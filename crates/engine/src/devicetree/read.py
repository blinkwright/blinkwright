# Reads the devicetree of the last build with Zephyr's own library, tries
# changes and tells what they mean. Runs in the Python of Zephyr. Gets a
# question as JSON on the input and answers with JSON.
import json
import logging
import os
import pickle
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ask = json.load(sys.stdin)
sys.path.insert(0, ask["library"])
from devicetree import edtlib  # noqa: E402

logging.disable(logging.CRITICAL)

# Shown in other ways, or only of use for the build.
HIDDEN = {"compatible", "status", "reg", "ranges", "interrupts", "interrupts-extended"}
KINDS = {
    "boolean": "switch",
    "int": "number",
    "array": "numbers",
    "uint8-array": "bytes",
    "string": "text",
    "string-array": "texts",
    "phandle": "reference",
    "phandles": "reference",
    "phandle-array": "reference",
}
GROUPS = [
    (
        "Communication",
        "uart usart lpuart serial i2c spi qspi octospi can fdcan usb usbd usbotg eth ethernet "
        "mdio i2s sai pdm radio ieee802154 bt hci smbus phy nfct sdmmc sdhc bluetooth wifi modem i3c",
    ),
    ("Pins", "gpio pin pinctrl gpiote exti"),
    ("Timers", "timer timers rtc pwm wdt watchdog wdog counter qdec systick dtimer lptim"),
    ("Analog", "dietemp adc dac comp comparator lpcomp temp vref vbat opamp"),
    ("Memory", "memory sram flash partition eeprom retention nvmc rram mram"),
]
# What the user connects things to comes first.
ORDER = ["Board", *(name for name, _ in GROUPS), "System"]


def short(node):
    if node.labels:
        return node.labels[0]
    # Each timer of an STM32 has a `pwm` without a name of its own.
    parent = node.parent
    return f"{parent.labels[0]}/{node.name}" if parent and parent.labels else node.name


def is_on(node):
    return node.status == "okay"


def sentences(text):
    return (text or "").strip()


def title(node):
    label = node.props.get("label")
    if label is not None and label.type == "string" and label.val:
        return label.val
    text = getattr(node, "title", None) or sentences(node.description)
    text = " ".join(re.split(r"\n\s*\n", text)[0].split())
    text = re.split(r"\. |\.$", text)[0]
    return text if len(text) <= 90 else text[:87].rstrip() + "…"


def group(node):
    if not node.path.startswith("/soc"):
        parent = node.parent
        if parent is not None and re.match(r"gpio-(leds|keys)|pwm-leds", parent.matching_compat or ""):
            return "Board"
    name = re.split(r"[@]", node.name)[0].lower()
    words = set(re.split(r"[^a-z0-9]+", re.sub(r"\d+\b", "", name)))
    for group, names in GROUPS:
        if words & set(names.split()):
            return group
    if node.path.startswith(("/soc", "/cpus", "/clocks")) or "clock" in name or "mco" in words:
        return "System"
    return "Board"


def functions():
    """The names of what a pin of an nRF chip can do."""
    file = Path(ask["library"]).parents[3] / "include/zephyr/dt-bindings/pinctrl/nrf-pinctrl.h"
    try:
        text = file.read_text(encoding="utf-8")
    except OSError:
        return {}
    found = re.findall(r"#define NRF_FUN_(\w+)\s+(\d+)U?\b", text)
    return {int(number): name for name, number in found if name not in ("POS", "MSK")}


FUNCTIONS = functions()


def gpio_pin(controller, number):
    label = short(controller)
    compat = controller.matching_compat or ""
    if compat.startswith("nordic,") and "port" in controller.props:
        return f"P{controller.props['port'].val}.{number:02}"
    letter = re.fullmatch(r"gpio([a-z])", label)
    if letter and compat.startswith("st,"):
        return f"P{letter[1].upper()}{number}"
    return f"{label} {number}"


