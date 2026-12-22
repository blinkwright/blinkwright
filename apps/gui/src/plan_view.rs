//! Shows what a build runs, and how it calls the compiler and the linker.
use crate::{
    debug::mono,
    preferences::controls::{choice, muted},
};
use client::build_plan::{Plan, Step};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

/// More lines help nobody. The filter finds the rest.
const MOST_FILES: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    Steps,
    Compiler,
    Linker,
}

const PAGES: [Page; 3] = [Page::Steps, Page::Compiler, Page::Linker];

pub(crate) struct PlanView {
    plan: Plan,
    page: Page,
    /// Index of the file whose compiler call is shown.
    chosen: usize,
    filter: Entity<InputState>,
}

/// `current` is the open file, whose compiler call is the likely question.
pub(crate) fn open(
    plan: Plan,
    current: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PlanView> {
    let chosen = plan
        .sources
        .iter()
        .position(|source| Some(source.file.as_str()) == current)
        .unwrap_or(0);
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files"));
    let view = cx.new(|cx| {
        cx.subscribe(&filter, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        PlanView {
            plan,
            page: Page::Steps,
            chosen,
            filter,
        }
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(792.))
            .centered()
            .p_0()
            .close_button(false)
            .child(content.clone())
    });
    view
}

/// A long command, one option in each line, split where a shell would split.
fn wrapped(command: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut quote = None;
    let mut fresh = true;
    let mut escaped = false;
    for c in command.chars() {
        if c.is_whitespace() && quote.is_none() && !escaped {
            fresh = true;
            continue;
        }
        if fresh {
            words.push(String::new());
            fresh = false;
        }
        words.last_mut().expect("just added").push(c);
        match quote {
            _ if escaped => escaped = false,
            _ if c == '\\' && !cfg!(windows) && quote != Some('\'') => escaped = true,
            None if c == '"' || c == '\'' => quote = Some(c),
            Some(open) if open == c => quote = None,
            _ => {}
        }
    }
    let mut lines: Vec<String> = Vec::new();
    // These belong to the next word.
    let pairs = [
        "-o", "-c", "-MF", "-MT", "-isystem", "-include", "-I", "-D", "-T", "&&", "cd", "-O",
    ];
    let mut value = false;
    for word in words {
        let joins = value;
        value = pairs.contains(&word.as_str());
        match lines.last_mut() {
            Some(line) if joins => *line = format!("{line} {word}"),
            _ => lines.push(word),
        }
    }
    lines
}

impl PlanView {
    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn chosen_file(&self) -> Option<&str> {
        Some(self.plan.sources.get(self.chosen)?.file.as_str())
    }

    /// What the button copies: exactly the command, not the lines shown.
    fn command(&self) -> Option<String> {
        match self.page {
            Page::Steps => {
                let steps = self.plan.steps.iter().map(|step| step.command.clone());
                Some(steps.collect::<Vec<_>>().join("\n"))
            }
            Page::Compiler => Some(self.plan.sources.get(self.chosen)?.command.clone()),
            Page::Linker => self.plan.link.clone(),
        }
    }

    fn block(&self, id: &'static str, lines: Vec<String>, cx: &App) -> Stateful<Div> {
        v_flex()
            .id(id)
            .p_3()
            .rounded_md()
            .bg(cx.theme().sidebar)
            .font_family(mono(cx))
            .text_xs()
            .overflow_y_scroll()
            .children(lines.into_iter().map(|line| div().flex_none().child(line)))
    }

    fn step(&self, index: usize, step: &Step, cx: &App) -> Div {
        let mut detail = format!("in {}", step.folder.display());
        if let Some(seconds) = step.timeout_seconds {
            let after = if step.may_fail {
                "may fail"
            } else {
                "stops the build if it fails"
            };
            detail.push_str(&format!(" · at most {seconds} s · {after}"));
        }
        v_flex()
            .flex_none()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .text_sm()
                    .child(format!("{}. {}", index + 1, step.kind.label()))
                    .child(muted(detail, cx).truncate()),
            )
            .child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(cx.theme().sidebar)
                    .font_family(mono(cx))
                    .text_xs()
                    .child(step.command.clone()),
            )
    }

    fn steps(&self, cx: &App) -> Stateful<Div> {
        let plan = &self.plan;
        let path = plan
            .folders
            .iter()
            .map(|f| format!("PATH starts with {}", f.display()));
        let variables = plan
            .variables
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        let set: Vec<_> = path.chain(variables).collect();
        v_flex()
            .id("plan-steps")
            .flex_1()
            .min_h_0()
            .gap_3()
            .overflow_y_scroll()
            .children(
                plan.steps
                    .iter()
                    .enumerate()
                    .map(|(i, s)| self.step(i, s, cx)),
            )
            .when(!set.is_empty(), |view| {
                view.child(div().text_sm().child("Set by Blinkwright"))
                    .child(self.block("plan-variables", set, cx).flex_none())
            })
    }

    fn compiler(&self, cx: &Context<Self>) -> Div {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let found: Vec<_> = self
            .plan
            .sources
            .iter()
            .enumerate()
            .filter(|(_, source)| source.file.to_lowercase().contains(&query))
            .collect();
        let more = found.len().saturating_sub(MOST_FILES);
        let nothing = found.is_empty();
        let theme = cx.theme();
        let (chosen, hover) = (theme.primary.opacity(0.12), theme.sidebar_accent);
        let files = found.into_iter().take(MOST_FILES).map(|(index, source)| {
            div()
                .id(index)
                .flex_none()
                .px_2()
                .py_1()
                .rounded_md()
                .text_xs()
                .truncate()
                .cursor_pointer()
                .hover(|line| line.bg(hover))
                .when(index == self.chosen, |line| line.bg(chosen))
                .child(source.file.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = index;
                    cx.notify();
                }))
        });
        let call = self.plan.sources.get(self.chosen);
        let call = call
            .map(|source| wrapped(&source.command))
            .unwrap_or_default();
        h_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .items_stretch()
            .child(
                v_flex()
                    .w(px(230.))
                    .flex_none()
                    .gap_2()
                    .child(Input::new(&self.filter).small())
                    .child(
                        v_flex()
                            .id("plan-files")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(files)
                            .when(nothing, |list| list.child(muted("Nothing found.", cx)))
                            .when(more > 0, |list| {
                                list.child(muted(format!("{more} more. Type to find them."), cx))
                            }),
                    ),
            )
            .child(self.block("plan-call", call, cx).flex_1().min_w_0())
    }

    fn empty(text: &'static str, cx: &App) -> Div {
        v_flex().flex_1().child(muted(text, cx).p_3())
    }

    fn content(&self, cx: &Context<Self>) -> AnyElement {
        match self.page {
            Page::Steps => self.steps(cx).into_any_element(),
            Page::Compiler if self.plan.sources.is_empty() => {
                Self::empty("No compiler calls yet.", cx).into_any_element()
            }
            Page::Compiler => self.compiler(cx).into_any_element(),
            Page::Linker => match &self.plan.link {
                Some(link) => self
                    .block("plan-link", wrapped(link), cx)
                    .flex_1()
                    .min_h_0()
                    .into_any_element(),
                None => Self::empty(
                    "The linker call is known after a build with CMake and Ninja.",
                    cx,
                )
                .into_any_element(),
            },
        }
    }
}

