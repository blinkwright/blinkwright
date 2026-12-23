# Reads the options of a Zephyr or ESP-IDF project with the library of that
# system, tries changes, and tells what they do. Runs in the Python of the
# system. The input and the output are JSON. Writes only to `output`.
import difflib
import json
import os
import re
import sys

MOST_FOUND = 100
LONGEST_HELP = 300

answer, sys.stdout = sys.stdout, sys.stderr
ask = json.load(sys.stdin)
os.environ.update(ask["environment"])
if ask["environment_file"]:
    with open(ask["environment_file"], encoding="utf-8") as file:
        os.environ.update({k: str(v) for k, v in json.load(file).items()})
if ask["library"]:
    sys.path.insert(0, ask["library"])
try:
    import esp_kconfiglib.core as kconfig
except ImportError:
    import kconfiglib as kconfig

tree = kconfig.Kconfig(ask["root"], warn_to_stderr=False)


def absolute(path):
    return os.path.normcase(os.path.realpath(path))


def load():
    """Returns the files of the user, in the order in which they count."""
    if ask["build_info"]:
        import yaml

        with open(ask["build_info"], encoding="utf-8") as file:
            info = yaml.safe_load(file)["cmake"]["kconfig"]
        for index, path in enumerate(info["files"]):
            tree.load_config(path, replace=index == 0)
        return info.get("user-files") or []
    tree.load_config(os.environ["KCONFIG_CONFIG"])
    return [os.environ["KCONFIG_CONFIG"]]


def assigned(path):
    """The options that a file sets."""
    names = set()
    with open(path, encoding="utf-8") as file:
        for line in file:
            line = line.strip()
            if line.startswith("# CONFIG_") and line.endswith(" is not set"):
                names.add(line[9 : -len(" is not set")])
            elif line.startswith("CONFIG_"):
                names.add(line[7:].partition("=")[0].strip())
    return names


files = load()
set_in = [assigned(path) for path in files]


def missing(condition):
    parts = kconfig.split_expr(condition, kconfig.AND)
    return [kconfig.expr_str(part) for part in parts if kconfig.expr_value(part) == 0]


def needs(item):
    """What must be set first. Of several ways, the one that is said shortest."""
    ways = [missing(node.prompt[1]) for node in item.nodes if node.prompt]
    return min(ways, key=lambda way: sum(map(len, way)), default=[])


def is_own(symbol):
    if hasattr(symbol, "has_active_default_value"):
        return symbol.str_value != "" and not symbol.has_active_default_value()
    return any(symbol.name in names for names in set_in)


def selectors(symbol):
    parts = kconfig.split_expr(symbol.rev_dep, kconfig.OR)
    active = [part for part in parts if kconfig.expr_value(part) > 0]
    return [kconfig.expr_str(part) for part in active]


KINDS = {"bool": "switch", "tristate": "switch", "int": "number", "hex": "hex", "string": "text"}


def active_range(symbol):
    # Newer versions add the place in the file.
    for low, high, condition, *_ in symbol.ranges:
        if kconfig.expr_value(condition) > 0:
            return [low.str_value, high.str_value]
    return None


def shown(node):
    return bool(node.prompt) and kconfig.expr_value(node.prompt[1]) > 0


def members(node):
    child = node.list
    while child:
        if isinstance(child.item, kconfig.Symbol) and child.prompt:
            yield child
        child = child.next


def entry(node, menu):
    item = node.item
    result = {
        "name": item.name or "",
        "prompt": node.prompt[0],
        "menu": menu,
        "help": (getattr(node, "help", None) or "").strip(),
        "needs": [] if shown(node) else needs(item),
        "range": None,
        "options": [],
        "fixed_by": [],
    }
    if isinstance(item, kconfig.Choice):
        chosen = item.selection
        result["kind"] = "choice"
        result["value"] = chosen.name if chosen else ""
        result["options"] = [
            {"name": n.item.name, "prompt": n.prompt[0], "help": (n.help or "").strip()}
            for n in members(node)
            if shown(n)
        ]
        result["own"] = bool(chosen) and is_own(chosen)
        return result
    result["kind"] = KINDS.get(kconfig.TYPE_TO_STR[item.type], "text")
    result["value"] = item.str_value
    result["range"] = active_range(item)
    result["own"] = is_own(item)
    if result["kind"] == "switch" and shown(node) and len(item.assignable) < 2:
        result["fixed_by"] = selectors(item)
    return result


