//! The devices of a Zephyr board: a list at the left, and pins, settings and
//! conflicts of one at the right. Each change is tried at once by Zephyr's own
//! library, and only saved after the user has seen all of them.

mod add;
mod detail;
mod list;

use std::{collections::HashMap, path::Path};

use add::Adding;
use api::{
    ConfigChange, Device, DeviceChange, DeviceKind, DeviceProperty, DeviceTree, NewDevice,
    ReadDevices, SaveConfig, SaveDevices,
};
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

use crate::{
    debug::Session,
    preferences::controls::{choice, muted},
    question::{Answer, Question, Tone, note, notice},
    workbench::Workbench,
};

const HEIGHT: f32 = 620.;
const MOST_SHOWN: usize = 6;
const STATUS: &str = "status";
/// Before the role of a pin, in the name of a property.
const PIN: &str = "pin:";
const CONFLICT: &str = "These devices get in each other's way";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Filter {
    On,
    All,
    Changed,
}

impl Filter {
    const ALL: [Self; 3] = [Self::On, Self::All, Self::Changed];
}

/// A property by the path of its device and its name.
type Place = (String, String);

pub(crate) struct DevicesView {
    workbench: WeakEntity<Workbench>,
    session: Entity<Session>,
    saved: HashMap<Place, String>,
    /// With all changes.
    tree: Option<DeviceTree>,
    /// Their device is a path.
    changes: Vec<DeviceChange>,
    additions: Vec<NewDevice>,
    /// The user connects something to a bus.
    adding: Option<Adding>,
    filter: Filter,
    search: Entity<InputState>,
    /// The path of the device at the right.
    chosen: Option<String>,
    /// Also shows what is not set.
    shows_all: bool,
    /// The property with its explanation.
    open: Option<String>,
    editing: Option<(Place, Entity<InputState>)>,
    problem: Option<String>,
    /// Only the answer to the last question counts.
    ticket: u64,
    waits: bool,
}

/// Whether this file describes devices.
pub(crate) fn belongs(path: &Path) -> bool {
    path.extension()
        .is_some_and(|end| end == "overlay" || end == "dts" || end == "dtsi")
}

pub(crate) fn open(
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DevicesView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    let search = cx.new(|cx| {
        InputState::new(window, cx).placeholder("Search by name, text or pin, like uart or PA5")
    });
    let view = cx.new(|cx| {
        cx.subscribe(&search, |_: &mut DevicesView, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut view = DevicesView {
            workbench,
            session,
            saved: HashMap::new(),
            tree: None,
            changes: Vec::new(),
            additions: Vec::new(),
            adding: None,
            filter: Filter::On,
            search: search.clone(),
            chosen: None,
            shows_all: false,
            open: None,
            editing: None,
            problem: None,
            ticket: 0,
            waits: false,
        };
        view.ask(Vec::new(), Vec::new(), cx);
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
            .on_cancel(move |_, _, cx| view.update(cx, DevicesView::may_close))
            .child(content.clone())
    });
    search.update(cx, |search, cx| search.focus(window, cx));
    view
}

fn values(tree: &DeviceTree) -> HashMap<Place, String> {
    let mut values = HashMap::new();
    for device in &tree.devices {
        let mut keep = |name: &str, value: &str| {
            values.insert((device.path.clone(), name.to_owned()), value.to_owned());
        };
        keep(STATUS, status(device.on));
        for property in &device.properties {
            keep(&property.name, &property.value);
        }
        for pin in &device.pins {
            keep(&format!("{PIN}{}", pin.role), &pin.name);
        }
    }
    values
}

fn status(on: bool) -> &'static str {
    if on { "okay" } else { "disabled" }
}

/// Words instead of the values of the devicetree.
fn spoken(value: &str) -> String {
    match value {
        "okay" | "y" => "on".into(),
        "disabled" | "n" => "off".into(),
        "" => "not set".into(),
        other => other.into(),
    }
}

