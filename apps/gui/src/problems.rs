//! The list of errors and warnings, below the editor.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::Button,
        h_flex,
        input::{Position, ToggleCodeActions},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use language::lsp_types::{Diagnostic, DiagnosticSeverity, Range};

use crate::{
    assistant::{Assistant, State},
    palette::file_name,
};

pub fn color(severity: Option<DiagnosticSeverity>, cx: &App) -> Hsla {
    match severity {
        Some(DiagnosticSeverity::ERROR) => cx.theme().danger,
        Some(DiagnosticSeverity::WARNING) => cx.theme().warning,
        _ => cx.theme().muted_foreground,
    }
}

pub fn icon(severity: Option<DiagnosticSeverity>) -> IconName {
    match severity {
        Some(DiagnosticSeverity::ERROR) => IconName::CircleX,
        Some(DiagnosticSeverity::WARNING) => IconName::TriangleAlert,
        _ => IconName::Info,
    }
}

/// An error or warning of the compiler or the analysis, in the form that clangd uses.
pub fn from_build(problem: &api::Problem) -> (PathBuf, Diagnostic) {
    let at = Position::new(
        problem.line.saturating_sub(1),
        problem.column.saturating_sub(1),
    );
    let severity = if problem.error {
        DiagnosticSeverity::ERROR
    } else {
        DiagnosticSeverity::WARNING
    };
    let diagnostic = Diagnostic {
        range: Range { start: at, end: at },
        severity: Some(severity),
        message: problem.message.clone(),
        ..Diagnostic::default()
    };
    (problem.file.clone(), diagnostic)
}

/// What the last build has reported. Each problem follows its line while the user
/// writes, and is gone when that line has changed: only the next build knows more.
#[derive(Default)]
pub struct Built {
    all: Vec<Reported>,
    now: Vec<api::Problem>,
}

struct Reported {
    problem: api::Problem,
    /// What stood in its line, if anything.
    text: Option<String>,
    /// Where this line is now.
    line: Option<u32>,
}

impl Built {
    pub fn new(problems: &[api::Problem]) -> Self {
        let mut texts = HashMap::new();
        let reported = problems.iter().map(|problem| {
            let text = texts
                .entry(&problem.file)
                .or_insert_with(|| fs::read_to_string(&problem.file).unwrap_or_default());
            let line = text.lines().nth(problem.line.saturating_sub(1) as usize);
            Reported {
                problem: problem.clone(),
                text: line
                    .filter(|line| !line.trim().is_empty())
                    .map(str::to_owned),
                line: Some(problem.line),
            }
        });
        Self {
            all: reported.collect(),
            now: problems.to_vec(),
        }
    }

    pub fn now(&self) -> &[api::Problem] {
        &self.now
    }

    pub fn has(&self, path: &Path) -> bool {
        self.all.iter().any(|one| one.problem.file == path)
    }

    /// The text of a file has changed.
    pub fn follow(&mut self, path: &Path, text: &str) {
        let lines: Vec<_> = text.lines().collect();
        for one in self.all.iter_mut().filter(|one| one.problem.file == path) {
            if let Some(text) = &one.text {
                one.line = nearest(&lines, text, one.problem.line);
            }
        }
        let here = self.all.iter().filter_map(|one| {
            Some(api::Problem {
                line: one.line?,
                ..one.problem.clone()
            })
        });
        self.now = here.collect();
    }
}

/// The number of the line with this text that is closest to where it was.
fn nearest(lines: &[&str], text: &str, line: u32) -> Option<u32> {
    let same = (1..).zip(lines).filter(|(_, one)| **one == text);
    same.map(|(number, _)| number)
        .min_by_key(|number| line.abs_diff(*number))
}

/// Problems that were found by a build or the analysis, then those of clangd
/// for lines that have none yet.
pub fn all(assistant: &Assistant, found: &[api::Problem]) -> Vec<(PathBuf, Diagnostic)> {
    join(found.iter().map(from_build).collect(), assistant.problems())
}

fn join<'a>(
    mut built: Vec<(PathBuf, Diagnostic)>,
    others: impl Iterator<Item = (&'a Path, &'a Diagnostic)>,
) -> Vec<(PathBuf, Diagnostic)> {
    let mut more = Vec::new();
    for (path, problem) in others {
        let line = problem.range.start.line;
        let same = |(file, other): &(PathBuf, Diagnostic)| {
            file == path && other.severity == problem.severity && other.range.start.line == line
        };
        if built.iter().any(same) {
            continue;
        }
        // GCC names the line that lacks a semicolon, and clangd the next one with
        // code. That of clangd stays, because it can correct it.
        built.retain(|(file, other)| {
            let before = other.range.start.line;
            let near = before < line && line - before <= NEXT_CODE;
            let lacks = lacking(&other.message);
            file != path || !near || lacks.is_none() || lacks != lacking(&problem.message)
        });
        more.push((path.to_owned(), problem.clone()));
    }
    built.extend(more);
    built
}

/// Comments and empty lines can lie between.
const NEXT_CODE: u32 = 20;

/// `;` of "expected ';' before 'motor'".
fn lacking(message: &str) -> Option<&str> {
    let rest = message
        .strip_prefix("expected '")
        .or_else(|| message.strip_prefix("Expected '"))?;
    rest.split_once('\'').map(|(what, _)| what)
}

/// Lines for which clangd has a correction. It says so in the message.
fn correctable(assistant: &Assistant) -> HashSet<(PathBuf, u32)> {
    let problems = assistant.problems();
    let known = problems.filter(|(_, problem)| {
        let text = &problem.message;
        text.contains("(fix available)") || text.contains("(fixes available)")
    });
    let places = known.map(|(path, problem)| (path.to_owned(), problem.range.start.line));
    places.collect()
}

