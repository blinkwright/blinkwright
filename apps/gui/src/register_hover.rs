//! Explains registers in the code, such as `TIM2->CR1` and `TIM_CR1_CEN`,
//! with the names of the manufacturer.

use std::time::Duration;

use api::{ExplainRegister, PeripheralField, ReadPeripheral, RegisterMeaning, Request};
use futures_channel::oneshot;
use gpui_kit::{
    component::input::{Rope, RopeExt as _},
    *,
};

use crate::debug::Session;

/// clangd's answer must not wait for a slow chip.
const LONGEST_WAIT: Duration = Duration::from_millis(700);
/// More would not fit into the hint.
const MOST_FIELDS: usize = 16;

/// The text about the register at this place, if it is one.
pub fn explain(
    session: &WeakEntity<Session>,
    text: &Rope,
    offset: usize,
    cx: &mut App,
) -> Option<Task<Option<String>>> {
    let row = text.offset_to_position(offset).line as usize;
    let start = text.line_start_offset(row);
    let line = text.slice_line(row).to_string();
    let code = code_at(&line, offset - start)?.to_owned();
    let session = session.upgrade()?;
    session.read(cx).project().read(cx).folder()?;
    Some(cx.spawn(async move |cx| {
        let request = ExplainRegister { code: code.clone() };
        let meaning = ask(&session, request, cx).await??;
        let connected = session.read_with(cx, |session, _| session.state().is_connected());
        let register = &meaning.register;
        let harmless = register.readable && !register.changes_when_read;
        let value = if connected && meaning.exact && harmless {
            let path = format!("{}.{}", meaning.peripheral, register.name);
            let values = ask(&session, ReadPeripheral { path }, cx).await;
            values.and_then(|values| values.first()?.value)
        } else {
            None
        };
        Some(about(&meaning, value))
    }))
}

/// `None` if the engine cannot tell, or not in time.
async fn ask<R: Request + 'static>(
    session: &Entity<Session>,
    request: R,
    cx: &mut AsyncApp,
) -> Option<R::Reply>
where
    R::Reply: Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    session.update(cx, |session, cx| {
        let answer = move |_: &mut Session, result, _: &mut Context<Session>| {
            drop(sender.send(result));
        };
        session.ask(request, answer, cx);
    });
    let executor = cx.background_executor().clone();
    let answer = receiver.with_timeout(LONGEST_WAIT, &executor).await;
    answer.ok()?.ok()?.ok()
}

/// The name at a place of a line, with the peripheral before `->`.
fn code_at(line: &str, place: usize) -> Option<&str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = |end: usize| {
        line[..end].rfind(|c| !word(c)).map_or(0, |at| {
            at + line[at..].chars().next().map_or(1, char::len_utf8)
        })
    };
    let end = line.get(place..)?.find(|c| !word(c));
    let mut end = end.map_or(line.len(), |length| place + length);
    // One of several equal registers, such as `CC[0]`.
    if let Some((index, _)) = line[end..]
        .strip_prefix('[')
        .and_then(|it| it.split_once(']'))
        && !index.is_empty()
        && index.bytes().all(|digit| digit.is_ascii_digit())
    {
        end += index.len() + 2;
    }
    let begin = start(place);
    let before = &line[..begin];
    let base = before
        .strip_suffix("->")
        .or_else(|| before.strip_suffix('.'));
    let begin = match base {
        Some(base) => start(base.len()),
        None => begin,
    };
    let code = line.get(begin..end)?;
    // Names of the manufacturers begin with a capital letter.
    let possible = code.starts_with(|c: char| c.is_ascii_uppercase())
        && code.contains(['_', '-', '.'])
        && !code.ends_with(['>', '.']);
    possible.then_some(code)
}

/// Markdown for the hint.
fn about(meaning: &RegisterMeaning, value: Option<u32>) -> String {
    let register = &meaning.register;
    let digits = register.size.div_ceil(4) as usize;
    let path = format!("{}.{}", meaning.peripheral, register.name);
    // `TIM_CR1_CEN` belongs to every timer.
    let place = match meaning.exact {
        true => format!("`{path}` at `0x{:08X}`", register.address),
        false => format!("`{}`, for example `{path}`", register.name),
    };
    if let Some(field) = &meaning.field {
        let mut text = format!("**{}**: {}", field.name, plain(&field.description));
        text += &format!("\n\n{} of {place}", bits(field));
        if let Some(value) = value {
            text += &format!(". Now `{}`", field_value(field, field.value(value)));
        }
        if !field.choices.is_empty() {
            text += "\n";
        }
        for choice in &field.choices {
            let about = plain(&choice.description);
            text += &format!("\n- `{:#X}` {} {about}", choice.value, choice.name);
        }
        return text;
    }
    let place = match meaning.exact {
        true => format!("At `0x{:08X}`", register.address),
        false => format!("For example `{path}`"),
    };
    let mut text = format!("**{path}**: {}\n\n{place}", plain(&register.description));
    match value {
        Some(value) => text += &format!(". Now `0x{value:0digits$X}`"),
        None if register.changes_when_read => {
            text += ". Reading it changes it, so its value is not shown";
        }
        None => {}
    }
    if register.fields.is_empty() {
        return text;
    }
    let (now, line) = match value {
        Some(_) => (" Now |", "---|"),
        None => ("", ""),
    };
    text += &format!("\n\n| Bits | Field |{now} Meaning |\n|---|---|{line}---|");
    for field in register.fields.iter().take(MOST_FIELDS) {
        let bits = bits_short(field);
        let now = value.map(|value| format!(" {} |", field_value(field, field.value(value))));
        let (now, about) = (now.unwrap_or_default(), plain(&field.description));
        text += &format!("\n| {bits} | {} |{now} {about} |", field.name);
    }
    let more = register.fields.len().saturating_sub(MOST_FIELDS);
    if more > 0 {
        text += &format!("\n\nAnd {more} more, under Peripherals in the debugger.");
    }
    text
}