/// Adds a change. What is again as it was saved is no change.
fn merge(
    old: &[DeviceChange],
    new: DeviceChange,
    saved: &HashMap<Place, String>,
) -> Vec<DeviceChange> {
    let mut all = old.to_vec();
    all.retain(|one| (&one.device, &one.property) != (&new.device, &new.property));
    if saved.get(&(new.device.clone(), new.property.clone())) != Some(&new.value) {
        all.push(new);
    }
    all
}

impl DevicesView {
    fn words(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    /// Tries these changes. They count only if all of them are possible.
    fn ask(
        &mut self,
        additions: Vec<NewDevice>,
        changes: Vec<DeviceChange>,
        cx: &mut Context<Self>,
    ) {
        self.ticket += 1;
        self.waits = true;
        let ticket = self.ticket;
        let request = ReadDevices {
            additions: additions.clone(),
            changes: changes.clone(),
        };
        let answer = move |this: &mut Self,
                           result: Result<DeviceTree, api::Failure>,
                           cx: &mut Context<Self>| {
            if this.ticket != ticket {
                return;
            }
            this.waits = false;
            match result {
                Ok(tree) => {
                    if !tree.problems.is_empty() {
                        this.problem = Some(tree.problems.join(" "));
                    }
                    if this.tree.is_none() {
                        this.saved = values(&tree);
                        this.tree = Some(tree);
                    } else if tree.problems.is_empty() {
                        this.show_new(&tree, &additions);
                        this.tree = Some(tree);
                        this.changes = changes;
                        this.additions = additions;
                    }
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    pub(crate) fn change(
        &mut self,
        device: &str,
        property: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        self.editing = None;
        let new = DeviceChange {
            device: device.into(),
            property: property.into(),
            value: value.into(),
        };
        let changes = merge(&self.changes, new, &self.saved);
        self.ask(self.additions.clone(), changes, cx);
    }

    fn undo(&mut self, device: &str, property: &str, cx: &mut Context<Self>) {
        self.problem = None;
        let mut changes = self.changes.clone();
        changes.retain(|one| one.device != device || one.property != property);
        self.ask(self.additions.clone(), changes, cx);
    }

    fn undo_all(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        if self.filter == Filter::Changed {
            self.filter = Filter::On;
        }
        self.adding = None;
        self.ask(Vec::new(), Vec::new(), cx);
    }

    fn count(&self) -> usize {
        self.changes.len() + self.additions.len()
    }

    /// It is not in the files yet.
    fn is_new(&self, device: &Device) -> bool {
        let place = (device.path.clone(), STATUS.to_owned());
        !self.saved.contains_key(&place)
    }

    fn is_changed(&self, device: &Device, property: Option<&str>) -> bool {
        if property.is_none() && self.is_new(device) {
            return true;
        }
        self.changes.iter().any(|change| {
            change.device == device.path && property.is_none_or(|name| change.property == name)
        })
    }

    fn edit(
        &mut self,
        device: &str,
        property: &DeviceProperty,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let example = match property.kind {
                DeviceKind::Reference => "&gpio0 13 1",
                DeviceKind::Numbers => "1 2 3",
                DeviceKind::Bytes => "01 ff",
                _ => "",
            };
            InputState::new(window, cx)
                .placeholder(example)
                .default_value(property.value.clone())
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.finish_edit(&input, cx);
            }
        })
        .detach();
        self.editing = Some(((device.to_owned(), property.name.clone()), input));
        cx.notify();
    }

    fn finish_edit(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some((place, _)) = self.editing.take_if(|(_, field)| field == input) else {
            return;
        };
        let value = input.read(cx).value().trim().to_owned();
        let old = self.tree.as_ref().and_then(|tree| {
            let device = tree.devices.iter().find(|one| one.path == place.0)?;
            let property = device.properties.iter().find(|one| one.name == place.1)?;
            Some(property.value.clone())
        });
        if old.is_some_and(|old| old != value) {
            self.change(&place.0, &place.1, &value, cx);
        }
        cx.notify();
    }

    /// Escape first ends what was begun last.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editing.take().is_some() || self.adding.take().is_some() {
            cx.notify();
            return false;
        }
        if self.count() == 0 {
            return true;
        }
        self.problem = Some("Your changes are not saved. Save or discard them first.".into());
        cx.notify();
        false
    }