/// Not every error names a line, such as a memory that is full.
fn nothing(build_failed: bool) -> &'static str {
    if build_failed {
        "The last build failed, but no line of a file is to blame. Build output tells why."
    } else {
        "No problems."
    }
}

/// `on_open` is told whether to offer the corrections there.
pub fn panel(
    assistant: &Assistant,
    found: &[api::Problem],
    build_failed: bool,
    on_open: impl Fn(&Path, Position, bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let mut problems = all(assistant, found);
    problems.sort_by_key(|(path, p)| (p.severity, path.clone(), p.range.start));
    let guessing = assistant.state() == State::Running && !assistant.knows_the_build();
    let correctable = correctable(assistant);
    let empty = problems.is_empty();
    let on_open = Rc::new(on_open);
    let count = problems.len();

    v_flex()
        .size_full()
        .bg(cx.theme().background)
        .when(guessing, |panel| {
            panel.child(
                div()
                    .px_4()
                    .pb_2()
                    .text_xs()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "Build the project once, so that all headers are found. Until then, files \
                         that lack one show no errors.",
                    ),
            )
        })
        .when(empty, |panel| {
            panel.child(
                div()
                    .px_4()
                    .text_size(px(12.5))
                    .text_color(cx.theme().muted_foreground)
                    .child(nothing(build_failed)),
            )
        })
        .child(
            uniform_list("problems", count, move |range, _, cx| {
                range
                    .map(|index| {
                        let (path, problem) = &problems[index];
                        let start = problem.range.start;
                        let correct =
                            correctable.contains(&(path.clone(), start.line)).then(|| {
                                let (path, on_open) = (path.clone(), on_open.clone());
                                Button::new(("correct", index))
                                    .xsmall()
                                    .label("Fix")
                                    .tooltip_with_action(
                                        "Show the corrections",
                                        &ToggleCodeActions,
                                        Some("Input"),
                                    )
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_open(&path, start, true, window, cx);
                                    })
                            });
                        let (path, on_open) = (path.clone(), on_open.clone());
                        let muted = cx.theme().muted_foreground;
                        h_flex()
                            .id(index)
                            .w_full()
                            .h(px(26.))
                            .px_4()
                            .gap_3()
                            .text_size(px(12.5))
                            .cursor_pointer()
                            .hover(|row| row.bg(cx.theme().sidebar_accent))
                            .child(
                                Icon::new(icon(problem.severity))
                                    .xsmall()
                                    .text_color(color(problem.severity, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .child(problem.message.lines().next().unwrap_or("").to_owned()),
                            )
                            .children(correct)
                            .child(div().flex_none().text_color(muted).child(format!(
                                "{}:{}",
                                file_name(&path),
                                start.line + 1
                            )))
                            .on_click(move |_, window, cx| on_open(&path, start, false, window, cx))
                    })
                    .collect()
            })
            .flex_1(),
        )
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use language::lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};

    use super::{Built, from_build, join};

    fn problem(file: &Path, line: u32, message: &str) -> api::Problem {
        api::Problem {
            error: true,
            file: file.into(),
            line,
            column: 1,
            message: message.into(),
        }
    }

    #[test]
    fn an_error_of_the_compiler_goes_with_its_line() {
        let file = std::env::temp_dir().join(format!("blinkwright-line-{}.c", std::process::id()));
        fs::write(&file, "int a;\nint b\n\nint c;\n").unwrap();
        let (other, empty) = (Path::new("/other.c"), 3);
        let mut built = Built::new(&[
            problem(&file, 2, "expected ';'"),
            problem(other, 7, "far away"),
            problem(&file, empty, "of an empty line"),
        ]);
        fs::remove_file(&file).unwrap();
        assert!(built.has(&file) && built.has(other) && !built.has(Path::new("/third.c")));
        let lines = |built: &Built| -> Vec<u32> { built.now().iter().map(|p| p.line).collect() };
        assert_eq!(lines(&built), [2, 7, 3]);
        built.follow(&file, "// new\n// lines\nint a;\nint b\n\nint c;\n");
        assert_eq!(lines(&built), [4, 7, 3]);
        built.follow(&file, "int a;\nint b;\n\nint c;\n");
        assert_eq!(lines(&built), [7, 3]);
        // Undone, the mistake is there again.
        built.follow(&file, "int a;\nint b\n\nint c;\n");
        assert_eq!(lines(&built), [2, 7, 3]);
    }

    #[test]
    fn a_missing_semicolon_is_told_once() {
        let file = Path::new("/main.c");
        let compiler = |line, message| from_build(&problem(file, line, message));
        let clangd = |line: u32, message: &str| {
            let at = Position::new(line - 1, 4);
            Diagnostic {
                range: Range { start: at, end: at },
                severity: Some(DiagnosticSeverity::ERROR),
                message: message.into(),
                ..Diagnostic::default()
            }
        };
        let built = vec![
            compiler(4, "'struct m' has no member named 'cur'"),
            compiler(4, "expected ';' before 'motor'"),
            compiler(40, "expected ')' before 'x'"),
        ];
        let others = [
            clangd(4, "No member named 'cur' in 'struct m'"),
            clangd(6, "Expected ';' after expression (fix available)"),
            clangd(41, "Expected ';' after expression (fix available)"),
        ];
        let all = join(built, others.iter().map(|one| (file, one)));
        let all: Vec<_> = all
            .iter()
            .map(|(_, one)| (one.range.start.line + 1, one.message.as_str()))
            .collect();
        assert_eq!(
            all,
            [
                (4, "'struct m' has no member named 'cur'"),
                (40, "expected ')' before 'x'"),
                (6, "Expected ';' after expression (fix available)"),
                (41, "Expected ';' after expression (fix available)"),
            ]
        );
    }
}
