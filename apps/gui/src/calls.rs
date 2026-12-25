//! Suggested functions come with their parameters. Each one is selected until
//! something else stands in its place, and Tab goes to the next.

use std::{cell::RefCell, ops::Range, rc::Rc};

use language::lsp_types::{CompletionItem, CompletionItemKind, CompletionTextEdit};

/// A function with its parameters, as a suggestion writes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    text: String,
    /// The name and the parenthesis.
    head: String,
    parameters: Vec<String>,
}

#[derive(Default)]
pub struct Calls {
    /// What the list of suggestions can write now.
    pub offered: Vec<Call>,
    /// Those in which Tab goes on. The inner ones are last.
    open: Vec<Call>,
}

pub type SharedCalls = Rc<RefCell<Calls>>;

/// Lets the suggestion of a function write its parameters too. `before` and
/// `after` are the parts of the line around the name.
pub fn complete(item: &mut CompletionItem, before: &str, after: &str) -> Option<Call> {
    let is_function = matches!(
        item.kind,
        Some(CompletionItemKind::FUNCTION | CompletionItemKind::METHOD)
    );
    let Some(CompletionTextEdit::Edit(edit)) = &mut item.text_edit else {
        return None;
    };
    let is_void = item.detail.as_deref() == Some("void");
    if !is_function || takes_only_the_name(before, after, is_void) {
        return None;
    }
    let call = Call::new(&edit.new_text, &item.label)?;
    edit.new_text.clone_from(&call.text);
    Some(call)
}

/// Whether the function is not called here, or already has its parentheses.
fn takes_only_the_name(before: &str, after: &str, is_void: bool) -> bool {
    let before = before.trim_end();
    if after.trim_start().starts_with('(') || before.starts_with('#') {
        return true;
    }
    if let Some(left) = before.strip_suffix('&') {
        // Between two values it is an operator, and so is the second of two.
        let is_value = |c: char| c.is_alphanumeric() || "_)]&".contains(c);
        return !left.trim_end().ends_with(is_value);
    }
    // Nothing is no value, so this passes on the function itself, as a task.
    is_void && before.ends_with(['(', ',', '='])
}

impl Call {
    /// `label` is the name with the parameters, as clangd writes it.
    fn new(name: &str, label: &str) -> Option<Self> {
        let inside = label.strip_prefix(name)?.strip_prefix('(')?;
        let (parts, end) = split(inside, true);
        end?;
        let parts = parts.into_iter().map(|part| &inside[part]);
        // Those with a value of their own can be left out, as can the rest of
        // a list without an end.
        let is_needed = |part: &&str| !["", "void", "..."].contains(part) && !part.contains('=');
        let parameters: Vec<_> = parts.filter(is_needed).map(str::to_owned).collect();
        let head = format!("{name}(");
        Some(Self {
            text: format!("{head}{})", parameters.join(", ")),
            head,
            parameters,
        })
    }

    /// The next parameter after `column` that nobody has replaced yet, or the
    /// place behind the call. `None` if the column is not in this call.
    fn next(&self, line: &str, column: usize) -> Option<(Range<usize>, bool)> {
        let start = line.get(..column)?.rfind(&self.head)? + self.head.len();
        let has_angles = self.parameters.iter().any(|one| one.contains('<'));
        let (parts, end) = split(&line[start..], has_angles);
        let end = start + end?;
        if column > end {
            return None;
        }
        let mut parts = parts
            .into_iter()
            .map(|part| start + part.start..start + part.end);
        let next = parts.find(|part| {
            let text = &line[part.clone()];
            part.start >= column && self.parameters.iter().any(|one| one == text)
        });
        Some(match next {
            Some(part) => (part, false),
            None => (end + 1..end + 1, true),
        })
    }
}

impl Calls {
    /// Whether one of the suggestions was just written: what to select then.
    pub fn written(&mut self, line: &str, column: usize) -> Option<Range<usize>> {
        let before = line.get(..column)?;
        let call = self.offered.iter().find(|call| {
            // Without parameters, the cursor already is at the right place.
            !call.parameters.is_empty() && before.ends_with(&call.text)
        });
        let call = call?.clone();
        self.offered.clear();
        let inside = column - call.text.len() + call.head.len();
        let first = call.next(line, inside)?.0;
        self.open.push(call);
        Some(first)
    }

    /// Where Tab goes in this line, if it is in a call that was suggested.
    pub fn next(&mut self, line: &str, column: usize) -> Option<Range<usize>> {
        while let Some(call) = self.open.last() {
            let next = call.next(line, column);
            if next.as_ref().is_none_or(|(_, is_end)| *is_end) {
                self.open.pop();
            }
            if let Some((range, _)) = next {
                return Some(range);
            }
        }
        None
    }
}

