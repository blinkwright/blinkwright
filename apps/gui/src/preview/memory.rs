//! One dialog keeps the overview and its editing pages in the same focus scope.
use super::{Block, Snapshot, linker, preview};
use crate::preferences::controls::{muted, text_field};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::InputState,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

#[derive(Clone)]
pub(crate) enum Page {
    Edit(linker::Region),
    Reserve,
    Split,
    Heap,
    Place,
    Custom(Option<linker::custom::Section>),
}

struct Field {
    name: &'static str,
    hint: &'static str,
    input: Entity<InputState>,
}

struct Form {
    page: Page,
    title: String,
    hint: &'static str,
    fields: Vec<Field>,
    destination: Option<String>,
    choices: Option<linker::ram::Placement>,
}

pub(crate) struct Memory {
    snapshot: Snapshot,
    rows: Vec<Block>,
    form: Option<Form>,
    error: Option<String>,
    changed: bool,
    review: Option<String>,
    details: bool,
}

pub(crate) fn open(
    snapshot: Snapshot,
    rows: Vec<Block>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Memory> {
    let view = cx.new(|_| Memory {
        snapshot,
        rows,
        form: None,
        error: None,
        changed: false,
        review: None,
        details: false,
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let cancel = content.clone();
        dialog
            .w(px(792.))
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| cancel.update(cx, |this, cx| this.back(cx)))
            .child(content.clone())
    });
    view
}

fn size_label(n: u64) -> String {
    if n.is_multiple_of(1024) {
        format!("{} KiB", n / 1024)
    } else {
        format!("{n} bytes")
    }
}

