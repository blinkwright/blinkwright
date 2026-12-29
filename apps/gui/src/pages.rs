//! Dialogs. There is never more than one to see: a dialog that opens above
//! another takes its place, and the one below comes back as it was left.

use crate::busy::working;
use std::{cell::RefCell, rc::Rc, rc::Weak};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{AlertDialog, Dialog, DialogEntrance, DialogId},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    assets,
    preferences::controls::muted,
    question::{Tone, note, notice},
};

/// The usual width of a page. Only questions are narrower.
pub(crate) const WIDTH: Pixels = px(680.);
/// For two columns, tables and pictures of the memory.
pub(crate) const WIDE: Pixels = px(940.);
const MOST_HEIGHT: Pixels = px(560.);
/// For pages whose content changes, so that the buttons stay where they are.
pub(crate) const HEIGHT: Pixels = px(620.);

/// Room for the ring around what has the focus, which would be cut off.
pub(crate) const RING: Pixels = px(4.);

/// Scrolls also to what the Tab key reaches. With `overflow_y_scroll` alone,
/// the focus goes where nobody sees it.
pub(crate) fn scrolls(area: Stateful<Div>, scroll: &ScrollHandle) -> Stateful<Div> {
    let area = area.overflow_y_scroll().track_scroll(scroll);
    let axis = base::ScrollbarAxis::Vertical;
    base::Scrollbar::bind_scroll_parent(area, Rc::new(scroll.clone()), axis)
}

/// The middle of a page, which scrolls.
#[derive(IntoElement)]
struct Body(Vec<AnyElement>);

impl RenderOnce for Body {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state("page-scroll", cx, |_, _| ScrollHandle::new());
        let body = v_flex().id("page-body").flex_1().min_h_0();
        let body = body.mx(-RING).px(RING).gap_3().children(self.0);
        scrolls(body, scroll.read(cx))
    }
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

thread_local! {
    /// The dialogs of all windows, the newest last. Each belongs to what draws
    /// it, so it is gone when the dialog is.
    static OPEN: RefCell<Vec<(WindowId, Weak<()>)>> = const { RefCell::new(Vec::new()) };
}

struct Place {
    window: WindowId,
    token: Rc<()>,
    /// It took the place of another one.
    is_above: bool,
}

impl Place {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        let is_above = window.has_active_dialog(cx);
        cx.set_global(Opened);
        let (window, token) = (window.window_handle().window_id(), Rc::new(()));
        OPEN.with_borrow_mut(|open| {
            open.retain(|(_, one)| one.strong_count() > 0);
            open.push((window, Rc::downgrade(&token)));
        });
        Self {
            window,
            token,
            is_above,
        }
    }

    fn is_covered(&self) -> bool {
        OPEN.with_borrow(|open| {
            let alive = open
                .iter()
                .rev()
                .filter(|(window, _)| *window == self.window);
            let newest = alive.filter_map(|(_, one)| one.upgrade()).next();
            newest.is_some_and(|one| !Rc::ptr_eq(&one, &self.token))
        })
    }

    /// Two dialogs that fade into each other would both be seen for a moment.
    fn entrance(&self) -> Option<DialogEntrance> {
        self.is_above.then_some(DialogEntrance::None)
    }
}

/// Changes whenever a dialog opens. The editor then hides what it says about the
/// word under the pointer, which would lie above the dialog.
pub(crate) struct Opened;

impl Global for Opened {}

/// Whether the next dialog takes the place of another one, to which it leads
/// back.
pub(crate) fn has_page_below(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_dialog(cx)
}

pub(crate) fn open<F>(window: &mut Window, cx: &mut App, build: F) -> DialogId
where
    F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
{
    let place = Place::new(window, cx);
    #[expect(clippy::disallowed_methods, reason = "the one place that opens them")]
    window.open_dialog(cx, move |dialog, window, cx| {
        let mut dialog = build(dialog, window, cx);
        if let Some(entrance) = place.entrance() {
            dialog = dialog.entrance(entrance);
        }
        if place.is_covered() {
            dialog = dialog.invisible();
        }
        dialog
    })
}

/// For pages without a next step: Enter belongs to the control that has the
/// focus, and closes nothing.
pub(crate) fn leave_enter(_: &ClickEvent, _: &mut Window, cx: &mut App) -> bool {
    cx.propagate();
    false
}

/// The same for a short question, which only its buttons close.
pub(crate) fn open_alert<F>(window: &mut Window, cx: &mut App, build: F) -> DialogId
where
    F: Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
{
    let place = Place::new(window, cx);
    #[expect(clippy::disallowed_methods, reason = "the one place that opens them")]
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let mut dialog = build(dialog, window, cx);
        if let Some(entrance) = place.entrance() {
            dialog = dialog.entrance(entrance).centered();
        }
        if place.is_covered() {
            dialog = dialog.invisible();
        }
        dialog
    })
}

