//! A linker map: how full each memory is, and which sections fill it. Two maps
//! show what made the program larger.

mod listing;

use std::path::PathBuf;

use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{
    link_map::{OutputSection, RegionChange, RegionUsage, SectionChange},
    preview::{self, Block},
    size::{bytes, difference},
};

use self::listing::{Changes, Listing, home, percent, reserves, share, total, word};
use super::Snapshot;
use crate::{
    debug::{Session, mono},
    pages::{self, Act, shows_details},
    preferences::controls::muted,
    question::Tone,
};

const NUMBER: Pixels = px(84.);
const WORD: Pixels = px(64.);
const ADDRESS: Pixels = px(100.);
const REGION: Pixels = px(190.);

/// Lines that few want to see. One button shows or hides each kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fold {
    Empty,
    Metadata,
    Moved,
}

struct Comparison {
    after: PathBuf,
    changes: Changes,
}

pub(crate) struct MapView {
    snapshot: Snapshot,
    listing: Listing,
    comparison: Option<Comparison>,
    opened: Vec<Fold>,
    /// How much of the stack and the heap the chip has in use.
    measured: Vec<String>,
}

pub(crate) fn open(
    snapshot: Snapshot,
    blocks: Vec<Block>,
    session: &Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<MapView> {
    let view = cx.new(|_| MapView {
        snapshot,
        listing: Listing::new(blocks),
        comparison: None,
        opened: Vec::new(),
        measured: Vec::new(),
    });
    measure(session, &view, cx);
    let content = view.clone();
    pages::open(window, cx, move |dialog, _, _| {
        let view = content.clone();
        dialog
            .w(pages::WIDE)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| view.update(cx, MapView::back))
            .child(content.clone())
    });
    view
}

/// Asks the chip only if it is stopped anyway. The answer can come after the
/// dialog has opened.
fn measure(session: &Entity<Session>, view: &Entity<MapView>, cx: &mut App) {
    if !session.read(cx).state().is_halted() {
        return;
    }
    let view = view.downgrade();
    session.update(cx, |session, cx| {
        session.ask(
            api::GetHeap {},
            move |session, heaps, cx| {
                let stack = session.stack_use.as_ref().and_then(super::stack_line);
                let heaps = heaps.map(|found| found.heaps).unwrap_or_default();
                let lines = stack.into_iter().chain(heaps.iter().map(super::heap_line));
                let lines = lines.collect();
                view.update(cx, |view, cx| {
                    view.measured = lines;
                    cx.notify();
                })
                .ok();
            },
            cx,
        );
    });
}

impl MapView {
    #[cfg(test)]
    pub(crate) fn is_comparing(&self) -> bool {
        self.comparison.is_some()
    }

