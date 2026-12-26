# Reads the devicetree of the last build with Zephyr's own library, tries
# changes and tells what they mean. Runs in the Python of Zephyr. Gets a
# question as JSON on the input and answers with JSON.
import difflib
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
    if node.on_buses and node.on_buses[0] in ("i2c", "spi"):
        return "Board"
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


def nrf_pin(value):
    """The number of a pin and what it does, from an entry of `psels`."""
    return value & 0x1FF, value >> 24 & 0xFF


def nrf_name(pin):
    return f"P{pin // 32}.{pin % 32:02}"


def gpio_pin(controller, number):
    label = short(controller)
    compat = controller.matching_compat or ""
    if compat.startswith("nordic,") and "port" in controller.props:
        return f"P{controller.props['port'].val}.{number:02}"
    letter = re.fullmatch(r"gpio([a-z])", label)
    if letter and compat.startswith("st,"):
        return f"P{letter[1].upper()}{number}"
    return f"{label} {number}"


def controllers(edt):
    """All pins of the chip by name, with their controller and number."""
    result = {}
    for node in edt.nodes:
        if "gpio-controller" not in node._node.props:
            continue
        compat = node.matching_compat or ""
        if not compat.startswith(("nordic,", "st,")) or not node.labels:
            continue
        count = node.props["ngpios"].val if "ngpios" in node.props else 32
        for number in range(count):
            result[gpio_pin(node, number)] = (node, number)
    return result


def stm_label(node):
    """`usart2_tx_pa2` is the signal `usart2_tx` at the pin PA2."""
    found = re.fullmatch(r"(.+)_p([a-z])(\d+)", node.name)
    if found and "pinmux" in node.props:
        return found[1], f"P{found[2].upper()}{found[3]}"
    return None


def stm_pins(signal):
    """Where ST allows a signal. Zephyr drops the unused ones after reading."""
    found = re.findall(rf"\b{re.escape(signal)}_p([a-z])(\d+)\s*:", TEXT)
    return sorted({(port.upper(), int(number)) for port, number in found})


def pins(node):
    found = []

    def add(name, role, note="", options=()):
        if not name or all(pin["name"] != name for pin in found):
            one = {"name": name, "role": role, "note": note, "shared": []}
            found.append({**one, "options": list(options)})

    # The first state is the one while the device works.
    for conf in node.pinctrls[0].conf_nodes if node.pinctrls else []:
        nrf = [child for child in conf.children.values() if "psels" in child.props]
        for child in nrf:
            for value in child.props["psels"].val:
                pin, function = nrf_pin(value)
                if pin != 0x1FF:
                    role = FUNCTIONS.get(function, "")
                    add(nrf_name(pin), role, options=PINS if role else ())
        if nrf:
            continue
        stm = stm_label(conf)
        if stm:
            options = [f"P{port}{number}" for port, number in stm_pins(stm[0])]
            add(stm[1], stm[0].upper(), options=options)
        else:
            add("", conf.name)
    for name, prop in node.props.items():
        if prop.type != "phandle-array" or not re.search(r"(^|-)gpios?$", name):
            continue
        for entry in prop.val:
            if entry is None or "pin" not in entry.data:
                continue
            low = entry.data.get("flags", 0) & 1
            pin = gpio_pin(entry.controller, entry.data["pin"])
            can_move = len(prop.val) == 1 and pin in PINS
            add(pin, name, "active low" if low else "", PINS if can_move else ())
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


def binding(node):
    """Newer versions of Zephyr have it as a public name, older ones do not."""
    return getattr(node, "binding", None) or getattr(node, "_binding", None)


def specs(node):
    found = binding(node)
    return found.prop2specs if found else {}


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
    return node.matching_compat is not None or (binding(node) is not None and node.labels)