impl Memory {
    fn placement(&self) -> Option<&linker::ram::Placement> {
        self.rows.iter().find_map(|r| {
            if let Block::Placement(p) = r {
                Some(p)
            } else {
                None
            }
        })
    }

    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        self.error = None;
        let close = self.review.take().is_none() && self.form.take().is_none();
        cx.notify();
        close
    }

    pub(crate) fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let mut fields = Vec::new();
        let mut field = |name, hint, value: String| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            fields.push(Field { name, hint, input });
        };
        let mut choices = None;
        let mut destination = None;
        let (title, hint) = match &page {
            Page::Custom(item) => {
                destination = Some(
                    item.as_ref()
                        .map_or_else(|| "RAM".into(), |s| s.region.clone()),
                );
                let title = if let Some(s) = item {
                    format!("Edit {}   ·   currently in {}", s.name, s.region)
                } else {
                    field(
                        "Section name",
                        "Start with a dot. Use letters, digits and underscores. The C declaration must match exactly.",
                        ".samples".into(),
                    );
                    "Add custom section".into()
                };
                (
                    title,
                    "Group variables in a named section and choose where the linker places them. Only memory.ld will change.",
                )
            }
            Page::Edit(r) => {
                field(
                    "Start address",
                    "First address of this region. Use hexadecimal, for example 0x20000000.",
                    format!("{:#010X}", r.origin),
                );
                field(
                    "Size",
                    "Enter bytes or use K for KiB. A smaller region leaves a gap for another use.",
                    r.length.to_string(),
                );
                (
                    format!("Edit {}", r.name),
                    "Keep the region inside its bank. Moving FLASH can require changes to the bootloader.",
                )
            }
            Page::Reserve => {
                let gap = self.rows.iter().find_map(|b| {
                    if let Block::Bank(s) = b {
                        s.gaps.first()
                    } else {
                        None
                    }
                });
                field(
                    "Region name",
                    "Choose a unique name, such as BOOT or CONFIG.",
                    "CONFIG".into(),
                );
                field(
                    "Start address",
                    "Use the start of an unassigned gap.",
                    gap.map(|g| format!("{:#010X}", g.origin))
                        .unwrap_or_default(),
                );
                field(
                    "Size",
                    "Use bytes or K for KiB. The range must fit inside the gap.",
                    gap.map(|g| g.length.to_string()).unwrap_or_default(),
                );
                (
                    "Reserve a range".into(),
                    "Keep space aside for a bootloader or settings. If there is no gap, reduce a region first.",
                )
            }
            Page::Split => {
                let next = (2..)
                    .find(|i| {
                        !self
                            .rows
                            .iter()
                            .any(|r| matches!(r,Block::Region(r) if r.name==format!("RAM{i}")))
                    })
                    .unwrap();
                field(
                    "New region",
                    "Use a unique name starting with RAM.",
                    format!("RAM{next}"),
                );
                field(
                    "Size",
                    "Use a multiple of 8 bytes, for example 1K for 1024 bytes.",
                    String::new(),
                );
                (
                    "Split RAM".into(),
                    "Take space from the end of RAM. The stack moves down. Use Place sections to assign variables to the new region.",
                )
            }
            Page::Heap => {
                let (heap, stack) = linker::ram::sizes(&self.snapshot.text)
                    .ok()
                    .flatten()
                    .map(|(h, s)| (h.to_string(), s.to_string()))
                    .unwrap_or_default();
                field(
                    "Heap",
                    "Space for dynamic allocation after static data. Use 0 to skip it. The allocator is configured separately.",
                    heap,
                );
                field(
                    "Stack",
                    "Space for calls and local variables at the top of RAM. Choose a nonzero size.",
                    stack,
                );
                (
                    "Heap and stack".into(),
                    "Use multiples of 8 bytes. For example, 2K reserves 2048 bytes. Rebuild to check that everything fits.",
                )
            }
            Page::Place => {
                choices = self.placement().cloned();
                (
                    "Place sections".into(),
                    "Choose where variables live while the program runs. Startup still copies initial values from FLASH and clears .bss.",
                )
            }
        };
        if let Some(first) = fields.first() {
            if matches!(page, Page::Custom(_)) {
                cx.observe(&first.input, |_, _, cx| cx.notify()).detach();
            }
            first.input.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.form = Some(Form {
            page,
            title,
            hint,
            fields,
            choices,
            destination,
        });
        self.error = None;
        cx.notify();
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn sample_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.as_ref().unwrap().fields[1]
            .input
            .update(cx, |v, cx| v.set_value("1K", window, cx));
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn overview_visible(&self) -> bool {
        self.form.is_none()
    }

    pub(crate) fn advance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(form) = &self.form else {
            return Ok(());
        };
        let values: Vec<_> = form
            .fields
            .iter()
            .map(|f| f.input.read(cx).value().trim().to_owned())
            .collect();
        let s = &mut self.snapshot;
        s.check_current(cx)?;
        let (path, text) = (&s.path, &s.text);
        let draft = match &form.page {
            Page::Custom(item) => {
                let name = if let Some(s) = item {
                    &s.name
                } else {
                    if self.rows.iter().any(|b|matches!(b,Block::Placement(p) if p.custom.iter().any(|s|s.name==values[0]))){return Err("That section already exists. Go back and select it to change its destination.".into());}
                    &values[0]
                };
                linker::custom::draft(path, text, name, form.destination.as_deref())
            }
            Page::Heap => linker::ram::draft(path, text, &values[0], &values[1]),
            Page::Split => linker::ram::split(path, text, &values[0], &values[1]),
            Page::Reserve => preview::reserve_draft(path, text, &values[0], &values[1], &values[2]),
            Page::Edit(r) => preview::linker_draft(path, text, &r.name, &values[0], &values[1]),
            Page::Place => {
                let p = form
                    .choices
                    .as_ref()
                    .ok_or("Choose a supported STM32 script.")?;
                linker::ram::place(path, text, &p.data, &p.bss)
            }
        }?;
        if draft == s.text.as_ref() {
            return Err("Choose a different value to change the layout.".into());
        }
        if self.review.as_ref() != Some(&draft) {
            self.review = Some(draft);
            self.details = false;
            self.error = None;
            cx.notify();
            return Ok(());
        }
        let rows = preview::blocks(path, &draft)?;
        s.replace(draft, window, cx)?;
        self.changed = true;
        self.rows = rows;
        self.review = None;
        self.back(cx);
        Ok(())
    }

    fn overview(&self, cx: &Context<Self>) -> Div {
        let action = |id, label, page: Page| {
            Button::new(id)
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.go(page.clone(), window, cx)))
        };
        let placement = self.placement();
        let sizes = linker::ram::sizes(&self.snapshot.text);
        let mut body = v_flex().gap_3().child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .when(
                    sizes.is_ok()
                        && self
                            .snapshot
                            .path
                            .file_name()
                            .is_some_and(|n| n == "memory.ld"),
                    |bar| bar.child(action("heap-stack", "Heap and stack…", Page::Heap)),
                )
                .when(placement.is_some(), |bar| {
                    bar.child(action("place", "Place sections…", Page::Place))
                        .child(action("custom", "Add section…", Page::Custom(None)))
                        .child(action("split", "Split RAM…", Page::Split))
                })
                .child(action("reserve", "Reserve range…", Page::Reserve)),
        );
        let mut summary = Vec::new();
        if let Some(p) = placement {
            summary.push(format!(".data → {}     .bss → {}", p.data, p.bss));
        }
        if let Ok(Some((h, s))) = sizes {
            summary.push(format!(
                "Heap {}     Stack {}",
                size_label(h),
                size_label(s)
            ));
        }
        if !summary.is_empty() {
            body = body.child(div().text_sm().child(summary.join("      ·      ")));
        }
        let mut list = v_flex()
            .id("memory-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2();
        if let Some(p) = placement {
            for (i, item) in p.custom.iter().enumerate() {
                let section = item.clone();
                list = list.child(
                    h_flex()
                        .flex_none()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(cx.theme().sidebar)
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .child(format!("{}    →    {}", item.name, item.region)),
                        )
                        .child(muted(
                            if item.region == "FLASH" {
                                "Constants"
                            } else {
                                "Uninitialized buffer"
                            },
                            cx,
                        ))
                        .child(
                            Button::new(("edit-custom", i))
                                .small()
                                .label("Edit…")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.go(Page::Custom(Some(section.clone())), window, cx)
                                })),
                        ),
                );
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            let Block::Region(r) = row else { continue };
            let bank = r.bank.as_ref();
            let kind = match bank.map(|b| b.name) {
                _ if r.attributes == "!a" => "Reserved",
                Some("FLASH") => "Program storage",
                Some("CCMRAM") => "CPU data only",
                Some("RAM") => "Working memory",
                _ => "Device limits unknown",
            };
            let region = r.clone();
            let mut card =
                h_flex()
                    .gap_3()
                    .flex_none()
                    .rounded_md()
                    .bg(cx.theme().sidebar)
                    .px_3()
                    .py_2()
                    .child(
                        v_flex()
                            .w(px(170.))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(r.name.clone())
                                    .truncate(),
                            )
                            .child(muted(format!("{kind}  ·  {}", r.attributes), cx).truncate()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(crate::debug::mono(cx))
                                    .child(format!("{:#010X} – {:#010X}", r.origin, r.last)),
                            )
                            .children(bank.filter(|_| r.check().is_ok()).map(|b| {
                                let part = |n| relative(n as f32 / b.length as f32);
                                div()
                                    .relative()
                                    .h(px(5.))
                                    .rounded_md()
                                    .bg(cx.theme().border)
                                    .child(
                                        div()
                                            .absolute()
                                            .h_full()
                                            .rounded_md()
                                            .left(part(r.origin - b.origin))
                                            .w(part(r.length))
                                            .bg(if b.name == "FLASH" {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().info
                                            }),
                                    )
                            })),
                    )
                    .child(
                        v_flex()
                            .w(px(126.))
                            .child(div().text_sm().child(size_label(r.length)))
                            .children(bank.map(|b| {
                                muted(format!("of {} {}", size_label(b.length), b.name), cx)
                            })),
                    );
            card = card.child(Button::new(("region", i)).small().label("Edit…").on_click(
                cx.listener(move |this, _, window, cx| {
                    this.go(Page::Edit(region.clone()), window, cx)
                }),
            ));
            list = list.child(card);
            if let Err(message) = r.check() {
                list = list.child(div().text_sm().text_color(cx.theme().danger).child(message));
            }
        }
        for row in &self.rows {
            if let Block::Bank(s) = row {
                for gap in &s.gaps {
                    list = list.child(muted(
                        format!(
                            "{} available in {} at {:#010X}",
                            size_label(gap.length),
                            s.bank.name,
                            gap.origin
                        ),
                        cx,
                    ));
                }
            }
        }
        body.flex_1().min_h_0().child(list)
    }

    fn fields(&self, form: &Form, cx: &Context<Self>) -> Stateful<Div> {
        let mut body = v_flex()
            .id("memory-fields")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(
                form.fields
                    .iter()
                    .map(|f| text_field(f.name, f.hint, &f.input, cx).flex_none()),
            );
        if let Page::Custom(item) = &form.page
            && let Some(p) = self.placement()
        {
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
                let name = item.as_ref().map_or_else(
                    || form.fields[0].input.read(cx).value().trim().to_owned(),
                    |s| s.name.clone(),
                );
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
        body
    }
}

