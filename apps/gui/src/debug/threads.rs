//! The threads of FreeRTOS, Zephyr or ThreadX: what each one does, its stack, and the
//! queues, semaphores and timers that they share.

use api::{
    GetObjects, GetThreads, Object, Objects, SelectThread, Thread, ThreadStack, ThreadState,
    Threads,
};
use gpui_kit::component::{
    Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *};

use super::{
    mono,
    session::{Session, SessionEvent, ask},
    size_text, text_note,
};
use crate::palette::file_name;

const NAME_WIDTH: f32 = 150.;
const STATE_WIDTH: f32 = 96.;
const PRIORITY_WIDTH: f32 = 64.;
const STACK_WIDTH: f32 = 250.;
const NEED_WIDTH: f32 = 96.;
/// From here on a stack is nearly full.
const NARROW: f32 = 0.9;

pub struct ThreadsView {
    session: Entity<Session>,
    list: Option<Threads>,
    objects: Option<Objects>,
    /// Instead of the threads.
    shows_objects: bool,
    problem: Option<String>,
    visible: bool,
}

impl ThreadsView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&session, |this, _, event, cx| {
            if matches!(event, SessionEvent::Place) {
                this.program_moved(cx);
            }
        })
        .detach();
        Self {
            session,
            list: None,
            objects: None,
            shows_objects: false,
            problem: None,
            visible: false,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.program_moved(cx);
        }
    }

    #[cfg(test)]
    pub fn list(&self) -> Option<&Threads> {
        self.list.as_ref()
    }

    #[cfg(test)]
    pub fn objects(&self) -> Option<&Objects> {
        self.objects.as_ref()
    }

    fn program_moved(&mut self, cx: &mut Context<Self>) {
        if !self.session.read(cx).state().is_halted() {
            self.list = None;
            self.objects = None;
            self.problem = None;
            return cx.notify();
        }
        if !self.visible {
            return;
        }
        ask(
            &self.session,
            GetThreads {},
            |this: &mut Self, result, cx| {
                match result {
                    Ok(list) => (this.list, this.problem) = (Some(list), None),
                    Err(failure) => (this.list, this.problem) = (None, Some(failure.message)),
                }
                cx.notify();
            },
            cx,
        );
        ask(
            &self.session,
            GetObjects {},
            |this: &mut Self, result, cx| {
                // The list of threads tells the same problem.
                this.objects = result.ok();
                cx.notify();
            },
            cx,
        );
    }

    /// The first thread that waits for something.
    #[cfg(any(test, feature = "measure"))]
    pub fn choose_waiting(&mut self, cx: &mut Context<Self>) {
        let threads = self.list.iter().flat_map(|list| &list.threads);
        let mut own = threads.filter(|thread| thread.state == ThreadState::Waiting);
        if let Some(thread) = own.find(|thread| thread.frame > 0).cloned() {
            self.choose(&thread, cx);
        }
    }

    /// Shows the functions and variables of a thread.
    pub fn choose(&mut self, thread: &Thread, cx: &mut Context<Self>) {
        let running = thread.state == ThreadState::Running;
        // The one of the other core gets a message that tells why not.
        let id = (!running || thread.core.is_some()).then_some(thread.id);
        let frame = if running { 0 } else { thread.frame };
        self.session.update(cx, |session, cx| {
            session.choose_thread(SelectThread { id }, frame, cx);
        });
    }

    fn row(
        &self,
        index: usize,
        thread: &Thread,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, warning) = (theme.muted_foreground, theme.warning);
        let hover = theme.secondary_hover;
        let place = match &thread.location {
            Some(location) => format!("{}:{}", file_name(&location.file), location.line),
            None => String::new(),
        };
        let state = match thread.core {
            Some(core) => format!("{} on {core}", state_text(thread.state)),
            None => state_text(thread.state).to_owned(),
        };
        let runs = thread.state == ThreadState::Running;
        let clicked = thread.clone();
        h_flex()
            .id(("thread", index))
            .h(px(28.))
            .flex_none()
            .px_4()
            .gap_4()
            .cursor_pointer()
            .hover(|row| row.bg(hover))
            .when(chosen, |row| row.bg(warning.opacity(0.12)))
            .child(
                div()
                    .w(px(NAME_WIDTH))
                    .flex_none()
                    .truncate()
                    .child(thread.name.clone()),
            )
            .child(
                div()
                    .w(px(STATE_WIDTH))
                    .flex_none()
                    .when(!runs, |state| state.text_color(muted))
                    .child(state),
            )
            .child(
                div()
                    .w(px(PRIORITY_WIDTH))
                    .flex_none()
                    .text_color(muted)
                    .child(thread.priority.to_string()),
            )
            .child(
                div()
                    .w(px(STACK_WIDTH))
                    .flex_none()
                    .children(thread.stack.map(|stack| stack_bar(stack, cx))),
            )
            .child(
                div()
                    .id(("need", index))
                    .w(px(NEED_WIDTH))
                    .flex_none()
                    .children(thread.stack.and_then(|stack| need(stack, cx)))
                    .when_some(thread.stack.and_then(need_about), |need, about| {
                        need.tooltip(move |window, cx| {
                            Tooltip::new(about.clone()).build(window, cx)
                        })
                    }),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(thread.function.clone().unwrap_or_default())
                    .child(div().truncate().text_color(muted).child(place)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&clicked, cx)))
            .into_any_element()
    }

    fn object_row(
        &self,
        index: usize,
        object: &Object,
        rate: Option<u32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let name = object.name.clone();
        let waiting = object.waiting.iter().enumerate().map(|(place, waiter)| {
            let id = waiter.thread;
            let text = match waiter.sends {
                true => format!("{} to send", waiter.name),
                false => waiter.name.clone(),
            };
            div()
                .id(("waiter", index * 256 + place))
                .cursor_pointer()
                .hover(|name| name.underline())
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_id(id, cx)))
        });
        let waiting: Vec<_> = waiting.collect();
        h_flex()
            .h(px(28.))
            .flex_none()
            .px_4()
            .gap_4()
            .child(
                div()
                    .w(px(NAME_WIDTH))
                    .flex_none()
                    .truncate()
                    .child(name.unwrap_or_else(|| format!("{:#010x}", object.id))),
            )
            .child(
                div()
                    .w(px(STATE_WIDTH))
                    .flex_none()
                    .text_color(muted)
                    .child(object.kind.text()),
            )
            .child(
                div()
                    .w(px(PRIORITY_WIDTH + STACK_WIDTH + 16.))
                    .flex_none()
                    .truncate()
                    .child(object.state(rate)),
            )
            .child(h_flex().flex_1().min_w_0().gap_3().children(waiting))
            .into_any_element()
    }

    fn choose_id(&mut self, id: u32, cx: &mut Context<Self>) {
        let threads = self.list.iter().flat_map(|list| &list.threads);
        if let Some(thread) = threads.into_iter().find(|one| one.id == id).cloned() {
            self.choose(&thread, cx);
        }
    }

    pub fn show_objects(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.shows_objects = shows;
        cx.notify();
    }

    fn choice(&self, threads: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let objects = self.objects.as_ref().map_or(0, |list| list.objects.len());
        let button = |id: &'static str, text: String, objects: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(text)
                .selected(self.shows_objects == objects)
                .on_click(cx.listener(move |this, _, _, cx| this.show_objects(objects, cx)))
        };
        h_flex()
            .flex_none()
            .px_3()
            .gap_1()
            .child(button("threads", format!("Threads {threads}"), false))
            .child(button(
                "objects",
                format!("Queues, semaphores, timers {objects}"),
                true,
            ))
    }

    fn object_table(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = self.objects.as_ref();
        let Some(list) = list.filter(|list| !list.objects.is_empty()) else {
            return text_note("The program has made none yet.", cx);
        };
        let title = |width: f32, text: &'static str| div().w(px(width)).flex_none().child(text);
        let head = head(cx)
            .child(title(NAME_WIDTH, "Object"))
            .child(title(STATE_WIDTH, "Kind"))
            .child(title(PRIORITY_WIDTH + STACK_WIDTH + 16., "State"))
            .child("Waiting");
        let rows = list.objects.iter().enumerate();
        let rows = rows.map(|(index, one)| self.object_row(index, one, list.ticks_per_second, cx));
        let rows = rows.collect();
        table("object-rows", head, rows, cx)
    }

    fn table(&self, list: &Threads, cx: &mut Context<Self>) -> AnyElement {
        let title = |width: f32, text: &'static str| div().w(px(width)).flex_none().child(text);
        let head = head(cx)
            .child(title(NAME_WIDTH, "Thread"))
            .child(title(STATE_WIDTH, "State"))
            .child(title(PRIORITY_WIDTH, "Priority"))
            .child(title(STACK_WIDTH, "Stack, now and at most"))
            .child(title(NEED_WIDTH, "Can need"))
            .child("Stands in");
        let rows = list.threads.iter().enumerate().map(|(index, thread)| {
            let chosen = match list.selected {
                Some(id) => id == thread.id,
                // The probe sees the one whose stack it knows.
                None => {
                    thread.state == ThreadState::Running
                        && thread.stack.is_none_or(|stack| stack.used.is_some())
                }
            };
            self.row(index, thread, chosen, cx)
        });
        let rows: Vec<_> = rows.collect();
        table("thread-rows", head, rows, cx)
    }
}

