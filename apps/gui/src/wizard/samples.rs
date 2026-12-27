//! The samples of Zephyr and the nRF Connect SDK that a new project can begin
//! with.

use super::*;
use crate::busy::busy;

/// More are found by typing.
const MOST_SHOWN: usize = 30;

/// Those that have all the words, in their order.
fn fitting<'a>(samples: &'a [Sample], words: &str) -> Vec<&'a Sample> {
    let words = words.to_lowercase();
    let fits = |sample: &&Sample| {
        let text = format!("{} {} {}", sample.id, sample.name, sample.description);
        let text = text.to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    };
    samples.iter().filter(fits).collect()
}

impl Wizard {
    /// The first board that the list shows, with its samples.
    #[cfg(feature = "measure")]
    pub fn show_samples(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.list.shown().next().cloned();
        if let Some(first) = first {
            self.chosen = first.key;
            self.choose(&first.item, window, cx);
        }
        let words = words.to_owned();
        self.sample_query
            .update(cx, |input, cx| input.set_value(words, window, cx));
        self.go(Step::Application, window, cx);
    }

    pub(super) fn find_samples(&mut self, board: String, cx: &mut Context<Self>) {
        self.samples = None;
        let folder = self.parent.clone().unwrap_or_default();
        let search = cx.background_spawn(async move { sdk_samples::find(&folder, &board, "") });
        self.sample_search = Some(cx.spawn(async move |this, cx| {
            let found = search.await;
            this.update(cx, |this, cx| {
                this.samples = Some(found);
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn sample_list(&self, cx: &Context<Self>) -> Div {
        let Some(samples) = &self.samples else {
            return v_flex().pt_3().child(busy("Looking for more examples", cx));
        };
        if samples.is_empty() {
            let is_new = self.board.as_ref().is_some_and(|board| board.to_install);
            let hint = "More examples come with the SDK, which the last page installs.";
            return v_flex().when(is_new, |page| page.pt_3().child(muted(hint, cx)));
        }
        let found = fitting(samples, &self.sample_query.read(cx).value());
        let count = match found.len() {
            0 => "No example fits. Try fewer letters.".into(),
            count if count > MOST_SHOWN => {
                format!("{MOST_SHOWN} of {count} examples. Type to find others.")
            }
            1 => "1 example".into(),
            count => format!("{count} examples"),
        };
        v_flex()
            .pt_3()
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Or begin with an example"),
            )
            .child(Input::new(&self.sample_query).cleanable(true))
            .child(div().py_1().child(muted(count, cx)))
            .children(
                found
                    .into_iter()
                    .take(MOST_SHOWN)
                    .map(|one| self.line(one, cx)),
            )
    }

    fn line(&self, sample: &Sample, cx: &Context<Self>) -> Stateful<Div> {
        let (view, own) = (cx.entity(), sample.clone());
        let version = tools::zephyr_name(&sample.version);
        let origin = match sample.knows_board {
            true => format!("Made for this board · {version}"),
            false => format!("Does not name this board · {version}"),
        };
        // Such as `central`, which three folders have.
        let mut all = self.samples.iter().flatten();
        let has_twin = all.any(|one| one.name == sample.name && one.id != sample.id);
        let origin = match has_twin || sample.description.is_empty() {
            true => format!("{}\n{origin}", sample.id),
            false => origin,
        };
        let about = match sample.description.is_empty() {
            true => origin,
            false => format!("{}\n{origin}", sample.description),
        };
        option(
            SharedString::from(sample.id.clone()),
            sample.name.clone(),
            Some(about.into()),
            self.sample.as_ref() == Some(sample),
            move |_, cx| {
                view.update(cx, |this, cx| {
                    this.sample = Some(own.clone());
                    cx.notify();
                });
            },
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Sample, fitting};

    #[test]
    fn finds_an_example_by_words() {
        let sample = |name: &str, description: &str| Sample {
            id: format!("zephyr/samples/{name}"),
            name: name.into(),
            description: description.into(),
            version: "zephyr-4.5.1".into(),
            knows_board: true,
            folder: "/none".into(),
        };
        let all = [sample("uart", "Sends over Bluetooth"), sample("light", "")];
        let names = |words| {
            fitting(&all, words)
                .iter()
                .map(|one| one.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("bluetooth UART"), ["uart"]);
        assert_eq!(names(""), ["uart", "light"]);
        assert!(names("light uart").is_empty());
    }
}