def pins(node):
    found = []

    def add(name, role, note=""):
        if not name or all(pin["name"] != name for pin in found):
            found.append({"name": name, "role": role, "note": note, "shared": []})

    # The first state is the one while the device works.
    for conf in node.pinctrls[0].conf_nodes if node.pinctrls else []:
        nrf = [child for child in conf.children.values() if "psels" in child.props]
        for child in nrf:
            for value in child.props["psels"].val:
                role = FUNCTIONS.get(value >> 24 & 0xFF, "")
                pin = value & 0x1FF
                if pin != 0x1FF:
                    add(f"P{pin // 32}.{pin % 32:02}", role)
        if nrf:
            continue
        stm = re.fullmatch(r"(.+)_p([a-z])(\d+)", conf.name)
        if stm and "pinmux" in conf.props:
            add(f"P{stm[2].upper()}{stm[3]}", stm[1].upper())
        else:
            add("", conf.name)
    for name, prop in node.props.items():
        if prop.type != "phandle-array" or not re.search(r"(^|-)gpios?$", name):
            continue
        for entry in prop.val:
            if entry is None or "pin" not in entry.data:
                continue
            low = entry.data.get("flags", 0) & 1
            role = entry.name or name
            add(gpio_pin(entry.controller, entry.data["pin"]), role, "active low" if low else "")
    return found


def reference(node, data=()):
    name = f"&{node.labels[0]}" if node.labels else f"&{{{node.path}}}"
    return " ".join([name, *(str(value) for value in data)])


def written(prop):
    """A value as the user reads and writes it."""
    value = prop.val
    if prop.type == "boolean":
        return "y" if value else "n"
    if prop.type == "array":
        return " ".join(str(one) for one in value)
    if prop.type == "uint8-array":
        return value.hex(" ")
    if prop.type == "string-array":
        return ", ".join(value)
    if prop.type == "phandle":
        return reference(value)
    if prop.type == "phandles":
        return ", ".join(reference(one) for one in value)
    if prop.type == "phandle-array":
        parts = (reference(one.controller, one.data.values()) if one else "0" for one in value)
        return ", ".join(parts)
    if hasattr(value, "path"):
        return value.path
    return "" if value is None else str(value)


def origin(node, name):
    """The file and the line that set a property."""
    raw = node._node.props.get(name)
    file = getattr(raw, "filename", None)
    if not file:
        return None, None
    return os.path.normpath(os.path.join(ask["source"], file)), raw.lineno


def is_own(file):
    if file is not None and os.path.basename(file) == TRIED:
        return True
    return file is not None and Path(os.path.realpath(file)).is_relative_to(ROOT)


TRIED = "blinkwright-tried.dts"
ROOT = Path(os.path.realpath(ask["folder"]))


def specs(node):
    return node.binding.prop2specs if node.binding else {}


def is_shown(name):
    return not (
        name in HIDDEN
        or name.startswith(("#", "pinctrl-"))
        or name.endswith("-names")
    )


def properties(node):
    result = []
    for name, spec in specs(node).items():
        if not is_shown(name):
            continue
        prop = node.props.get(name)
        file, _ = origin(node, name)
        is_set = prop is not None and (file is not None or prop.type != "boolean")
        kind = KINDS.get(spec.type, "other")
        result.append(
            {
                "name": name,
                "kind": kind,
                "value": written(prop) if prop else ("n" if kind == "switch" else ""),
                "is_set": is_set,
                "own": is_own(file),
                "required": spec.required,
                "options": [str(one) for one in spec.enum or []],
                "help": sentences(spec.description),
            }
        )
    result.sort(key=lambda one: not one["is_set"])
    return result


def is_device(node):
    if "gpio-controller" in node._node.props:
        return True
    above = node.parent
    while above is not None:
        if "pinctrl" in (above.matching_compat or "") or above.name.startswith("pin"):
            return False
        above = above.parent
    return node.matching_compat is not None or (node.binding is not None and node.labels)


def device(edt, node):
    register = node.regs[0] if node.regs else None
    uses = [name.split(",")[-1] for name, one in edt.chosen_nodes.items() if one is node]
    file, _ = origin(node, "status")
    raw = node._node.props.get("compatible")
    return {
        "path": node.path,
        "name": short(node),
        "labels": list(node.labels),
        "title": title(node),
        "compatible": node.matching_compat or (raw.to_strings()[0] if raw else ""),
        "group": group(node),
        "on": is_on(node),
        "own": is_own(file) or any(is_own(origin(node, name)[0]) for name in node.props),
        "address": register.addr if register else None,
        "size": register.size if register else None,
        "uses": uses + [name for name in node.aliases if name not in uses],
        "pins": pins(node),
        "properties": properties(node),
        "help": sentences(node.description),
    }