    /// Shows what would be saved.
    pub(crate) fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tree) = &self.tree else { return };
        let mut question = Question::new("Save these changes?")
            .lead(format!("They are kept in {}, not in Zephyr.", tree.file));
        let name = |change: &DeviceChange| {
            let device = tree.devices.iter().find(|one| one.path == change.device);
            let name = device.map_or(change.device.as_str(), |one| one.name.as_str());
            match change.property.as_str() {
                STATUS => name.to_owned(),
                property if property.starts_with(PIN) => format!("{name} · {}", &property[4..]),
                property => format!("{name} · {property}"),
            }
        };
        for new in &self.additions {
            let device = tree.devices.iter().find(|one| one.name == new.name);
            let meaning = device.map_or("", |one| one.title.as_str()).to_owned();
            let place = format!("{} on {}", new.name, new.bus);
            question = question.change(place, "not there", "connected", meaning);
        }
        for change in self.changes.iter().take(MOST_SHOWN) {
            let place = (change.device.clone(), change.property.clone());
            let old = self.saved.get(&place).map_or("", String::as_str);
            let device = tree.devices.iter().find(|one| one.path == change.device);
            let meaning = device.map_or("", |one| one.title.as_str()).to_owned();
            question = question.change(name(change), spoken(old), spoken(&change.value), meaning);
        }
        if self.changes.len() > MOST_SHOWN {
            let more = self.changes.iter().skip(MOST_SHOWN);
            let more = more.map(|one| format!("{}: {}", name(one), spoken(&one.value)));
            question = question.names(more.collect::<Vec<_>>());
        }
        if !tree.warnings.is_empty() {
            question = question.note(Tone::Warning, CONFLICT, tree.warnings.join("\n"));
        }
        if !tree.options.is_empty() {
            let title = format!("Also turned on in prj.conf: {}", tree.options.join(", "));
            question = question.note(Tone::Info, title, "The new drivers need these options.");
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
        let (Some(tree), Some(workbench)) = (&self.tree, self.workbench.upgrade()) else {
            return;
        };
        let file = tree.file.clone();
        let options = tree.options.clone();
        let mut files = vec![file.clone()];
        if !options.is_empty() {
            files.push("prj.conf".into());
        }
        let is_unsaved = |file: &String| workbench.read(cx).has_unsaved(file);
        if let Some(file) = files.into_iter().find(is_unsaved) {
            self.problem = Some(format!(
                "{file} is open and has changes that are not saved. Save it first."
            ));
            cx.notify();
            return;
        }
        self.waits = true;
        let handle = window.window_handle();
        let answer = move |this: &mut Self,
                           result: Result<DeviceTree, api::Failure>,
                           cx: &mut Context<Self>| {
            this.waits = false;
            cx.notify();
            if let Err(failure) = result {
                this.problem = Some(failure.message);
                return;
            }
            this.changes.clear();
            this.additions.clear();
            let finish = move |cx: &mut App| {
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
            };
            if options.is_empty() {
                cx.defer(finish);
            } else {
                this.save_options(options, finish, cx);
            }
        };
        let request = SaveDevices {
            additions: self.additions.clone(),
            changes: self.changes.clone(),
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    /// Drivers are part of the program only with their options.
    fn save_options(
        &mut self,
        options: Vec<String>,
        finish: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.waits = true;
        let changes = options.into_iter().map(|name| ConfigChange {
            name,
            value: "y".into(),
        });
        let request = SaveConfig {
            changes: changes.collect(),
        };
        let answer = move |this: &mut Self,
                           result: Result<api::Config, api::Failure>,
                           cx: &mut Context<Self>| {
            this.waits = false;
            cx.notify();
            match result {
                Ok(_) => cx.defer(finish),
                Err(failure) => {
                    this.problem = Some(format!(
                        "The devices are saved, but not the options of their drivers: {}",
                        failure.message
                    ));
                }
            }
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
    }

    /// For the pictures: shows a device and turns it on or off.
    #[cfg(feature = "measure")]
    pub(crate) fn example(&mut self, name: &str, is_changed: bool, cx: &mut Context<Self>) {
        let devices = self.tree.iter().flat_map(|tree| &tree.devices);
        let Some(device) = devices.into_iter().find(|one| one.name == name).cloned() else {
            return;
        };
        self.chosen = Some(device.path.clone());
        if is_changed {
            self.filter = Filter::All;
            self.change(&device.path, STATUS, status(!device.on), cx);
        }
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let selected = Filter::ALL.iter().position(|one| *one == self.filter);
        let labels = [
            "On".to_owned(),
            "All".to_owned(),
            match self.count() {
                0 => "Changed".to_owned(),
                count => format!("Changed ({count})"),
            },
        ];
        let view = cx.entity();
        let set = move |index: usize, _: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.filter = Filter::ALL[index];
                cx.notify();
            });
        };
        let board = self.tree.as_ref().map_or("", |tree| tree.board.as_str());
        let title = match board {
            "" => "Devices of the board".to_owned(),
            board => format!("Devices of {board}"),
        };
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
                            .child(title),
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
                    .child(choice("devices-filter", labels, selected.unwrap_or(0), set)),
            )
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let is_outdated = self.tree.as_ref().is_some_and(|tree| tree.outdated);
        let text = match self.count() {
            0 if is_outdated => "The last build does not have all of this yet.".to_owned(),
            0 => "No changes".to_owned(),
            1 => "1 change".to_owned(),
            count => format!("{count} changes"),
        };
        let count = self.count();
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
                    .child(text),
            )
            .child(match count {
                0 => Button::new("close-devices")
                    .label("Close")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
                _ => Button::new("discard-devices")
                    .label("Discard")
                    .on_click(cx.listener(|this, _, _, cx| this.undo_all(cx))),
            })
            .child(
                Button::new("review-devices")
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
            return page.child(muted("Reading the devices…", cx));
        };
        let workbench = self.workbench.clone();
        let build = Button::new("build-first")
            .primary()
            .label("Build the project")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| this.build(window, cx)).ok();
            });
        page.child(notice(Tone::Warning, problem.clone(), cx))
            .child(h_flex().child(build))
    }
}

