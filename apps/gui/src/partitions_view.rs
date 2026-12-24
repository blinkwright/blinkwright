//! The partitions of the flash of a Zephyr project as a picture. A change says
//! how large something shall be, and the engine tells what becomes of the rest.
//! Nothing is saved before the user has seen the result.

use api::{
    FlashPartition, PartitionChange, PartitionMemory, Partitions, ReadPartitions, SavePartitions,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        slider::{Slider, SliderEvent, SliderState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::linker::arrange::{size, size_text};

use crate::{
    debug::Session,
    preferences::controls::{muted, text_field},
    preview::memory::{Click, Part, names, picture},
    question::{Tone, note, notice},
    workbench::Workbench,
};

const KIB: u64 = 1024;
/// More steps than this cannot be told apart on the slider.
const STEPS: u64 = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Page {
    Resize(String),
    /// Address and size, and nothing else moves.
    Place(String),
    /// In this memory.
    Add(String),
}

struct Form {
    page: Page,
    title: String,
    hint: &'static str,
    /// The name of a new partition, or the exact address.
    first: Option<Entity<InputState>>,
    size: Entity<InputState>,
    slider: Option<Entity<SliderState>>,
    presets: Vec<u64>,
}

pub(crate) struct PartitionsView {
    workbench: WeakEntity<Workbench>,
    session: Entity<Session>,
    /// With all changes.
    partitions: Option<Partitions>,
    changes: Vec<PartitionChange>,
    form: Option<Form>,
    problem: Option<String>,
    /// Only the answer to the last question counts.
    ticket: u64,
    waits: bool,
}

pub(crate) fn open(
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PartitionsView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    let view = cx.new(|cx| {
        let mut view = PartitionsView {
            workbench,
            session,
            partitions: None,
            changes: Vec::new(),
            form: None,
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
            .w(px(820.))
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| view.update(cx, PartitionsView::back))
            .child(content.clone())
    });
    view
}

/// What it is for, in words that need no manual.
fn meaning(name: &str) -> Option<&'static str> {
    let name = name.trim_end_matches("_partition");
    Some(match name {
        "boot" => "Bootloader",
        "slot0" => "Program",
        "slot1" => "Next version",
        "storage" => "Settings",
        name if name.starts_with("scratch") => "Room to swap",
        _ => return None,
    })
}

fn called(part: &FlashPartition) -> String {
    let title = if part.title.is_empty() {
        part.name.trim_end_matches("_partition")
    } else {
        &part.title
    };
    meaning(&part.name).unwrap_or(title).to_owned()
}

fn hint(name: &str) -> &'static str {
    match name.trim_end_matches("_partition") {
        "boot" => "Starts the program and installs a new version. The slots share the rest.",
        "slot0" | "slot1" => {
            "The program, and the place for its next version. Both have the same size."
        }
        "storage" => "What the program saves, such as Bluetooth keys. The slots share the rest.",
        _ => "The slots for the program share what is left.",
    }
}

fn parts(memory: &PartitionMemory, cx: &App) -> Vec<Part> {
    let theme = cx.theme();
    let mut result = Vec::new();
    let mut next = 0;
    let free = |length| Part {
        name: "Free".into(),
        length,
        region: None,
        color: theme.border,
        is_free: true,
    };
    for part in &memory.partitions {
        if part.offset > next {
            result.push(free(part.offset - next));
        }
        let color = match part.name.trim_end_matches("_partition") {
            _ if part.holds_program => theme.primary,
            "slot1" => theme.primary.opacity(0.6),
            "boot" => theme.info,
            "storage" => theme.success,
            _ => theme.foreground.opacity(0.6),
        };
        result.push(Part {
            name: called(part),
            length: part.size,
            region: part.locked.is_empty().then(|| part.name.clone()),
            color,
            is_free: false,
        });
        next = next.max(part.offset + part.size);
    }
    if next < memory.size {
        result.push(free(memory.size - next));
    }
    result
}

/// Sizes that are worth a button.
fn presets(most: u64, block: u64) -> Vec<u64> {
    let usual = [4u64, 8, 16, 32, 64, 128, 256, 512].map(|kib| kib * KIB);
    let fits = |size: &u64| *size <= most && size.is_multiple_of(block.max(1));
    let fitting: Vec<_> = usual.into_iter().filter(fits).collect();
    fitting[fitting.len().saturating_sub(6)..].to_vec()
}

