//! One line as people type it in a terminal, and the program and arguments that
//! it means. No shell reads it, so nothing in it is replaced or runs by itself.

/// What only a shell understands. In quotes these are usual letters.
const OF_A_SHELL: [&str; 7] = ["&&", "||", "|", "&", ";", ">", "<"];

pub fn split(line: &str) -> Result<Vec<String>, String> {
    split_as(line, cfg!(windows))
}

/// The reverse of [`split`].
pub fn join(args: &[String]) -> String {
    join_as(args, cfg!(windows))
}

/// Collects letters. `None` between two arguments.
#[derive(Default)]
struct Words {
    all: Vec<String>,
    word: Option<String>,
    is_quoted: bool,
}

impl Words {
    fn push(&mut self, letter: char) {
        self.word.get_or_insert_default().push(letter);
    }

    /// Also an argument without letters is one.
    fn quote(&mut self) {
        self.word.get_or_insert_default();
        self.is_quoted = true;
    }

    fn end(&mut self) -> Result<(), String> {
        let is_quoted = std::mem::take(&mut self.is_quoted);
        let Some(word) = self.word.take() else {
            return Ok(());
        };
        if !is_quoted && let Some(sign) = of_a_shell(&word) {
            return Err(format!(
                "`{sign}` works only in a terminal. Add another command for what comes after it, \
                 or put it in quotes."
            ));
        }
        self.all.push(word);
        Ok(())
    }
}

fn of_a_shell(word: &str) -> Option<&'static str> {
    let word = word.trim_start_matches(|c: char| c.is_ascii_digit());
    OF_A_SHELL.into_iter().find(|sign| match *sign {
        ">" | "<" => word.starts_with(sign),
        ";" => word.ends_with(sign),
        _ => word == *sign,
    })
}

fn split_as(line: &str, is_windows: bool) -> Result<Vec<String>, String> {
    let mut words = Words::default();
    let mut open = None;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        match (letter, open) {
            ('\\', _) if is_windows => {
                // They mean something only before a quote, as in all of Windows.
                let mut count = 1;
                while letters.next_if_eq(&'\\').is_some() {
                    count += 1;
                }
                let is_before_quote = letters.peek() == Some(&'"');
                for _ in 0..if is_before_quote { count / 2 } else { count } {
                    words.push('\\');
                }
                if is_before_quote && count % 2 == 1 {
                    letters.next();
                    words.push('"');
                }
            }
            ('\\', None) => words.push(letters.next().unwrap_or('\\')),
            ('\\', Some('"')) => match letters.next_if(|next| "\"\\$`".contains(*next)) {
                Some(next) => words.push(next),
                None => words.push('\\'),
            },
            (letter, Some(quote)) if letter == quote => open = None,
            (letter, Some(_)) => words.push(letter),
            ('"', None) => {
                words.quote();
                open = Some('"');
            }
            ('\'', None) if !is_windows => {
                words.quote();
                open = Some('\'');
            }
            (letter, None) if letter.is_whitespace() => words.end()?,
            (letter, None) => words.push(letter),
        }
    }
    if let Some(quote) = open {
        return Err(format!("A quote is open. Add {quote} where its text ends."));
    }
    words.end()?;
    Ok(words.all)
}

fn join_as(args: &[String], is_windows: bool) -> String {
    let quoted = args.iter().map(|arg| {
        let plain =
            |c: char| c.is_alphanumeric() || "-_./:=,+@%".contains(c) || (is_windows && c == '\\');
        if !arg.is_empty() && arg.chars().all(plain) {
            arg.clone()
        } else if is_windows {
            quote_for_windows(arg)
        } else {
            format!("'{}'", arg.replace('\'', r"'\''"))
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// Backslashes count twice before a quote, also before the last one.
fn quote_for_windows(arg: &str) -> String {
    let mut text = String::from("\"");
    let mut slashes = 0;
    for letter in arg.chars() {
        match letter {
            '\\' => slashes += 1,
            '"' => text.push_str(&"\\".repeat(slashes + 1)),
            _ => {}
        }
        if letter != '\\' {
            slashes = 0;
        }
        text.push(letter);
    }
    text.push_str(&"\\".repeat(slashes));
    text.push('"');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str, is_windows: bool) -> Vec<String> {
        split_as(line, is_windows).unwrap()
    }

    #[test]
    fn splits_as_a_terminal_does() {
        for is_windows in [false, true] {
            assert!(words("   ", is_windows).is_empty());
            assert_eq!(words("  a   b ", is_windows), ["a", "b"]);
            assert_eq!(words(r#"a "b  c" """#, is_windows), ["a", "b  c", ""]);
            assert_eq!(words(r#"-D"X Y"=1"#, is_windows), ["-DX Y=1"]);
            assert_eq!(words(r#""a \"b\"""#, is_windows), [r#"a "b""#]);
            assert!(split_as(r#"a "b"#, is_windows).unwrap_err().contains('"'));
        }
        assert_eq!(words(r"a\ b 'c \d'", false), ["a b", r"c \d"]);
        assert_eq!(words("it's", true), ["it's"]);
        assert!(split_as("it's", false).is_err());
    }

    #[test]
    fn keeps_the_paths_of_windows() {
        let line = r#""C:\Program Files\Python\python.exe" C:\work\gen.py "C:\out dir\\""#;
        let args = [
            r"C:\Program Files\Python\python.exe",
            r"C:\work\gen.py",
            r"C:\out dir\",
        ];
        assert_eq!(words(line, true), args);
        assert_eq!(join_as(&args.map(String::from), true), line);
    }

    #[test]
    fn joining_is_the_reverse() {
        let args = [
            "/bin/echo",
            "a b",
            "",
            "it's",
            "-DX=1",
            r"a\b",
            r"end\",
            "\"",
            r#"\" "#,
            "&&",
            ">",
            "$HOME",
            "*.c",
            "é ü",
        ]
        .map(String::from);
        for is_windows in [false, true] {
            assert_eq!(words(&join_as(&args, is_windows), is_windows), args);
        }
        assert_eq!(join_as(&[], false), "");
    }

    #[test]
    fn refuses_what_needs_a_shell() {
        for line in [
            "a && b",
            "a | b",
            "a > log.txt",
            "a 2>&1",
            "a >log.txt",
            "a; b",
        ] {
            assert!(
                split_as(line, false).unwrap_err().contains("another"),
                "{line}"
            );
        }
        assert_eq!(words("a '&&' a;b x>y", false), ["a", "&&", "a;b", "x>y"]);
    }
}
