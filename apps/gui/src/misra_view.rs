//! Which rules of MISRA C count in this project.

use client::analysis::{MisraRule, PROFILES, choose_misra_profile, misra_rules, switch_misra_rule};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        switch::Switch,
        v_flex,
    },
    *,
};
use project::Analysis;

use crate::{
    debug::mono,
    preferences::controls::{choice, muted},
    project_file::ProjectFile,
    workbench::Workbench,
};

const HEIGHT: f32 = 620.;
const EDITIONS: [&str; 3] = ["2012", "2023", "2025"];
/// The groups of the rules, in our own words.
const GROUPS: [&str; 22] = [
    "The language",
    "Unused code",
    "Comments",
    "Characters",
    "Names",
    "Types",
    "Numbers and text",
    "Declarations",
    "Start values",
    "Kinds of types",
    "Pointers",
    "Expressions",
    "Side effects",
    "Conditions and loops",
    "Flow of the program",
    "Switch",
    "Functions",
    "Arrays and pointers",
    "Overlapping memory",
    "Preprocessor",
    "Standard library",
    "Memory, files and errno",
];

pub(crate) struct MisraView {
    project: Entity<ProjectFile>,
    wanted: Analysis,
    search: Entity<InputState>,
}

impl Workbench {
    pub(crate) fn choose_misra_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wants_misra(cx) {
            let project = self.project.clone();
            window.defer(cx, move |window, cx| {
                open(project, window, cx);
            });
        }
    }
}

pub(crate) fn open(
    project: Entity<ProjectFile>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MisraView> {
    // Another program can have changed the file.
    project.update(cx, ProjectFile::reload);
    let search = cx.new(|cx| {
        InputState::new(window, cx).placeholder("Search by number or text, like 8.7 or pointer")
    });
    let wanted = project.read(cx).get().analysis.clone();
    let view = cx.new(|cx| {
        cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        MisraView {
            project,
            wanted,
            search: search.clone(),
        }
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(760.))
            .centered()
            .p_0()
            .close_button(false)
            // The buttons decide, so that Enter in the search saves nothing.
            .on_ok(|_, _, _| false)
            .child(content.clone())
    });
    search.update(cx, |search, cx| search.focus(window, cx));
    view
}

impl MisraView {
    /// The rules that the search finds.
    fn shown(&self, cx: &App) -> Vec<MisraRule> {
        let words = self.search.read(cx).value().trim().to_lowercase();
        let mut rules = misra_rules(&self.wanted);
        rules.retain(|rule| {
            rule.number.starts_with(&words)
                || rule.about.to_lowercase().contains(&words)
                || group(rule).to_lowercase().contains(&words)
        });
        rules
    }

    fn switch_shown(&mut self, on: bool, cx: &mut Context<Self>) {
        for rule in self.shown(cx) {
            switch_misra_rule(&mut self.wanted, rule.number, on);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn switch(&mut self, rule: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        switch_misra_rule(&mut self.wanted, rule, on);
        self.save(window, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.wanted.clone();
        self.project.update(cx, |project, cx| {
            project.change(|project| project.analysis = wanted, cx);
        });
        window.close_dialog(cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let edition = EDITIONS.iter().position(|one| *one == self.wanted.misra);
        let view = cx.entity();
        let edition = choice(
            "misra-edition",
            EDITIONS.map(|edition| format!("C:{edition}")),
            edition.unwrap_or(EDITIONS.len() - 1),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.wanted.misra = EDITIONS[index].into();
                    cx.notify();
                });
            },
        );
        let view = cx.entity();
        let is_custom = !self.wanted.misra_on.is_empty() || !self.wanted.misra_off.is_empty();
        let profile = PROFILES
            .iter()
            .position(|one| *one == self.wanted.misra_profile);
        let mut names = vec!["Essential", "All"];
        if is_custom {
            names.push("Custom");
        }
        let chosen = if is_custom { 2 } else { profile.unwrap_or(1) };
        let profile = choice("misra-profile", names, chosen, move |index, _, cx| {
            view.update(cx, |this, cx| {
                if let Some(profile) = PROFILES.get(index) {
                    choose_misra_profile(&mut this.wanted, profile);
                    cx.notify();
                }
            });
        });
        let about = match chosen {
            0 => "Rules whose violations are nearly always mistakes.",
            1 => "Every rule that can be checked, also those about style.",
            _ => "Your own choice. Essential or All begins again.",
        };
        let title = div()
            .text_lg()
            .font_weight(FontWeight::SEMIBOLD)
            .child("Rules of MISRA C");
        let all = |id: &'static str, label: &'static str, on: bool| {
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.switch_shown(on, cx)))
        };
        let search = Input::new(&self.search)
            .prefix(IconName::Search)
            .cleanable(true);
        v_flex()
            .px_5()
            .pt_5()
            .pb_3()
            .gap_3()
            .child(h_flex().justify_between().child(title).child(edition))
            .child(
                h_flex()
                    .gap_3()
                    .child(profile)
                    .child(muted(about, cx).flex_1()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(search))
                    .child(all("misra-all-on", "All on", true))
                    .child(all("misra-all-off", "All off", false)),
            )
    }

    fn rows(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut list = v_flex()
            .id("misra-rules")
            .flex_1()
            .min_h_0()
            .px_5()
            .pb_4()
            .border_t_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll();
        let rules = self.shown(cx);
        if rules.is_empty() {
            return list.child(muted("No rule found. Try another word.", cx).pt_4());
        }
        let mut last = "";
        for rule in rules {
            let group = group(&rule);
            if group != last {
                last = group;
                list = list.child(
                    div()
                        .flex_none()
                        .pt_4()
                        .pb_1()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(group),
                );
            }
            list = list.child(row(&rule, cx));
        }
        list
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let rules = misra_rules(&self.wanted);
        let on = rules.iter().filter(|rule| rule.on).count();
        let is_changed = self.project.read(cx).get().analysis != self.wanted;
        h_flex()
            .px_5()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .text_sm()
                    .child(format!("{on} of {} rules are on", rules.len()))
                    .child(muted(
                        "The other rules of MISRA C cannot be checked yet.",
                        cx,
                    )),
            )
            .child(
                Button::new("cancel-misra")
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(
                Button::new("save-misra")
                    .primary()
                    .label("Save")
                    .disabled(!is_changed)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

impl Render for MisraView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .h(px(HEIGHT))
            .child(self.header(cx))
            .child(self.rows(cx))
            .child(self.footer(cx))
    }
}

fn group(rule: &MisraRule) -> &'static str {
    let number = rule.number.split('.').next();
    let number = number.and_then(|number| number.parse::<usize>().ok());
    let name = number.and_then(|number| GROUPS.get(number.checked_sub(1)?));
    name.copied().unwrap_or("Others")
}

fn row(rule: &MisraRule, cx: &mut Context<MisraView>) -> Div {
    let number = rule.number;
    h_flex()
        .flex_none()
        .min_h(px(34.))
        .gap_3()
        .text_sm()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(px(52.))
                .flex_none()
                .font_family(mono(cx))
                .text_color(cx.theme().muted_foreground)
                .child(number),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(spoken(rule.about)),
        )
        .child(
            Switch::new(SharedString::from(format!("rule-{number}")))
                .checked(rule.on)
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    switch_misra_rule(&mut this.wanted, number, *on);
                    cx.notify();
                })),
        )
}

/// Begins with a capital letter, and has no marks for code.
fn spoken(about: &str) -> String {
    let text = about.replace('`', "");
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    match about.starts_with('`') {
        true => text,
        false => first.unwrap_or_default() + letters.as_str(),
    }
}
