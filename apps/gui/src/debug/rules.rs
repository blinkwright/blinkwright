//! Asks when a breakpoint does something, and what.

use std::{cell::Cell, path::Path, rc::Rc};

use api::{Access, BreakpointState, Rule, Watchpoint};
use gpui_kit::{
    component::{WindowExt as _, input::InputState, notification::Notification, v_flex},
    *,
};

use crate::{
    breakpoints::Breakpoints,
    palette::file_name,
    preferences::controls::{choice, muted, row, text_field},
};

/// In the order of the choice.
const ACCESSES: [(Access, &str); 4] = [
    (Access::Change, "Changes"),
    (Access::Write, "Is written"),
    (Access::Read, "Is read"),
    (Access::Any, "Both"),
];

/// The fields of a rule.
#[derive(Clone)]
struct Form {
    condition: Entity<InputState>,
    skip: Entity<InputState>,
    message: Entity<InputState>,
}

impl Form {
    fn new(rule: &Rule, window: &mut Window, cx: &mut App) -> Self {
        let mut field = |value: String, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let skip = match rule.skip {
            0 => String::new(),
            skip => skip.to_string(),
        };
        Self {
            condition: field(rule.condition.clone(), "motor.duty > 0.9"),
            skip: field(skip, "0"),
            message: field(rule.message.clone(), "speed {motor.speed_rpm}"),
        }
    }

    fn fields(&self, cx: &App) -> Div {
        v_flex()
            .child(text_field(
                "Only if",
                "An expression in C. Empty means always.",
                &self.condition,
                cx,
            ))
            .child(text_field(
                "Pass first",
                "How many times the program comes here before something happens.",
                &self.skip,
                cx,
            ))
            .child(text_field(
                "Print and go on",
                "Values stand in brackets: {speed} or {speed,hex}. Empty means stop.",
                &self.message,
                cx,
            ))
            .child(
                muted(
                    "The program stands still for a moment each time this is checked.",
                    cx,
                )
                .pt_2(),
            )
    }

    fn rule(&self, cx: &App) -> Result<Rule, &'static str> {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let skip = match text(&self.skip).as_str() {
            "" => 0,
            number => number
                .parse()
                .map_err(|_| "Pass first needs a whole number.")?,
        };
        Ok(Rule {
            condition: text(&self.condition),
            skip,
            message: text(&self.message),
        })
    }
}

/// For the breakpoint at a line, which is created if there is none.
pub fn edit_line(
    breakpoints: &Entity<Breakpoints>,
    path: &Path,
    line: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let old = breakpoints.read(cx).rule(path, line).cloned();
    let form = Form::new(&old.unwrap_or_default(), window, cx);
    let title = SharedString::from(format!("Breakpoint at {}:{}", file_name(path), line + 1));
    let (breakpoints, path) = (breakpoints.clone(), path.to_owned());
    let needs_focus = Cell::new(true);
    crate::pages::open_alert(window, cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            form.condition
                .update(cx, |input, cx| input.focus(window, cx));
        }
        let (breakpoints, path, filled) = (breakpoints.clone(), path.clone(), form.clone());
        dialog
            .confirm()
            .title(title.clone())
            .ok_text("Apply")
            .child(form.fields(cx))
            .on_ok(move |_, window, cx| match filled.rule(cx) {
                Ok(rule) => {
                    breakpoints.update(cx, |breakpoints, cx| {
                        breakpoints.set_rule(&path, line, rule);
                        cx.notify();
                    });
                    true
                }
                Err(message) => {
                    window.push_notification(Notification::error(message), cx);
                    false
                }
            })
    });
}

/// For a variable that stops the program. `None` makes a new one.
pub fn edit_variable(
    breakpoints: &Entity<Breakpoints>,
    old: Option<Watchpoint>,
    window: &mut Window,
    cx: &mut App,
) {
    let start = old.clone().unwrap_or_default();
    let form = Form::new(&start.rule, window, cx);
    let expression = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("motor.duty")
            .default_value(start.expression.clone())
    });
    let access = Rc::new(Cell::new(start.access));
    let breakpoints = breakpoints.clone();
    let needs_focus = Cell::new(true);
    crate::pages::open_alert(window, cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            expression.update(cx, |input, cx| input.focus(window, cx));
        }
        let chosen = ACCESSES.iter().position(|(a, _)| *a == access.get());
        let choose = access.clone();
        let content = v_flex()
            .child(text_field(
                "Variable",
                "One that exists all the time, or an address such as *(uint32_t *)0x20000000.",
                &expression,
                cx,
            ))
            .child(row(
                "Stop when it",
                None,
                choice(
                    "access",
                    ACCESSES.map(|(_, name)| name),
                    chosen.unwrap_or(0),
                    move |index, window, _| {
                        choose.set(ACCESSES[index].0);
                        window.refresh();
                    },
                ),
                cx,
            ))
            .child(form.fields(cx));
        let (breakpoints, old, filled) = (breakpoints.clone(), old.clone(), form.clone());
        let (expression, access) = (expression.clone(), access.clone());
        dialog
            .confirm()
            .title("Stop at a variable")
            .ok_text("Apply")
            .child(content)
            .on_ok(move |_, window, cx| {
                let expression = expression.read(cx).value().trim().to_owned();
                let rule = match filled.rule(cx) {
                    Ok(_) if expression.is_empty() => Err("The variable is missing."),
                    rule => rule,
                };
                match rule {
                    Ok(rule) => {
                        let new = Watchpoint {
                            expression,
                            access: access.get(),
                            rule,
                        };
                        breakpoints.update(cx, |breakpoints, cx| {
                            breakpoints.set_variable(old.as_ref(), new);
                            cx.notify();
                        });
                        true
                    }
                    Err(message) => {
                        window.push_notification(Notification::error(message), cx);
                        false
                    }
                }
            })
    });
}

/// What a rule does, in a few words. `None` if it always stops.
pub fn summary(rule: &Rule, hits: u32) -> Option<String> {
    if rule.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if !rule.condition.is_empty() {
        parts.push(format!("if {}", rule.condition));
    }
    if rule.skip > 0 {
        parts.push(format!("passes {}", rule.skip));
    }
    if !rule.message.is_empty() {
        parts.push(format!("prints “{}”", rule.message));
    }
    if hits > 0 {
        parts.push(format!("{hits} hits"));
    }
    Some(parts.join(" · "))
}

pub fn verb(access: Access) -> &'static str {
    match access {
        Access::Change => "changes",
        Access::Write => "is written",
        Access::Read => "is read",
        Access::Any => "is used",
    }
}

/// Why a breakpoint does not stop where the user put it. Lines count from 1.
pub fn problem(state: Option<&BreakpointState>, wanted: usize) -> Option<String> {
    match state? {
        BreakpointState::Ready { line } if *line > 0 && *line as usize != wanted => {
            Some(format!("stops at line {line}"))
        }
        BreakpointState::Ready { .. } | BreakpointState::Waiting => None,
        BreakpointState::NoCode => Some("no code here".into()),
        BreakpointState::NoSlot { limit } => Some(format!("the chip allows only {limit} at once")),
        BreakpointState::Wrong { why } => Some(why.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Rule, summary};

    #[test]
    fn tells_what_a_rule_does() {
        assert_eq!(summary(&Rule::default(), 3), None);
        let rule = Rule {
            condition: "now > 5".into(),
            skip: 2,
            message: "{now}".into(),
        };
        let text = "if now > 5 · passes 2 · prints “{now}” · 4 hits";
        assert_eq!(summary(&rule, 4).as_deref(), Some(text));
    }
}
