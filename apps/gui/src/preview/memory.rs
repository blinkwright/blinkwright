//! The memory of the chip as a picture. Who wants room for a bootloader says
//! how much, and the addresses follow. All changes end in the linker script.
use super::{Snapshot, linker, preview};
use crate::preferences::controls::{muted, text_field};
use crate::question::{Tone, note, notice};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        slider::{Slider, SliderEvent, SliderState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use linker::arrange::{self, Memory as Bank, Side, size, size_text};
use linker::ram::Placement;

const KIB: u64 = 1024;
/// Below this share of the memory, a name does not fit into its part.
const NARROW: f32 = 0.11;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Page {
    /// Take something from this region.
    Aside(String, Side),
    /// Another size for this region.
    Resize(String),
    /// Address and size as they stand in the script. `None` makes a new range.
    Exact(Option<String>),
    Split,
    Heap,
    Place,
    Custom(Option<String>),
}

struct Field {
    name: &'static str,
    hint: &'static str,
    input: Entity<InputState>,
    /// Only for sizes.
    slider: Option<Entity<SliderState>>,
    presets: Vec<u64>,
}

impl Field {
    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    fn set(&self, bytes: u64, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            input.set_value(size_text(bytes), window, cx)
        });
        if let Some(slider) = &self.slider {
            slider.update(cx, |slider, cx| slider.set_value(bytes as f32, window, cx));
        }
    }
}

struct Form {
    page: Page,
    title: String,
    hint: &'static str,
    fields: Vec<Field>,
    destination: Option<String>,
    choices: Option<Placement>,
}

pub(crate) struct Memory {
    snapshot: Snapshot,
    banks: Vec<Bank>,
    placement: Option<Placement>,
    form: Option<Form>,
    error: Option<String>,
    changed: bool,
    details: bool,
}

pub(crate) fn open(snapshot: Snapshot, window: &mut Window, cx: &mut App) -> Entity<Memory> {
    let view = cx.new(|_| {
        let mut memory = Memory {
            snapshot,
            banks: Vec::new(),
            placement: None,
            form: None,
            error: None,
            changed: false,
            details: false,
        };
        memory.error = memory.read().err();
        memory
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let cancel = content.clone();
        dialog
            .w(px(820.))
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| cancel.update(cx, |this, cx| this.back(cx)))
            .child(content.clone())
    });
    view
}

/// One part of the picture.
pub(crate) struct Part {
    pub name: String,
    pub length: u64,
    /// The region that a click opens.
    pub region: Option<String>,
    pub color: Hsla,
    pub is_free: bool,
}

/// From the first address to the last. The heap and the stack are parts of
/// their own, although they lie in a region.
fn parts(bank: &Bank, cx: &App) -> Vec<Part> {
    let theme = cx.theme();
    let own = if bank.is_flash {
        theme.primary
    } else {
        theme.info
    };
    let mut places = Vec::new();
    for gap in &bank.gaps {
        places.push((
            gap.origin,
            Part {
                name: "Free".into(),
                length: gap.length,
                region: None,
                color: theme.border,
                is_free: true,
            },
        ));
    }
    let main = bank.main().map(|main| main.name.as_str());
    for region in &bank.regions {
        let part = |name: &str, length, color| Part {
            name: name.into(),
            length,
            region: Some(region.name.clone()),
            color,
            is_free: false,
        };
        let color = match region.is_reserved() {
            true => theme.warning,
            false if main == Some(&region.name) => own,
            false => own.opacity(0.7),
        };
        let inner = bank.heap_and_stack.filter(|_| region.name == "RAM");
        let inner = inner.filter(|(heap, stack)| heap + stack < region.length);
        let (heap, stack) = inner.unwrap_or_default();
        let rest = region.length - heap - stack;
        places.push((region.origin, part(&region.name, rest, color)));
        if heap > 0 {
            places.push((region.origin + rest, part("Heap", heap, theme.success)));
        }
        if stack > 0 {
            let origin = region.origin + rest + heap;
            places.push((origin, part("Stack", stack, theme.danger.opacity(0.8))));
        }
    }
    places.sort_by_key(|(origin, _)| *origin);
    places.into_iter().map(|(_, part)| part).collect()
}

fn heading(bank: &Bank, cx: &App) -> Div {
    let kind = if bank.is_flash {
        "Program and constants"
    } else {
        "Variables while the program runs"
    };
    let from = match bank.chip.as_str() {
        "" => "Size from the script, the chip is not known".to_owned(),
        chip => chip.to_owned(),
    };
    h_flex()
        .justify_between()
        .child(
            h_flex()
                .gap_2()
                .items_baseline()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{} · {}", bank.name, size_text(bank.length))),
                )
                .child(muted(kind, cx)),
        )
        .child(muted(from, cx))
}

