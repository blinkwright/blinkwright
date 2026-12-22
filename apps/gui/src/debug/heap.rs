//! The memory that the program has taken: how full the heap is, how its free
//! part is cut into pieces, and who has each block.

use api::{GetHeap, Heap, HeapBlock, HeapProblem};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use super::{
    mono,
    session::{Session, SessionEvent, ask},
    size_text, text_note,
};
use crate::question::{Tone, note, notice};

const ADDRESS_WIDTH: f32 = 110.;
const SIZE_WIDTH: f32 = 90.;
const STATE_WIDTH: f32 = 70.;
/// Narrower parts of the picture cannot be seen.
const NARROWEST: f32 = 0.002;

pub struct HeapView {
    session: Entity<Session>,
    heaps: Vec<Heap>,
    chosen: usize,
    problem: Option<String>,
    visible: bool,
}

/// Neighbours of the same kind, as parts of the whole width.
fn parts(heap: &Heap) -> Vec<(f32, bool)> {
    let mut parts: Vec<(f32, bool)> = Vec::new();
    for block in &heap.blocks {
        let width = block.size as f32 / heap.size.max(1) as f32;
        match parts.last_mut() {
            Some((last, used)) if *used == block.used || width < NARROWEST => *last += width,
            _ => parts.push((width, block.used)),
        }
    }
    parts
}

impl HeapView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&session, |this, _, event, cx| {
            if matches!(event, SessionEvent::Place) {
                this.program_moved(cx);
            }
        })
        .detach();
        Self {
            session,
            heaps: Vec::new(),
            chosen: 0,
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
    pub fn heaps(&self) -> &[Heap] {
        &self.heaps
    }

    /// Shows a heap that the measurement has made up.
    #[cfg(feature = "measure")]
    pub fn show(&mut self, change: impl FnOnce(&mut Heap), cx: &mut Context<Self>) {
        self.heaps.first_mut().map(change);
        cx.notify();
    }

    fn program_moved(&mut self, cx: &mut Context<Self>) {
        if !self.session.read(cx).state().is_halted() {
            self.heaps.clear();
            self.problem = None;
            return cx.notify();
        }
        if !self.visible {
            return;
        }
        ask(
            &self.session,
            GetHeap {},
            |this: &mut Self, result, cx| {
                match result {
                    Ok(found) => (this.heaps, this.problem) = (found.heaps, None),
                    Err(failure) => {
                        (this.heaps, this.problem) = (Vec::new(), Some(failure.message));
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Most programs have only one.
    fn choice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let button = |(index, heap): (usize, &Heap)| {
            Button::new(("heap", index))
                .ghost()
                .xsmall()
                .label(heap.name.clone())
                .selected(index == self.chosen)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = index;
                    cx.notify();
                }))
        };
        let buttons: Vec<_> = self.heaps.iter().enumerate().map(button).collect();
        (buttons.len() > 1).then(|| h_flex().flex_none().px_3().gap_1().children(buttons))
    }

    fn numbers(heap: &Heap, cx: &App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let number = |name: &'static str, value: String| {
            v_flex()
                .flex_none()
                .child(div().text_size(px(15.)).child(value))
                .child(div().text_size(px(11.)).text_color(muted).child(name))
        };
        let used = format!("{} of {}", size_text(heap.used), size_text(heap.size));
        let count = |count: Option<u32>| count.map_or_else(String::new, |count| count.to_string());
        h_flex()
            .flex_none()
            .px_4()
            .gap_8()
            .child(number("Used", used))
            .child(number("Largest free piece", size_text(heap.largest_free)))
            .children(
                heap.lowest_free
                    .map(|bytes| number("Free at the worst time", size_text(bytes))),
            )
            .when(heap.taken.is_some(), |row| {
                row.child(number("Taken", count(heap.taken)))
                    .child(number("Given back", count(heap.given_back)))
            })
            .child(div().flex_1())
            .child(number("Heap", heap.name.clone()))
    }

    fn picture(heap: &Heap, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (used, free) = (theme.primary, theme.secondary);
        let part = |(width, is_used): (f32, bool)| {
            div()
                .h_full()
                .flex_none()
                .w(relative(width))
                .bg(if is_used { used } else { free })
        };
        h_flex()
            .flex_none()
            .mx_4()
            .h(px(14.))
            .rounded_sm()
            .overflow_hidden()
            .bg(free)
            .children(parts(heap).into_iter().map(part))
    }

    fn row(block: &HeapBlock, damaged: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let cell = |width: f32| div().w(px(width)).flex_none();
        let state = if block.used { "Used" } else { "Free" };
        h_flex()
            .h(px(24.))
            .flex_none()
            .px_4()
            .gap_4()
            .when(!block.used, |row| row.text_color(muted))
            .when(damaged, |row| row.text_color(theme.danger))
            .child(cell(ADDRESS_WIDTH).child(format!("{:#010x}", block.address)))
            .child(cell(SIZE_WIDTH).child(size_text(block.size)))
            .child(cell(STATE_WIDTH).child(state))
            .child(div().truncate().children(block.owner.clone()))
            .into_any_element()
    }

    fn table(heap: &Heap, cx: &App) -> AnyElement {
        let bad = match &heap.problem {
            Some(HeapProblem::Damaged { before, .. }) => *before,
            _ => None,
        };
        let title = |width: f32, text: &'static str| div().w(px(width)).flex_none().child(text);
        let blocks = std::rc::Rc::new(heap.blocks.clone());
        let more = heap.more_blocks;
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .h(px(26.))
                    .flex_none()
                    .px_4()
                    .gap_4()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(title(ADDRESS_WIDTH, "Address"))
                    .child(title(SIZE_WIDTH, "Size"))
                    .child(title(STATE_WIDTH, "State"))
                    .child("Who has it")
                    .when(more > 0, |head| {
                        head.child(div().flex_1()).child(format!("{more} more"))
                    }),
            )
            .child(
                // Thousands of blocks are normal.
                uniform_list("heap-blocks", blocks.len(), move |range, _, cx| {
                    let rows = blocks[range].iter();
                    rows.map(|one| Self::row(one, Some(one.address) == bad, cx))
                        .collect::<Vec<_>>()
                })
                .flex_1()
                .font_family(mono(cx))
                .text_size(px(12.5)),
            )
            .into_any_element()
    }
}

