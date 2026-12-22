//! What takes the flash and the RAM of the built program.
use crate::{
    debug::mono,
    preferences::controls::{choice, muted},
};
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
use project::size::{Region, Report, bytes, difference};
use std::{path::PathBuf, rc::Rc};

/// More lines help nobody. The filter finds the rest.
const MOST_LINES: usize = 200;

/// A program and the one that the build before it made.
#[derive(Clone)]
pub struct Sizes {
    pub report: Rc<Report>,
    previous: Option<Rc<Report>>,
    /// Compared with an earlier commit, which says more than the last build.
    cost: Option<Rc<versions::Cost>>,
}

impl Sizes {
    /// Reading the same program again keeps the comparison.
    pub fn after(old: Option<Self>, report: Report, cost: Option<versions::Cost>) -> Self {
        let previous = old.and_then(|old| {
            if old.report.program != report.program {
                None
            } else if *old.report == report {
                old.previous
            } else {
                Some(old.report)
            }
        });
        Self {
            report: Rc::new(report),
            previous,
            cost: cost.map(Rc::new),
        }
    }

    /// How much more a region holds than before.
    fn change(&self, region: &Region) -> Option<i64> {
        if let Some(cost) = &self.cost {
            let change = cost.regions.get(&region.name).copied();
            return change.filter(|change| *change != 0);
        }
        let old = self.previous.as_ref()?;
        let old = old.regions.iter().find(|r| r.name == region.name)?;
        Some(region.used as i64 - old.used as i64).filter(|change| *change != 0)
    }
}

pub(crate) struct SizeView {
    sizes: Sizes,
    program: String,
    by_file: bool,
    filter: Entity<InputState>,
}