pub(crate) type Click = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

fn bar(bank: &Bank, click: Option<Click>, cx: &App) -> Div {
    picture(&bank.name, bank.length, parts(bank, cx), click, cx)
}

/// All parts of a memory side by side, each as wide as it is long.
pub(crate) fn picture(
    name: &str,
    length: u64,
    parts: Vec<Part>,
    click: Option<Click>,
    cx: &App,
) -> Div {
    let line = h_flex()
        .h(px(40.))
        .w_full()
        .gap(px(2.))
        .rounded_md()
        .overflow_hidden();
    let parts = parts.into_iter().enumerate();
    line.children(parts.map(|(index, part)| {
        let share = part.length as f32 / length as f32;
        let color = part.color;
        let is_free = part.is_free;
        v_flex()
            .id((SharedString::from(name.to_owned()), index))
            .h_full()
            .flex_basis(relative(share))
            .min_w(px(5.))
            .overflow_hidden()
            .justify_center()
            .px_2()
            .bg(color.opacity(if is_free { 0.35 } else { 0.28 }))
            .border_t_2()
            .border_color(color)
            .when(share > NARROW, |block| {
                block
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(part.name.clone()),
                    )
                    .child(muted(size_text(part.length), cx).truncate())
            })
            .when_some(part.region.zip(click.clone()), |block, (region, click)| {
                block
                    .cursor_pointer()
                    .hover(move |block| block.bg(color.opacity(0.42)))
                    .on_click(move |_, window, cx| click(region.clone(), window, cx))
            })
    }))
}

/// Names what is too narrow for its name in the picture.
fn legend(bank: &Bank, cx: &App) -> Option<Div> {
    names(bank.length, parts(bank, cx), cx)
}

pub(crate) fn names(length: u64, parts: Vec<Part>, cx: &App) -> Option<Div> {
    let narrow: Vec<_> = parts
        .into_iter()
        .filter(|part| part.length as f32 / length as f32 <= NARROW)
        .collect();
    (!narrow.is_empty()).then(|| {
        h_flex()
            .gap_4()
            .flex_wrap()
            .children(narrow.into_iter().map(|part| {
                h_flex()
                    .gap(px(6.))
                    .child(div().size(px(8.)).rounded_full().bg(part.color))
                    .child(muted(
                        format!("{} {}", part.name, size_text(part.length)),
                        cx,
                    ))
            }))
    })
}

/// The picture of one memory, without buttons.
pub(crate) fn overview(bank: &Bank, cx: &App) -> Div {
    v_flex()
        .flex_none()
        .gap_2()
        .child(heading(bank, cx))
        .child(bar(bank, None, cx))
        .children(legend(bank, cx))
}

fn address(value: u64) -> String {
    format!("0x{value:08X}")
}

impl Memory {
    /// What the text says now.
    fn read(&mut self) -> Result<(), String> {
        let (path, text) = (&self.snapshot.path, &self.snapshot.text);
        self.banks = arrange::memories(path, text)?;
        let regions = linker::for_file(path, text)?;
        self.placement = linker::ram::placement(text, &regions).ok();
        regions.iter().try_for_each(linker::Region::check)
    }

    fn bank(&self, region: &str) -> Option<&Bank> {
        let holds = |bank: &&Bank| bank.regions.iter().any(|one| one.name == region);
        self.banks.iter().find(holds)
    }

    fn region(&self, name: &str) -> Option<&linker::Region> {
        let mut regions = self.banks.iter().flat_map(|bank| &bank.regions);
        regions.find(|region| region.name == name)
    }

