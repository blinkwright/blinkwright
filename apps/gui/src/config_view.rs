//! The options of a Zephyr or ESP-IDF project. Each change is tried at once, so
//! the list always shows what is possible, and nothing is saved before the user
//! has seen what else changes.

mod changes;
mod rows;

use std::{collections::HashMap, path::Path, time::Duration};

use api::{Config, ConfigChange, ConfigEntry, ReadConfig, SaveConfig};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::System;

use crate::{
    debug::Session,
    preferences::controls::{choice, muted},
    question::{Answer, Question, Tone, notice},
    workbench::Workbench,
};
use changes::{key, values};
pub(crate) use rows::{badge, flowing};

const HEIGHT: f32 = 620.;
/// More rows make the list slow, and nobody reads them.
const MOST_ROWS: usize = 150;
/// The typing pauses before options that are not available are searched too.
const PAUSE: Duration = Duration::from_millis(300);
const SHORTEST_SEARCH: usize = 3;
const MOST_SHOWN: usize = 6;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Filter {
    All,
    Own,
    Changed,
}

impl Filter {
    const ALL: [Self; 3] = [Self::All, Self::Own, Self::Changed];
}

pub(crate) struct ConfigView {
    workbench: WeakEntity<Workbench>,
    session: Entity<Session>,
    system: System,
    /// The saved values by name.
    saved: HashMap<String, String>,
    /// With all changes.
    config: Option<Config>,
    changes: Vec<ConfigChange>,
    filter: Filter,
    menu: Vec<String>,
    search: Entity<InputState>,
    /// The entry with its explanation.
    open: Option<String>,
    editing: Option<(String, Entity<InputState>)>,
    problem: Option<String>,
    /// Only the answer to the last question counts.
    ticket: u64,
    waits: bool,
}

/// Whether this file keeps such options.
pub(crate) fn belongs(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == "prj.conf" || name == "sdkconfig" || name == ".config")
}

pub(crate) fn open(
    workbench: &Entity<Workbench>,
    system: System,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ConfigView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    let search = cx.new(|cx| {
        InputState::new(window, cx).placeholder("Search by name or text, like stack size")
    });
    let view = cx.new(|cx| {
        cx.subscribe(&search, |this: &mut ConfigView, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_soon(cx);
            }
        })
        .detach();
        let mut view = ConfigView {
            workbench,
            session,
            system,
            saved: HashMap::new(),
            config: None,
            changes: Vec::new(),
            filter: Filter::All,
            menu: Vec::new(),
            search: search.clone(),
            open: None,
            editing: None,
            problem: None,
            ticket: 0,
            waits: false,
        };
        view.ask(Vec::new(), cx);
        view
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let view = content.clone();
        dialog
            .w(px(980.))
            .centered()
            .p_0()
            .close_button(false)
            // The buttons decide, so that Enter in a field saves nothing.
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| view.update(cx, ConfigView::may_close))
            .child(content.clone())
    });
    search.update(cx, |search, cx| search.focus(window, cx));
    view
}

