//! The list of errors and warnings, below the editor.

use std::{
    collections::HashSet,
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

/// An error or warning of the compiler, in the form that clangd uses.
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

/// Problems of the last build, then those of clangd for lines that have none
/// yet. `None` for the build if there was none.
pub fn all(assistant: &Assistant, build: Option<&api::BuildReport>) -> Vec<(PathBuf, Diagnostic)> {
    let build = build.into_iter().flat_map(|report| &report.problems);
    let mut problems: Vec<_> = build.map(from_build).collect();
    let built = problems.len();
    for (path, problem) in assistant.problems() {
        let same = |(file, other): &(PathBuf, Diagnostic)| {
            file == path
                && other.severity == problem.severity
                && other.range.start.line == problem.range.start.line
        };
        if !problems[..built].iter().any(same) {
            problems.push((path.to_owned(), problem.clone()));
        }
    }
    problems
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

/// `on_open` is told whether to offer the corrections there.
pub fn panel(
    assistant: &Assistant,
    build: Option<&api::BuildReport>,
    on_open: impl Fn(&Path, Position, bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let mut problems = all(assistant, build);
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
                        "Build the project once, so that missing headers are found. Until then, \
                         errors about them can be wrong.",
                    ),
            )
        })
        .when(empty, |panel| {
            panel.child(
                div()
                    .px_4()
                    .text_size(px(12.5))
                    .text_color(cx.theme().muted_foreground)
                    .child("No problems."),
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
                                    .label("Fix…")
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