    /// A name that no region has yet.
    fn new_name(&self, name: &str) -> String {
        let names = std::iter::once(name.to_owned()).chain((2..).map(|i| format!("{name}{i}")));
        let mut free = names.filter(|name| self.region(name).is_none());
        free.next().expect("endless names")
    }

    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        self.error = None;
        let close = self.form.take().is_none();
        cx.notify();
        close
    }

    pub(crate) fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let mut form = Form {
            title: String::new(),
            hint: "",
            fields: Vec::new(),
            destination: None,
            choices: None,
            page,
        };
        self.fill(&mut form, window, cx);
        // The size is what most people come for.
        let sized = form.fields.iter().find(|field| field.slider.is_some());
        if let Some(field) = sized.or(form.fields.first()) {
            field.input.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.form = Some(form);
        self.error = None;
        self.details = false;
        cx.notify();
    }

    fn fill(&self, form: &mut Form, window: &mut Window, cx: &mut Context<Self>) {
        let page = form.page.clone();
        match &page {
            Page::Aside(from, side) => {
                let Some(bank) = self.bank(from) else { return };
                let (title, name, hint) = match (bank.is_flash, side) {
                    (true, Side::Start) => (
                        "Space at the start",
                        "BOOT",
                        "For a bootloader. The program moves up and begins behind it.",
                    ),
                    (true, Side::End) => (
                        "Space at the end",
                        "CONFIG",
                        "For settings that the program saves. The linker puts nothing there.",
                    ),
                    (false, _) => (
                        "Keep a part of the RAM free",
                        "KEEP",
                        "For data that has to survive a reset, or that another program uses.",
                    ),
                };
                let presets = bank.sizes(*side);
                let usual = if bank.is_flash { 16 * KIB } else { KIB };
                let first = presets.iter().copied().find(|size| *size >= usual);
                let most = bank.room_beside(from);
                (form.title, form.hint) = (format!("{title} of {}", bank.name), hint);
                form.fields.push(self.size_field(
                    ("Size", ""),
                    first.unwrap_or(usual).min(most),
                    most,
                    presets,
                    window,
                    cx,
                ));
                let hint = "How the linker script calls it.";
                form.fields.push(self.text_field_of(
                    ("Name", hint),
                    self.new_name(name),
                    window,
                    cx,
                ));
            }
            Page::Resize(name) => {
                let Some((bank, region)) = self.bank(name).zip(self.region(name)) else {
                    return;
                };
                let most = bank.room_for(name);
                let mut presets = bank.sizes(Side::Start);
                if !region.is_reserved() {
                    presets = [4, 2, 1].map(|part| most / part).to_vec();
                }
                form.title = format!("Size of {name}");
                form.hint = match region.is_reserved() {
                    true => "The program gets what is left.",
                    false => "What it does not use stays free. The start stays where it is.",
                };
                let field = self.size_field(("Size", ""), region.length, most, presets, window, cx);
                form.fields.push(field);
            }
            Page::Exact(name) => {
                let region = name.as_deref().and_then(|name| self.region(name));
                let gap = self.banks.iter().find_map(|bank| bank.gaps.first());
                let (origin, length) = match (region, gap) {
                    (Some(region), _) => (region.origin, region.length),
                    (None, Some(gap)) => (gap.origin, gap.length),
                    (None, None) => (0, 0),
                };
                (form.title, form.hint) = match name {
                    Some(name) => (
                        format!("Exact values of {name}"),
                        "Written to the script as they are. Other regions do not move.",
                    ),
                    None => (
                        "Keep an exact range free".into(),
                        "It has to lie in free space.",
                    ),
                };
                if name.is_none() {
                    let hint = "How the linker script calls it.";
                    let own = self.new_name("CONFIG");
                    form.fields
                        .push(self.text_field_of(("Name", hint), own, window, cx));
                }
                for (title, value) in [
                    (("Start address", "Such as 0x08008000."), address(origin)),
                    (("Size", "Such as 16 KB, 512 or 0x4000."), size_text(length)),
                ] {
                    form.fields
                        .push(self.text_field_of(title, value, window, cx));
                }
            }
            Page::Split => {
                let Some(bank) = self.bank("RAM") else { return };
                form.title = "Split the RAM".into();
                form.hint =
                    "A second region at the end. Place sections then puts variables into it.";
                let most = bank.room_beside("RAM");
                let presets = bank.sizes(Side::End);
                form.fields
                    .push(self.size_field(("Size", ""), KIB, most, presets, window, cx));
                let hint = "Has to begin with RAM.";
                form.fields.push(self.text_field_of(
                    ("Name", hint),
                    self.new_name("RAM2"),
                    window,
                    cx,
                ));
            }
            Page::Heap => {
                let bank = self.bank("RAM");
                let length = self.region("RAM").map_or(0, |ram| ram.length);
                let both = bank.and_then(|bank| bank.heap_and_stack);
                let (heap, stack) = both.unwrap_or((0, 2 * KIB));
                (form.title, form.hint) = (
                    "Heap and stack".into(),
                    "The build fails if the variables leave less room than this.",
                );
                let sizes = |all: &[u64]| {
                    let all = all.iter().map(|kib| kib * KIB);
                    all.filter(|size| *size <= length / 2).collect::<Vec<_>>()
                };
                let heap_hint = "For malloc. 0 if the program does not use it.";
                let stack_hint = "For function calls and their variables. printf needs about 2 KB.";
                form.fields.push(self.size_field(
                    ("Heap", heap_hint),
                    heap,
                    length,
                    sizes(&[0, 1, 2, 4, 8, 16]),
                    window,
                    cx,
                ));
                form.fields.push(self.size_field(
                    ("Stack", stack_hint),
                    stack,
                    length,
                    sizes(&[1, 2, 4, 8, 16]),
                    window,
                    cx,
                ));
            }
            Page::Place => {
                form.choices.clone_from(&self.placement);
                (form.title, form.hint) = (
                    "Place variables".into(),
                    "Where they live while the program runs. The startup code still fills them.",
                );
            }
            Page::Custom(name) => {
                form.hint = "Variables with this section name go where you choose.";
                form.destination = Some("RAM".into());
                if let Some(section) = self.custom(name.as_deref()) {
                    form.title = format!("{} in {}", section.name, section.region);
                    form.destination = Some(section.region.clone());
                    return;
                }
                form.title = "Add a section".into();
                let hint = "Starts with a dot. The C code has to use the same name.";
                let field =
                    self.text_field_of(("Section name", hint), ".samples".into(), window, cx);
                form.fields.push(field);
            }
        }
    }

    fn custom(&self, name: Option<&str>) -> Option<&linker::custom::Section> {
        let sections = self.placement.iter().flat_map(|one| &one.custom);
        sections.into_iter().find(|one| Some(&*one.name) == name)
    }

    fn text_field_of(
        &self,
        (name, hint): (&'static str, &'static str),
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        Field {
            name,
            hint,
            input,
            slider: None,
            presets: Vec::new(),
        }
    }

    /// The text and the slider show the same size.
    fn size_field(
        &self,
        name: (&'static str, &'static str),
        value: u64,
        most: u64,
        presets: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let mut field = self.text_field_of(name, size_text(value), window, cx);
        // About two hundred steps, so that each is a size with a short name.
        let step = (most / 200).next_power_of_two().clamp(128, 64 * KIB);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max((most - most % step) as f32)
                .step(step as f32)
                .default_value(value as f32)
        });
        let input = field.input.clone();
        cx.subscribe_in(&slider, window, move |this, _, event, window, cx| {
            if let SliderEvent::Change(value) = event {
                let text = size_text(value.end() as u64);
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        let other = slider.clone();
        cx.subscribe_in(&field.input, window, move |_, input, event, window, cx| {
            let typed = size(&input.read(cx).value());
            if let (InputEvent::Change, Ok(bytes)) = (event, typed) {
                other.update(cx, |slider, cx| slider.set_value(bytes as f32, window, cx));
            }
        })
        .detach();
        field.slider = Some(slider);
        field.presets = presets;
        field
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn type_size(&mut self, bytes: u64, window: &mut Window, cx: &mut Context<Self>) {
        let form = self.form.as_ref().unwrap();
        let field = form.fields.iter().find(|field| field.slider.is_some());
        field.unwrap().set(bytes, window, cx);
        cx.notify();
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn overview_visible(&self) -> bool {
        self.form.is_none()
    }

    /// The script with what the form says.
    fn draft(&self, form: &Form, cx: &App) -> Result<String, String> {
        let (path, text) = (&self.snapshot.path, &self.snapshot.text);
        let value = |index: usize| form.fields.get(index).map_or(String::new(), |f| f.text(cx));
        let bytes = |index: usize| size(&value(index)).map(|bytes| bytes.to_string());
        match &form.page {
            Page::Aside(from, side) => {
                arrange::set_aside(path, text, from, &value(1), size(&value(0))?, *side)
            }
            Page::Resize(name) => arrange::resize(path, text, name, size(&value(0))?),
            Page::Exact(Some(name)) => {
                preview::linker_draft(path, text, name, &value(0), &bytes(1)?)
            }
            Page::Exact(None) => {
                preview::reserve_draft(path, text, &value(0), &value(1), &bytes(2)?)
            }
            Page::Split => linker::ram::split(path, text, &value(1), &bytes(0)?),
            Page::Heap => linker::ram::draft(path, text, &bytes(0)?, &bytes(1)?),
            Page::Place => {
                let place = form.choices.as_ref().ok_or("Edit this script as text.")?;
                linker::ram::place(path, text, &place.data, &place.bss)
            }
            Page::Custom(Some(name)) => {
                linker::custom::draft(path, text, name, form.destination.as_deref())
            }
            Page::Custom(None) => {
                let name = value(0);
                if self.custom(Some(&name)).is_some() {
                    return Err("This section exists already. Go back and change it there.".into());
                }
                linker::custom::draft(path, text, &name, form.destination.as_deref())
            }
        }
    }

    /// Writes what the form shows into the editor.
    pub(crate) fn apply(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(form) = &self.form else {
            return Ok(());
        };
        let draft = self.draft(form, cx)?;
        self.write(draft, window, cx)
    }

    fn write(
        &mut self,
        draft: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.snapshot.replace(draft, window, cx)?;
        self.changed = true;
        self.form = None;
        self.error = None;
        cx.notify();
        self.read()
    }

    pub(crate) fn give_back(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (path, text) = (&self.snapshot.path, &self.snapshot.text);
        let done =
            arrange::give_back(path, text, name).and_then(|draft| self.write(draft, window, cx));
        self.error = done.err();
        cx.notify();
    }

    fn link(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        page: Page,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| this.go(page.clone(), window, cx)))
    }

    fn main_page(&self, cx: &Context<Self>) -> Stateful<Div> {
        let gap = self.banks.iter().any(|bank| !bank.gaps.is_empty());
        v_flex()
            .id("memory-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_6()
            .children(self.banks.iter().map(|bank| self.card(bank, cx)))
            .children(self.sections(cx))
            .when(gap, |page| {
                let page_of = Page::Exact(None);
                let button = self.link("exact-range", "Keep an exact range free…", page_of, cx);
                page.child(h_flex().flex_none().child(button.ghost()))
            })
    }

    fn card(&self, bank: &Bank, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let click: Click = std::rc::Rc::new(move |region, window, cx| {
            view.update(cx, |this, cx| this.go(Page::Resize(region), window, cx));
        });
        let id = |what: &str| SharedString::from(format!("{what}-{}", bank.name));
        let mut actions = h_flex().gap_2().flex_wrap();
        if let Some(main) = bank.main() {
            let aside = |side| Page::Aside(main.name.clone(), side);
            if bank.is_flash {
                // Something is there already, and its size can be changed.
                let is_first = main.origin == bank.origin;
                actions = actions
                    .when(is_first, |line| {
                        let label = "Space for a bootloader…";
                        line.child(self.link(id("boot"), label, aside(Side::Start), cx))
                    })
                    .child(self.link(id("end"), "Space for settings…", aside(Side::End), cx));
            } else {
                // Only of a script whose sizes are known.
                let is_ram = main.name == "RAM" && linker::ram::sizes(&self.snapshot.text).is_ok();
                actions = actions
                    .when(is_ram, |line| {
                        line.child(self.link(id("heap"), "Heap and stack…", Page::Heap, cx))
                    })
                    .child(self.link(id("keep"), "Keep a part free…", aside(Side::End), cx))
                    .when(is_ram && self.placement.is_some(), |line| {
                        line.child(self.link(id("split"), "Split…", Page::Split, cx))
                    });
            }
        }
        v_flex()
            .flex_none()
            .gap_2()
            .child(heading(bank, cx))
            .child(bar(bank, Some(click), cx))
            .children(legend(bank, cx))
            .children(bank.regions.iter().map(|region| self.line(region, cx)))
            .child(actions)
    }

    /// Name, size and addresses of a region.
    fn line(&self, region: &linker::Region, cx: &Context<Self>) -> Div {
        let name = region.name.clone();
        let id = |what: &str| SharedString::from(format!("{what}-{name}"));
        // Only what was made here can be taken away again.
        let marks = ["Reserved range", "RAM region"].map(|kind| format!("/* {kind} {name}. */"));
        let is_own = marks.iter().any(|mark| self.snapshot.text.contains(mark));
        h_flex()
            .h(px(28.))
            .gap_3()
            .text_sm()
            .child(div().w(px(110.)).truncate().child(name.clone()))
            .child(div().w(px(90.)).child(size_text(region.length)))
            .child(
                muted(
                    format!("{} – {}", address(region.origin), address(region.last)),
                    cx,
                )
                .flex_1()
                .font_family(crate::debug::mono(cx)),
            )
            .when(is_own, |line| {
                let name = name.clone();
                let button = Button::new(id("back")).small().ghost().label("Give back");
                line.child(button.on_click(cx.listener(move |this, _, window, cx| {
                    this.give_back(&name, window, cx);
                })))
            })
            .child(
                self.link(
                    id("exact"),
                    "Exact values…",
                    Page::Exact(Some(name.clone())),
                    cx,
                )
                .ghost(),
            )
            .child(self.link(id("size"), "Change size…", Page::Resize(name.clone()), cx))
    }

    /// Which variables lie where. Only for scripts of the starters.
    fn sections(&self, cx: &Context<Self>) -> Option<Div> {
        let place = self.placement.as_ref()?;
        let line = |name: String, region: &str| {
            h_flex()
                .h(px(28.))
                .gap_3()
                .text_sm()
                .child(div().w(px(210.)).truncate().child(name))
                .child(div().flex_1().child(region.to_owned()))
        };
        let custom = place.custom.iter().enumerate().map(|(index, one)| {
            let page = Page::Custom(Some(one.name.clone()));
            line(one.name.clone(), &one.region).child(self.link(
                ("custom", index),
                "Change…",
                page,
                cx,
            ))
        });
        Some(
            v_flex()
                .flex_none()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Variables"),
                )
                .child(line("With a value (.data)".into(), &place.data))
                .child(line("Start at zero (.bss)".into(), &place.bss))
                .children(custom)
                .child(
                    h_flex()
                        .gap_2()
                        .pt_1()
                        .child(self.link("place", "Place variables…", Page::Place, cx))
                        .child(self.link("section", "Add a section…", Page::Custom(None), cx)),
                ),
        )
    }
}

impl Memory {
    fn field(&self, index: usize, field: &Field, cx: &Context<Self>) -> Div {
        let Some(slider) = &field.slider else {
            return text_field(field.name, field.hint, &field.input, cx).flex_none();
        };
        let current = size(&field.text(cx)).ok();
        let presets = field.presets.iter().enumerate().map(|(place, bytes)| {
            let bytes = *bytes;
            Button::new(SharedString::from(format!("preset-{index}-{place}")))
                .small()
                .label(size_text(bytes))
                .when(current == Some(bytes), |button| button.primary())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(field) = this.form.as_ref().and_then(|f| f.fields.get(index)) {
                        field.set(bytes, window, cx);
                    }
                    this.error = None;
                    cx.notify();
                }))
        });
        v_flex()
            .flex_none()
            .py_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().text_sm().child(field.name))
                    .child(muted(field.hint, cx)),
            )
            .child(
                h_flex()
                    .gap_4()
                    // Room for the frame of the field.
                    .px_1()
                    .child(div().w(px(130.)).child(Input::new(&field.input).small()))
                    .child(div().flex_1().child(Slider::new(slider))),
            )
            .child(h_flex().px_1().gap_2().flex_wrap().children(presets))
    }

    fn form_page(
        &self,
        form: &Form,
        draft: &Result<String, String>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let fields = form.fields.iter().enumerate();
        let mut body = v_flex()
            .id("memory-fields")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .children(fields.map(|(index, field)| self.field(index, field, cx)));
        if let Page::Custom(item) = &form.page
            && let Some(p) = &self.placement
        {
            let item = self.custom(item.as_deref());
            let mut buttons = h_flex().flex_none().gap_2().flex_wrap();
            for (i, target) in p
                .custom_targets
                .iter()
                .map(Some)
                .chain(item.iter().map(|_| None))
                .enumerate()
            {
                if let (Some(old), Some(new)) = (item, target)
                    && (old.region == "FLASH") != (new == "FLASH")
                {
                    continue;
                }
                let dest = target.cloned();
                buttons = buttons.child(
                    Button::new(("custom-target", i))
                        .small()
                        .label(dest.clone().unwrap_or_else(|| "Remove rule".into()))
                        .when(dest == form.destination, |b| b.primary())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(f) = &mut this.form {
                                f.destination = dest.clone();
                            }
                            this.error = None;
                            cx.notify();
                        })),
                );
            }
            body = body
                .child(div().text_sm().pt_3().pb_2().child("Destination"))
                .child(buttons);
            if let Some(target) = &form.destination {
                let (hint, example) = match target.as_str() {
                    "FLASH" => (
                        "Use const data with an initial value. Writing to FLASH at runtime can cause a fault.",
                        "const unsigned table[] = {1, 2, 3};",
                    ),
                    "CCMRAM" => (
                        "CPU only. Keep DMA buffers in RAM. Initialize in your code before reading, without a C initializer.",
                        "unsigned buffer[32];",
                    ),
                    _ => (
                        "Startup skips this buffer. Omit the C initializer and fill the buffer in your code before reading it.",
                        "unsigned buffer[32];",
                    ),
                };
                let name = item
                    .as_ref()
                    .map_or_else(|| form.fields[0].text(cx), |s| s.name.clone());
                body = body
                    .child(div().text_sm().py_3().child(hint))
                    .child(muted("Example C declaration", cx))
                    .child(
                        div()
                            .mt_1()
                            .text_xs()
                            .font_family(crate::debug::mono(cx))
                            .bg(cx.theme().sidebar)
                            .p_3()
                            .rounded_md()
                            .child(format!(
                                "__attribute__((section({name:?}), used))\n{example}"
                            )),
                    );
            } else {
                body=body.child(div().pt_3().text_sm().child("Remove the matching C attributes too. Otherwise the linker may choose an unexpected address."));
            }
        }
        if let Some(p) = &form.choices {
            for (id, title, current) in [
                ("data", ".data   ·   Variables with initial values", &p.data),
                ("bss", ".bss   ·   Variables initialized to zero", &p.bss),
            ] {
                body = body
                    .child(div().text_sm().pt_3().pb_2().child(title))
                    .child(h_flex().gap_2().flex_wrap().flex_none().children(
                        p.targets.iter().enumerate().map(|(i, name)| {
                            let target = name.clone();
                            Button::new((id, i))
                                .label(name.clone())
                                .small()
                                .when(name == current, |b| b.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(p) =
                                        this.form.as_mut().and_then(|f| f.choices.as_mut())
                                    {
                                        if id == "data" {
                                            p.data = target.clone()
                                        } else {
                                            p.bss = target.clone()
                                        }
                                        cx.notify();
                                    }
                                }))
                        }),
                    ));
            }
            if p.targets.len() == 1 {
                body=body.child(muted("Only RAM is available. Go back and choose Split RAM to create another destination.",cx).pt_4());
            }
            if p.targets.iter().any(|n| n == "CCMRAM") {
                body = body.child(
                    muted(
                        "CCMRAM is for CPU data. Keep buffers used by DMA in regular RAM.",
                        cx,
                    )
                    .pt_4(),
                );
            }
        }
        let changed = draft.as_ref().ok();
        let changed = changed.filter(|draft| *draft != self.snapshot.text.as_ref());
        body.when_some(changed, |body, draft| {
            body.children(self.notes(form, draft, cx))
                .children(self.result(form, draft, cx))
                .child(self.script(draft, cx))
        })
        .when(matches!(form.page, Page::Resize(_)), |body| {
            let Page::Resize(name) = &form.page else {
                return body;
            };
            let page = Page::Exact(Some(name.clone()));
            let button = self.link("to-exact", "Exact values…", page, cx).ghost();
            body.child(h_flex().flex_none().child(button))
        })
    }

    /// The memory as it is after the change.
    fn result(&self, form: &Form, draft: &str, cx: &Context<Self>) -> Option<Div> {
        if matches!(form.page, Page::Place | Page::Custom(_)) {
            return None;
        }
        let banks = arrange::memories(&self.snapshot.path, draft).ok()?;
        let differs = |bank: &&Bank| {
            let before = self.banks.iter().find(|one| one.origin == bank.origin);
            let shape = |bank: &Bank| {
                let regions = bank.regions.iter().map(|one| (one.origin, one.length));
                (regions.collect::<Vec<_>>(), bank.heap_and_stack)
            };
            before.is_none_or(|before| shape(before) != shape(bank))
        };
        let bank = banks.iter().find(differs)?;
        let places = bank.regions.iter().map(|region| {
            let place = format!("{} – {}", address(region.origin), address(region.last));
            h_flex()
                .gap_3()
                .text_xs()
                .child(div().w(px(110.)).truncate().child(region.name.clone()))
                .child(div().w(px(90.)).child(size_text(region.length)))
                .child(muted(place, cx).font_family(crate::debug::mono(cx)))
        });
        Some(
            v_flex()
                .flex_none()
                .gap_2()
                .p_3()
                .rounded_md()
                .bg(cx.theme().sidebar)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child("Afterwards"),
                )
                .child(bar(bank, None, cx))
                .children(legend(bank, cx))
                .children(places),
        )
    }

    fn notes(&self, form: &Form, draft: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut notes = Vec::new();
        let after = arrange::memories(&self.snapshot.path, draft).unwrap_or_default();
        let start = |banks: &[Bank]| {
            let flash = banks.iter().find(|bank| bank.is_flash)?;
            Some((flash.origin, flash.main()?.origin))
        };
        if let (Some((first, before)), Some((_, now))) = (start(&self.banks), start(&after))
            && before != now
        {
            let place = address(now);
            let detail = if now == first {
                "Remove what moved the vector table (SCB->VTOR), if the program does that.".into()
            } else {
                format!(
                    "Something else has to start it, like a bootloader. Set SCB->VTOR to {place} \
                     first. Files of ST have VECT_TAB_OFFSET for that: {:#x}.",
                    now - first
                )
            };
            let headline = format!("The program then starts at {place}");
            notes.push(note(Tone::Warning, headline, detail, cx).into_any_element());
        }
        let aside = match &form.page {
            Page::Aside(from, side) => self.bank(from).map(|bank| (bank, *side)),
            _ => None,
        };
        let bytes = form
            .fields
            .first()
            .and_then(|field| size(&field.text(cx)).ok());
        if let Some(((bank, side), bytes)) = aside.zip(bytes)
            && let Some(whole) = bank.whole_blocks(bytes, side)
        {
            let button = Button::new("whole-blocks")
                .small()
                .label(format!("Use {}", size_text(whole)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(field) = this.form.as_ref().and_then(|form| form.fields.first()) {
                        field.set(whole, window, cx);
                    }
                    cx.notify();
                }));
            let text = "Erasing it would erase a part of the program too";
            let detail = "This chip erases its flash in large blocks, and one would hold both.";
            notes.push(
                v_flex()
                    .gap_2()
                    .child(note(Tone::Warning, text, detail, cx))
                    .child(h_flex().child(button))
                    .into_any_element(),
            );
        }
        notes
    }

    fn script(&self, draft: &str, cx: &Context<Self>) -> Div {
        let label = match self.details {
            true => "Hide the script",
            false => "Show the script",
        };
        let toggle = Button::new("memory-details").small().ghost().label(label);
        let toggle = toggle.on_click(cx.listener(|this, _, _, cx| {
            this.details = !this.details;
            cx.notify();
        }));
        let current = self.snapshot.text.as_ref();
        let sides = [
            ("Now", changed_lines(current, draft), cx.theme().warning),
            (
                "Afterwards",
                changed_lines(draft, current),
                cx.theme().success,
            ),
        ];
        v_flex()
            .flex_none()
            .gap_2()
            .child(h_flex().child(toggle))
            .when(self.details, |page| {
                let sides = sides.into_iter().filter(|(_, lines, _)| !lines.is_empty());
                page.children(sides.map(|(title, lines, color)| {
                    v_flex()
                        .gap_2()
                        .rounded_md()
                        .bg(cx.theme().sidebar)
                        .p_3()
                        .child(div().text_sm().text_color(color).child(title))
                        .child(
                            div()
                                .font_family(crate::debug::mono(cx))
                                .text_xs()
                                .child(lines.join("\n")),
                        )
                }))
            })
    }

    fn footer(&self, can_apply: bool, cx: &Context<Self>) -> Div {
        let bar = h_flex()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .gap_3()
            .justify_between();
        if self.form.is_none() {
            let status = match self.changed {
                true => "Changed in the editor. Build the project to use it. Undo works there.",
                false => "Click a part to change its size.",
            };
            return bar.child(muted(status, cx)).child(
                Button::new("memory-done")
                    .primary()
                    .label("Done")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        }
        bar.child(
            Button::new("memory-back")
                .label("← Back")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.back(cx);
                })),
        )
        .child(
            Button::new("memory-apply")
                .primary()
                .label("Change the memory")
                .disabled(!can_apply)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Err(e) = this.apply(window, cx) {
                        this.error = Some(e);
                        cx.notify();
                    }
                })),
        )
    }
}