/// The shape of a page: what it is, how things stand, what there is, and at the
/// bottom right the one next step.
pub(crate) struct Page {
    title: SharedString,
    hint: SharedString,
    control: Option<AnyElement>,
    status: Option<Div>,
    problem: Option<String>,
    notices: Vec<Div>,
    body: Vec<AnyElement>,
    fill: Vec<AnyElement>,
    height: Option<Pixels>,
    most: Pixels,
    details: Option<Button>,
    left: SharedString,
    /// What stands there goes on now.
    is_busy: bool,
    close: Close,
    buttons: Vec<Button>,
}

enum Close {
    Page(&'static str),
    Back(Click),
    Other(Box<Button>),
}

impl Page {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            hint: SharedString::default(),
            control: None,
            status: None,
            problem: None,
            notices: Vec::new(),
            body: Vec::new(),
            fill: Vec::new(),
            height: None,
            most: MOST_HEIGHT,
            details: None,
            left: SharedString::default(),
            is_busy: false,
            close: Close::Page("Close"),
            buttons: Vec::new(),
        }
    }

    /// What the page is for, where nothing has to be told about its state.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Beside the title.
    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    /// The answer to what the user wants to know. The rest can be skipped.
    pub fn status(
        mut self,
        tone: Tone,
        headline: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        cx: &App,
    ) -> Self {
        self.status = Some(note(tone, headline, detail, cx).flex_none());
        self
    }

    pub fn problem(mut self, problem: Option<String>) -> Self {
        self.problem = problem;
        self
    }

    /// What needs care, and stays in sight.
    pub fn notices(mut self, notices: Vec<Div>) -> Self {
        self.notices = notices;
        self
    }

    /// Scrolls if it is long.
    pub fn body(mut self, parts: impl IntoIterator<Item = impl IntoElement>) -> Self {
        let parts = parts.into_iter().map(IntoElement::into_any_element);
        self.body.extend(parts);
        self
    }

    /// Takes the room that is left, and scrolls by itself.
    pub fn fill(mut self, part: impl IntoElement) -> Self {
        self.fill.push(part.into_any_element());
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    /// For long texts, which need more room than most pages.
    pub fn most(mut self, height: Pixels) -> Self {
        self.most = height;
        self
    }

    /// Offers to show or hide what only some want to know.
    pub fn details(mut self, cx: &App) -> Self {
        self.details = Some(details_button(cx));
        self
    }

    /// A few words at the bottom, such as the number of changes.
    pub fn left(mut self, text: impl Into<SharedString>) -> Self {
        self.left = text.into();
        self
    }

    /// What goes on now, at the same place.
    pub fn busy(mut self, text: impl Into<SharedString>) -> Self {
        self.is_busy = true;
        self.left(text)
    }

    /// Closing gives up what was begun.
    pub fn cancels(mut self) -> Self {
        self.close = Close::Page("Cancel");
        self
    }

    /// Leads to the page before, instead of closing.
    pub fn back(mut self, back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.close = Close::Back(Box::new(back));
        self
    }

    /// Something else than closing, such as `Discard`.
    pub fn instead_of_close(mut self, button: Button) -> Self {
        self.close = Close::Other(Box::new(button));
        self
    }

    /// The last one is the next step.
    pub fn button(mut self, button: Button) -> Self {
        self.buttons.push(button);
        self
    }

    pub fn show(self, cx: &App) -> Div {
        let border = cx.theme().border;
        let close = match self.close {
            Close::Page(label) => {
                let close = Button::new("close-page")
                    .label(label)
                    .on_click(|_, window, cx| window.close_dialog(cx));
                // Never in the colour of the next step, also if it is alone.
                match self.buttons.is_empty() {
                    true => close,
                    false => close.ghost(),
                }
            }
            Close::Back(back) => back_button(back),
            Close::Other(button) => *button,
        };
        let title = h_flex()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.title),
            )
            .children(self.control);
        let hint = (!self.hint.is_empty()).then(|| muted(self.hint, cx));
        let problem = self.problem;
        v_flex()
            .debug_selector(|| "page".into())
            .map(|page| match self.height {
                Some(height) => page.h(height),
                None => page.max_h(self.most),
            })
            .p_5()
            .gap_4()
            .child(v_flex().flex_none().gap_1().child(title).children(hint))
            .children(self.status)
            .children(problem.map(|why| notice(Tone::Danger, why, cx).flex_none()))
            .children(self.notices)
            .when(!self.body.is_empty(), |page| page.child(Body(self.body)))
            .when(!self.fill.is_empty(), |page| {
                let room = v_flex().flex_1().min_h_0().overflow_hidden();
                let room = room.m(-RING).p(RING);
                page.child(room.gap_3().children(self.fill))
            })
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(border)
                    .children(self.details)
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(
                        match self.is_busy {
                            true => working(self.left).into_any_element(),
                            false => self.left.into_any_element(),
                        },
                    ))
                    .child(close)
                    .children(self.buttons),
            )
    }
}