/// The parts between the commas, and the place of the parenthesis that closes.
/// `angles` tells that `<` opens the parameters of a template.
fn split(text: &str, angles: bool) -> (Vec<Range<usize>>, Option<usize>) {
    let mut parts = Vec::new();
    let (mut start, mut depth) = (0, 0);
    let mut quote = None;
    let mut characters = text.char_indices();
    let trimmed = |start: usize, end: usize| {
        let part = &text[start..end];
        let start = end - part.trim_start().len();
        start..start + part.trim().len()
    };
    while let Some((at, c)) = characters.next() {
        match c {
            '\\' if quote.is_some() => {
                characters.next();
            }
            _ if quote.is_some() => quote = quote.filter(|open| *open != c),
            '"' | '\'' => quote = Some(c),
            ')' if depth == 0 => {
                parts.push(trimmed(start, at));
                return (parts, Some(at));
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '<' if angles => depth += 1,
            '>' if angles => depth -= 1,
            ',' if depth == 0 => {
                parts.push(trimmed(start, at));
                start = at + 1;
            }
            _ => {}
        }
    }
    (parts, None)
}

#[cfg(test)]
mod tests {
    use super::{Call, Calls, takes_only_the_name};

    fn text(name: &str, parameters: &str) -> String {
        let call = Call::new(name, &format!("{name}{parameters}"));
        call.unwrap().text
    }

    #[test]
    fn writes_what_a_function_needs() {
        for (parameters, expected) in [
            ("()", "f()"),
            ("(void)", "f()"),
            ("(x, y)", "f(x, y)"),
            ("(const char *fmt, ...)", "f(const char *fmt)"),
            ("(int a, int b = 5)", "f(int a)"),
            (
                "(void (*fn)(void *, int), int n)",
                "f(void (*fn)(void *, int), int n)",
            ),
            ("(std::array<int, 4> a) const", "f(std::array<int, 4> a)"),
        ] {
            assert_eq!(text("f", parameters), expected);
        }
        assert_eq!(Call::new("motor", "motor"), None);
    }

    #[test]
    fn passes_on_a_function_without_calling_it() {
        for (before, after, is_void) in [
            ("  ", "(1);", false),
            ("#ifdef ", "", false),
            ("  callback = &", ";", false),
            ("  f(a, &", ");", false),
            ("  xTaskCreate(", ");", true),
            ("  callback = ", ";", true),
        ] {
            assert!(takes_only_the_name(before, after, is_void), "{before}");
        }
        for (before, after, is_void) in [
            ("  ", "", true),
            ("void ", "", true),
            ("  int a = ", ";", false),
            ("  f(", ");", false),
            ("  a & ", ";", false),
            ("  if (a && ", ")", false),
        ] {
            assert!(!takes_only_the_name(before, after, is_void), "{before}");
        }
    }

    #[test]
    fn goes_from_one_parameter_to_the_next() {
        let send = Call::new("send", "send(int *port, char *text, int size)").unwrap();
        let count = Call::new("count", "count(char *text)").unwrap();
        let mut calls = Calls {
            offered: vec![send, count.clone()],
            open: Vec::new(),
        };
        let mut line = "  send(int *port, char *text, int size)".to_owned();
        let selected = calls.written(&line, line.len()).unwrap();
        assert_eq!(&line[selected.clone()], "int *port");
        assert_eq!(calls.written(&line, line.len()), None);
        line.replace_range(selected, "&uart2");
        let selected = calls.next(&line, "  send(&uart2".len()).unwrap();
        assert_eq!(&line[selected.clone()], "char *text");
        // A text can hold what looks like the end.
        line.replace_range(selected.clone(), "\"a, b)\"");
        let selected = calls.next(&line, selected.start + 7).unwrap();
        assert_eq!(&line[selected.clone()], "int size");
        // Another suggestion in the place of a parameter.
        calls.offered = vec![count];
        line.replace_range(selected.clone(), "count(char *text)");
        let inner = calls.written(&line, selected.start + 17).unwrap();
        line.replace_range(inner.clone(), "x");
        assert_eq!(line, "  send(&uart2, \"a, b)\", count(x))");
        let end = calls.next(&line, inner.start + 1).unwrap();
        assert_eq!(&line[end.start..], ")");
        assert_eq!(calls.next(&line, end.start).unwrap().start, line.len());
        // Now Tab indents again.
        assert_eq!(calls.next(&line, line.len()), None);
    }

    #[test]
    fn leaves_a_call_that_the_cursor_has_left() {
        let call = Call::new("send", "send(int a, int b)").unwrap();
        let line = "send(int a, int b)";
        for column in [0, line.len()] {
            let mut calls = Calls {
                open: vec![call.clone()],
                ..Calls::default()
            };
            assert_eq!(calls.next(line, column), None);
            assert!(calls.open.is_empty());
        }
    }
}