impl Render for PlanView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let index = PAGES.iter().position(|page| *page == self.page);
        let pages = choice(
            "plan-pages",
            ["What Build runs", "Compiler", "Linker"],
            index.unwrap_or(0),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.page = PAGES[index];
                    cx.notify();
                });
            },
        );
        let command = self.command();
        v_flex()
            .h(px(526.))
            .p_5()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Build commands"),
                    )
                    .child(muted(
                        "Nothing runs here. Compiler and linker calls are those of the last build.",
                        cx,
                    )),
            )
            .child(h_flex().child(pages))
            .children(
                self.plan
                    .notes
                    .iter()
                    .map(|note| div().flex_none().text_sm().child(note.clone())),
            )
            .child(self.content(cx))
            .child(
                h_flex()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .justify_between()
                    .child(div().children(command.map(|command| {
                        Button::new("plan-copy")
                            .label("Copy command")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                            })
                    })))
                    .child(
                        Button::new("plan-done")
                            .primary()
                            .label("Done")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::wrapped;

    #[test]
    fn options_stand_in_their_own_lines() {
        let lines = wrapped(r#"gcc -I "/a b/inc" -DNAME=\"x y\" -o main.o -c 'my file.c'"#);
        let expected = if cfg!(windows) {
            return;
        } else {
            [
                "gcc",
                r#"-I "/a b/inc""#,
                r#"-DNAME=\"x"#,
                r#"y\""#,
                "-o main.o",
                "-c 'my file.c'",
            ]
        };
        assert_eq!(lines, expected);
        assert_eq!(
            wrapped("ld -o a && cd b && c"),
            ["ld", "-o a", "&& cd b", "&& c"]
        );
        assert!(wrapped("  ").is_empty());
    }
}
