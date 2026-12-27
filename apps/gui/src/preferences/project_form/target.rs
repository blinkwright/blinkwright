//! The chip or the board of a project, from the same list as for a new one.

use super::*;
use crate::busy::busy;
use crate::{
    finder,
    targets::{Entry, List},
};

/// Short names are part of too many others.
const SHORTEST_NAME: usize = 4;

fn chip_entries(chips: &[ChipEntry], system: System) -> Vec<Entry<()>> {
    let builds =
        |chip: &&ChipEntry| system != System::EspIdf || project::esp_family_name(&chip.name);
    let entry = |chip: &ChipEntry| {
        let probes = match chip.probes.is_empty() {
            true => "No debugging yet".to_owned(),
            false => chip.probes.join(", "),
        };
        let about = format!("{probes} · {}", chip.description(""));
        let (maker, family) = (&chip.manufacturer, &chip.family);
        Entry::new((), chip.name.clone(), about, maker, family)
    };
    List::sorted(chips.iter().filter(builds).map(entry).collect())
}

fn board_entries(boards: &[BoardEntry]) -> Vec<Entry<()>> {
    let entry = |board: &BoardEntry| {
        let (maker, family) = (&board.manufacturer, &board.family);
        Entry::new((), board.id.clone(), board.name.clone(), maker, family)
    };
    List::sorted(boards.iter().map(entry).collect())
}

/// A name that no list has can still be right.
fn own_name(typed: &str, is_board: bool) -> Option<String> {
    let is_name = typed.len() >= SHORTEST_NAME && !typed.contains(char::is_whitespace);
    if !is_name || is_board {
        return is_name.then(|| typed.to_owned());
    }
    // Other manufacturers also use small letters: nRF52840_xxAA.
    let upper = typed.to_uppercase();
    let one_case = upper.starts_with("STM32") || upper.starts_with("ESP32");
    let name = if one_case { upper } else { typed.to_owned() };
    name.contains(|c: char| c.is_ascii_digit()).then_some(name)
}

impl ProjectForm {
    /// Sorts what the engine told on another thread, since there are thousands.
    pub(super) fn arrange(&mut self, cx: &mut Context<Self>) {
        let system = self.system;
        let work = match (&mut self.chips, &mut self.boards) {
            (Loading::Done(chips), _) if !chips.is_empty() => {
                let chips = std::mem::take(chips);
                cx.background_spawn(async move { chip_entries(&chips, system) })
            }
            (_, Loading::Done(boards)) if !boards.is_empty() => {
                let boards = std::mem::take(boards);
                cx.background_spawn(async move { board_entries(&boards) })
            }
            _ => return,
        };
        self.sorting = Some(cx.spawn(async move |this, cx| {
            let entries = work.await;
            this.update(cx, |this, cx| {
                this.sorting = None;
                this.list.set(entries);
                this.show_chosen(cx);
            })
            .ok();
        }));
    }

    /// The name in the project file, or what its other files tell.
    fn wanted(&self, cx: &App) -> String {
        let target = &self.project.read(cx).get().target;
        let chosen = match self.system.has_boards() {
            true => &target.board,
            false => &target.chip,
        };
        match chosen.is_empty() {
            true => self.suggestion.clone().unwrap_or_default(),
            false => chosen.clone(),
        }
    }

    /// Starts at the manufacturer of the chosen one.
    fn show_chosen(&mut self, cx: &mut Context<Self>) {
        let wanted = self.wanted(cx);
        let key = wanted.to_lowercase();
        let known = self.list.get(&key).map(|entry| entry.maker.clone());
        let maker = known.or_else(|| tools::maker_of(&wanted).map(Into::into));
        self.list.choose_maker(maker);
        self.filter(cx);
        self.list.reveal(&key);
    }

    pub(super) fn filter(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value();
        self.list.filter(&typed, |_| true);
        cx.notify();
    }

    /// Chooses the connected board, or shows all that it can be.
    pub(super) fn show_connected(
        &mut self,
        target: &client::FoundTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list.choose_maker(None);
        let query = finder::query(&mut self.list, target, |_| true);
        let query = query.unwrap_or_else(|| target.search.clone());
        self.search
            .update(cx, |input, cx| input.set_value(query, window, cx));
        self.filter(cx);
        let key = finder::entry(&self.list, target, |_| true);
        if let Some(entry) = key.and_then(|key| self.list.get(&key)) {
            self.choose(&entry.name, cx);
            self.list.reveal(&entry.key);
        }
    }

    fn choose(&self, name: &str, cx: &mut App) {
        let (name, is_board) = (name.to_owned(), self.system.has_boards());
        self.project.update(cx, |file, cx| {
            file.change(
                |project| {
                    if is_board {
                        project.target.board = name;
                        // A chip that was chosen before can be another one.
                        project.target.chip.clear();
                    } else {
                        project.target.chip = name;
                    }
                },
                cx,
            );
        });
    }

    fn target_option(
        &self,
        id: &'static str,
        name: &str,
        about: impl Into<SharedString>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let chosen = name.eq_ignore_ascii_case(&self.chosen(cx));
        let (view, own) = (cx.entity(), name.to_owned());
        option(
            id,
            name.to_owned(),
            Some(about.into()),
            chosen,
            move |_, cx| view.update(cx, |this, cx| this.choose(&own, cx)),
            cx,
        )
    }

    fn misses_version(&self, cx: &App) -> bool {
        let sdks = self.sdks.as_ref();
        sdks.is_some_and(|sdks| sdks.read(cx).misses_version())
    }

    fn chosen(&self, cx: &App) -> String {
        let target = &self.project.read(cx).get().target;
        let is_board = self.system.has_boards();
        if is_board {
            &target.board
        } else {
            &target.chip
        }
        .clone()
    }