def walk(node, menu, words, seen, found):
    while node:
        item = node.item
        is_option = isinstance(item, (kconfig.Symbol, kconfig.Choice))
        if is_option and node.prompt and not getattr(item, "choice", None):
            text = f"{item.name or ''} {node.prompt[0]}".lower()
            wanted = shown(node) or (
                words and len(found) < MOST_FOUND and all(w in text for w in words)
            )
            if wanted and id(item) not in seen:
                target = seen if shown(node) else found
                target[id(item)] = entry(node, menu)
        below = menu
        if node.prompt and (item == kconfig.MENU or node.is_menuconfig):
            below = menu + [node.prompt[0]]
        if node.list and not isinstance(item, kconfig.Choice):
            walk(node.list, below, words, seen, found)
        node = node.next


def values():
    # Only what a person can see. The others follow from these.
    return {
        s.name: s.str_value for s in tree.unique_defined_syms if any(n.prompt for n in s.nodes)
    }


def prompt(symbol):
    return next((n.prompt[0] for n in symbol.nodes if n.prompt), symbol.name)


def why_not(symbol, value):
    name = f"CONFIG_{symbol.name}"
    if not any(node.prompt for node in symbol.nodes):
        return f"{name} cannot be set. It follows from other options."
    first = needs(symbol)
    if first:
        return f"{name} needs {' and '.join(first)}."
    limits = active_range(symbol)
    if limits:
        return f"{name} must be between {limits[0]} and {limits[1]}."
    forced = selectors(symbol)
    if forced:
        return f"{name} is needed by {', '.join(forced)}."
    return f"{name} stays {symbol.str_value or 'empty'} and does not become {value or 'empty'}."


def same(symbol, value):
    if kconfig.TYPE_TO_STR[symbol.type] in ("int", "hex"):
        try:
            return int(symbol.str_value, 0) == int(value, 0)
        except ValueError:
            return False
    return symbol.str_value == value


def usable():
    return {
        s.name for s in tree.unique_defined_syms if s.visibility > 0
    }


def known():
    """All options that a person can set, for the suggestions while typing."""
    for symbol in tree.unique_defined_syms:
        node = next((one for one in symbol.nodes if one.prompt), None)
        if node is None:
            continue
        text = " ".join((getattr(node, "help", None) or "").split())
        yield {
            "name": symbol.name,
            "prompt": node.prompt[0],
            "kind": KINDS.get(kconfig.TYPE_TO_STR[symbol.type], "text"),
            "value": symbol.str_value,
            "help": text if len(text) <= LONGEST_HELP else text[: LONGEST_HELP - 1].rstrip() + "…",
            "needs": [] if any(shown(one) for one in symbol.nodes) else needs(symbol),
        }


def wrong_form(symbol, value):
    """What Kconfig refuses before it looks at any dependency."""
    kind = kconfig.TYPE_TO_STR[symbol.type]
    name = f"CONFIG_{symbol.name}"
    if kind == "bool" and value not in ("y", "n"):
        return f"{name} can be y or n, not {value or 'empty'}."
    if kind == "string" and not re.fullmatch(r'"(?:[^"\\]|\\.)*"', value):
        return f'{name} is a text. Write it in quotation marks: {name}="…".'
    if kind == "int" and not re.fullmatch(r"-?\d+", value):
        return f"{name} needs a whole number, not {value or 'nothing'}."
    if kind == "hex" and not re.fullmatch(r"(0[xX])?[0-9a-fA-F]+", value):
        return f"{name} needs a number like 0x20, not {value or 'nothing'}."
    return None


