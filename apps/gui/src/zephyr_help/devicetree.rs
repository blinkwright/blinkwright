//! Help for files of the devicetree.

use api::{DeviceKind, DeviceProperty, KnownDevices, KnownNode};

use super::{Suggestion, name_at, rank};

/// `label: name@40 { … }`, from its opening to its closing brace.
#[derive(Debug, Default)]
struct Block {
    /// What stands before the brace, without its own label.
    head: String,
    parent: Option<usize>,
    compatible: Vec<String>,
}

/// Where a place is, and all blocks of the file.
#[derive(Debug, Default)]
struct Place {
    blocks: Vec<Block>,
    block: Option<usize>,
    /// The statement up to the place.
    statement: String,
    /// Inside of a comment.
    is_silent: bool,
}

/// Reads as much as is needed here. Wrong files are normal while typing.
fn read(text: &str, offset: usize) -> Place {
    let mut place = Place::default();
    let mut open: Vec<usize> = Vec::new();
    let mut statement = String::new();
    let mut at = 0;
    let mut is_found = false;
    while at <= text.len() {
        let rest = &text[at..];
        let step = step(rest);
        let end = at + step;
        // A place inside of a comment or a text, or before this character.
        // The end of a line still belongs to its comment.
        let is_last = offset == end && is_comment(rest) && !rest[..step].ends_with("*/");
        if !is_found && (offset < end || step == 0 || is_last) {
            is_found = true;
            place.block = open.last().copied();
            place.is_silent = is_comment(rest) && offset > at;
            place.statement = statement.clone() + &text[at..offset.max(at)];
        }
        if step == 0 {
            break;
        }
        let part = &rest[..step];
        match part {
            "{" => {
                place.blocks.push(Block {
                    head: head(&statement),
                    parent: open.last().copied(),
                    compatible: Vec::new(),
                });
                open.push(place.blocks.len() - 1);
                statement.clear();
            }
            "}" => {
                open.pop();
                statement.clear();
            }
            ";" => {
                if let Some(block) = open.last()
                    && let Some(names) = value_of(&statement, "compatible")
                {
                    place.blocks[*block].compatible = strings(names);
                }
                statement.clear();
            }
            _ if is_comment(part) => {}
            // The line of an `#include` has no end mark.
            _ if part.starts_with('#') && part.len() > 1 => {}
            _ => statement.push_str(part),
        }
        at = end;
    }
    place
}

fn is_comment(text: &str) -> bool {
    text.starts_with("//") || text.starts_with("/*")
}

/// The length of the next part: a comment, a text, a line for the preprocessor
/// or one character.
fn step(rest: &str) -> usize {
    let line = || rest.find('\n').unwrap_or(rest.len());
    if rest.starts_with("//") || rest.starts_with("#include") || rest.starts_with("#define") {
        return line();
    }
    if rest.starts_with("/*") {
        return rest.find("*/").map_or(rest.len(), |at| at + 2);
    }
    if rest.starts_with("&{") {
        // A path as in `&{/soc/uart@1}` opens no block.
        let end = rest.find(['}', '\n']);
        return end.map_or(2, |at| at + 1);
    }
    if let Some(inside) = rest.strip_prefix('"') {
        // A text that is being typed has no end yet.
        let end = inside.find(['"', '\n']);
        return end.map_or(rest.len(), |at| {
            at + if inside[at..].starts_with('"') { 2 } else { 1 }
        });
    }
    rest.chars().next().map_or(0, char::len_utf8)
}

fn head(statement: &str) -> String {
    let words = statement.trim();
    words.rsplit(':').next().unwrap_or(words).trim().to_owned()
}

fn value_of<'a>(statement: &'a str, name: &str) -> Option<&'a str> {
    let (left, right) = statement.split_once('=')?;
    (left.trim() == name).then_some(right)
}