impl PartitionsView {
    /// Tries these changes. They count only if all of them are possible.
    fn ask(&mut self, changes: Vec<PartitionChange>, cx: &mut Context<Self>) {
        self.ticket += 1;
        self.waits = true;
        let ticket = self.ticket;
        let request = ReadPartitions {
            changes: changes.clone(),
        };
        let answer = move |this: &mut Self,
                           result: Result<Partitions, api::Failure>,
                           cx: &mut Context<Self>| {
            if this.ticket != ticket {
                return;
            }
            this.waits = false;
            match result {
                Ok(new) if new.problems.is_empty() => {
                    this.problem = None;
                    this.form = None;
                    this.partitions = Some(new);
                    this.changes = changes;
                }
                Ok(new) => {
                    this.problem = Some(new.problems.join(" "));
                    if this.partitions.is_none() {
                        this.partitions = Some(new);
                    }
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    pub(crate) fn change(&mut self, change: PartitionChange, cx: &mut Context<Self>) {
        self.problem = None;
        let mut changes = self.changes.clone();
        changes.push(change);
        self.ask(changes, cx);
    }

    /// Whether the dialog may close.
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        cx.notify();
        if self.form.take().is_some() {
            return false;
        }
        if self.changes.is_empty() {
            return true;
        }
        self.problem = Some("Your changes are not saved. Save or discard them first.".into());
        false
    }

    fn find(&self, name: &str) -> Option<(&PartitionMemory, &FlashPartition)> {
        let mut memories = self.partitions.iter().flat_map(|all| &all.memories);
        memories.find_map(|memory| {
            let mut parts = memory.partitions.iter();
            Some((memory, parts.find(|part| part.name == name)?))
        })
    }

    pub(crate) fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let mut form = match &page {
            Page::Resize(name) => {
                let Some((memory, part)) = self.find(name) else {
                    return;
                };
                let (title, now, most) = (called(part), part.size, part.most);
                let presets = presets(most, memory.block);
                let block = memory.block;
                let mut form = self.form(page.clone(), now, window, cx);
                form.title = format!("Size of {title}");
                form.hint = hint(name);
                self.slide(&mut form, now, most, block, window, cx);
                form.presets = presets;
                form
            }
            Page::Place(name) => {
                let Some((_, part)) = self.find(name) else {
                    return;
                };
                let (title, now, offset) = (called(part), part.size, part.offset);
                let mut form = self.form(page.clone(), now, window, cx);
                form.title = format!("Exact place of {title}");
                form.hint = "The others stay where they are, so it has to fit between them.";
                form.first = Some(self.input(format!("{offset:#x}"), window, cx));
                form
            }
            Page::Add(memory) => {
                let mut all = self.partitions.iter().flat_map(|all| &all.memories);
                let Some(memory) = all.find(|one| one.name == *memory) else {
                    return;
                };
                let (most, block) = (memory.room, memory.block);
                let sizes = presets(most, block);
                let usual = sizes.iter().rfind(|size| **size <= 64 * KIB).copied();
                let now = usual.unwrap_or(most);
                let mut form = self.form(page.clone(), now, window, cx);
                form.title = "A new partition".into();
                form.hint = "For files, logs or data of your own. The slots for the program share \
                             what is left.";
                form.first = Some(self.input("files".into(), window, cx));
                self.slide(&mut form, now, most, block, window, cx);
                form.presets = sizes;
                form
            }
        };
        form.size.read(cx).focus_handle(cx).focus(window, cx);
        self.problem = None;
        form.page = page;
        self.form = Some(form);
        cx.notify();
    }

    fn form(&self, page: Page, now: u64, window: &mut Window, cx: &mut Context<Self>) -> Form {
        Form {
            page,
            title: String::new(),
            hint: "",
            first: None,
            size: self.input(size_text(now), window, cx),
            slider: None,
            presets: Vec::new(),
        }
    }

    fn input(
        &self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Change => {
                this.problem = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.apply(cx),
            _ => {}
        })
        .detach();
        input
    }

    /// The text and the slider show the same size.
    fn slide(
        &self,
        form: &mut Form,
        now: u64,
        most: u64,
        block: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = (most / STEPS).next_power_of_two().max(block).max(KIB);
        if most < step * 2 {
            return;
        }
        let slider = cx.new(|_| {
            SliderState::new()
                .min(step as f32)
                .max((most - most % step) as f32)
                .step(step as f32)
                .default_value(now as f32)
        });
        let input = form.size.clone();
        cx.subscribe_in(&slider, window, move |this, _, event, window, cx| {
            if let SliderEvent::Change(value) = event {
                let text = size_text(value.end() as u64);
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                this.problem = None;
                cx.notify();
            }
        })
        .detach();
        let other = slider.clone();
        cx.subscribe_in(&form.size, window, move |_, input, event, window, cx| {
            let typed = size(&input.read(cx).value());
            if let (InputEvent::Change, Ok(bytes)) = (event, typed) {
                other.update(cx, |slider, cx| slider.set_value(bytes as f32, window, cx));
            }
        })
        .detach();
        form.slider = Some(slider);
    }

    /// What the form says.
    fn wanted(&self, cx: &App) -> Option<Result<PartitionChange, String>> {
        let form = self.form.as_ref()?;
        let bytes = size(&form.size.read(cx).value());
        let first = form.first.as_ref();
        let first = first.map_or(String::new(), |one| one.read(cx).value().trim().to_owned());
        Some(bytes.and_then(|bytes| {
            Ok(match &form.page {
                Page::Resize(name) => PartitionChange::Resize {
                    name: name.clone(),
                    size: bytes,
                },
                Page::Place(name) => PartitionChange::Place {
                    name: name.clone(),
                    offset: size(&first)?,
                    size: bytes,
                },
                Page::Add(memory) => PartitionChange::Add {
                    memory: memory.clone(),
                    name: first,
                    size: bytes,
                },
            })
        }))
    }

    pub(crate) fn apply(&mut self, cx: &mut Context<Self>) {
        match self.wanted(cx) {
            Some(Ok(change)) if !self.waits => self.change(change, cx),
            Some(Err(why)) => self.problem = Some(why),
            _ => {}
        }
        cx.notify();
    }

    fn save(&mut self, builds: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(all), Some(workbench)) = (&self.partitions, self.workbench.upgrade()) else {
            return;
        };
        let files = [&all.file, &all.bootloader_file];
        let files: Vec<_> = files.into_iter().filter(|name| !name.is_empty()).collect();
        if let Some(file) = files
            .iter()
            .find(|file| workbench.read(cx).has_unsaved(file))
        {
            self.problem = Some(format!(
                "{file} is open and has changes that are not saved. Save it first."
            ));
            cx.notify();
            return;
        }
        let file = files.into_iter().cloned().collect::<Vec<_>>().join(" and ");
        self.waits = true;
        let handle = window.window_handle();
        let answer = move |this: &mut Self,
                           result: Result<Partitions, api::Failure>,
                           cx: &mut Context<Self>| {
            this.waits = false;
            cx.notify();
            if let Err(failure) = result {
                this.problem = Some(failure.message);
                return;
            }
            this.changes.clear();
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
        let request = SavePartitions {
            changes: self.changes.clone(),
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    fn link(&self, id: String, label: &'static str, page: Page, cx: &mut Context<Self>) -> Button {
        Button::new(SharedString::from(id))
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| this.go(page.clone(), window, cx)))
    }

    fn card(&self, memory: &PartitionMemory, cx: &mut Context<Self>) -> Div {
        let view = cx.entity();
        let click: Click = std::rc::Rc::new(move |name, window, cx| {
            view.update(cx, |this, cx| this.go(Page::Resize(name), window, cx));
        });
        let place = match memory.is_main {
            true => "Flash of the chip, with the program",
            false if memory.address.is_some() => "In the chip",
            false => "Beside the chip",
        };
        let lines: Vec<_> = memory
            .partitions
            .iter()
            .map(|one| self.line(one, cx))
            .collect();
        let name = memory.name.clone();
        let add = self.link(
            format!("add-{name}"),
            "Add a partition…",
            Page::Add(name.clone()),
            cx,
        );
        let divide = Button::new(SharedString::from(format!("divide-{name}")))
            .small()
            .primary()
            .label("Divide it for updates")
            .on_click(cx.listener(move |this, _, _, cx| {
                let memory = name.clone();
                this.change(PartitionChange::Divide { memory }, cx);
            }));
        v_flex()
            .flex_none()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} · {}", memory.name, size_text(memory.size))),
                    )
                    .child(muted(place, cx)),
            )
            .child(picture(
                &memory.name,
                memory.size,
                parts(memory, cx),
                Some(click),
                cx,
            ))
            .children(names(memory.size, parts(memory, cx), cx))
            .children(lines)
            .when(memory.can_divide && memory.is_main, |card| {
                card.child(muted(
                    "Room for a bootloader, two versions of the program and settings.",
                    cx,
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .when(memory.can_divide && memory.is_main, |line| {
                        line.child(divide)
                    })
                    .when(memory.room > 0, |line| line.child(add)),
            )
    }

    /// Name, size and addresses of a partition.
    fn line(&self, part: &FlashPartition, cx: &mut Context<Self>) -> Div {
        let id = |what: &str| format!("{what}-{}", part.name);
        let place = format!(
            "{:#08x} – {:#08x}",
            part.offset,
            part.offset + part.size - 1
        );
        let mono = crate::debug::mono(cx);
        let line = h_flex()
            .h(px(28.))
            .gap_3()
            .text_sm()
            .child(div().w(px(120.)).truncate().child(called(part)))
            .child(div().w(px(80.)).child(size_text(part.size)))
            .child(muted(place, cx).w(px(170.)).font_family(mono.clone()))
            .child(
                muted(part.name.clone(), cx)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(mono),
            );
        if !part.locked.is_empty() {
            return line.child(muted(format!("{}. Change it as text", part.locked), cx));
        }
        let name = part.name.clone();
        let remove = Button::new(SharedString::from(id("remove")))
            .small()
            .ghost()
            .label("Remove")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change(PartitionChange::Remove { name: name.clone() }, cx);
            }));
        let name = part.name.clone();
        line.when(!part.holds_program, |line| line.child(remove))
            .child(self.link(id("size"), "Change size…", Page::Resize(name), cx))
    }

    fn main_page(&self, all: &Partitions, cx: &mut Context<Self>) -> Stateful<Div> {
        let cards: Vec<_> = all.memories.iter().map(|one| self.card(one, cx)).collect();
        let mut parts = all.memories.iter().flat_map(|one| &one.partitions);
        let is_moved = parts.any(|one| one.holds_program && one.offset > 0);
        v_flex()
            .id("partitions-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_6()
            .when(cards.is_empty(), |page| {
                page.child(notice(
                    Tone::Info,
                    "This board has no flash that can be divided.",
                    cx,
                ))
            })
            .when(is_moved && !all.uses_partition, |page| {
                page.child(
                    note(
                        Tone::Info,
                        "The last build has no bootloader",
                        "Its program begins at the start of the flash and can take all of it.",
                        cx,
                    )
                    .flex_none(),
                )
            })
            .children(cards)
    }

    fn form_page(&self, form: &Form, cx: &mut Context<Self>) -> Stateful<Div> {
        let current = size(&form.size.read(cx).value()).ok();
        let presets: Vec<_> = form
            .presets
            .iter()
            .map(|bytes| {
                let bytes = *bytes;
                Button::new(SharedString::from(format!("preset-{bytes}")))
                    .small()
                    .label(size_text(bytes))
                    .when(current == Some(bytes), |button| button.primary())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_size(bytes, window, cx);
                    }))
            })
            .collect();
        let first = form.first.as_ref().map(|input| {
            let (name, hint) = match form.page {
                Page::Add(_) => (
                    "Name",
                    "Small letters, as the program calls it, like `files`.",
                ),
                _ => ("Begins at", "From the start of this memory, like 0x10000."),
            };
            text_field(name, hint, input, cx).flex_none()
        });
        let exact = match &form.page {
            Page::Resize(name) => {
                let page = Page::Place(name.clone());
                Some(
                    self.link("to-place".into(), "Exact place…", page, cx)
                        .ghost(),
                )
            }
            _ => None,
        };
        v_flex()
            .id("partition-form")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_4()
            .children(first)
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .child(div().text_sm().child("Size"))
                    .child(
                        h_flex()
                            .gap_4()
                            // Room for the frame of the field.
                            .px_1()
                            .child(div().w(px(130.)).child(Input::new(&form.size).small()))
                            .children(
                                form.slider
                                    .as_ref()
                                    .map(|slider| div().flex_1().child(Slider::new(slider))),
                            ),
                    )
                    .child(h_flex().px_1().gap_2().flex_wrap().children(presets)),
            )
            .children(exact.map(|button| h_flex().flex_none().child(button)))
    }

    #[cfg(feature = "measure")]
    pub(crate) fn main_memory(&self) -> String {
        let mut all = self.partitions.iter().flat_map(|all| &all.memories);
        let main = all.find(|memory| memory.is_main);
        main.map_or(String::new(), |memory| memory.name.clone())
    }

    pub(crate) fn set_size(&mut self, bytes: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.form {
            form.size.update(cx, |input, cx| {
                input.set_value(size_text(bytes), window, cx)
            });
            if let Some(slider) = &form.slider {
                slider.update(cx, |slider, cx| slider.set_value(bytes as f32, window, cx));
            }
        }
        self.problem = None;
        cx.notify();
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let bar = h_flex()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .gap_2();
        if self.form.is_some() {
            return bar
                .child(
                    Button::new("partitions-back")
                        .label("← Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.back(cx);
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("partitions-apply")
                        .primary()
                        .label("Show the result")
                        .disabled(self.waits)
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                );
        }
        let is_changed = !self.changes.is_empty();
        let mut parts = self.partitions.iter().flat_map(|all| &all.memories);
        let is_own = parts.any(|memory| memory.partitions.iter().any(|one| one.own));
        let text = match (is_changed, self.waits) {
            (_, true) => "Checking…",
            (true, _) => "Not saved yet",
            _ => "Click a part to change its size.",
        };
        let bar =
            bar.child(div().flex_1().child(muted(text, cx)))
                .when(is_own && !is_changed, |bar| {
                    bar.child(
                        Button::new("partitions-reset")
                            .ghost()
                            .label("Back to those of the board")
                            .disabled(self.waits)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(PartitionChange::Reset {}, cx);
                            })),
                    )
                });
        if !is_changed {
            return bar.child(
                Button::new("partitions-close")
                    .label("Close")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        }
        let save = |id: &'static str, label: &'static str, builds: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .disabled(self.waits)
                .on_click(cx.listener(move |this, _, window, cx| this.save(builds, window, cx)))
        };
        bar.child(
            Button::new("partitions-discard")
                .label("Discard")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.problem = None;
                    this.ask(Vec::new(), cx);
                })),
        )
        .child(save("partitions-save", "Save", false, cx))
        .child(save("partitions-build", "Save and build", true, cx).primary())
    }

    /// Without partitions there is only a reason.
    fn nothing(&self, cx: &mut Context<Self>) -> Div {
        let page = v_flex().flex_1().gap_3();
        if self.problem.is_none() {
            return page.child(muted("Reading the partitions…", cx));
        }
        let workbench = self.workbench.clone();
        let build = Button::new("build-first")
            .primary()
            .label("Build the project")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| this.build(window, cx)).ok();
            });
        page.child(h_flex().child(build))
    }
}

