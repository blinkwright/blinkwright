//! What a terminal sends for a key.

use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

impl Modifiers {
    /// As xterm counts them.
    fn code(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.control)
    }
}

/// The bytes for a key that is not plain text. `application` is the state that
/// full-screen programs switch the arrows to.
pub fn encode(key: &str, modifiers: Modifiers, application: bool) -> Option<Cow<'static, [u8]>> {
    let Modifiers {
        shift,
        alt,
        control,
    } = modifiers;
    let simple: &'static [u8] = match key {
        "enter" if alt => b"\x1b\r",
        "enter" => b"\r",
        "tab" if shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        // One word.
        "backspace" if alt || control => b"\x1b\x7f",
        "backspace" => b"\x7f",
        // Shells know these for a word better than the codes of xterm.
        "left" if alt && !cfg!(windows) => b"\x1bb",
        "right" if alt && !cfg!(windows) => b"\x1bf",
        _ => return special(key, modifiers, application).or_else(|| letter(key, alt, control)),
    };
    Some(simple.into())
}

/// Arrows, function keys and their neighbors.
fn special(key: &str, modifiers: Modifiers, application: bool) -> Option<Cow<'static, [u8]>> {
    let code = modifiers.code();
    let ending = match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        _ => None,
    };
    if let Some(ending) = ending {
        let text = match (code, application) {
            (1, true) => format!("\x1bO{ending}"),
            (1, false) => format!("\x1b[{ending}"),
            _ => format!("\x1b[1;{code}{ending}"),
        };
        return Some(text.into_bytes().into());
    }
    let first = match key {
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(ending) = first {
        let text = if code == 1 {
            format!("\x1bO{ending}")
        } else {
            format!("\x1b[1;{code}{ending}")
        };
        return Some(text.into_bytes().into());
    }
    let number = match key {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => return None,
    };
    let text = if code == 1 {
        format!("\x1b[{number}~")
    } else {
        format!("\x1b[{number};{code}~")
    };
    Some(text.into_bytes().into())
}

/// A letter with Ctrl or Alt.
fn letter(key: &str, alt: bool, control: bool) -> Option<Cow<'static, [u8]>> {
    let mut bytes = Vec::new();
    if alt {
        bytes.push(0x1b);
    }
    if control {
        let letter = if key == "space" { b' ' } else { one(key)? };
        bytes.push(match letter.to_ascii_uppercase() {
            b' ' | b'@' | b'2' => 0,
            letter @ b'A'..=b'_' => letter & 0x1f,
            b'/' | b'-' => 0x1f,
            _ => return None,
        });
    } else if alt {
        bytes.push(one(key)?);
    } else {
        return None;
    }
    Some(bytes.into())
}

fn one(key: &str) -> Option<u8> {
    match key.as_bytes() {
        [byte] if byte.is_ascii_graphic() => Some(*byte),
        _ => None,
    }
}

/// `marked` if the program wants to know what was pasted. Then it does not run
/// each line at once.
pub fn pasted(text: &str, marked: bool) -> Vec<u8> {
    if marked {
        // The text must not be able to end the mark itself.
        let text = text.replace('\x1b', "");
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(key: &str, modifiers: &str, application: bool) -> Option<String> {
        let modifiers = Modifiers {
            shift: modifiers.contains('s'),
            alt: modifiers.contains('a'),
            control: modifiers.contains('c'),
        };
        let bytes = encode(key, modifiers, application)?;
        Some(String::from_utf8(bytes.into_owned()).unwrap())
    }

    #[test]
    fn keys_become_what_programs_expect() {
        for (key, modifiers, application, expected) in [
            ("c", "c", false, "\x03"),
            ("space", "c", false, "\0"),
            ("[", "c", false, "\x1b"),
            ("up", "", false, "\x1b[A"),
            ("up", "", true, "\x1bOA"),
            ("right", "c", true, "\x1b[1;5C"),
            ("tab", "s", false, "\x1b[Z"),
            ("delete", "", false, "\x1b[3~"),
            ("f5", "s", false, "\x1b[15;2~"),
            ("x", "a", false, "\x1bx"),
        ] {
            let result = text(key, modifiers, application);
            assert_eq!(result.as_deref(), Some(expected), "{modifiers} {key}");
        }
        // Plain text comes from the keyboard layout instead.
        assert_eq!(text("a", "", false), None);
        assert_eq!(text("è", "c", false), None);
    }

    #[test]
    fn pasted_text_cannot_leave_its_mark() {
        assert_eq!(pasted("a\r\nb\n", false), b"a\rb\r");
        let bytes = pasted("a\x1b[201~\nrm", true);
        assert_eq!(bytes, b"\x1b[200~a[201~\nrm\x1b[201~");
    }
}
