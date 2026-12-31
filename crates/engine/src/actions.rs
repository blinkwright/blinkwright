//! Who did what to the chip, for the other clients.

use std::{
    collections::{HashMap, VecDeque},
    time::{SystemTime, UNIX_EPOCH},
};

use api::{Action, Actor, Call, StepKind};

use crate::server::ClientId;

/// Older ones are forgotten.
const MOST: usize = 200;
/// Longer names and values are cut.
const LONGEST: usize = 60;

#[derive(Default)]
pub(crate) struct Actions {
    names: HashMap<ClientId, String>,
    list: VecDeque<Action>,
}

impl Actions {
    pub fn introduce(&mut self, client: ClientId, name: &str) {
        self.names.insert(client, short(name));
    }

    pub fn forget(&mut self, client: ClientId) {
        self.names.remove(&client);
    }

    pub fn actor(&self, client: ClientId) -> Actor {
        let name = self.names.get(&client).filter(|name| !name.is_empty());
        Actor {
            client,
            name: name.map_or_else(|| "another program".into(), String::clone),
        }
    }

    pub fn add(&mut self, client: ClientId, what: String) -> Action {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let action = Action {
            time: now.map_or(0, |time| time.as_secs() as i64),
            by: self.actor(client),
            what,
        };
        if self.list.len() >= MOST {
            self.list.pop_front();
        }
        self.list.push_back(action.clone());
        action
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Action> {
        self.list.iter().cloned().collect()
    }
}

/// One line without control characters, because it comes from another program.
fn short(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.trim();
    match clean.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &clean[..end]),
        None => clean.to_owned(),
    }
}

/// Whether the program stands still because of this request, once it does.
pub(crate) fn moves(call: &Call) -> bool {
    matches!(
        call,
        Call::Pause(_)
            | Call::Step(_)
            | Call::RunTo(_)
            | Call::Reset(_)
            | Call::Connect(_)
            | Call::SetOptionBytes(_)
    )
}

/// Whether the request ends or replaces the connection.
pub(crate) fn connects(call: &Call) -> bool {
    matches!(
        call,
        Call::Connect(_)
            | Call::Disconnect(_)
            | Call::OpenState(_)
            | Call::WriteProgram(_)
            | Call::EraseChip(_)
    )
}

/// What a request does to the chip, after a name: “the window *halted the
/// program*”. `None` if it only looks. Breakpoints are told where they change.
pub(crate) fn describe(call: &Call) -> Option<String> {
    Some(match call {
        Call::Connect(request) if request.program => {
            "wrote the program and started debugging".into()
        }
        Call::Connect(_) => "attached to the chip".into(),
        Call::Disconnect(_) => "gave the chip back".into(),
        Call::OpenState(_) => "opened a saved state".into(),
        Call::WriteProgram(_) => "wrote the program to the chip".into(),
        Call::EraseChip(_) => "erased the chip".into(),
        Call::Run(_) => "let the program run".into(),
        Call::Pause(_) => "halted the program".into(),
        Call::Step(request) => match request.kind {
            StepKind::Over => "stepped to the next line".into(),
            StepKind::Into => "stepped into a function".into(),
            StepKind::Out => "stepped out of a function".into(),
            StepKind::Instruction => "stepped one instruction".into(),
        },
        Call::RunTo(request) => {
            let file = request.file.file_name().unwrap_or_default();
            format!("ran to {}:{}", short(&file.to_string_lossy()), request.line)
        }
        Call::Reset(request) if request.exact => {
            "reset the chip, to find the exact line of a crash".into()
        }
        Call::Reset(_) => "reset the chip".into(),
        Call::SetOptionBytes(request) => {
            let changes = request.changes.iter();
            let changes = changes.map(|one| set(&one.name, &format!("{:#x}", one.value)));
            changes.collect::<Vec<_>>().join(", ")
        }
        Call::Assign(request) => set(&request.expression, &request.value),
        Call::WriteRegister(request) => set(&request.name, &format!("{:#x}", request.value)),
        Call::WritePeripheral(request) => set(&request.path, &request.value),
        Call::WriteMemory(request) => wrote(request.data.len(), &request.address),
        Call::FillMemory(request) => wrote(request.length as usize, &request.address),
        Call::MeasureStack(_) => "filled the free stack to measure its use".into(),
        _ => return None,
    })
}

fn set(name: &str, value: &str) -> String {
    format!("set {} to {}", short(name), short(value))
}

fn wrote(length: usize, address: &str) -> String {
    format!("wrote {length} bytes at {}", short(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_and_on_one_line() {
        let mut actions = Actions::default();
        assert_eq!(actions.actor(1).name, "another program");
        actions.introduce(1, " \n");
        assert_eq!(actions.actor(1).name, "another program");
        actions.introduce(1, "an\nassistant\u{1b}[31m");
        assert_eq!(actions.actor(1).name, "an assistant [31m");
        actions.introduce(1, &"ü".repeat(1000));
        assert_eq!(actions.actor(1).name.chars().count(), LONGEST + 1);
    }

    #[test]
    fn forgets_the_oldest() {
        let mut actions = Actions::default();
        for number in 0..MOST + 5 {
            actions.add(1, number.to_string());
        }
        let list = actions.list();
        assert_eq!(list.len(), MOST);
        assert_eq!(list[0].what, "5");
    }

    #[test]
    fn looking_is_no_action() {
        let assign = Call::Assign(api::Assign {
            expression: "motor.duty".into(),
            value: "0.5".into(),
            frame: 0,
        });
        assert_eq!(describe(&assign).unwrap(), "set motor.duty to 0.5");
        assert!(describe(&Call::GetStatus(api::GetStatus {})).is_none());
    }
}