impl Render for HeapView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().gap_3().pb_2();
        if let Some(problem) = &self.problem {
            return panel.child(text_note(super::sentence(problem), cx));
        }
        self.chosen = self.chosen.min(self.heaps.len().saturating_sub(1));
        let Some(heap) = self.heaps.get(self.chosen) else {
            let halted = self.session.read(cx).state().is_halted();
            let hint = if halted {
                "Reading the heap."
            } else {
                "Halt the program to see its heap."
            };
            return panel.child(text_note(hint, cx));
        };
        let problem = heap.problem.as_ref().map(|problem| {
            let tone = match problem {
                HeapProblem::Damaged { .. } => Tone::Danger,
                HeapProblem::OnlyFree => Tone::Info,
            };
            div()
                .flex_none()
                .px_4()
                .child(match problem.text().split_once(". ") {
                    Some((headline, detail)) => {
                        note(tone, format!("{headline}."), detail.to_owned(), cx)
                    }
                    None => notice(tone, problem.text(), cx),
                })
        });
        let is_empty = heap.blocks.is_empty();
        panel
            .children(self.choice(cx))
            .child(Self::numbers(heap, cx))
            .children(problem)
            .when(!is_empty, |panel| {
                panel
                    .child(Self::picture(heap, cx))
                    .child(Self::table(heap, cx))
            })
            .when(is_empty, |panel| {
                panel.child(text_note("The program has taken no memory yet.", cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use api::{Heap, HeapBlock};

    use super::parts;

    #[test]
    fn joins_neighbours_in_the_picture() {
        let block = |size, used| HeapBlock {
            address: 0,
            size,
            used,
            owner: None,
        };
        let heap = Heap {
            size: 1000,
            blocks: vec![
                block(250, true),
                block(250, true),
                block(1, false),
                block(249, true),
                block(250, false),
            ],
            ..Heap::default()
        };
        assert_eq!(parts(&heap), [(0.75, true), (0.25, false)]);
    }
}
