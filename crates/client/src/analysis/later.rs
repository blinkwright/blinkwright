//! Two rules that came with MISRA C:2025 and that Cppcheck does not know yet:
//! 8.18 and 8.19. The structure of the text is enough to see them.

use std::{fs, path::Path};

use super::{Finding, hints::hint, is_foreign};

type Found = Vec<(&'static str, Finding)>;

/// Something between two semicolons outside of all functions.
#[derive(Debug, Default)]
struct Statement {
    line: u32,
    /// Names, and `()`, `{}`, `=` for what is inside or behind them.
    parts: Vec<String>,
}

pub(super) fn check(folder: &Path, files: &[&Path], findings: &mut Found) {
    for file in files {
        look(folder, file, "8.19", is_external, findings);
    }
    for file in headers(folder) {
        look(folder, &file, "8.18", is_tentative, findings);
    }
}

fn look(
    folder: &Path,
    file: &Path,
    rule: &'static str,
    is_against: fn(&Statement) -> bool,
    findings: &mut Found,
) {
    let Ok(bytes) = fs::read(file) else { return };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<_> = text.lines().collect();
    let allowed = format!("misra-c2025-{rule}");
    for statement in statements(&text).iter().filter(|s| is_against(s)) {
        // The comment of Cppcheck, in the same line or above.
        let line = statement.line as usize;
        let near = lines.iter().take(line).skip(line.saturating_sub(2));
        let mut near = near.filter(|line| line.contains("cppcheck-suppress"));
        if near.any(|line| line.contains(&allowed)) {
            continue;
        }
        let about = hint(rule).unwrap_or_default();
        let finding = Finding {
            file: file
                .strip_prefix(folder)
                .unwrap_or(file)
                .display()
                .to_string(),
            line: statement.line,
            column: 1,
            error: false,
            message: format!("MISRA {rule}: {about}"),
            rules: vec![allowed.clone()],
        };
        findings.push((rule, finding));
    }
}

/// Headers of the project that the user can change.
fn headers(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![folder.to_owned()];
    while let Some(next) = waiting.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let inside = path.strip_prefix(folder).unwrap_or(&path);
            let is_hidden = name.to_string_lossy().starts_with('.');
            // Whatever CMake built, under any name.
            let is_build = path.join("CMakeCache.txt").is_file();
            if kind.is_dir() && !is_hidden && !is_foreign(inside) && !is_build {
                waiting.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|kind| kind == "h") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn is_external(statement: &Statement) -> bool {
    let has = |word: &str| statement.parts.iter().any(|part| part == word);
    has("extern") && !has("=")
}

fn is_tentative(statement: &Statement) -> bool {
    let parts = &statement.parts;
    let no = ["extern", "static", "typedef", "=", "()"];
    // Macros such as `APP_EXTERN` are used for headers of this kind.
    if parts
        .iter()
        .any(|part| no.contains(&&**part) || part.to_lowercase().contains("extern"))
    {
        return false;
    }
    let skipped = ["const", "volatile"];
    let mut rest: Vec<_> = parts
        .iter()
        .filter(|part| !skipped.contains(&&***part))
        .collect();
    let first = rest.first().map(|first| first.as_str());
    if matches!(first, Some("struct" | "union" | "enum")) {
        rest.remove(0);
        let has_body = rest.iter().any(|part| *part == "{}");
        let has_tag = rest.first().is_some_and(|part| *part != "{}");
        let used = usize::from(has_body) + usize::from(has_tag);
        return rest.len() > used;
    }
    rest.len() > 1
}

fn statements(text: &str) -> Vec<Statement> {
    let mut all = Vec::new();
    let mut now = Statement::default();
    let mut depth = 0u32;
    let mut line = 1;
    let mut starts_line = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        match c {
            '\n' => (line, starts_line) = (line + 1, true),
            c if c.is_whitespace() => {}
            '/' if next == Some('/') => skip_line(&mut chars, &mut line, false),
            '/' if next == Some('*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    line += u32::from(c == '\n');
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
            }
            '#' if starts_line => skip_line(&mut chars, &mut line, true),
            '"' | '\'' => {
                while let Some(inside) = chars.next() {
                    match inside {
                        '\\' => drop(chars.next()),
                        '\n' => line += 1,
                        _ => {}
                    }
                    if inside == c || inside == '\n' {
                        break;
                    }
                }
                starts_line = false;
            }
            '{' | '(' | '[' => {
                starts_line = false;
                if depth == 0 && c != '[' {
                    now.parts.push(if c == '{' { "{}" } else { "()" }.into());
                }
                depth += 1;
            }
            '}' | ')' | ']' => {
                starts_line = false;
                depth = depth.saturating_sub(1);
                // The body of a function has no semicolon behind it.
                let is_function = c == '}' && depth == 0 && now.parts.iter().any(|p| p == "()");
                if is_function && !now.parts.iter().any(|p| p == "=") {
                    now = Statement::default();
                }
            }
            ';' if depth == 0 => {
                starts_line = false;
                all.push(std::mem::take(&mut now));
            }
            c => {
                starts_line = false;
                if depth > 0 {
                    continue;
                }
                if now.parts.is_empty() {
                    now.line = line;
                }
                if c == '=' {
                    now.parts.push("=".into());
                } else if c.is_alphabetic() || c == '_' {
                    let mut word = String::from(c);
                    while let Some(c) = chars.next_if(|c| c.is_alphanumeric() || *c == '_') {
                        word.push(c);
                    }
                    now.parts.push(word);
                }
            }
        }
    }
    all
}

/// The line end stays, unless a `\` continues the line of a directive.
fn skip_line(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    line: &mut u32,
    can_continue: bool,
) {
    let mut last = ' ';
    while let Some(c) = chars.next_if(|c| *c != '\n' || (can_continue && last == '\\')) {
        *line += u32::from(c == '\n');
        if c != '\r' {
            last = c;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, is_against: fn(&Statement) -> bool) -> Vec<u32> {
        let all = statements(text);
        let found = all.iter().filter(|statement| is_against(statement));
        found.map(|statement| statement.line).collect()
    }

    #[test]
    fn finds_variables_in_headers() {
        let header = "#ifndef A_H\n#define A_H \\\n  int x;\n/* int a; */\nint speed; // int b;\n\
            extern int right;\nstruct motor;\nstruct motor { int speed; };\n\
            struct motor left;\nenum { ON, OFF };\ntypedef struct { int a; } other;\n\
            static inline int get(void) { int c; return c; }\nvoid set(int value);\n\
            volatile uint32_t ticks[4];\nunion { int a; } both;\nAPP_EXTERN int d;\n\
            const char *name = \"int e;\";\n#endif\n";
        assert_eq!(lines(header, is_tentative), [5, 9, 14, 15]);
    }

    #[test]
    fn finds_extern_in_sources() {
        let source = "extern int a;\nint b;\nint main(void)\n{\n    extern int c;\n    return ';';\n}\n\
            extern void\nset(int value);\nint d[] = { 1, 2 };\n";
        assert_eq!(lines(source, is_external), [1, 8]);
    }
}
