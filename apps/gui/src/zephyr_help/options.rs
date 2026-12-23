//! Help for `prj.conf` and other files with options of Kconfig.

use api::{ConfigKind, KnownOption};

use super::{Suggestion, name_at, rank};

const PREFIX: &str = "CONFIG_";

/// The line up to a place, and the whole line.
fn lines(text: &str, offset: usize) -> (&str, &str) {
    let start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |at| offset + at);
    (&text[start..offset], &text[start..end])
}

pub fn suggest(options: &[KnownOption], text: &str, offset: usize) -> Vec<Suggestion> {
    let (line, _) = lines(text, offset);
    if line.starts_with('#') {
        return Vec::new();
    }
    if let Some((name, value)) = line.split_once('=') {
        let name = name.trim().strip_prefix(PREFIX);
        let option = options.iter().find(|one| Some(&*one.name) == name);
        return option.map_or(Vec::new(), |option| values(option, value));
    }
    // `gpio` alone finds the options too.
    let typed = line.strip_prefix(PREFIX).unwrap_or(line);
    let has_prefix = line.starts_with(PREFIX);
    if !has_prefix && PREFIX.starts_with(line) && line.len() > 1 {
        // `CONF` is the beginning of all names.
        return first(options, line);
    }
    if typed.is_empty() && !has_prefix || !typed.chars().all(|c| c == '_' || c.is_alphanumeric()) {
        return Vec::new();
    }
    let mut found: Vec<_> = options
        .iter()
        .filter_map(|one| Some((rank(&one.name, typed)?, !one.needs.is_empty(), one)))
        .collect();
    found.sort_by_key(|(rank, waits, one)| (*rank, *waits, one.name.len(), &one.name));
    let found = found.into_iter().map(|(_, _, one)| one);
    found.map(|one| suggestion(one, line)).collect()
}

fn first(options: &[KnownOption], typed: &str) -> Vec<Suggestion> {
    let usable = options.iter().filter(|one| one.needs.is_empty());
    usable.map(|one| suggestion(one, typed)).collect()
}

fn suggestion(option: &KnownOption, typed: &str) -> Suggestion {
    let name = format!("{PREFIX}{}", option.name);
    let text = match option.kind {
        ConfigKind::Switch if option.value != "y" => format!("{name}=y"),
        ConfigKind::Switch => format!("{name}=n"),
        ConfigKind::Text => format!("{name}=\"{}\"", option.value),
        _ => format!("{name}={}", option.value),
    };
    let begins = name
        .to_ascii_lowercase()
        .starts_with(&typed.to_ascii_lowercase());
    Suggestion {
        typed: if begins {
            typed.to_owned()
        } else {
            String::new()
        },
        detail: option.prompt.clone(),
        help: about(option),
        text: Some(text),
        name,
    }
}

fn values(option: &KnownOption, typed: &str) -> Vec<Suggestion> {
    let values: Vec<String> = match option.kind {
        ConfigKind::Switch => vec!["y".into(), "n".into()],
        ConfigKind::Text if typed.is_empty() => vec![format!("\"{}\"", option.value)],
        ConfigKind::Text => Vec::new(),
        _ => vec![option.value.clone()],
    };
    values
        .into_iter()
        .filter(|value| value.starts_with(typed) && value != typed)
        .map(|value| Suggestion {
            detail: match value.trim_matches('"') == option.value {
                true => "as it is now".into(),
                false => String::new(),
            },
            typed: typed.to_owned(),
            help: about(option),
            text: None,
            name: value,
        })
        .collect()
}

pub fn explain(options: &[KnownOption], text: &str, offset: usize) -> Option<String> {
    let (_, name) = name_at(text, offset);
    let name = name.strip_prefix(PREFIX)?;
    options.iter().find(|one| one.name == name).map(about)
}

fn about(option: &KnownOption) -> String {
    let mut text = format!("**{}**. ", option.prompt);
    let value = if option.value.is_empty() {
        "empty"
    } else {
        &option.value
    };
    text += &format!("Now `{value}`");
    if !option.needs.is_empty() {
        text += &format!(". Needs `{}` first", option.needs.join("`, `"));
    }
    if !option.help.is_empty() {
        text += &format!("\n\n{}", option.help);
    }
    text
}

#[cfg(test)]
mod tests {
    use api::{ConfigKind, KnownOption};

    use super::{explain, suggest};

    fn options() -> Vec<KnownOption> {
        let one = |name: &str, kind, value: &str, needs: &[&str]| KnownOption {
            name: name.into(),
            prompt: format!("About {name}"),
            kind,
            value: value.into(),
            help: String::new(),
            needs: needs.iter().map(|one| (*one).to_owned()).collect(),
        };
        vec![
            one("SHELL_GPIO", ConfigKind::Switch, "n", &["SHELL"]),
            one("GPIO", ConfigKind::Switch, "y", &[]),
            one("GPIO_HOGS", ConfigKind::Switch, "n", &[]),
            one("MAIN_STACK_SIZE", ConfigKind::Number, "1024", &[]),
            one("BT_DEVICE_NAME", ConfigKind::Text, "Zephyr", &[]),
        ]
    }

    fn names(text: &str) -> Vec<String> {
        let found = suggest(&options(), text, text.len()).into_iter();
        found.map(|one| one.text.unwrap_or(one.name)).collect()
    }

    #[test]
    fn suggests_options_and_their_values() {
        let gpio = ["CONFIG_GPIO=n", "CONFIG_GPIO_HOGS=y", "CONFIG_SHELL_GPIO=y"];
        assert_eq!(names("# start\nCONFIG_GPIO"), gpio);
        assert_eq!(names("gpio"), gpio);
        assert_eq!(names("CONFIG_STACK"), ["CONFIG_MAIN_STACK_SIZE=1024"]);
        assert_eq!(names("CONFIG_BT_"), ["CONFIG_BT_DEVICE_NAME=\"Zephyr\""]);
        assert_eq!(names("CONFIG_GPIO="), ["y", "n"]);
        assert_eq!(names("CONFIG_MAIN_STACK_SIZE="), ["1024"]);
        assert_eq!(names("CONFIG_GPIO=y"), [""; 0]);
        assert_eq!(names("# CONFIG_GP"), [""; 0]);
        assert_eq!(names("CONF").len(), 4, "what can be used at once");
        assert_eq!(names(""), [""; 0]);
    }

    #[test]
    fn explains_an_option() {
        let text = "CONFIG_SHELL_GPIO=y\n";
        let about = explain(&options(), text, 9).unwrap();
        assert!(about.contains("About SHELL_GPIO") && about.contains("Needs `SHELL` first"));
        assert!(explain(&options(), text, 18).is_none());
    }
}