// The generated edits add or replace lines and never reorder the rest of the script.
pub(super) fn changed_lines(source: &str, other: &str) -> Vec<String> {
    let mut counts = std::collections::HashMap::new();
    for line in other.lines() {
        *counts.entry(line).or_insert(0usize) += 1;
    }
    let mut changed = Vec::new();
    for (i, line) in source.lines().enumerate() {
        let n = counts.entry(line).or_default();
        if *n > 0 {
            *n -= 1;
        } else if !line.trim().is_empty() {
            changed.push(format!("{:>3}   {}", i + 1, line.trim()));
        }
    }
    changed
}

impl Render for Memory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = self.form.as_ref().map(|form| self.draft(form, cx));
        let is_new = |draft: &String| draft != self.snapshot.text.as_ref();
        let can_apply = matches!(&draft, Some(Ok(draft)) if is_new(draft));
        let (title, hint, body) = match (&self.form, &draft) {
            (Some(form), Some(draft)) => (
                form.title.as_str(),
                form.hint,
                self.form_page(form, draft, cx).into_any_element(),
            ),
            _ => (
                "Memory",
                "Who gets how much. The linker script follows.",
                self.main_page(cx).into_any_element(),
            ),
        };
        let wrong = draft.and_then(Result::err);
        let error = self.error.clone().or(wrong);
        v_flex()
            .h(px(640.))
            .p_5()
            .gap_4()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.to_owned()),
                    )
                    .child(muted(hint, cx)),
            )
            .child(body)
            .children(error.map(|e| notice(Tone::Danger, e, cx).flex_none()))
            .child(self.footer(can_apply, cx))
    }
}