def devices(edt):
    result = [device(edt, node) for node in edt.nodes if is_device(node)]
    result.sort(key=lambda one: ORDER.index(one["group"]))
    users = {}
    for one in result:
        for pin in one["pins"]:
            if one["on"] and pin["name"]:
                users.setdefault(pin["name"], []).append(one["name"])
    for one in result:
        for pin in one["pins"]:
            others = users.get(pin["name"], [])
            pin["shared"] = sorted({name for name in others if name != one["name"]})
    return result


def conflicts(edt, found):
    """Devices that are on and stand in each other's way, by place."""
    places = {}
    for node in edt.nodes:
        if is_on(node) and node.regs and is_device(node) and node.regs[0].size:
            key = (node.parent.path, node.regs[0].addr)
            places.setdefault(key, set()).add(short(node))
    for one in found:
        for pin in one["pins"]:
            if one["on"] and pin["name"]:
                places.setdefault(pin["name"], set()).add(one["name"])
    return {place: names for place, names in places.items() if len(names) > 1}


def new_conflicts(before, after):
    for place, names in after.items():
        # Boards have some of their own, such as an LED that also has a PWM.
        if names <= before.get(place, set()):
            continue
        who = " and ".join(sorted(names))
        if isinstance(place, str):
            yield f"{who} use the same pin {place}."
        else:
            yield f"{who} are the same hardware at {place[1]:#x}. Turn off one of them."


NUMBER = r"-?(?:0[xX][0-9a-fA-F]+|\d+)"
TARGET = r"&(?:[A-Za-z_]\w*|\{/[\w/,.@+-]*\})"