impl ConfigView {
    fn words(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    fn search_soon(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        self.ticket += 1;
        let ticket = self.ticket;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| {
                if this.ticket == ticket {
                    this.ask(this.changes.clone(), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Tries these changes. They count only if all of them are possible.
    fn ask(&mut self, changes: Vec<ConfigChange>, cx: &mut Context<Self>) {
        self.ticket += 1;
        self.waits = true;
        let ticket = self.ticket;
        let words = self.words(cx);
        let request = ReadConfig {
            changes: changes.clone(),
            search: if words.len() < SHORTEST_SEARCH {
                String::new()
            } else {
                words
            },
        };
        let answer =
            move |this: &mut Self, result: Result<Config, api::Failure>, cx: &mut Context<Self>| {
                if this.ticket != ticket {
                    return;
                }
                this.waits = false;
                match result {
                    Ok(config) if config.problems.is_empty() => {
                        if this.config.is_none() {
                            this.saved = values(&config);
                        }
                        this.config = Some(config);
                        this.changes = changes;
                    }
                    Ok(config) => this.problem = Some(config.problems.join(" ")),
                    Err(failure) => this.problem = Some(failure.message),
                }
                cx.notify();
            };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    /// Changes options. `rivals` are the other possibilities of a choice.
    pub(crate) fn change(
        &mut self,
        new: Vec<ConfigChange>,
        rivals: &[String],
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        self.editing = None;
        let changes = changes::merge(&self.changes, new, rivals, &self.saved);
        self.ask(changes, cx);
    }

    fn undo(&mut self, entry: &ConfigEntry, cx: &mut Context<Self>) {
        self.problem = None;
        let mut changes = self.changes.clone();
        changes.retain(|change| !changes::concerns(change, entry));
        self.ask(changes, cx);
    }

    fn undo_all(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.filter = Filter::All;
        self.ask(Vec::new(), cx);
    }

    fn edit(&mut self, entry: &ConfigEntry, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(entry.value.clone()));
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.finish_edit(&input, cx);
            }
        })
        .detach();
        self.editing = Some((key(entry).to_owned(), input));
        cx.notify();
    }

    fn finish_edit(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some((name, _)) = self.editing.take_if(|(_, field)| field == input) else {
            return;
        };
        let value = input.read(cx).value().trim().to_owned();
        let entries = self.config.iter().flat_map(|config| &config.entries);
        let old = entries.into_iter().find(|entry| key(entry) == name);
        if old.is_some_and(|entry| entry.value != value) {
            self.change(vec![ConfigChange { name, value }], &[], cx);
        }
        cx.notify();
    }

    /// Escape first ends what was begun last.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editing.take().is_some() {
            cx.notify();
            return false;
        }
        if self.changes.is_empty() {
            return true;
        }
        self.problem = Some("Your changes are not saved. Save or discard them first.".into());
        cx.notify();
        false
    }