impl Render for DevicesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex().h(px(HEIGHT)).child(self.header(cx));
        let Some(tree) = &self.tree else {
            return page.child(self.nothing(cx).flex_1()).child(self.footer(cx));
        };
        let found = self.found(tree, cx);
        let is_chosen = |device: &&&Device| Some(&device.path) == self.chosen.as_ref();
        let chosen = found.iter().find(is_chosen).or(found.first()).copied();
        let problem = self.problem.as_ref();
        let problem = problem.map(|text| notice(Tone::Danger, text.clone(), cx));
        let has_conflicts = !tree.warnings.is_empty();
        let conflicts =
            has_conflicts.then(|| note(Tone::Warning, CONFLICT, tree.warnings.join("\n"), cx));
        let notes: Vec<_> = problem.into_iter().chain(conflicts).collect();
        page.child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(self.list(&found, chosen, cx))
                .child(match (&self.adding, chosen) {
                    (Some(adding), _) => self.form(adding, tree, cx).into_any_element(),
                    (None, Some(device)) => self.detail(device, cx).into_any_element(),
                    (None, None) => div().flex_1().into_any_element(),
                }),
        )
        .when(!notes.is_empty(), |page| {
            page.child(v_flex().px_5().py_2().gap_2().children(notes))
        })
        .child(self.footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use api::DeviceChange;

    use super::merge;

    #[test]
    fn forgets_what_is_as_before() {
        let change = |property: &str, value: &str| DeviceChange {
            device: "/soc/uart".into(),
            property: property.into(),
            value: value.into(),
        };
        let place = |property: &str| ("/soc/uart".to_owned(), property.to_owned());
        let saved = HashMap::from([
            (place("status"), "okay".to_owned()),
            (place("speed"), "9600".to_owned()),
        ]);
        let one = merge(&[], change("speed", "4800"), &saved);
        let two = merge(&one, change("status", "disabled"), &saved);
        assert_eq!(two, [change("speed", "4800"), change("status", "disabled")]);
        assert_eq!(merge(&two, change("status", "okay"), &saved), one);
        assert!(merge(&one, change("speed", "9600"), &saved).is_empty());
    }
}
