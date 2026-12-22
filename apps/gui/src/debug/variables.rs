//! All variables with a fixed address, to find one and follow it.

use std::{collections::HashMap, ops::Range, time::Duration};

use api::{Evaluate, ListStatics, State, Static, Variable};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        tab::{Tab as TabItem, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    mono,
    session::{Session, SessionEvent, ask},
    size_text, text_note,
};

/// How often visible values are read while the program runs.
const REFRESH: Duration = Duration::from_millis(500);
const ROW_HEIGHT: f32 = 24.;

pub struct VariablesView {
    session: Entity<Session>,
    search: Entity<InputState>,
    list: Vec<Static>,
    problem: Option<String>,
    loaded: bool,
    by_size: bool,
    /// By name and address, because two files can use the same name.
    values: HashMap<(String, u32), Variable>,
    /// The rows on the screen. The others are not read.
    rows: Range<usize>,
    /// Values that have not arrived yet.
    waiting: usize,
    visible: bool,
    refresh: Task<()>,
}

impl VariablesView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name or type"));
        cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.read(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&session, |this, _, event, cx| match event {
            SessionEvent::Place => this.program_changed(cx),
            SessionEvent::Built(_) => {
                this.loaded = false;
                this.program_changed(cx);
            }
            _ => {}
        })
        .detach();
        Self {
            session,
            search,
            list: Vec::new(),
            problem: None,
            loaded: false,
            by_size: false,
            values: HashMap::new(),
            rows: 0..0,
            waiting: 0,
            visible: false,
            refresh: Task::ready(()),
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.program_changed(cx);
        }
    }

    fn program_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh = Task::ready(());
        if !self.visible {
            return;
        }
        if !self.loaded {
            self.load(cx);
        }
        let state = self.session.read(cx).state().clone();
        if !state.is_connected() {
            self.values.clear();
            cx.notify();
            return;
        }
        self.read(cx);
        // Also halted, because scrolling shows rows that were not read.
        self.refresh = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                let read = this.update(cx, |this, cx| {
                    let running = *this.session.read(cx).state() == State::Running;
                    if running || this.misses_values(cx) {
                        this.read(cx);
                    }
                });
                if read.is_err() {
                    break;
                }
            }
        });
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loaded = true;
        ask(
            &self.session,
            ListStatics {},
            |this, result, cx| {
                this.values.clear();
                match result {
                    Ok(list) => {
                        this.list = list;
                        this.problem = None;
                    }
                    Err(failure) => {
                        this.list.clear();
                        this.problem = Some(failure.message);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn found(&self, cx: &App) -> Vec<Static> {
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let fits = |one: &&Static| {
            one.name.to_lowercase().contains(&typed)
                || one.type_name.to_lowercase().contains(&typed)
        };
        let mut found: Vec<_> = self.list.iter().filter(fits).cloned().collect();
        if self.by_size {
            found.sort_by_key(|one| std::cmp::Reverse(one.size));
        }
        found
    }

    fn on_screen(&self, cx: &App) -> Vec<Static> {
        let rows = self.rows.clone();
        self.found(cx)
            .into_iter()
            .skip(rows.start)
            .take(rows.len())
            .collect()
    }

    fn misses_values(&self, cx: &App) -> bool {
        let rows = self.on_screen(cx);
        rows.into_iter()
            .any(|one| !self.values.contains_key(&(one.name, one.address)))
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        // A slow probe must not collect requests.
        if !self.visible || self.waiting > 0 || !self.session.read(cx).state().is_connected() {
            return;
        }
        for one in self.on_screen(cx) {
            self.waiting += 1;
            let request = Evaluate {
                expression: one.name.clone(),
                frame: 0,
                format: api::Format::Automatic,
            };
            ask(
                &self.session,
                request,
                move |this, result, cx| {
                    this.waiting = this.waiting.saturating_sub(1);
                    if let Ok(value) = result {
                        this.values.insert((one.name, one.address), value);
                    }
                    cx.notify();
                },
                cx,
            );
        }
    }

    fn row(&self, index: usize, one: &Static, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
        let session = self.session.read(cx);
        let watched = session
            .project()
            .read(cx)
            .get()
            .debug
            .watch
            .contains(&one.name);
        let key = (one.name.clone(), one.address);
        let value = self.values.get(&key);
        // The name can mean a variable of another file.
        let other = value.is_some_and(|value| value.address != Some(one.address));
        let text = match value {
            Some(value) if !other => value.text.clone(),
            _ => "–".into(),
        };
        let (icon, about) = if watched {
            (IconName::Eye, "Remove from the Live Watch")
        } else {
            (IconName::Plus, "Add to the Live Watch")
        };
        let name = one.name.clone();
        h_flex()
            .id(index)
            .w_full()
            .h(px(ROW_HEIGHT))
            .px_3()
            .gap_3()
            .hover(|line| line.bg(hover.opacity(0.5)))
            .child(
                Button::new(("watch", index))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .selected(watched)
                    .disabled(other)
                    .tooltip(about)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.update(cx, |session, cx| {
                            if watched {
                                session.remove_watch(&name, cx);
                            } else {
                                session.add_watch(&name, cx);
                            }
                        });
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .w(px(220.))
                    .flex_none()
                    .truncate()
                    .child(one.name.clone()),
            )
            .child(div().w(px(190.)).flex_none().truncate().child(text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(one.type_name.clone()),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .text_color(muted)
                    .child(format!("0x{:08X}", one.address)),
            )
            .child(
                h_flex()
                    .w(px(64.))
                    .flex_none()
                    .justify_end()
                    .text_color(muted)
                    .child(size_text(one.size)),
            )
            .into_any_element()
    }

    fn toolbar(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = match count {
            1 => "1 variable".to_owned(),
            count => format!("{count} variables"),
        };
        h_flex()
            .px_3()
            .pb_2()
            .gap_3()
            .child(
                div()
                    .w(px(260.))
                    .child(Input::new(&self.search).small().cleanable(true)),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(count),
            )
            .child(
                TabBar::new("sort")
                    .segmented()
                    .xsmall()
                    .selected_index(usize::from(self.by_size))
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        this.by_size = *index == 1;
                        this.read(cx);
                        cx.notify();
                    }))
                    .children(["By name", "Largest first"].map(|name| TabItem::new().label(name))),
            )
    }
}

impl Render for VariablesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.list.is_empty() {
            let hint = "Build the program to see its global and static variables.";
            let text = self.problem.clone().unwrap_or_else(|| hint.into());
            return text_note(text, cx);
        }
        let found = self.found(cx);
        let count = found.len();
        let rows = uniform_list(
            "variables",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                this.rows = range.clone();
                let rows = range.filter_map(|index| Some(this.row(index, found.get(index)?, cx)));
                rows.collect::<Vec<_>>()
            }),
        );
        v_flex()
            .size_full()
            .child(self.toolbar(count, cx))
            .when(count == 0, |view| {
                view.child(text_note("No variable has this name or type.", cx))
            })
            .child(
                rows.flex_1()
                    .min_h_0()
                    .font_family(mono(cx))
                    .text_size(px(12.5)),
            )
            .into_any_element()
    }
}

#[cfg(any(test, feature = "measure"))]
impl VariablesView {
    pub fn value(&self, name: &str) -> Option<&str> {
        let mut values = self.values.iter();
        let found = values.find(|((known, _), _)| known == name)?;
        Some(&found.1.text)
    }

    pub fn search(&self) -> Entity<InputState> {
        self.search.clone()
    }

    pub fn names(&self, cx: &App) -> Vec<String> {
        self.found(cx).into_iter().map(|one| one.name).collect()
    }
}
