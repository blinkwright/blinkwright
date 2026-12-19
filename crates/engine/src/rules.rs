//! Decides at a breakpoint or watchpoint whether the program really stops.

use std::{collections::HashMap, path::PathBuf, time::Instant};

use api::{Access, Format, Printed, Rule};
use symbols::{Context as _, Program};

use crate::{Result, breakpoints::Watched, session::Session};

/// What the user has set.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Line(PathBuf, u32),
    Data(String, Access),
}

/// The rule is a part of it, so that a changed rule counts from the beginning.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Mark {
    pub key: Key,
    pub rule: Rule,
}

pub(crate) type Hits = HashMap<Mark, u32>;

/// What happened at the marks of one place.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub stops: bool,
    /// For the user, if it stops.
    pub explanation: Vec<String>,
}

/// The content of a variable, to see whether it changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Content {
    bytes: Vec<u8>,
    text: String,
}

impl Session {
    /// Goes through the rules of all marks at the place where the core stands.
    pub(crate) fn judge_marks(&mut self, program: &Program, marks: &[Mark]) -> Outcome {
        let mut outcome = Outcome::default();
        let needs_frame =
            |mark: &Mark| !mark.rule.condition.is_empty() || !mark.rule.message.is_empty();
        // Reading the registers takes time, so only if it is necessary.
        let frame = if marks.iter().any(needs_frame) {
            program.innermost(&mut self.core)
        } else {
            None
        };
        let frame = frame.as_ref();
        for mark in marks {
            let condition = &mark.rule.condition;
            if !condition.is_empty() {
                match program.condition(condition, frame, &mut self.core) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        outcome.stops = true;
                        let why = format!("The condition `{condition}` has no result: {error}");
                        outcome.explanation.push(why);
                        continue;
                    }
                }
            }
            let hits = self.hits.entry(mark.clone()).or_default();
            *hits = hits.saturating_add(1);
            if *hits <= mark.rule.skip {
                continue;
            }
            if mark.rule.message.is_empty() {
                outcome.stops = true;
                continue;
            }
            let text = program.fill(&mark.rule.message, frame, &mut self.core);
            let time = self.start.elapsed().as_secs_f64();
            self.messages.push(Printed { time, text });
        }
        outcome
    }

    /// The breakpoints at an address. Asking twice gives the same answer as
    /// long as the core stands there.
    pub(crate) fn stops_at(&mut self, program: &Program, pc: u32) -> bool {
        if let Some((address, stops)) = self.judged
            && address == pc
        {
            return stops;
        }
        let Some(marks) = self.marks.get(&pc).cloned() else {
            return false;
        };
        let outcome = self.judge_marks(program, &marks);
        self.explanation.extend(outcome.explanation);
        self.judged = Some((pc, outcome.stops));
        outcome.stops
    }

    /// A watchpoint has halted the core.
    pub(crate) fn stops_for_data(&mut self, program: &Program) -> Result<bool> {
        let hit = self.core.probe.watchpoint_hit()?;
        let at =
            |watched: &Watched, address: u32| address.wrapping_sub(watched.address) < watched.size;
        let mut stops = false;
        // A whole structure and one of its members can be watched together.
        for index in 0..self.watched.len() {
            let watched = self.watched[index].clone();
            if !hit.is_none_or(|address| at(&watched, address)) {
                continue;
            }
            let new = self.content(program, &watched);
            let old = std::mem::replace(&mut self.contents[index], new.clone());
            if watched.access == Access::Change && old.is_some() && old == new {
                continue;
            }
            let outcome = self.judge_marks(program, std::slice::from_ref(&watched.mark));
            if outcome.stops {
                stops = true;
                self.explanation.push(describe(&watched, old, new));
                self.explanation.extend(outcome.explanation);
            }
        }
        Ok(stops)
    }

    fn content(&mut self, program: &Program, watched: &Watched) -> Option<Content> {
        /// Enough to see a change in all usual variables.
        const MOST: u32 = 256;
        let mut bytes = vec![0; watched.size.min(MOST) as usize];
        if !self.core.memory(watched.address, &mut bytes) {
            return None;
        }
        let (name, place) = (&watched.expression, &watched.place);
        let value = program.value(name, place, Format::Automatic, None, &mut self.core);
        let text = value.ok()?.text;
        Some(Content { bytes, text })
    }

    /// Remembers the values before the program goes on.
    pub(crate) fn remember_contents(&mut self, program: &Program) {
        for index in 0..self.watched.len() {
            let watched = self.watched[index].clone();
            self.contents[index] = self.content(program, &watched);
        }
    }

    /// The program passes breakpoints without stopping, so it needs the engine
    /// again soon.
    pub(crate) fn is_passing(&self) -> bool {
        const SOON: std::time::Duration = std::time::Duration::from_millis(200);
        self.passed
            .is_some_and(|passed: Instant| passed.elapsed() < SOON)
    }
}

fn describe(watched: &Watched, old: Option<Content>, new: Option<Content>) -> String {
    let name = &watched.expression;
    let text = |content: Option<Content>| content.map_or("?".into(), |content| content.text);
    let same = old == new;
    let (old, new) = (text(old), text(new));
    match watched.access {
        Access::Read => format!("{name} was read: {new}"),
        Access::Any if same => format!("{name} was used: {new}"),
        Access::Write if same => format!("{name} was written again: {new}"),
        _ if old == new => format!("{name} has changed"),
        _ => format!("{name} changed from {old} to {new}"),
    }
}