def check():
    """The lines of the user's files that do not do what they say."""
    found, last = [], {}

    def tell(path, number, is_error, message):
        found.append(
            {"file": path, "line": number, "column": 1, "error": is_error, "message": message}
        )

    for path in files:
        with open(path, encoding="utf-8") as file:
            lines = file.read().splitlines()
        for number, line in enumerate(lines, 1):
            unset = re.fullmatch(r"# CONFIG_(\w+) is not set\s*", line)
            given = re.fullmatch(r"CONFIG_(\w+)=(.*?)\s*", line)
            if not unset and not given:
                if line.strip() and not line.lstrip().startswith("#"):
                    tell(path, number, True, "Write an option as CONFIG_NAME=value, without spaces.")
                continue
            name, value = (unset[1], "n") if unset else (given[1], given[2])
            symbol = tree.syms.get(name)
            if symbol is None or not symbol.nodes:
                names = [one.name for one in tree.unique_defined_syms]
                close = difflib.get_close_matches(name, names, 1, 0.8)
                hint = f" Did you mean CONFIG_{close[0]}?" if close else ""
                tell(path, number, True, f"There is no option CONFIG_{name}.{hint}")
            elif not any(node.prompt for node in symbol.nodes):
                tell(path, number, True, why_not(symbol, value))
            elif given and wrong_form(symbol, value):
                tell(path, number, True, wrong_form(symbol, value))
            else:
                last[name] = path, number, symbol, value
    chosen = set()
    for path, number, symbol, value in reversed(list(last.values())):
        if symbol.choice and value == "y":
            # A later line can choose another one.
            if symbol.choice in chosen:
                continue
            chosen.add(symbol.choice)
        if value.startswith('"'):
            value = kconfig.unescape(value[1:-1])
        if not same(symbol, value):
            tell(path, number, False, why_not(symbol, value))
    return sorted(found, key=lambda one: (one["file"], one["line"]))


if ask["wants"]:
    json.dump(list(known()) if ask["wants"] == "known" else check(), answer)
    sys.exit()

before, usable_before = values(), usable()
problems = []
asked = []
for change in ask["changes"]:
    symbol = tree.syms.get(change["name"])
    if symbol is None or not symbol.nodes:
        problems.append(f"There is no option CONFIG_{change['name']}.")
        continue
    value = change["value"]
    is_hex = kconfig.TYPE_TO_STR[symbol.type] == "hex"
    if is_hex and not value.lower().startswith("0x"):
        value = "0x" + value
    # Numbers of a wrong form are refused here.
    if not symbol.set_value(value):
        problems.append(f"{value or 'Nothing'} is no value for CONFIG_{symbol.name}.")
        continue
    asked.append((symbol, value))
problems += [why_not(symbol, value) for symbol, value in asked if not same(symbol, value)]

after = values()
others = {symbol.name for symbol, _ in asked}
for symbol, _ in asked:
    if symbol.choice:
        others.update(member.name for member in symbol.choice.syms)
# Numbers and texts without a value before have only become available.
effects = [
    {
        "name": name,
        "prompt": prompt(tree.syms[name]),
        "from": before[name],
        "to": value,
        "is_new": name not in usable_before,
    }
    for name, value in after.items()
    if name not in others and value != before[name] and before[name] != ""
]

seen, found = {}, {}
words = [word.removeprefix("config_") for word in ask["search"].lower().split()]
walk(tree.top_node.list, [], words, seen, found)


def edit(symbol, value):
    kind = kconfig.TYPE_TO_STR[symbol.type]
    places = [i for i, names in enumerate(set_in) if symbol.name in names]
    rivals = [m.name for m in symbol.choice.syms if m is not symbol] if symbol.choice else []
    return {
        "name": symbol.name,
        "line": f'CONFIG_{symbol.name}="{kconfig.escape(value)}"'
        if kind == "string"
        else f"CONFIG_{symbol.name}={value}",
        "file": files[places[-1]] if places else None,
        "rivals": rivals,
    }


if ask["output"] and not problems:
    try:
        from esp_kconfiglib.deprecated import load_rename_files_from_env

        load_rename_files_from_env(tree, ask["renames"], "semicolon")
        from kconfgen.core import write_config

        write_config(tree, ask["output"])
    except ImportError:
        # The next build adds what older versions write differently.
        tree.write_config(ask["output"])

json.dump(
    {
        "entries": [e for e in seen.values()],
        "unavailable": [e for key, e in found.items() if key not in seen],
        "effects": effects,
        "problems": problems,
        "files": files,
        "edits": [edit(symbol, value) for symbol, value in asked],
    },
    answer,
)