def device(edt, node):
    register = node.regs[0] if node.regs else None
    uses = [name.split(",")[-1] for name, one in edt.chosen_nodes.items() if one is node]
    file, _ = origin(node, "status")
    raw = node._node.props.get("compatible")
    return {
        "path": node.path,
        "bus": node.buses[0] if node.buses and node.buses[0] in ("i2c", "spi") else "",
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
    return line_of(specs(node), short(node), name, value)


def line_of(all_specs, device, name, value):
    spec = all_specs.get(name)
    if spec is None:
        raise ValueError(f"{device} has no property {name}")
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


def move(node, role, name):
    """Puts a signal on another pin. Gives a node, a property and its line for
    each place to change."""
    pin = next((one for one in pins(node) if one["role"] == role), None)
    if pin is None:
        raise ValueError(f"{short(node)} has no pin for {role}")
    if name not in pin["options"]:
        raise ValueError(f"{role} of {short(node)} cannot use {name}")
    if role in node.props:
        entry = node.props[role].val[0]
        controller, number = PINS[name]
        data = [number if key == "pin" else value for key, value in entry.data.items()]
        yield node, role, f"{role} = <{reference(controller, data)}>;"
        return
    # The state for sleep has the same pins.
    for state, pinctrl in enumerate(node.pinctrls):
        labels = [conf.labels[0] for conf in pinctrl.conf_nodes if conf.labels]
        for conf in pinctrl.conf_nodes:
            stm = stm_label(conf)
            if stm and stm[1] == pin["name"] and stm[0] in (role.lower(), "analog"):
                changed = f"{stm[0]}_{name.lower()}"
                if not re.search(rf"\b{changed}\s*:", TEXT):
                    raise ValueError(f"{changed} is not known. Write it in the overlay")
                labels = [changed if label == conf.name else label for label in labels]
                targets = " ".join(f"&{label}" for label in labels)
                yield node, f"pinctrl-{state}", f"pinctrl-{state} = <{targets}>;"
            for child in conf.children.values():
                psels = child.props["psels"].val if "psels" in child.props else []
                parts = [nrf_pin(value) for value in psels]
                if role not in [FUNCTIONS.get(function) for _, function in parts]:
                    continue
                values = (psel(*part, role, name) for part in parts)
                yield child, "psels", f"psels = {', '.join(f'<{one}>' for one in values)};"


def psel(pin, function, role, name):
    known = FUNCTIONS.get(function)
    if known == role:
        controller, number = PINS[name]
        port, pin = controller.props["port"].val, number
    else:
        port, pin = divmod(pin, 32)
    if known is None or port * 32 + pin == 0x1FF:
        raise ValueError(f"the pins beside {role} are not known. Write them in the overlay")
    return f"NRF_PSEL({known}, {port}, {pin})"


def without_macros(line):
    """The tried text comes after the preprocessor."""
    numbers = {name: number for number, name in FUNCTIONS.items()}

    def value(found):
        return str(numbers[found[1]] << 24 | int(found[2]) * 32 + int(found[3]))

    return re.sub(r"NRF_PSEL\((\w+), (\d+), (\d+)\)", value, line)


def binding_files():
    for folder in old.bindings_dirs:
        for place, _, names in os.walk(folder):
            yield from (os.path.join(place, one) for one in names if one.endswith(".yaml"))


def parts(files):
    """The devices that these files describe and that sit on a bus."""
    known = {os.path.basename(file): file for file in ALL_BINDINGS}
    for file in files:
        try:
            binding = edtlib.Binding(file, known)
        except Exception:
            continue
        if binding.on_bus in ("i2c", "spi") and binding.compatible:
            yield binding


def is_open(name, spec):
    """The user has to give a value."""
    return spec.required and spec.const is None and name not in ("reg", "compatible")


def search_parts(words):
    words = words.lower().split()
    found = []
    for file in ALL_BINDINGS:
        text = Path(file).read_text(encoding="utf-8", errors="replace").lower()
        if "compatible:" not in text or not all(word in text for word in words):
            continue
        # A name says more than a text.
        name = os.path.basename(file).lower()
        found.append((not all(word in name for word in words), name, file))
    result = []
    for binding in parts(file for _, _, file in sorted(found)[:MOST_PARTS]):
        text = binding.title or " ".join(sentences(binding.description).split("\n\n")[0].split())
        needs = [
            {
                "name": name,
                "kind": KINDS.get(spec.type, "other"),
                "value": "" if spec.default is None else str(spec.default),
                "is_set": False,
                "own": True,
                "required": True,
                "options": [str(one) for one in spec.enum or []],
                "help": sentences(spec.description),
            }
            for name, spec in binding.prop2specs.items()
            if is_open(name, spec)
        ]
        one = {"compatible": binding.compatible, "title": text, "bus": binding.on_bus}
        result.append({**one, "help": sentences(binding.description), "needs": needs})
    return result


def add(edt, new):
    """The text of an overlay for a new device on a bus."""
    bus = find(edt, new["bus"])
    if bus is None or not bus.buses:
        raise ValueError(f"{new['bus']} is not a bus of this board")
    vendor = new["compatible"].split(",")
    name = f"{new['compatible']}-{bus.buses[0]}.yaml", f"{new['compatible']}.yaml"
    files = [file for file in ALL_BINDINGS if os.path.basename(file) in name]
    files = files or [
        file
        for file in ALL_BINDINGS
        if f'"{new["compatible"]}"' in Path(file).read_text(encoding="utf-8", errors="replace")
    ]
    fits = (one for one in parts(files) if one.compatible == new["compatible"])
    binding = next((one for one in fits if one.on_bus in bus.buses), None)
    if binding is None:
        raise ValueError(f"Zephyr has no {new['compatible']} for {bus.buses[0]}")
    address = new["address"]
    for child in bus.children.values():
        if child.regs and child.regs[0].addr == address:
            raise ValueError(f"{short(child)} already has {address:#x} on {short(bus)}")
    if bus.buses[0] == "i2c" and not 0x08 <= address <= 0x77:
        raise ValueError("an I2C address lies between 0x08 and 0x77. The datasheet tells it")
    label = new["name"] or re.sub(r"\W", "_", vendor[-1]).lower()
    if not re.fullmatch(r"[a-z_]\w*", label):
        raise ValueError("a name has letters, digits and _, and begins with a letter")
    if label in edt.label2node:
        raise ValueError(f"there is already a device {label}. Choose another name")
    lines = [f'compatible = "{new["compatible"]}";', f"reg = <{address:#x}>;"]
    values = {one["name"]: one["value"] for one in new["properties"]}
    for wanted, spec in binding.prop2specs.items():
        if spec.const is not None and spec.type == "int":
            lines.append(f"{wanted} = <{spec.const}>;")
        elif is_open(wanted, spec) and not values.get(wanted):
            raise ValueError(f"{label} needs a value for {wanted}")
    all_specs = binding.prop2specs
    lines += [line_of(all_specs, label, *one) for one in values.items() if one[1]]
    inside = "\n".join(f"\t\t{line}" for line in lines)
    child = f"\t{label}: {label}@{address:x} {{\n{inside}\n\t}};\n"
    first = select_pin(edt, bus, new) + ("" if is_on(bus) else '\tstatus = "okay";\n')
    return f"{reference(bus)} {{\n{first}{child}}};\n"


def select_pin(edt, bus, new):
    """A device on SPI listens while its own pin is low."""
    if bus.buses[0] != "spi":
        return ""
    selects = bus.props["cs-gpios"].val if "cs-gpios" in bus.props else []
    if new["address"] < len(selects):
        return ""
    if new["address"] > len(selects):
        raise ValueError(f"the next free number on {short(bus)} is {len(selects)}")
    if not new["select"]:
        raise ValueError(f"{short(bus)} has no select pin for this number. Choose one")
    if new["select"] not in PINS:
        raise ValueError(f"the board has no pin {new['select']}")
    controller, number = PINS[new["select"]]
    entries = [reference(one.controller, one.data.values()) for one in selects if one]
    entries.append(f"{reference(controller)} {number} GPIO_ACTIVE_LOW")
    return f"\tcs-gpios = {', '.join(f'<{one}>' for one in entries)};\n"


def missing_options(files):
    """Options of the kernel that the drivers of new devices need."""
    try:
        config = (build / ".config").read_text(encoding="utf-8")
    except OSError:
        return []
    wanted = []
    for new in ask["additions"]:
        bus = find(old, new["bus"])
        if bus is not None and bus.buses:
            wanted.append(bus.buses[0].upper())
        for file in files:
            if f'"{new["compatible"]}"' in Path(file).read_text(encoding="utf-8", errors="replace"):
                folder = os.path.basename(os.path.dirname(os.path.dirname(file)))
                folder = folder if folder in DRIVERS else os.path.basename(os.path.dirname(file))
                wanted.append(DRIVERS.get(folder, ""))
    result = []
    for name in wanted:
        if name and name not in result and f"CONFIG_{name}=y" not in config.splitlines():
            result.append(name)
    return result


# The option that turns on the drivers of a folder of bindings.
DRIVERS = {
    "sensor": "SENSOR",
    "display": "DISPLAY",
    "rtc": "RTC",
    "gpio": "GPIO",
    "led": "LED",
    "led_strip": "LED_STRIP",
    "mtd": "FLASH",
    "flash_controller": "FLASH",
    "adc": "ADC",
    "dac": "DAC",
    "input": "INPUT",
    "can": "CAN",
    "ethernet": "NET_L2_ETHERNET",
    "eeprom": "EEPROM",
    "regulator": "REGULATOR",
}
MOST_PARTS = 40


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


def preprocess(without=""):
    """Does what Zephyr's build does first, with the files as they are now. Can
    leave out what stands between the two lines of `without`."""
    import yaml

    with open(build.parent / "build_info.yml", encoding="utf-8") as file:
        info = yaml.safe_load(file)["cmake"]["devicetree"]
    overlays = info.get("user-files") or [ask["overlay"]]
    files = [*info["files"], *overlays, *info.get("extra-user-files", [])]
    command = [ask["compiler"], "-x", "assembler-with-cpp", "-nostdinc"]
    for folder in info["include-dirs"]:
        command += ["-isystem", folder]
    folder = tempfile.TemporaryDirectory()
    for number, file in enumerate(files):
        file = os.path.join(ask["source"], file)
        if not os.path.isfile(file):
            continue
        if without:
            text = Path(file).read_text(encoding="utf-8", errors="replace")
            begin, end = text.find(without[0]), text.find(without[1])
            if 0 <= begin < end:
                # What it includes is still beside the original.
                command += ["-iquote", os.path.dirname(file)]
                file = os.path.join(folder.name, f"{number}.overlay")
                text = text[:begin] + text[end + len(without[1]) :]
                Path(file).write_text(text, encoding="utf-8")
        command += ["-include", file]
    empty = Path(ask["library"]).parents[3] / "misc/empty_file.c"
    command += ["-undef", "-D__DTS__", "-E", str(empty)]
    done = subprocess.run(command, cwd=ask["source"], capture_output=True, encoding="utf-8")
    folder.cleanup()
    if done.returncode:
        error = next((line for line in done.stderr.splitlines() if "error" in line), "")
        raise ValueError(error or "the devicetree cannot be read")
    return done.stdout


PARTITION = "zephyr,mapped-partition"
OF_PARTITIONS = ("fixed-partitions", "fixed-subpartitions", "nordic,owned-partitions")
KIB = 1024
# These erase in blocks of different sizes, which the devicetree does not tell.
SECTORS = {
    "st,stm32f2-flash-controller": [16, 16, 16, 16, 64, *[128] * 7],
    "st,stm32f4-flash-controller": [16, 16, 16, 16, 64, *[128] * 7] * 2,
}


def is_partition(node):
    above = node.parent and node.parent.compats
    return PARTITION in node.compats or any(one in OF_PARTITIONS for one in above or [])


def cells(node, name):
    raw = node._node.props.get(name)
    return raw.to_nums() if raw else []


def memory_size(node):
    if "size-in-bytes" in node.props:
        return node.props["size-in-bytes"].val[0]
    if "size" in node.props:
        # Of a memory on SPI, in bits.
        size = node.props["size"].val
        return size // 8 if isinstance(size, int) else None
    return node.regs[0].size if node.regs else None


def memory_of(node):
    above = node.parent
    while above is not None:
        if not is_partition(above) and "partition" not in (above.matching_compat or ""):
            if memory_size(above) and above.name != "soc":
                return above
        above = above.parent
    return None


def lock(node):
    """Why this program cannot write a partition again as it is."""
    if cells(node.parent, "#address-cells") + cells(node.parent, "#size-cells") != [1, 1]:
        return "Its address has more than 32 bits"
    if node.children:
        return "It is divided again"
    if "nordic,owned-partitions" in node.parent.compats:
        return "It has rights for other cores"
    known = {"compatible", "label", "reg", "read-only", "#address-cells", "#size-cells"}
    others = [name for name in node._node.props if name not in {*known, "ranges", "phandle"}]
    return f"It also has {others[0]}" if others else ""


def partition(edt, node):
    # The register of a mapped one is its address in the chip, not in the memory.
    numbers = cells(node, "reg")
    many = (cells(node.parent, "#address-cells") or [1])[0]
    label = node._node.props.get("label")
    return {
        "name": node.labels[0] if node.labels else node.path,
        "title": label.to_string() if label else "",
        "offset": joined(numbers[:many]),
        "size": joined(numbers[many:]),
        "read_only": "read-only" in node._node.props,
        "is_mapped": PARTITION in node.compats,
        "locked": lock(node),
        "holds_program": edt.chosen_nodes.get("zephyr,code-partition") in family(node),
    }


def joined(numbers):
    return sum(one << 32 * place for place, one in enumerate(reversed(numbers)))


def family(node):
    return [node, *(one for child in node.children.values() for one in family(child))]


def memories(edt):
    found = {}
    for node in edt.nodes:
        usual = {"soc-nv-flash", "jedec,spi-nor", "nordic,qspi-nor"}
        if is_on(node) and usual & set(node.compats) and memory_size(node):
            found.setdefault(node.path, (node, []))
        if is_partition(node) and not is_partition(node.parent) and node.regs:
            memory = memory_of(node)
            above = node.parent
            while above is not None and not is_partition(above):
                above = above.parent
            if memory is not None and above is None:
                found.setdefault(memory.path, (memory, []))[1].append(node)
    result = [about_memory(edt, *one) for one in found.values()]
    return sorted(result, key=lambda one: not one["is_main"])


def about_memory(edt, node, inner):
    sectors = []
    for compat in node.parent.compats if node.parent else []:
        sectors = SECTORS.get(compat, [])
    block = node.props["erase-block-size"].val if "erase-block-size" in node.props else 0
    size = memory_size(node)
    is_inside = "soc-nv-flash" in node.compats
    box = next((one.parent for one in inner), node.children.get("partitions"))
    parts = sorted((partition(edt, one) for one in inner), key=lambda one: one["offset"])
    return {
        "name": short(node),
        "path": node.path,
        "size": size,
        "address": node.regs[0].addr if is_inside and node.regs else None,
        "block": 0 if sectors else block or (0 if is_inside else 4 * KIB),
        "sectors": [one * KIB for one in sectors],
        "reference": reference(node),
        # The node around the partitions, if there is one.
        "box": reference(box) if box is not None else "",
        "box_name": box.name if box is not None and box.parent is node else "",
        "is_mapped": is_inside and "ranges" in node._node.props and mapped_exists(),
        "is_main": edt.chosen_nodes.get("zephyr,flash") is node,
        "partitions": parts,
    }


def mapped_exists():
    """Zephyr before 4.4 has no such partitions."""
    files = (os.path.join(one, "mtd", f"{PARTITION}.yaml") for one in old.bindings_dirs)
    return any(os.path.isfile(file) for file in files)


def partitions(text, problems):
    """The memories as the board has them, and with what the project adds."""
    now, base = old, old
    try:
        marks = ask["marks"]
        kept = Path(ask["overlay"])
        kept = kept.read_text(encoding="utf-8", errors="replace") if kept.is_file() else ""
        if marks[0] in kept:
            text = preprocess(marks)
            base = parse(old, text)
        if ask["block"] is not None:
            now = parse(old, f"{text}\n{ask['block']}\n")
    except ValueError as error:
        problems.append(str(error))
    try:
        config = (build / ".config").read_text(encoding="utf-8").splitlines()
    except OSError:
        config = []
    program = build / "zephyr.bin"
    return {
        "base": memories(base),
        "now": memories(now),
        "problems": problems,
        "has_program_partition": "zephyr,code-partition" in base.chosen_nodes,
        "uses_slot": "CONFIG_USE_DT_CODE_PARTITION=y" in config,
        "by_nordic": "CONFIG_PARTITION_MANAGER_ENABLED=y" in config,
        "program": program.stat().st_size if program.is_file() else 0,
    }


def described(all_specs):
    return [
        {
            "name": name,
            "kind": KINDS.get(spec.type, "other"),
            "value": "" if spec.default is None else str(spec.default),
            "is_set": False,
            "own": False,
            "required": spec.required,
            "options": [str(one) for one in spec.enum or []],
            "help": sentences(spec.description),
        }
        for name, spec in all_specs.items()
        if name != "compatible"
    ]


def first_line(text):
    """What a binding says about itself, without reading all of it."""
    found = re.search(r"^(?:title|description):\s*[|>]?[-+]?\s*(\S.*)$", text, re.MULTILINE)
    line = found[1].strip().strip("\"'") if found else ""
    return line if len(line) <= 120 else line[:119].rstrip() + "…"


def known(edt):
    wanted = set(ask["compatible"])
    nodes = []
    for node in edt.nodes:
        compat = node.matching_compat or ""
        wanted.add(compat)
        if node.labels or node.path in ("/chosen", "/aliases", "/"):
            nodes.append(
                {
                    "labels": list(node.labels),
                    "path": node.path,
                    "compatible": compat,
                    "on": is_on(node),
                    "title": title(node),
                }
            )
    names, files = {}, []
    for file in ALL_BINDINGS:
        text = Path(file).read_text(encoding="utf-8", errors="replace")
        found = re.search(r"^compatible:\s*[\"']?([^\s\"'#]+)", text, re.MULTILINE)
        if found:
            names.setdefault(found[1], first_line(text))
            if found[1] in wanted:
                files.append(file)
    paths = {os.path.basename(file): file for file in ALL_BINDINGS}
    kinds = {}
    for file in files:
        try:
            binding = edtlib.Binding(file, paths)
        except Exception:
            continue
        # The same chip on I2C and on SPI: what one of them allows is right.
        one = kinds.setdefault(binding.compatible, {"properties": {}, "inner": {}, "help": ""})
        one["help"] = one["help"] or sentences(binding.description)
        for place, specs_ in (("properties", binding), ("inner", binding.child_binding)):
            for about in described(specs_.prop2specs) if specs_ else []:
                one[place].setdefault(about["name"], about)
    return {
        "nodes": nodes,
        "names": [{"compatible": name, "title": text} for name, text in sorted(names.items())],
        "kinds": [
            {
                "compatible": name,
                "help": one["help"],
                "properties": list(one["properties"].values()),
                "inner": list(one["inner"].values()),
            }
            for name, one in kinds.items()
        ],
    }


def place_of(message, text):
    """Where the mistake is. Of a wrong value only the device is told."""
    found = re.search(r"([^\s:'\"]+):(\d+)(?::(\d+)| \(column (\d+)\))?", message)
    if found and TRIED not in found[1] and not found[1].endswith((".yaml", ".py")):
        return found[1], int(found[2]), int(found[3] or found[4] or 1)
    node = re.search(r"(/[\w@,./+-]+)", message)
    wanted = re.search(r"'([\w,#.+-]+)'", message)
    if not node:
        return None
    from devicetree import dtlib

    with tempfile.TemporaryDirectory() as folder:
        file = os.path.join(folder, TRIED)
        Path(file).write_text(text, encoding="utf-8")
        try:
            raw = dtlib.DT(file).get_node(node[1].rstrip(".,:"))
        except Exception:
            return None
    # The property itself, else the last line about this device.
    own = [raw.props[wanted[1]]] if wanted and wanted[1] in raw.props else raw.props.values()
    places = [(one.filename, one.lineno) for one in own if getattr(one, "filename", None)]
    mine = [one for one in places if is_own(os.path.join(ask["source"], one[0]))]
    return (*(mine or places)[-1], 1) if places else None


def plain(message):
    """What Zephyr's library says, in words for people who do not know it."""
    message = re.sub(r"^\S+?:\d+(:\d+| \(column \d+\))?:\s*", "", " ".join(message.split()))
    message = re.sub(r"^(fatal error|parse error|error):\s*", "", message)

    def device(path):
        node = find(old, path)
        return short(node) if node else path.rsplit("/", 1)[-1]

    label = re.search(r"undefined node label '([^']+)'", message, re.IGNORECASE)
    if label:
        close = difflib.get_close_matches(label[1], old.label2node, 1, 0.7)
        hint = f" Did you mean &{close[0]}?" if close else ""
        return f"This board has no device &{label[1]}.{hint}"
    header = re.match(r"(\S+): No such file or directory", message)
    if header:
        return f"The file {header[1]} was not found."
    unknown = re.match(r"'(\S+)' appears in (\S+) .*not declared", message)
    if unknown:
        return f"{device(unknown[2])} has no property {unknown[1]}."
    needed = re.match(r"'(\S+)' is marked as required .*<Node (\S+) in", message)
    if needed:
        return f"{device(needed[2])} needs a value for {needed[1]}."
    limited = re.match(
        r"value of property '(\S+)' on (\S+) in .*?\((.*)\) is not in 'enum' list.*\(\[(.*)\]\)",
        message,
    )
    if limited:
        choices = limited[4].replace("'", "")
        return f"{limited[1]} of {device(limited[2])} can be {choices}, not {limited[3]}."
    form = re.match(
        r"expected property '(\S+)' (?:on|at) (\S+) in .* to be assigned with '(.*)', not '(.*)'",
        message,
    )
    if form:
        return f"Write {form[3]} in {device(form[2])}, not {form[4]}"
    if re.match(r"expected ';' or ','", message, re.IGNORECASE):
        return "A ; is missing, often at the end of the line before."
    message = re.sub(r"\S*" + TRIED + r"(:\d+(:\d+)?)?:?\s*", "", message)
    message = re.sub(r"/\S+/(\S+?\.yaml)", r"\1", message)
    return message[:1].upper() + message[1:]


def check_files(problems):
    try:
        text = preprocess()
    except ValueError as error:
        message, text = str(error), ""
    else:
        with tempfile.TemporaryDirectory() as folder:
            file = os.path.join(folder, TRIED)
            Path(file).write_text(text, encoding="utf-8")
            try:
                edtlib.EDT(
                    file,
                    old.bindings_dirs,
                    workspace_dir=folder,
                    default_prop_types=True,
                    infer_binding_for_paths=["/zephyr,user"],
                )
                return []
            except Exception as error:
                message = str(error)
    place = place_of(message, text)
    if place is None or place[0].endswith("misc/empty_file.c"):
        # The text ended too early, which is seen only after the last file.
        lines = Path(ask["overlay"]).read_text(encoding="utf-8") if place else ""
        place = (ask["overlay"], max(1, len(lines.splitlines())), 1)
        if lines:
            message = "The end of a block is missing. Close each { with };"
    message = plain(message)
    return [
        {
            "file": os.path.normpath(os.path.join(ask["source"], place[0])),
            "line": place[1],
            "column": place[2],
            "error": True,
            "message": message,
        }
    ]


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

if ask["wants"] == "check":
    json.dump(check_files(problems), sys.stdout)
    sys.exit()
if ask["wants"] == "partitions":
    json.dump(partitions(text, problems), sys.stdout)
    sys.exit()
TEXT = "" if problems else text
PINS = controllers(old)
needs_bindings = ask["additions"] or ask["parts"] is not None or ask["wants"]
ALL_BINDINGS = list(binding_files()) if needs_bindings else []
if ask["wants"] == "known":
    json.dump(known(old), sys.stdout)
    sys.exit()
if ask["parts"] is not None:
    json.dump(search_parts(ask["parts"]), sys.stdout)
    sys.exit()

base, added, tried = old, [], []
for new in ask["additions"] if not problems else []:
    try:
        added.append(add(base, new))
        tried.append(added[-1].replace("GPIO_ACTIVE_LOW", "1"))
        base = parse(old, "\n".join([text, *tried]))
    except ValueError as error:
        problems.append(str(error))
        break
for change in ask["changes"] if not problems else []:
    node = find(base, change["device"])
    if node is None:
        problems.append(f"there is no device {change['device']}")
        continue
    name, value = change["property"], change["value"]
    try:
        if name.startswith("pin:"):
            lines = list(move(node, name[4:], value))
            if not lines:
                raise ValueError(f"{name[4:]} of {short(node)} cannot be moved here")
        else:
            lines = [(node, name, statement(node, name, value))]
    except ValueError as error:
        problems.append(str(error))
        continue
    for target, name, line in lines:
        file, number = origin(target, name)
        if file and os.path.basename(file) == TRIED:
            file, number = None, None
        edits.append(
            {
                "path": target.path,
                "labels": list(target.labels),
                "property": name,
                "statement": line,
                "file": file,
                "line": number,
            }
        )
        blocks.append(f"&{{{target.path}}} {{ {without_macros(line)} }};")
    if change["property"].startswith("pin:"):
        # Pins share a line, so the next one has to know of this.
        try:
            base = parse(old, "\n".join([text, *tried, *blocks, ""]))
        except ValueError as error:
            problems.append(str(error))
            break


def useless(edt):
    """Devices that were turned on inside of one that is off."""
    for change in ask["changes"]:
        node = find(edt, change["device"])
        if node and change["property"] == "status" and change["value"] == "okay" and node.parent:
            if not is_on(node.parent):
                yield f"{short(node)} does nothing while {short(node.parent)} is off."


new = base
if blocks and not problems:
    try:
        new = parse(old, "\n".join([text, *tried, *blocks, ""]))
    except ValueError as error:
        problems.append(str(error))

found = devices(new)
warnings = []
if new is not old:
    before = conflicts(old, devices(old))
    warnings = list(new_conflicts(before, conflicts(new, found)))
    warnings.extend(useless(new))
model = new.get_node("/")._node.props.get("model")
answer = {
    "board": model.to_string() if model else "",
    "devices": found,
    "warnings": warnings,
    "problems": problems,
    "blocks": added,
    "edits": edits,
    "options": missing_options(ALL_BINDINGS),
}
json.dump(answer, sys.stdout)