pub(crate) fn open(
    sizes: Sizes,
    folder: PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SizeView> {
    let program = &sizes.report.program;
    let program = program.strip_prefix(&folder).unwrap_or(program);
    let program = program.display().to_string();
    let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name or file"));
    let view = cx.new(|cx| {
        cx.subscribe(&filter, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        SizeView {
            sizes,
            program,
            by_file: false,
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

/// A line of the list: name, where it is from, and its sizes.
struct Line {
    name: String,
    detail: String,
    sizes: Vec<u64>,
}

impl SizeView {
    #[cfg(feature = "measure")]
    pub(crate) fn show_files(&mut self, cx: &mut Context<Self>) {
        self.by_file = true;
        cx.notify();
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        let report = &self.sizes.report;
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let fits = |line: &Line| {
            query.is_empty()
                || line.name.to_lowercase().contains(&query)
                || line.detail.to_lowercase().contains(&query)
        };
        if self.by_file {
            let lines = report.files.iter().map(|file| Line {
                name: file.name.clone(),
                detail: String::new(),
                sizes: vec![file.flash, file.ram],
            });
            return lines.filter(fits).collect();
        }
        let lines = report.symbols.iter().map(|symbol| {
            let file = symbol.file.as_deref().unwrap_or(&symbol.section);
            Line {
                name: symbol.name.clone(),
                detail: format!("{} · {file}", symbol.kind.label()),
                sizes: vec![symbol.size],
            }
        });
        lines.filter(fits).collect()
    }

    fn region(&self, region: &Region, cx: &App) -> Div {
        let theme = cx.theme();
        let color = if region.nearly_full() {
            theme.warning
        } else {
            // The main color looks the same as a warning.
            theme.info
        };
        let mut numbers = format!("{} of {}", bytes(region.used), bytes(region.length));
        if region.reserved > 0 {
            numbers.push_str(&format!(" · {} reserved", bytes(region.reserved)));
        }
        let change = self.sizes.change(region);
        v_flex()
            .flex_none()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .text_sm()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(region.name.clone()),
                    )
                    .child(muted(numbers, cx))
                    .children(change.map(|change| {
                        div()
                            .text_xs()
                            .text_color(if change > 0 {
                                theme.warning
                            } else {
                                theme.success
                            })
                            .child(if self.sizes.cost.is_some() {
                                difference(change)
                            } else {
                                format!("{} since the last change", difference(change))
                            })
                    }))
                    .child(div().flex_1())
                    .child(muted(format!("{} free", bytes(region.free)), cx))
                    .child(
                        div()
                            .w(px(56.))
                            .text_right()
                            .when(region.nearly_full(), |n| n.text_color(color))
                            .child(region.percent()),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_md()
                    .bg(theme.border)
                    .child(
                        div()
                            .h_full()
                            .rounded_md()
                            .when(region.used > 0, |bar| bar.min_w(px(2.)))
                            .w(relative(region.share() as f32))
                            .bg(color),
                    ),
            )
    }

    /// What was done since the commit that was built before.
    fn cost(&self, cost: &versions::Cost, cx: &App) -> Div {
        let numbers = format!(
            "Flash {}   ·   RAM {}",
            difference(cost.flash),
            difference(cost.ram)
        );
        let commit = format!("since commit {}, “{}”", cost.short(), cost.subject);
        h_flex()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(numbers),
            )
            .child(muted(commit, cx).min_w_0().truncate())
    }

    fn overview(&self, cx: &App) -> Div {
        let report = &self.sizes.report;
        let used = report.regions.iter().filter(|region| region.used > 0);
        v_flex()
            .gap_3()
            .children(used.map(|region| self.region(region, cx)))
            .children(report.note.clone().map(|note| div().text_sm().child(note)))
    }

    fn heading(&self, cx: &App) -> Div {
        let columns: &[&str] = if self.by_file {
            &["Flash", "RAM"]
        } else {
            &["Size"]
        };
        h_flex()
            .px_3()
            .child(muted(if self.by_file { "File" } else { "Name" }, cx).flex_1())
            .children(
                columns
                    .iter()
                    .map(|name| muted(*name, cx).w(px(72.)).ml_3().text_right()),
            )
    }

    fn list(&self, cx: &App) -> Stateful<Div> {
        let lines = self.lines(cx);
        let more = lines.len().saturating_sub(MOST_LINES);
        let theme = cx.theme();
        let list = v_flex()
            .id(if self.by_file { "files" } else { "symbols" })
            .flex_1()
            .min_h(px(120.))
            .overflow_y_scroll()
            .rounded_md()
            .bg(theme.sidebar)
            .py_1();
        if lines.is_empty() {
            return list.child(muted("Nothing found.", cx).p_3());
        }
        list.children(lines.into_iter().take(MOST_LINES).map(|line| {
            h_flex()
                .flex_none()
                .px_3()
                .py(px(3.))
                .gap_3()
                .text_xs()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono(cx))
                        .child(line.name),
                )
                .when(!line.detail.is_empty(), |row| {
                    row.child(muted(line.detail, cx).w(px(290.)).truncate())
                })
                .children(line.sizes.into_iter().map(|size| {
                    div()
                        .w(px(72.))
                        .flex_none()
                        .text_right()
                        .when(size == 0, |n| n.text_color(theme.muted_foreground))
                        .child(if size == 0 { "–".into() } else { bytes(size) })
                }))
        }))
        .when(more > 0, |list| {
            list.child(muted(format!("{more} more. Type a name to find them."), cx).p_3())
        })
    }
}

impl Render for SizeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let report = &self.sizes.report;
        let total = format!(
            "{}   ·   {} in flash   ·   {} of RAM before the program runs",
            self.program,
            bytes(report.flash),
            bytes(report.ram)
        );
        let view = cx.entity();
        let kinds = choice(
            "size-kinds",
            ["Functions and variables", "Files"],
            usize::from(self.by_file),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.by_file = index == 1;
                    cx.notify();
                });
            },
        );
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
                            .child("Firmware size"),
                    )
                    .child(muted(total, cx))
                    .children(self.sizes.cost.as_ref().map(|cost| self.cost(cost, cx))),
            )
            .child(
                div()
                    .id("size-regions")
                    .flex_none()
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .child(self.overview(cx)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .when(!report.files.is_empty(), |bar| bar.child(kinds))
                    .child(div().flex_1().child(Input::new(&self.filter).small())),
            )
            .child(self.heading(cx))
            .child(self.list(cx))
            .child(
                h_flex()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .justify_between()
                    .child(
                        Button::new("size-options")
                            .label("Build options…")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                window.defer(cx, |window, cx| {
                                    window.dispatch_action(Box::new(crate::ShowBuildOptions), cx);
                                });
                            }),
                    )
                    .child(
                        Button::new("size-done")
                            .primary()
                            .label("Done")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Sizes;
    use project::size::{Region, Report};

    fn report(used: u64) -> Report {
        Report {
            program: "build/firmware.elf".into(),
            map: None,
            note: None,
            flash: used,
            ram: 0,
            regions: vec![Region {
                name: "FLASH".into(),
                origin: 0,
                length: 1000,
                used,
                free: 1000 - used,
                reserved: 0,
            }],
            sections: Vec::new(),
            files: Vec::new(),
            symbols: Vec::new(),
        }
    }

    #[test]
    fn compares_with_the_build_before() {
        let change = |sizes: &Sizes| sizes.change(&sizes.report.regions[0]);
        let first = Sizes::after(None, report(100), None);
        assert_eq!(change(&first), None);
        let second = Sizes::after(Some(first), report(128), None);
        assert_eq!(change(&second), Some(28));
        // Opening the report again, or a build without changes.
        let again = Sizes::after(Some(second), report(128), None);
        assert_eq!(change(&again), Some(28));
        let mut other = report(50);
        other.program = "build/release/firmware.elf".into();
        assert_eq!(
            change(&Sizes::after(Some(again.clone()), other, None)),
            None
        );
        // A commit is a better start than the build before.
        let cost = versions::Cost {
            commit: "0123456789".into(),
            subject: "Add the display".into(),
            flash: 40,
            ram: 0,
            regions: [("FLASH".to_owned(), 40)].into(),
        };
        let since = Sizes::after(Some(again), report(128), Some(cost));
        assert_eq!(change(&since), Some(40));
    }
}