impl Render for PartitionsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, hint) = match &self.form {
            Some(form) => (form.title.clone(), form.hint),
            None => (
                "Partitions of the flash".into(),
                "Who gets how much. The devicetree of the project follows.",
            ),
        };
        let body = match (&self.form, &self.partitions) {
            (Some(form), _) => self.form_page(form, cx).into_any_element(),
            (None, Some(all)) => self.main_page(all, cx).into_any_element(),
            (None, None) => self.nothing(cx).into_any_element(),
        };
        let warnings = self.partitions.iter().flat_map(|all| &all.warnings);
        let warnings = warnings.filter(|_| self.form.is_none());
        let notes: Vec<_> = warnings
            .map(|text| notice(Tone::Warning, text.clone(), cx).flex_none())
            .chain(
                self.problem
                    .iter()
                    .map(|text| notice(Tone::Danger, text.clone(), cx).flex_none()),
            )
            .collect();
        v_flex()
            .h(px(640.))
            .p_5()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_lg().font_weight(FontWeight::MEDIUM).child(title))
                    .child(muted(hint, cx)),
            )
            .child(body)
            .children((!notes.is_empty()).then(|| v_flex().flex_none().gap_2().children(notes)))
            .child(self.footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use api::FlashPartition;

    use super::{called, presets};

    #[test]
    fn offers_sizes_that_fit() {
        let kib = |sizes: &[u64]| sizes.iter().map(|size| size * 1024).collect::<Vec<_>>();
        assert_eq!(presets(100 * 1024, 4096), kib(&[4, 8, 16, 32, 64]));
        assert_eq!(presets(300 * 1024, 128 * 1024), kib(&[128, 256]));
        assert!(presets(1024, 4096).is_empty());
        assert_eq!(presets(1 << 30, 0).len(), 6);
    }

    #[test]
    fn names_partitions_in_plain_words() {
        let part = |name: &str, title: &str| FlashPartition {
            name: name.into(),
            title: title.into(),
            offset: 0,
            size: 1,
            most: 1,
            holds_program: false,
            locked: String::new(),
            own: false,
        };
        assert_eq!(called(&part("slot1_partition", "image-1")), "Next version");
        assert_eq!(called(&part("files_partition", "")), "files");
        assert_eq!(called(&part("lfs1_partition", "My files")), "My files");
    }
}
