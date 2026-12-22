//! What the user has changed and not saved.

use std::collections::HashMap;

use api::{Config, ConfigChange, ConfigEntry, ConfigKind};

/// Most choices have no name. Their first possibility stands for them.
pub(super) fn key(entry: &ConfigEntry) -> &str {
    match (entry.name.is_empty(), entry.options.first()) {
        (true, Some(first)) => &first.name,
        _ => &entry.name,
    }
}

/// All values by name. Of a choice, one is `y` and the others are `n`.
pub(super) fn values(config: &Config) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for entry in &config.entries {
        if entry.kind == ConfigKind::Choice {
            for option in &entry.options {
                let value = if option.name == entry.value { "y" } else { "n" };
                values.insert(option.name.clone(), value.into());
            }
        } else {
            values.insert(entry.name.clone(), entry.value.clone());
        }
    }
    values
}

pub(super) fn concerns(change: &ConfigChange, entry: &ConfigEntry) -> bool {
    match entry.kind {
        ConfigKind::Choice => entry.options.iter().any(|one| one.name == change.name),
        _ => entry.name == change.name,
    }
}

/// Adds new changes. What is again as it was saved is no change.
pub(super) fn merge(
    old: &[ConfigChange],
    new: Vec<ConfigChange>,
    rivals: &[String],
    saved: &HashMap<String, String>,
) -> Vec<ConfigChange> {
    let mut all = old.to_vec();
    all.retain(|change| {
        !rivals.contains(&change.name) && new.iter().all(|other| other.name != change.name)
    });
    let is_new = |change: &ConfigChange| saved.get(&change.name) != Some(&change.value);
    all.extend(new.into_iter().filter(is_new));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(name: &str, value: &str) -> ConfigChange {
        ConfigChange {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn forgets_what_is_as_before() {
        let saved = HashMap::from([
            ("LOG".to_owned(), "n".to_owned()),
            ("FAST".into(), "y".into()),
            ("SMALL".into(), "n".into()),
        ]);
        let rivals = ["FAST".to_owned(), "SMALL".into()];
        let one = merge(&[], vec![change("LOG", "y")], &[], &saved);
        assert_eq!(one, [change("LOG", "y")]);
        let two = merge(&one, vec![change("SMALL", "y")], &rivals, &saved);
        assert_eq!(two, [change("LOG", "y"), change("SMALL", "y")]);
        let back = merge(&two, vec![change("FAST", "y")], &rivals, &saved);
        assert_eq!(back, one);
        assert!(merge(&one, vec![change("LOG", "n")], &[], &saved).is_empty());
    }
}