fn strings(value: &str) -> Vec<String> {
    value
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// All names after `compatible` in a file.
pub fn compatibles(text: &str) -> Vec<String> {
    let blocks = read(text, 0).blocks.into_iter();
    blocks.flat_map(|block| block.compatible).collect()
}

/// The device of the board that a block changes.
fn node<'a>(known: &'a KnownDevices, place: &Place, block: usize) -> Option<&'a KnownNode> {
    let head = &place.blocks[block].head;
    if let Some(label) = head.strip_prefix('&') {
        let path = label
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'));
        return known.nodes.iter().find(|node| match path {
            Some(path) => node.path == path,
            None => node.labels.iter().any(|one| one == label),
        });
    }
    let above = place.blocks[block].parent;
    let path = match above {
        None if head == "/" => "/".to_owned(),
        None => return None,
        Some(above) => format!(
            "{}/{head}",
            node(known, place, above)?.path.trim_end_matches('/')
        ),
    };
    known.nodes.iter().find(|node| node.path == path)
}

/// The names that Zephyr can find a description for.
fn names(known: &KnownDevices, place: &Place, block: usize) -> Vec<String> {
    match &place.blocks[block].compatible {
        own if !own.is_empty() => own.clone(),
        _ => node(known, place, block)
            .map(|node| vec![node.compatible.clone()])
            .unwrap_or_default(),
    }
}

fn properties<'a>(known: &'a KnownDevices, place: &Place, block: usize) -> Vec<&'a DeviceProperty> {
    let kind = |names: Vec<String>| {
        let mut kinds = known.kinds.iter();
        kinds.find(|kind| names.contains(&kind.compatible))
    };
    if let Some(kind) = kind(names(known, place, block)) {
        return kind.properties.iter().collect();
    }
    // Each light of `gpio-leds` is described by its parent.
    let above = place.blocks[block].parent;
    let kind = above.and_then(|above| kind(names(known, place, above)));
    kind.map_or(Vec::new(), |kind| kind.inner.iter().collect())
}

pub fn suggest(known: &KnownDevices, text: &str, offset: usize) -> Vec<Suggestion> {
    let place = read(text, offset);
    if place.is_silent {
        return Vec::new();
    }
    let statement = place.statement.trim_start();
    let (start, _) = name_at(text, offset);
    let typed = &text[start..offset];
    if text[..start].ends_with('&') {
        return labels(known, typed);
    }
    let Some(block) = place.block else {
        return Vec::new();
    };
    let Some((name, value)) = statement.split_once('=') else {
        // Only the first word of a statement is a property.
        let is_first = statement.len() == typed.len() && !typed.is_empty();
        return match is_first {
            true => property_names(known, &place, block, typed),
            false => Vec::new(),
        };
    };
    let in_text = value.matches('"').count() % 2 == 1;
    let choices = choices(known, &place, block, name.trim());
    let is_text = |name: &str| !name.starts_with(|c: char| c.is_ascii_digit());
    let choices = choices
        .into_iter()
        .filter(|(name, _)| in_text == is_text(name));
    let mut found: Vec<_> = choices
        .filter_map(|(name, about)| Some((rank(&name, typed)?, name, about)))
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found
        .into_iter()
        .map(|(rank, name, detail)| Suggestion {
            name,
            detail,
            help: String::new(),
            text: None,
            typed: beginning(rank, typed),
        })
        .collect()
}

/// The values of a property that has a list of them.
fn choices(known: &KnownDevices, place: &Place, block: usize, name: &str) -> Vec<(String, String)> {
    match name {
        "status" => vec![
            ("okay".into(), "The device is used".into()),
            ("disabled".into(), "The device is off".into()),
        ],
        "compatible" => {
            let all = known.names.iter();
            all.map(|one| (one.compatible.clone(), one.title.clone()))
                .collect()
        }
        _ => {
            let all = properties(known, place, block).into_iter();
            let mut same = all.filter(|one| one.name == name);
            let options = same.next().map(|one| one.options.clone());
            let options = options.unwrap_or_default().into_iter();
            options.map(|one| (one, String::new())).collect()
        }
    }
}

fn beginning(rank: u8, typed: &str) -> String {
    if rank == 0 {
        typed.to_owned()
    } else {
        String::new()
    }
}

fn labels(known: &KnownDevices, typed: &str) -> Vec<Suggestion> {
    let mut found: Vec<_> = known
        .nodes
        .iter()
        .flat_map(|node| node.labels.iter().map(move |label| (label, node)))
        .filter_map(|(label, node)| Some((rank(label, typed)?, !node.on, label, node)))
        .collect();
    found.sort_by_key(|(rank, is_off, label, _)| (*rank, *is_off, *label));
    let found = found.into_iter();
    found
        .map(|(rank, _, label, node)| Suggestion {
            name: label.clone(),
            detail: match node.on {
                true => node.title.clone(),
                false => format!("{} (off)", node.title),
            },
            help: about_node(node),
            text: None,
            typed: beginning(rank, typed),
        })
        .collect()
}