/// A message about something that takes a moment.
pub(crate) fn going_on(
    text: impl Into<SharedString>,
) -> gpui_kit::component::notification::Notification {
    let text = text.into();
    gpui_kit::component::notification::Notification::new()
        .content(move |_, _, _| working(text.clone()).text_sm().into_any_element())
}

/// Shows or hides the details of all pages.
pub(crate) fn details_button(cx: &App) -> Button {
    let is_shown = shows_details(cx);
    Button::new("page-details")
        .ghost()
        .icon(match is_shown {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        })
        .label("Details")
        .on_click(move |_, window, cx| {
            cx.set_global(Details(!is_shown));
            window.refresh();
        })
}

/// Looks the same wherever something leads back.
pub(crate) fn back_button(back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button {
    Button::new("page-back")
        .ghost()
        .icon(IconName::ArrowLeft)
        .label("Back")
        .on_click(back)
}

/// What a button does, if a picture tells it faster than the word. All others
/// have none, so that these are found at once.
#[derive(Clone, Copy)]
pub(crate) enum Act {
    Add,
    Build,
    /// Chooses a file or a folder.
    Choose,
    /// Also what is downloaded.
    Install,
    Remove,
    /// Opens the browser.
    Website,
}

impl Act {
    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::Add => IconName::Plus.into(),
            Self::Build => Icon::empty().path(assets::BUILD),
            Self::Choose => IconName::FolderOpen.into(),
            Self::Install => crate::git::icon(gpui_kit::assets::IconName::ArrowDownToLine),
            Self::Remove => crate::git::icon(gpui_kit::assets::IconName::Trash),
            Self::Website => IconName::ExternalLink.into(),
        }
    }
}

/// A list at the left, and what is chosen at the right.
pub(crate) fn columns(cx: &App) -> Div {
    h_flex()
        .flex_1()
        .min_h_0()
        .items_stretch()
        .overflow_hidden()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
}

/// The next step of many pages.
pub(crate) fn build_button() -> Button {
    Button::new("build-now")
        .debug_selector(|| "build-now".into())
        .primary()
        .icon(Act::Build.icon())
        .label("Build now")
        .on_click(|_, window, cx| {
            // Also what is below, such as the settings of the project.
            window.close_all_dialogs(cx);
            window.defer(cx, |window, cx| {
                window.dispatch_action(Box::new(crate::Build), cx);
            });
        })
}

/// A page whose content is not there: it is being read, or the project has to be
/// built first.
pub(crate) fn unread(
    mut page: Page,
    reading: &'static str,
    problem: &Option<String>,
    cx: &App,
) -> Div {
    // It is as tall as its few lines, unless the content comes in a moment.
    if problem.is_some() {
        page.height = None;
    }
    match problem {
        None => page.busy(reading),
        Some(why) => page
            .status(
                Tone::Warning,
                "There is nothing to show yet",
                sentence(why),
                cx,
            )
            .button(build_button()),
    }
    .show(cx)
}

/// Messages of the engine begin small, because they often follow other words.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// Whether pages show paths, versions and technical names. The user chooses it
/// once for all of them, and the workbench remembers it.
pub(crate) struct Details(pub bool);

impl Global for Details {}

pub(crate) fn shows_details(cx: &App) -> bool {
    cx.try_global::<Details>().is_some_and(|details| details.0)
}

/// Names and values for those who know what they mean. Without a value, a name
/// is left out.
pub(crate) fn facts<'a>(facts: impl IntoIterator<Item = (&'static str, &'a str)>, cx: &App) -> Div {
    let facts = facts.into_iter().filter(|(_, value)| !value.is_empty());
    let lines = facts.map(|(name, value)| {
        h_flex()
            .items_start()
            .gap_3()
            .child(muted(name, cx).flex_none().w(px(72.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(value.to_owned()),
            )
    });
    v_flex().flex_none().gap_1().children(lines)
}

/// Dots at the end belong to menus. In a button they say nothing that its page
/// does not, and with them on every button they mean nothing at all.
#[core::prelude::v1::test]
fn no_button_ends_with_dots() {
    fn look(folder: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                look(&path, found);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let labels = text.split(".label(").skip(1);
            let labels = labels.filter_map(|rest| rest.split(')').next());
            // What a button chooses by `match` can tell that something is going on.
            let fixed = labels.filter(|label| !label.starts_with("match"));
            let dotted = fixed.filter(|label| label.contains("\u{2026}\""));
            found.extend(dotted.map(|label| format!("{}: {label}", path.display())));
        }
    }
    let mut found = Vec::new();
    look(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.is_empty(), "{found:#?}");
}