def quoted(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def statement(node, name, value):
    """The line of an overlay for a new value, or why there is none."""
    if name == "status":
        if value not in ("okay", "disabled"):
            raise ValueError("status can be okay or disabled")
        return f"status = {quoted(value)};"
    spec = specs(node).get(name)
    if spec is None:
        raise ValueError(f"{short(node)} has no property {name}")
    if not is_shown(name) or KINDS.get(spec.type) is None:
        raise ValueError(f"{name} cannot be changed here. Write it in the overlay")
    if spec.enum and value not in [str(one) for one in spec.enum]:
        choices = ", ".join(str(one) for one in spec.enum)
        raise ValueError(f"{name} can be {choices}, not {value}")
    if spec.type == "boolean":
        if value not in ("y", "n"):
            raise ValueError(f"{name} can be y or n")
        return f"{name};" if value == "y" else f"/delete-property/ {name};"
    if "\n" in value:
        raise ValueError(f"{name} cannot have several lines")
    if spec.type == "string":
        return f"{name} = {quoted(value)};"
    parts = [part.strip() for part in value.split(",")]
    if spec.type == "string-array":
        return f"{name} = {', '.join(quoted(part) for part in parts)};"
    if spec.type in ("int", "array"):
        many = "" if spec.type == "int" else rf"(?:\s+{NUMBER})*"
        if not re.fullmatch(NUMBER + many, value.strip()):
            wanted = "a number" if spec.type == "int" else "numbers with spaces between them"
            raise ValueError(f"{name} needs {wanted}, not {value or 'nothing'}")
        numbers = (f"({one})" if one.startswith("-") else one for one in value.split())
        return f"{name} = <{' '.join(numbers)}>;"
    if spec.type == "uint8-array":
        if not re.fullmatch(r"[0-9a-fA-F]{2}(\s+[0-9a-fA-F]{2})*", value.strip()):
            raise ValueError(f"{name} needs bytes like 01 ff")
        return f"{name} = [{value.strip()}];"
    if not all(re.fullmatch(rf"{TARGET}(\s+{NUMBER})*", part) for part in parts):
        raise ValueError(f"{name} needs a reference like &gpio0 13 1, not {value or 'nothing'}")
    return f"{name} = {', '.join(f'<{part}>' for part in parts)};"


def find(edt, wanted):
    name = wanted.lstrip("&")
    node = edt.label2node.get(name)
    if node is None:
        names = (one for one in edt.nodes if wanted in (one.path, short(one), *one.aliases))
        node = next(names, None)
    return node


def explain_missing(name, wanted):
    what = "pins" if wanted.startswith("pinctrl-") else f"a value for {wanted}"
    return f"{name} needs {what} first. The board gives none, so write {wanted} in the overlay"


def parse(old, text):
    with tempfile.TemporaryDirectory() as folder:
        file = os.path.join(folder, TRIED)
        Path(file).write_text(text, encoding="utf-8")
        try:
            return edtlib.EDT(
                file,
                old.bindings_dirs,
                workspace_dir=folder,
                default_prop_types=True,
                infer_binding_for_paths=["/zephyr,user"],
            )
        except Exception as error:
            missing = re.search(r"'([\w,#-]+)' is marked as required .* <Node (\S+) in", str(error))
            if missing:
                node = find(old, missing[2])
                name = short(node) if node else missing[2]
                raise ValueError(explain_missing(name, missing[1])) from None
            text = re.sub(rf"\S*{TRIED}(:\d+(:\d+)?)?:?\s*", "", str(error))
            text = re.sub(r" in /\S+/(\S+?\.yaml)", r" in \1", text)
            raise ValueError(" ".join(text.split())) from None


def preprocess():
    """Does what Zephyr's build does first, with the files as they are now."""
    import yaml

    with open(build.parent / "build_info.yml", encoding="utf-8") as file:
        info = yaml.safe_load(file)["cmake"]["devicetree"]
    overlays = info.get("user-files") or [ask["overlay"]]
    files = [*info["files"], *overlays, *info.get("extra-user-files", [])]
    command = [ask["compiler"], "-x", "assembler-with-cpp", "-nostdinc"]
    for folder in info["include-dirs"]:
        command += ["-isystem", folder]
    for file in files:
        if os.path.isfile(file):
            command += ["-include", file]
    empty = Path(ask["library"]).parents[3] / "misc/empty_file.c"
    command += ["-undef", "-D__DTS__", "-E", str(empty)]
    done = subprocess.run(command, cwd=ask["source"], capture_output=True, encoding="utf-8")
    if done.returncode:
        error = next((line for line in done.stderr.splitlines() if "error" in line), "")
        raise ValueError(error or "the devicetree cannot be read")
    return done.stdout


build = Path(ask["build"])
with open(build / "edt.pickle", "rb") as file:
    old = pickle.load(file)

edits, problems, blocks = [], [], []
if ask["outdated"]:
    try:
        text = preprocess()
        old = parse(old, text)
    except ValueError as error:
        problems.append(f"The overlay has an error: {error}")
else:
    text = (build / "zephyr.dts.pre").read_text(encoding="utf-8")
for change in ask["changes"] if not problems else []:
    node = find(old, change["device"])
    if node is None:
        problems.append(f"there is no device {change['device']}")
        continue
    try:
        line = statement(node, change["property"], change["value"])
    except ValueError as error:
        problems.append(str(error))
        continue
    file, number = origin(node, change["property"])
    edits.append(
        {
            "path": node.path,
            "labels": list(node.labels),
            "property": change["property"],
            "statement": line,
            "file": file,
            "line": number,
        }
    )
    blocks.append(f"&{{{node.path}}} {{ {line} }};")

def useless(edt):
    """Devices that were turned on inside of one that is off."""
    for change in ask["changes"]:
        node = find(edt, change["device"])
        if node and change["property"] == "status" and change["value"] == "okay" and node.parent:
            if not is_on(node.parent):
                yield f"{short(node)} does nothing while {short(node.parent)} is off."


new = old
if blocks and not problems:
    try:
        new = parse(old, "\n".join([text, *blocks, ""]))
    except ValueError as error:
        problems.append(str(error))

found = devices(new)
warnings = []
if new is not old:
    before = conflicts(old, devices(old))
    warnings = list(new_conflicts(before, conflicts(new, found)))
    warnings.extend(useless(new))
model = new.get_node("/")._node.props.get("model")
json.dump(
    {"board": model.to_string() if model else "", "devices": found, "warnings": warnings, "problems": problems, "edits": edits}, sys.stdout
)