fn table(id: &'static str, head: Div, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .child(head)
        .child(
            v_flex()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .font_family(mono(cx))
                .text_size(px(12.5))
                .children(rows),
        )
        .into_any_element()
}

/// A row for the titles of the columns.
fn head(cx: &App) -> Div {
    h_flex()
        .h(px(26.))
        .flex_none()
        .px_4()
        .gap_4()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
}

fn state_text(state: ThreadState) -> &'static str {
    match state {
        ThreadState::Running => "Running",
        ThreadState::Ready => "Ready",
        ThreadState::Waiting => "Waiting",
        ThreadState::Sleeping => "Sleeping",
        ThreadState::Suspended => "Suspended",
        ThreadState::Ended => "Ended",
    }
}

/// What the code of a thread can need, in red if its stack is smaller.
fn need(stack: ThreadStack, cx: &App) -> Option<AnyElement> {
    let more = if stack.needs_more { " +" } else { "" };
    let text = format!("{}{more}", size_text(stack.needed?));
    let theme = cx.theme();
    let line = h_flex().gap_1();
    Some(if stack.is_too_small() {
        line.text_color(theme.danger)
            .child(Icon::new(IconName::TriangleAlert).xsmall())
            .child(text)
            .into_any_element()
    } else {
        line.text_color(theme.muted_foreground)
            .child(text)
            .into_any_element()
    })
}