fn property_names(
    known: &KnownDevices,
    place: &Place,
    block: usize,
    typed: &str,
) -> Vec<Suggestion> {
    let general = [
        ("compatible", "Which device this is", "compatible = \""),
        ("status", "Turns the device on or off", "status = \""),
    ];
    let general = general.into_iter().filter_map(|(name, detail, text)| {
        Some((
            rank(name, typed)?,
            false,
            Suggestion {
                name: name.into(),
                detail: detail.into(),
                help: String::new(),
                text: Some(text.into()),
                typed: typed.into(),
            },
        ))
    });
    let own = properties(known, place, block).into_iter();
    let own = own.filter(|one| !matches!(&*one.name, "status" | "compatible"));
    let own = own.filter_map(|one| {
        Some((
            rank(&one.name, typed)?,
            !one.required,
            Suggestion {
                name: one.name.clone(),
                detail: match one.required {
                    true => "needed".into(),
                    false => String::new(),
                },
                help: about_property(one),
                text: Some(beginning_of(one)),
                typed: typed.into(),
            },
        ))
    });
    let mut found: Vec<_> = general.chain(own).collect();
    found.sort_by(|a, b| (a.0, a.1, &a.2.name).cmp(&(b.0, b.1, &b.2.name)));
    found
        .into_iter()
        .map(|(rank, _, one)| Suggestion {
            typed: beginning(rank, typed),
            ..one
        })
        .collect()
}

/// What comes after a name, as far as the kind of the value tells it.
fn beginning_of(property: &DeviceProperty) -> String {
    let name = &property.name;
    match property.kind {
        DeviceKind::Switch => format!("{name};"),
        DeviceKind::Text | DeviceKind::Texts => format!("{name} = \""),
        DeviceKind::Number | DeviceKind::Numbers | DeviceKind::Reference => {
            format!("{name} = <")
        }
        _ => format!("{name} = "),
    }
}

pub fn explain(known: &KnownDevices, text: &str, offset: usize) -> Option<String> {
    let place = read(text, offset);
    let (start, name) = name_at(text, offset);
    if place.is_silent || name.is_empty() {
        return None;
    }
    if text[..start].ends_with('&') {
        let mut nodes = known.nodes.iter();
        let node = nodes.find(|node| node.labels.iter().any(|label| label == name));
        return node.map(about_node);
    }
    if let Some(one) = known.names.iter().find(|one| one.compatible == name) {
        let kind = known.kinds.iter().find(|kind| kind.compatible == name);
        let help = kind.map_or(&one.title, |kind| &kind.help);
        return Some(format!("**{name}**\n\n{help}"));
    }
    // A property is named at the beginning of its statement.
    let before = place.statement.trim_start();
    let is_property = name.starts_with(before) || before.starts_with(name) && !before.contains('=');
    let properties = properties(known, &place, place.block?);
    let mut same = properties.into_iter().filter(|one| one.name == name);
    same.next().filter(|_| is_property).map(about_property)
}

fn about_node(node: &KnownNode) -> String {
    let state = if node.on { "On" } else { "Off" };
    let mut text = format!("**{}**. {state}, `{}`", node.title, node.path);
    if !node.compatible.is_empty() {
        text += &format!("\n\nDriver for `{}`", node.compatible);
    }
    text
}

fn about_property(property: &DeviceProperty) -> String {
    let mut text = format!("**{}**\n\n{}", property.name, property.help);
    if !property.options.is_empty() {
        text += &format!("\n\nCan be `{}`", property.options.join("`, `"));
    }
    if !property.value.is_empty() {
        text += &format!("\n\nWithout it, `{}`", property.value);
    }
    if property.required {
        text += "\n\nThe device needs it.";
    }
    text
}

#[cfg(test)]
mod tests {
    use api::{DeviceKind, DeviceProperty, KnownDevices, KnownKind, KnownName, KnownNode};

    use super::{compatibles, explain, suggest};