    /// Whether the dialog may close.
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.comparison.take().is_none()
    }

    fn choose(&self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Compare with newer map".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = answer.await else {
                return;
            };
            let Some(after) = paths.pop() else { return };
            this.update_in(cx, |this, window, cx| this.compare(after, window, cx))
                .ok();
        })
        .detach();
    }

    /// This map is the older one.
    pub(crate) fn compare(&self, after: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (before, text) = (self.snapshot.path.clone(), self.snapshot.text.clone());
        let newer = after.clone();
        let reading = cx
            .background_executor()
            .spawn(async move { preview::compare_maps(&before, &text, &newer) });
        cx.spawn_in(window, async move |this, cx| {
            let result = reading.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(blocks) => {
                    let changes = Changes::new(blocks);
                    this.comparison = Some(Comparison { after, changes });
                    cx.notify();
                }
                Err(why) => window.push_notification(Notification::error(why), cx),
            })
            .ok();
        })
        .detach();
    }

    fn overview(&self, cx: &mut Context<Self>) -> pages::Page {
        let list = &self.listing;
        let tone = match () {
            () if list.regions.is_empty() => Tone::Info,
            () if list.fullest().is_some() => Tone::Warning,
            () => Tone::Good,
        };
        let compare = Button::new("compare-map")
            .icon(Act::Choose.icon())
            .label("Compare with another")
            .on_click(cx.listener(|this, _, window, cx| this.choose(window, cx)));
        let (empty, metadata) = (list.empty.len(), list.metadata.len());
        let sections = v_flex()
            .flex_none()
            .child(section_heading(cx))
            .children(list.sections.iter().map(|one| section_line(one, cx)))
            .children(self.fold(Fold::Empty, count(empty, "empty section"), &list.empty, cx))
            .children(self.fold(
                Fold::Metadata,
                format!(
                    "{}, not on the chip",
                    count(metadata, "section for the debugger",)
                ),
                &list.metadata,
                cx,
            ));
        pages::Page::new("Linker map")
            .status(tone, list.headline(), list.detail(), cx)
            .body(self.regions(cx))
            .body(self.in_use(cx))
            .body([sections])
            .button(compare)
    }

    fn regions(&self, cx: &App) -> Vec<Div> {
        let (used, unused): (Vec<_>, Vec<_>) = self
            .listing
            .regions
            .iter()
            .partition(|r| self.listing.used(r) > 0);
        let unused: Vec<_> = unused
            .iter()
            .map(|r| format!("{} ({})", r.region.name, bytes(r.region.length)))
            .collect();
        let used = used.into_iter().map(|region| self.region(region, cx));
        let unused = (!unused.is_empty())
            .then(|| muted(format!("Not used: {}", unused.join(", ")), cx).flex_none());
        used.chain(unused).collect()
    }

    /// How full one memory is, in words and as a bar.
    fn region(&self, usage: &RegionUsage, cx: &App) -> Div {
        let theme = cx.theme();
        let (region, used) = (&usage.region, self.listing.used(usage));
        let color = match self.listing.is_nearly_full(usage) {
            true => theme.warning,
            // The main colour looks the same as a warning.
            false => theme.info,
        };
        let sizes = format!("{} of {} used", bytes(used), bytes(region.length));
        let copies = self.listing.copies(&region.name);
        let copies = (copies > 0).then(|| {
            format!(
                "With {} of first values, which are copied to the RAM",
                bytes(copies)
            )
        });
        let overlap = usage
            .overlapping_run_ranges
            .then(|| "Some sections share the same place, which counts once".to_owned());
        let place = shows_details(cx).then(|| {
            let last = region.origin + region.length.saturating_sub(1);
            format!(
                "{:#010x} – {last:#010x} {}",
                region.origin, region.attributes
            )
        });
        let words = [reserves(usage), copies, overlap, place];
        let words: Vec<_> = words.into_iter().flatten().collect();
        let fill = relative(share(used, region.length) as f32);
        v_flex()
            .flex_none()
            .gap_1()
            .child(
                h_flex()
                    .gap_3()
                    .text_sm()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(region.name.clone()),
                    )
                    .child(div().flex_1().child(sizes))
                    .child(percent(used, region.length)),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_md()
                    .bg(theme.border)
                    .child(div().h_full().min_w(px(2.)).rounded_md().w(fill).bg(color)),
            )
            .when(!words.is_empty(), |view| {
                view.child(muted(words.join(" · "), cx))
            })
    }

    fn in_use(&self, cx: &App) -> Option<Div> {
        if self.measured.is_empty() {
            return None;
        }
        let lines = self.measured.iter();
        Some(
            v_flex()
                .debug_selector(|| "measured".into())
                .flex_none()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .child(muted("In use while the program is stopped", cx))
                .children(lines.map(|line| div().text_sm().child(line.clone()))),
        )
    }

    /// One line in place of many, and the many if they are wanted.
    fn fold(
        &self,
        fold: Fold,
        text: String,
        sections: &[OutputSection],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let lines = sections.iter().map(|one| section_line(one, cx)).collect();
        self.folded(fold, text, lines, cx)
    }

    fn folded(
        &self,
        fold: Fold,
        text: String,
        lines: Vec<Div>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if lines.is_empty() {
            return None;
        }
        let is_open = self.opened.contains(&fold);
        let button = Button::new(("fold", fold as usize))
            .debug_selector(move || format!("fold-{}", fold as usize))
            .ghost()
            .small()
            .icon(match is_open {
                true => IconName::ChevronDown,
                false => IconName::ChevronRight,
            })
            .label(text)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold, cx)));
        Some(
            v_flex()
                .flex_none()
                .child(h_flex().pt_1().child(button))
                .when(is_open, |view| view.children(lines)),
        )
    }

    fn toggle(&mut self, fold: Fold, cx: &mut Context<Self>) {
        match self.opened.iter().position(|one| *one == fold) {
            Some(place) => {
                self.opened.remove(place);
            }
            None => self.opened.push(fold),
        }
        cx.notify();
    }

    fn compared(&self, comparison: &Comparison, cx: &mut Context<Self>) -> pages::Page {
        let changes = &comparison.changes;
        let tone = match changes.total() {
            1.. => Tone::Info,
            _ => Tone::Good,
        };
        let files = shows_details(cx).then(|| {
            pages::facts(
                [
                    ("Before", &*self.snapshot.path.display().to_string()),
                    ("After", &*comparison.after.display().to_string()),
                ],
                cx,
            )
        });
        let lines = |list: &[SectionChange], cx: &App| -> Vec<Div> {
            list.iter().map(|one| change_line(one, cx)).collect()
        };
        let sections = lines(&changes.sections, cx);
        let (moved, metadata) = (lines(&changes.moved, cx), lines(&changes.metadata, cx));
        let moved_text = format!("{} only moved", count(moved.len(), "section"));
        let text = count(metadata.len(), "change");
        let metadata_text = format!("{text} for the debugger, not on the chip");
        let table = v_flex()
            .flex_none()
            .when(!sections.is_empty(), |view| {
                view.child(change_heading(cx)).children(sections)
            })
            .children(self.folded(Fold::Moved, moved_text, moved, cx))
            .children(self.folded(Fold::Metadata, metadata_text, metadata, cx));
        let regions = changes.regions.iter();
        pages::Page::new("What changed between two linker maps")
            .status(tone, changes.headline(), changes.detail(), cx)
            .body(files)
            .body(regions.map(|one| region_change(one, cx)))
            .body([table])
            .back(cx.listener(|this, _, _, cx| {
                this.back(cx);
            }))
    }
}