fn need_about(stack: ThreadStack) -> Option<String> {
    let needed = stack.needed?;
    let size = size_text(stack.size);
    Some(match (stack.is_too_small(), stack.needs_more) {
        (true, _) => format!(
            "The deepest calls need {}, but the stack has only {size}. Make it larger.",
            size_text(needed)
        ),
        (false, true) => "At least this much. Not all calls can be followed.".into(),
        (false, false) => format!("Even the deepest calls fit into {size}."),
    })
}

/// How full the stack of a thread is.
fn stack_bar(stack: ThreadStack, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let part = |bytes: u32| (bytes as f32 / stack.size.max(1) as f32).min(1.0);
    let most = stack.highest.or(stack.used).unwrap_or(0);
    let color = if part(most) > NARROW {
        theme.danger
    } else {
        theme.primary
    };
    let fill = |bytes, opacity| {
        div()
            .absolute()
            .h_full()
            .rounded(px(2.))
            .bg(color.opacity(opacity))
            .w(relative(part(bytes)))
    };
    let text = |bytes: Option<u32>| bytes.map(size_text);
    let numbers = [text(stack.used), text(stack.highest)];
    let numbers: Vec<_> = numbers.into_iter().flatten().collect();
    h_flex()
        .gap_3()
        .child(
            div()
                .relative()
                .w(px(60.))
                .h(px(4.))
                .flex_none()
                .rounded(px(2.))
                .bg(theme.border)
                .child(fill(most, 0.35))
                .children(stack.used.map(|used| fill(used, 1.0))),
        )
        .child(div().text_color(theme.muted_foreground).child(format!(
            "{} of {}",
            numbers.join(", "),
            size_text(stack.size)
        )))
}

impl Render for ThreadsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match (&self.list, &self.problem) {
            (Some(list), _) => {
                let list = list.clone();
                let table = match self.shows_objects {
                    true => self.object_table(cx),
                    false => self.table(&list, cx),
                };
                v_flex()
                    .size_full()
                    .gap_1()
                    .child(self.choice(list.threads.len(), cx))
                    .child(table)
                    .into_any_element()
            }
            (None, Some(problem)) => text_note(problem.clone(), cx),
            _ if self.session.read(cx).state().is_halted() => text_note("Reading…", cx),
            _ => text_note("Halt the program to see its threads.", cx),
        };
        div().size_full().child(content)
    }
}