impl Memory {
    fn review(&self, draft: &str, cx: &Context<Self>) -> Stateful<Div> {
        let mut list = v_flex()
            .id("changes")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_3();
        let form = self.form.as_ref().unwrap();
        let explanation = match &form.page {
            Page::Custom(_) => match form.destination.as_deref() {
                Some("FLASH") => {
                    "Use this section only for constants. Rebuild and verify its contents in the map."
                }
                Some(_) => {
                    "Startup will neither copy nor clear these buffers. Initialize them before reading."
                }
                None => {
                    "Remove the matching section attributes in your C code and rebuild to verify the layout."
                }
            },
            Page::Split => {
                "The new region takes space from RAM. The stack moves down and variables stay in their current regions until you move them."
            }
            Page::Place => {
                "These destinations take effect after a successful rebuild. Check the addresses in the new linker map."
            }
            Page::Edit(_) => {
                "The linker will check the new boundaries when you rebuild. Check the boot address if you moved FLASH."
            }
            Page::Reserve => {
                "The linker will leave this range out of automatic section placement. Check any explicit section assignments."
            }
            Page::Heap => {
                "The linker will reserve these amounts in RAM and reject a build if static data overlaps the stack."
            }
        };
        let mut summary = v_flex()
            .flex_none()
            .gap_2()
            .rounded_md()
            .bg(cx.theme().sidebar)
            .p_4()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(form.title.clone()),
            );
        let line = |name: &'static str, value: String| {
            h_flex()
                .justify_between()
                .text_sm()
                .child(name)
                .child(div().text_color(cx.theme().primary).child(value))
        };
        if matches!(form.page, Page::Custom(_)) {
            summary = summary.child(line(
                "Destination",
                form.destination
                    .clone()
                    .unwrap_or_else(|| "Remove rule".into()),
            ));
        }
        for f in &form.fields {
            summary = summary.child(line(f.name, f.input.read(cx).value().trim().to_owned()));
        }
        if let Some(p) = &form.choices {
            summary = summary
                .child(line("Initialized variables (.data)", p.data.clone()))
                .child(line("Zero-initialized variables (.bss)", p.bss.clone()));
        }
        list = list
            .child(summary)
            .child(div().text_sm().child(explanation))
            .child(
                h_flex().child(
                    Button::new("memory-details")
                        .small()
                        .label(if self.details {
                            "Hide script changes"
                        } else {
                            "Show script changes"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.details = !this.details;
                            cx.notify();
                        })),
                ),
            );
        if !self.details {
            return list;
        }
        for (title, source, other, color) in [
            (
                "Current script",
                self.snapshot.text.as_ref(),
                draft,
                cx.theme().warning,
            ),
            (
                "Proposed script",
                draft,
                self.snapshot.text.as_ref(),
                cx.theme().success,
            ),
        ] {
            let lines = changed_lines(source, other);
            if !lines.is_empty() {
                list = list.child(
                    v_flex()
                        .flex_none()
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
                        ),
                );
            }
        }
        list
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let bar = h_flex()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .gap_3()
            .justify_between();
        if self.form.is_none() {
            let status = if self.changed {
                "Applied to the editor. Rebuild to check the layout. Use Undo in the editor to revert."
            } else {
                "Changes follow your editor’s auto-save setting."
            };
            return bar.child(muted(status, cx)).child(
                Button::new("memory-done")
                    .primary()
                    .label("Done")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        }
        let (hint, action) = if self.review.is_some() {
            ("Back keeps your entries.", "Apply to editor")
        } else {
            ("Back discards this form.", "Review changes")
        };
        bar.child(
            Button::new("memory-back")
                .label("← Back")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.back(cx);
                })),
        )
        .child(muted(hint, cx))
        .child(
            Button::new("memory-apply")
                .primary()
                .label(action)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Err(e) = this.advance(window, cx) {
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
        let (title, hint, body) = if let Some(draft) = &self.review {
            (
                "Review changes",
                "Applying updates the editor and follows your auto-save setting. You can undo the edit.",
                self.review(draft, cx).into_any_element(),
            )
        } else if let Some(form) = &self.form {
            (
                form.title.as_str(),
                form.hint,
                self.fields(form, cx).into_any_element(),
            )
        } else {
            (
                "Memory regions",
                "Bars show each region’s position in its bank. Open the build’s .map file to see actual section sizes.",
                self.overview(cx).into_any_element(),
            )
        };
        v_flex()
            .h(px(514.))
            .p_5()
            .gap_3()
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
            .children(self.error.as_ref().map(|e| {
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(e.clone())
            }))
            .child(self.footer(cx))
    }
}