/// Descriptions are not Markdown.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '|' | '*' | '_' | '`' | '<' | '[' | '\\') {
            plain.push('\\');
        }
        plain.push(if c == '\n' { ' ' } else { c });
    }
    plain
}

fn field_value(field: &PeripheralField, value: u32) -> String {
    match field.choice(value) {
        Some(choice) => format!("{value:#X} {}", choice.name),
        None if field.width == 1 => value.to_string(),
        None => format!("{value:#X}"),
    }
}

fn bits_short(field: &PeripheralField) -> String {
    match field.width {
        0 | 1 => field.offset.to_string(),
        width => format!("{}:{}", field.offset + width - 1, field.offset),
    }
}

fn bits(field: &PeripheralField) -> String {
    let word = if field.width > 1 { "Bits" } else { "Bit" };
    format!("{word} {}", bits_short(field))
}

#[cfg(test)]
mod tests {
    use api::{FieldChoice, PeripheralField, PeripheralRegister, RegisterMeaning};

    use super::{about, code_at};

    #[test]
    fn finds_the_register_at_the_cursor() {
        let line = "  TIM2->CR1 |= TIM_CR1_CEN; motor.speed = è->CR1;";
        let at = |text: &str| line.find(text).unwrap();
        assert_eq!(code_at(line, at("CR1") + 1), Some("TIM2->CR1"));
        assert_eq!(code_at(line, at("TIM_") + 5), Some("TIM_CR1_CEN"));
        assert_eq!(code_at(line, at("TIM2")), None);
        assert_eq!(code_at(line, at("speed")), None);
        assert_eq!(code_at(line, at("|=")), None);
        assert_eq!(code_at(line, line.len()), None);
        for place in 0..=line.len() {
            code_at(line, place);
        }
        let line = "NRF_TIMER1->CC[0] = NRF_TIMER1->CC[i]; NRF_P0->PIN_CNF[13";
        assert_eq!(code_at(line, 13), Some("NRF_TIMER1->CC[0]"));
        assert_eq!(code_at(line, 33), Some("NRF_TIMER1->CC"));
        assert_eq!(
            code_at(line, line.find("PIN").unwrap()),
            Some("NRF_P0->PIN_CNF")
        );
    }

    #[test]
    fn explains_registers_and_fields() {
        let field = PeripheralField {
            name: "CEN".into(),
            description: "Counter | enable".into(),
            offset: 0,
            width: 1,
            writable: true,
            choices: vec![FieldChoice {
                value: 1,
                name: "Enabled".into(),
                description: "Counts".into(),
            }],
        };
        let mut meaning = RegisterMeaning {
            peripheral: "TIM2".into(),
            exact: true,
            register: PeripheralRegister {
                name: "CR1".into(),
                description: "control register 1".into(),
                address: 0x4000_0000,
                size: 16,
                readable: true,
                writable: true,
                changes_when_read: false,
                fields: vec![field.clone()],
            },
            field: None,
        };
        assert_eq!(
            about(&meaning, Some(0x81)),
            "**TIM2.CR1**: control register 1\n\nAt `0x40000000`. Now `0x0081`\n\n\
             | Bits | Field | Now | Meaning |\n|---|---|---|---|\n\
             | 0 | CEN | 0x1 Enabled | Counter \\| enable |"
        );
        assert!(!about(&meaning, None).contains("Now"));
        meaning.register.changes_when_read = true;
        assert!(about(&meaning, None).contains("Reading it changes it"));
        meaning.exact = false;
        meaning.field = Some(field);
        assert_eq!(
            about(&meaning, None),
            "**CEN**: Counter \\| enable\n\nBit 0 of `CR1`, for example `TIM2.CR1`\n\n\
             - `0x1` Enabled Counts"
        );
    }
}
