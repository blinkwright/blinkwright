//! What AI assistants need: guides, the skill, and a command that they find.

use ::assistants::{
    GUIDES, guide as find,
    path::{self, State as Found},
    skill::{Place, Skill, State},
};

use crate::{Result, SkillCommand, print_json, print_line};

pub fn guide(topic: Option<String>, json: bool) -> Result<bool> {
    let entry = |name: &str, about: &str| serde_json::json!({ "name": name, "about": about });
    let Some(topic) = topic else {
        if json {
            let all = GUIDES.iter().map(|guide| entry(guide.name, guide.about));
            print_json(&all.collect::<Vec<_>>());
            return Ok(true);
        }
        for guide in GUIDES {
            print_line(&format!("{:<10} {}", guide.name, guide.about));
        }
        print_line("\nRead one with `blinkwright guide <topic>`.");
        return Ok(true);
    };
    let guide = find(&topic)?;
    if json {
        let mut value = entry(guide.name, guide.about);
        value["text"] = guide.text.into();
        print_json(&value);
    } else {
        print_line(guide.text.trim_end());
    }
    Ok(true)
}

pub fn skill(command: Option<SkillCommand>, json: bool) -> Result<bool> {
    let skill = Skill::of_the_user().ok_or("this user has no home folder")?;
    let wants_all = matches!(command, Some(SkillCommand::Install { .. }));
    let places = match command {
        None => Ok(skill.places()),
        Some(SkillCommand::Install { replace }) => skill.install(replace),
        Some(SkillCommand::Remove) => skill.remove(),
    }
    .map_err(|error| format!("the skill was not changed: {}", storage::explain(&error)))?;
    if json {
        print_json(&places);
    } else {
        for place in &places {
            print_line(&describe(place));
        }
    }
    let changed = places.iter().any(|place| place.state == State::Changed);
    if wants_all && changed && !json {
        print_line("\nReplace a changed copy with `blinkwright skill install --replace`.");
    }
    Ok(!(wants_all && changed))
}

fn describe(place: &Place) -> String {
    let state = match place.state {
        State::Missing => "not installed",
        State::Current => "installed",
        State::Old => "of another version",
        State::Changed => "changed by somebody, and left as it is",
    };
    format!("{state}: {}\n  for {}", place.file.display(), place.readers)
}

pub fn add_to_path(json: bool) -> Result<bool> {
    let before = path::state();
    let file = match &before {
        Found::Here(file) => file.clone(),
        Found::Other(_) | Found::Missing => path::add()?,
    };
    if json {
        print_json(&serde_json::json!({ "command": file }));
    } else {
        print_line(&format!(
            "{} starts this Blinkwright. Open a new terminal if it does not find it.",
            file.display()
        ));
    }
    Ok(true)
}