    fn property(name: &str, kind: DeviceKind, required: bool, options: &[&str]) -> DeviceProperty {
        DeviceProperty {
            name: name.into(),
            kind,
            value: String::new(),
            is_set: false,
            own: false,
            required,
            options: options.iter().map(|one| (*one).to_owned()).collect(),
            help: format!("About {name}"),
        }
    }

    fn known() -> KnownDevices {
        let node = |label: &str, path: &str, compatible: &str, on| KnownNode {
            labels: vec![label.into()],
            path: path.into(),
            compatible: compatible.into(),
            on,
            title: format!("Device {label}"),
        };
        let kind = |compatible: &str, properties, inner| KnownKind {
            compatible: compatible.into(),
            help: format!("Help of {compatible}"),
            properties,
            inner,
        };
        let name = |compatible: &str| KnownName {
            compatible: compatible.into(),
            title: "A part".into(),
        };
        KnownDevices {
            nodes: vec![
                node("uart1", "/soc/uart@2", "nordic,nrf-uarte", false),
                node("uart0", "/soc/uart@1", "nordic,nrf-uarte", true),
            ],
            names: vec![name("bosch,bme280"), name("gpio-leds")],
            kinds: vec![
                kind(
                    "nordic,nrf-uarte",
                    vec![
                        property("current-speed", DeviceKind::Number, false, &[]),
                        property("parity", DeviceKind::Text, false, &["none", "odd"]),
                        property("data-bits", DeviceKind::Number, false, &["7", "8"]),
                        property("hw-flow-control", DeviceKind::Switch, false, &[]),
                    ],
                    vec![],
                ),
                kind(
                    "gpio-leds",
                    vec![],
                    vec![property("gpios", DeviceKind::Reference, true, &[])],
                ),
            ],
        }
    }

    /// `|` marks the place.
    fn names(text: &str) -> Vec<String> {
        let offset = text.find('|').unwrap();
        let found = suggest(&known(), &text.replace('|', ""), offset).into_iter();
        found.map(|one| one.text.unwrap_or(one.name)).collect()
    }

    #[test]
    fn suggests_what_fits_the_place() {
        for (text, expected) in [
            ("&ua| {\n};", vec!["uart0", "uart1"]),
            ("&uart0 {\n\tcur|\n};", vec!["current-speed = <"]),
            ("&uart0 { hw| };", vec!["hw-flow-control;"]),
            ("&uart0 { st| };", vec!["status = \""]),
            ("&uart0 {\n\tstatus = \"|", vec!["disabled", "okay"]),
            ("&uart0 { parity = \"o|\"; };", vec!["odd", "none"]),
            ("&uart0 { data-bits = <|>; };", vec!["7", "8"]),
            ("/ { a { compatible = \"bme|\"; }; };", vec!["bosch,bme280"]),
            // The description of the parent counts, also if it comes later.
            (
                "/ { a { b { gp| }; compatible = \"gpio-leds\"; }; };",
                vec!["gpios = <"],
            ),
            ("&{/soc/uart@1} { par| };", vec!["parity = \""]),
            ("// &ua|", vec![]),
            ("/* a; */ &uart0 { /* cur| */ };", vec![]),
            ("&uart0 { current-speed = <1>; }; cur|", vec![]),
            ("|", vec![]),
        ] {
            assert_eq!(names(text), expected, "{text}");
        }
    }

    #[test]
    fn explains_names() {
        let text = "&uart1 { parity = \"odd\"; };\n/ { x { compatible = \"gpio-leds\"; }; };";
        let about = |word: &str| explain(&known(), text, text.find(word).unwrap() + 2);
        assert!(about("uart1").unwrap().contains("Off, `/soc/uart@2`"));
        assert!(about("parity").unwrap().contains("Can be `none`, `odd`"));
        assert!(about("gpio-leds").unwrap().contains("Help of gpio-leds"));
        assert_eq!(about("odd"), None);
    }

    #[test]
    fn survives_unfinished_and_foreign_text() {
        let text = "#include <a.h>\n&uart0 { perù = \"é\n } } ; { compatible = \"x,y\", \"z\"; \"";
        assert_eq!(compatibles(text), ["x,y", "z"]);
        for offset in (0..=text.len()).filter(|at| text.is_char_boundary(*at)) {
            suggest(&known(), text, offset);
            explain(&known(), text, offset);
        }
    }
}