    /// Shows what would be saved.
    pub(crate) fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config) = &self.config else { return };
        let mut question =
            Question::new("Save these options?").lead(format!("They are kept in {}.", config.file));
        for change in self.changes.iter().take(MOST_SHOWN) {
            let old = self.saved.get(&change.name).map_or("", String::as_str);
            let entry = config
                .entries
                .iter()
                .find(|entry| changes::concerns(change, entry));
            let meaning = entry.map_or("", |entry| entry.prompt.as_str()).to_owned();
            question = question.change(
                change.name.clone(),
                rows::spoken(old),
                rows::spoken(&change.value),
                meaning,
            );
        }
        let more = self.changes.len().saturating_sub(MOST_SHOWN);
        if more > 0 {
            let names = self.changes.iter().skip(MOST_SHOWN);
            question = question.names(names.map(|c| format!("{} = {}", c.name, c.value)));
        }
        let (new, others): (Vec<_>, Vec<_>) = config.effects.iter().partition(|e| e.is_new);
        if !others.is_empty() {
            let list = others.iter().take(MOST_SHOWN);
            let list = list.map(|effect| {
                let (from, to) = (rows::spoken(&effect.from), rows::spoken(&effect.to));
                format!("{}: {from} → {to}", effect.name)
            });
            let mut list: Vec<_> = list.collect();
            if others.len() > MOST_SHOWN {
                list.push(format!("and {} more", others.len() - MOST_SHOWN));
            }
            let title = match others.len() {
                1 => "1 other option changes too".to_owned(),
                count => format!("{count} other options change too"),
            };
            question = question.note(Tone::Warning, title, list.join("\n"));
        }
        if !new.is_empty() {
            question = question.note(
                Tone::Info,
                format!("{} more options are now on by default", new.len()),
                "You can change them here.",
            );
        }
        let answer = |builds: bool| -> Answer {
            let view = cx.entity();
            Box::new(move |window, cx| {
                view.update(cx, |this, cx| this.save(builds, window, cx));
            })
        };
        let answers = vec![("Save", answer(false)), ("Save and build", answer(true))];
        question.ask(answers, window, cx);
    }

    fn save(&mut self, builds: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(config), Some(workbench)) = (&self.config, self.workbench.upgrade()) else {
            return;
        };
        let file = config.file.clone();
        if workbench.read(cx).has_unsaved(&file) {
            self.problem = Some(format!(
                "{file} is open and has changes that are not saved. Save it first."
            ));
            cx.notify();
            return;
        }
        self.waits = true;
        let handle = window.window_handle();
        let answer =
            move |this: &mut Self, result: Result<Config, api::Failure>, cx: &mut Context<Self>| {
                this.waits = false;
                cx.notify();
                if let Err(failure) = result {
                    this.problem = Some(failure.message);
                    return;
                }
                this.changes.clear();
                let workbench = workbench.clone();
                cx.defer(move |cx| {
                    let done = handle.update(cx, |_, window, cx| {
                        window.close_dialog(cx);
                        if builds {
                            workbench.update(cx, |this, cx| this.build(window, cx));
                        } else {
                            let text = format!("Saved in {file}. Build the project to use it.");
                            window.push_notification(Notification::success(text), cx);
                        }
                    });
                    done.ok();
                });
            };
        let changes = self.changes.clone();
        crate::debug::ask(&self.session.clone(), SaveConfig { changes }, answer, cx);
        cx.notify();
    }

    /// For the pictures: searches a switch and turns it on.
    #[cfg(feature = "measure")]
    pub(crate) fn example(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = name.to_lowercase();
        self.search
            .update(cx, |search, cx| search.set_value(text, window, cx));
        self.open = Some(name.to_owned());
        let (name, value) = (name.to_owned(), "y".to_owned());
        self.change(vec![ConfigChange { name, value }], &[], cx);
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let system = match self.system {
            System::EspIdf => "Options of ESP-IDF",
            _ => "Options of Zephyr",
        };
        let selected = Filter::ALL.iter().position(|one| *one == self.filter);
        let labels = [
            "All".to_owned(),
            "Set by this project".to_owned(),
            match self.changes.len() {
                0 => "Changed".to_owned(),
                count => format!("Changed ({count})"),
            },
        ];
        let view = cx.entity();
        let filter = choice(
            "config-filter",
            labels,
            selected.unwrap_or(0),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.filter = Filter::ALL[index];
                    cx.notify();
                });
            },
        );
        v_flex()
            .px_5()
            .pt_5()
            .pb_3()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(system),
                    )
                    .child(muted(if self.waits { "Checking…" } else { "" }, cx)),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.search)
                                .prefix(IconName::Search)
                                .cleanable(true),
                        ),
                    )
                    .child(filter),
            )
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let effects = self.config.iter().flat_map(|config| &config.effects);
        let others = effects.filter(|effect| !effect.is_new).count();
        let count = self.changes.len();
        let changed = match (count, others) {
            (0, _) => "No changes".to_owned(),
            (1, 0) => "1 change".to_owned(),
            (count, 0) => format!("{count} changes"),
            (1, 1) => "1 change, and 1 other option follows".to_owned(),
            (1, others) => format!("1 change, and {others} other options follow"),
            (count, 1) => format!("{count} changes, and 1 other option follows"),
            (count, others) => format!("{count} changes, and {others} other options follow"),
        };
        h_flex()
            .px_5()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .when(count == 0, |text| {
                        text.text_color(cx.theme().muted_foreground)
                    })
                    .child(changed),
            )
            .child(match count {
                0 => Button::new("close-config")
                    .label("Close")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
                _ => Button::new("discard-config")
                    .label("Discard")
                    .on_click(cx.listener(|this, _, _, cx| this.undo_all(cx))),
            })
            .child(
                Button::new("review-config")
                    .primary()
                    .label("Review and save…")
                    .disabled(count == 0 || self.waits)
                    .on_click(cx.listener(|this, _, window, cx| this.review(window, cx))),
            )
    }

    /// Without a list there is only a reason.
    fn nothing(&self, cx: &mut Context<Self>) -> Div {
        let page = v_flex().p_5().gap_3();
        let Some(problem) = &self.problem else {
            return page.child(muted("Reading the options…", cx));
        };
        let workbench = self.workbench.clone();
        page.child(notice(Tone::Warning, problem.clone(), cx))
            .child(
                h_flex().child(
                    Button::new("build-first")
                        .primary()
                        .label("Build the project")
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            workbench.update(cx, |this, cx| this.build(window, cx)).ok();
                        }),
                ),
            )
    }
}

impl Render for ConfigView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex().h(px(HEIGHT)).child(self.header(cx));
        let Some(config) = &self.config else {
            return page.child(self.nothing(cx).flex_1()).child(self.footer(cx));
        };
        page.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(self.menus(config, cx))
                .child(self.rows(config, cx)),
        )
        .children(self.problem.as_ref().map(|problem| {
            div()
                .px_5()
                .py_2()
                .child(notice(Tone::Warning, problem.clone(), cx))
        }))
        .child(self.footer(cx))
    }
}