impl Render for MapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size().height - px(112.);
        let page = match &self.comparison {
            Some(comparison) => self.compared(comparison, cx),
            None => self.overview(cx),
        };
        page.details(cx).most(room.min(px(720.))).show(cx)
    }
}

fn count(number: usize, name: &str) -> String {
    // Such as `section for the debugger`.
    let (first, rest) = name
        .split_once(" for ")
        .map_or((name, String::new()), |(a, b)| (a, format!(" for {b}")));
    match number {
        1 => format!("1 {first}{rest}"),
        _ => format!("{number} {first}s{rest}"),
    }
}

fn line() -> Div {
    h_flex().flex_none().px_3().py(px(3.)).gap_3().text_xs()
}

/// The names of the columns are not what anybody looks for.
fn heading(cells: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let theme = cx.theme();
    line()
        .border_b_1()
        .border_color(theme.border)
        .text_color(theme.muted_foreground)
        .children(cells)
}

fn name(text: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().truncate().child(text.into())
}

fn cell(width: Pixels, text: impl Into<SharedString>) -> Div {
    div().flex_none().w(width).truncate().child(text.into())
}

fn number(text: impl Into<SharedString>) -> Div {
    cell(NUMBER, text).text_right()
}

fn section_heading(cx: &App) -> Div {
    let address = shows_details(cx).then(|| cell(ADDRESS, "Address"));
    let cells = [name("Section"), number("Size")];
    let cells = cells.into_iter().chain(address);
    heading(cells.chain([cell(REGION, "Memory")]), cx)
}

fn section_line(section: &OutputSection, cx: &App) -> Div {
    let address = format!("{:#010x}", section.address);
    let address = shows_details(cx).then(|| {
        cell(ADDRESS, address)
            .font_family(mono(cx))
            .text_color(cx.theme().muted_foreground)
    });
    line()
        .child(name(section.name.clone()).font_family(mono(cx)))
        .child(number(bytes(section.size)))
        .children(address)
        .child(cell(REGION, home(section)))
}

fn change_heading(cx: &App) -> Div {
    let addresses = shows_details(cx).then(|| cell(ADDRESS * 2., "Address"));
    let cells = [name("Section"), cell(WORD, ""), number("Change")];
    let cells = cells.into_iter().chain([number("Before"), number("After")]);
    heading(cells.chain(addresses), cx)
}

fn change_line(change: &SectionChange, cx: &App) -> Div {
    let theme = cx.theme();
    let color = match change.size_delta {
        1.. => theme.warning,
        0 => theme.muted_foreground,
        _ => theme.success,
    };
    let addresses = shows_details(cx).then(|| {
        cell(ADDRESS * 2., places(change))
            .font_family(mono(cx))
            .text_color(theme.muted_foreground)
    });
    line()
        .child(name(change.name.clone()).font_family(mono(cx)))
        .child(cell(WORD, word(change)).text_color(color))
        .child(
            number(difference(change.size_delta))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color),
        )
        .child(number(total(&change.before)))
        .child(number(total(&change.after)))
        .children(addresses)
}

fn places(change: &SectionChange) -> String {
    let place = |list: &[OutputSection]| {
        let first = list.first();
        first.map_or("–".to_owned(), |one| format!("{:#010x}", one.address))
    };
    let (before, after) = (place(&change.before), place(&change.after));
    match before == after {
        true => after,
        false => format!("{before} → {after}"),
    }
}

/// Somebody changed the linker script or the chip.
fn region_change(change: &RegionChange, cx: &App) -> Div {
    let name = &change.name;
    let sizes = [&change.before, &change.after]
        .map(|region| region.as_ref().map(|region| bytes(region.length)));
    let text = match sizes {
        [Some(before), Some(after)] if before == after => {
            format!("The memory {name} begins elsewhere")
        }
        [Some(before), Some(after)] => format!("The memory {name} was {before} and is {after} now"),
        [Some(before), None] => format!("The memory {name} with {before} is gone"),
        [None, after] => format!(
            "The memory {name} with {} is new",
            after.unwrap_or_default()
        ),
    };
    crate::question::notice(Tone::Info, text, cx).flex_none()
}