    /// What the files of the project tell, above the list.
    fn suggestions(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let chosen = self.chosen(cx);
        let mut lines = Vec::new();
        // The chosen name is often the same with more detail.
        let suggestion = self.suggestion.as_ref().filter(|suggestion| {
            chosen.len() <= suggestion.len() || !chosen.starts_with(suggestion.as_str())
        });
        let is_suggested = suggestion.is_some_and(|one| one.eq_ignore_ascii_case(&chosen));
        if !chosen.is_empty() && !is_suggested {
            let known = self.list.get(&chosen.to_lowercase());
            let about = match known {
                Some(entry) if !entry.about.is_empty() => format!("Chosen · {}", entry.about),
                _ => "Chosen".to_owned(),
            };
            lines.push(self.target_option("chosen", &chosen, about, cx));
        }
        let import = import_view::offers(&self.imports, self.project.read(cx)).then(|| {
            let (project, imports) = (self.project.clone(), self.imports.clone());
            option(
                "import-project",
                format!("Import from {}", import_view::tools(&imports)),
                Some("See first what is added to this folder".into()),
                false,
                move |window, cx| {
                    import_view::open(project.clone(), imports.clone(), window, cx);
                },
                cx,
            )
        });
        let suggested = suggestion.map(|chip| self.suggested(chip, cx));
        // A makefile is built as it is, so its import can wait.
        let is_make = |one: &project::import::Candidate| one.tool == project::import::Tool::Make;
        match self.imports.iter().all(is_make) {
            true => lines.extend(suggested.into_iter().chain(import)),
            false => lines.extend(import.into_iter().chain(suggested)),
        }
        lines
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect()
    }

    fn suggested(&self, chip: &str, cx: &Context<Self>) -> Stateful<Div> {
        let about = match &self.cube {
            Ok(Some(info)) if !self.project.read(cx).exists() => {
                if info.build_command.is_some() {
                    let (project, own) = (self.project.clone(), chip.to_owned());
                    return option(
                        "import-cube",
                        format!("Import {chip}"),
                        Some(info.file.clone().into()),
                        false,
                        move |_, cx| project.update(cx, |file, cx| file.import_cube(&own, cx)),
                        cx,
                    );
                }
                match self.imports.is_empty() {
                    true => "Generate CMake files in CubeMX to enable import.",
                    // Such as a makefile, which is built as it is.
                    false => "Found in the files of this project",
                }
            }
            _ => "Found in the files of this project",
        };
        self.target_option("suggested", chip, about, cx)
    }

    pub fn target(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_board = self.system.has_boards();
        let typed = self.search.read(cx).value().trim().to_owned();
        let own =
            own_name(&typed, is_board).filter(|name| self.list.get(&name.to_lowercase()).is_none());
        let failure = match (&self.chips, &self.boards) {
            (Loading::Failed(why), _) | (_, Loading::Failed(why)) => Some(why.clone()),
            _ => None,
        };
        let is_waiting = self.sorting.is_some()
            || match is_board {
                true => matches!(self.boards, Loading::Waiting),
                false => matches!(self.chips, Loading::Waiting),
            };
        let (view, other) = (cx.entity(), cx.entity());
        let list = self.list.view(
            &self.chosen(cx),
            move |maker, _, cx| {
                view.update(cx, |this, cx| {
                    this.list.choose_maker(maker);
                    this.filter(cx);
                });
            },
            move |entry, _, cx| other.update(cx, |this, cx| this.choose(&entry.name, cx)),
            cx,
        );
        v_flex()
            .size_full()
            .gap_2()
            .children(self.sdks.clone())
            .children(self.suggestions(cx))
            .children(self.cube.as_ref().err().map(|why| muted(why.clone(), cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.search).cleanable(true)),
                    )
                    .child(Finder::button(&self.finder, cx))
                    .when(self.system == System::Zephyr, |line| {
                        line.child(
                            editor(
                                "Create your own board",
                                Page::Target,
                                || Box::new(crate::CreateBoard),
                                &self.session,
                            )
                            .icon(crate::pages::Act::Add.icon()),
                        )
                    }),
            )
            .children(Finder::results(&self.finder, cx))
            .children(own.map(|name| {
                let about = "Use this name, although no list has it";
                self.target_option("own-name", &name, about, cx)
            }))
            .map(|page| match (failure, is_waiting) {
                // The version above already tells what to do.
                (Some(_), _) if self.misses_version(cx) => page,
                (Some(why), _) => page.child(question::note(
                    Tone::Warning,
                    "The list cannot be read. Type the exact name instead",
                    why,
                    cx,
                )),
                (None, true) => page.child(busy("Reading the lists", cx)),
                (None, false) => page.child(list),
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{chip_entries, own_name};
    use project::System;

    #[test]
    fn esp_idf_offers_only_what_it_builds_for() {
        let chips = ["STM32F407VG", "ESP32-C3", "nRF52840_xxAA"].map(|name| api::ChipEntry {
            name: name.into(),
            ..Default::default()
        });
        assert_eq!(chip_entries(&chips, System::Other).len(), 3);
        let found = chip_entries(&chips, System::EspIdf);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "ESP32-C3");
    }

    #[test]
    fn unknown_names_can_be_used() {
        let own = |typed: &str| own_name(typed, false);
        assert_eq!(own("stm32u5a9zj").as_deref(), Some("STM32U5A9ZJ"));
        assert_eq!(own("nRF54LM20").as_deref(), Some("nRF54LM20"));
        assert!(own("nordic").is_none() && own("f4").is_none());
        assert_eq!(own_name("my_board", true).as_deref(), Some("my_board"));
        assert!(own_name("my board", true).is_none());
    }
}
