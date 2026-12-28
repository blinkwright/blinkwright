//! Finds the connected board, for a new project and for the settings of one.
//! Reads only, and needs no project.

use std::time::Duration;

use client::FoundTarget;
use gpui_kit::{
    assets::IconName as Symbol,
    component::{Disableable as _, Icon, button::Button, v_flex},
    *,
};

use crate::{
    preferences::controls::{muted, option},
    question::{Tone, note},
    targets::{Entry, List},
};

/// How often it looks whether a probe was plugged in.
const LOOK: Duration = Duration::from_secs(2);

/// The user or the search chose this one.
pub struct Picked(pub FoundTarget);

pub struct Finder {
    has_probe: bool,
    searching: Option<Task<()>>,
    /// `None` before the first search.
    result: Option<Result<Vec<FoundTarget>, String>>,
    picked: String,
    /// Whether the only board is taken without a second click.
    takes_only: bool,
    _look: Task<()>,
}

impl EventEmitter<Picked> for Finder {}

impl Finder {
    pub fn new(takes_only: bool, cx: &mut Context<Self>) -> Self {
        Self {
            has_probe: false,
            searching: None,
            result: None,
            picked: String::new(),
            takes_only,
            _look: cx.spawn(async move |this, cx| {
                // Tests must not depend on what is connected.
                while !cfg!(test) {
                    let look = cx.background_spawn(async { client::has_probe() });
                    let has_probe = look.await;
                    let known = this.update(cx, |this, cx| {
                        if this.has_probe != has_probe {
                            this.has_probe = has_probe;
                            cx.notify();
                        }
                    });
                    if known.is_err() {
                        break;
                    }
                    cx.background_executor().timer(LOOK).await;
                }
            }),
        }
    }

    pub fn has_probe(&self) -> bool {
        self.has_probe
    }

    pub fn search(&mut self, cx: &mut Context<Self>) {
        if self.searching.is_some() {
            return;
        }
        self.result = None;
        self.picked.clear();
        let find = cx.background_spawn(async { client::find_targets() });
        self.searching = Some(cx.spawn(async move |this, cx| {
            let result = find.await;
            this.update(cx, |this, cx| this.show(result, cx)).ok();
        }));
        cx.notify();
    }

    pub fn show(&mut self, result: Result<Vec<FoundTarget>, String>, cx: &mut Context<Self>) {
        self.searching = None;
        let known = result.iter().flatten().filter(|one| one.is_known());
        let known: Vec<_> = known.cloned().collect();
        self.result = Some(result);
        if let ([only], true) = (&known[..], self.takes_only) {
            self.pick(only.clone(), cx);
        }
        cx.notify();
    }

    pub(crate) fn pick(&mut self, target: FoundTarget, cx: &mut Context<Self>) {
        self.picked.clone_from(&target.probe);
        cx.emit(Picked(target));
        cx.notify();
    }

    /// The probe of the picked board, if a project must name it because several
    /// are connected.
    pub fn probe_to_name(&self) -> Option<&str> {
        let several = matches!(&self.result, Some(Ok(found)) if found.len() > 1);
        (several && !self.picked.is_empty()).then_some(&self.picked)
    }

    pub fn button(this: &Entity<Self>, cx: &App) -> Button {
        let searching = this.read(cx).searching.is_some();
        let view = this.clone();
        Button::new("find-target")
            .icon(Icon::new(Symbol::CircuitBoard))
            .label(match searching {
                true => "Looking",
                false => "Find the connected board",
            })
            .tooltip(
                "Asks each debug probe which chip it is connected to. The program on it goes on",
            )
            .loading_icon(Symbol::Hourglass)
            .loading(searching)
            .disabled(searching)
            .on_click(move |_, _, cx| view.update(cx, |this, cx| this.search(cx)))
    }

    /// What was found, below the button.
    pub fn results(this: &Entity<Self>, cx: &App) -> Option<Div> {
        let own = this.read(cx);
        let found = match own.result.as_ref()? {
            Ok(found) => found,
            Err(why) => {
                let headline = "The debug probes cannot be read";
                return Some(v_flex().child(note(Tone::Warning, headline, why.clone(), cx)));
            }
        };
        if found.is_empty() {
            return Some(v_flex().child(note(
                Tone::Warning,
                "No board is connected",
                "Connect it with its USB cable. An older board may need a debug probe between",
                cx,
            )));
        }
        let (known, others): (Vec<_>, Vec<_>) = found.iter().partition(|one| one.is_known());
        let rows = known.into_iter().enumerate().map(|(index, target)| {
            let (view, picked) = (this.clone(), target.clone());
            option(
                ("found-target", index),
                target.name().to_owned(),
                Some(about(target).into()),
                own.picked == target.probe,
                move |_, cx| view.update(cx, |this, cx| this.pick(picked.clone(), cx)),
                cx,
            )
        });
        let others = others.into_iter().map(|one| {
            let why = match one.problem.as_str() {
                "" => "Its chip is not known here. Choose it in the list",
                why => why,
            };
            muted(format!("{}: {why}", one.probe_name), cx).px_3()
        });
        Some(v_flex().gap_1().children(rows).children(others))
    }

    #[cfg(feature = "measure")]
    pub fn is_done(&self) -> bool {
        self.result.is_some()
    }
}

fn about(target: &FoundTarget) -> String {
    let facts = [&target.chip, &target.core, &target.probe_name];
    let facts = facts.into_iter().filter(|fact| !fact.is_empty());
    let facts: Vec<_> = facts
        .map(String::as_str)
        .filter(|fact| *fact != target.name())
        .collect();
    match target.board.is_empty() && target.chip.is_empty() {
        // The list below then shows all that it can be.
        true => format!("{} · Choose the exact one below", facts.join(" · ")),
        false => facts.join(" · "),
    }
}

/// The key of the entry for exactly this target, if the list has one that the
/// user wants to see.
pub fn entry<T: 'static>(
    list: &List<T>,
    target: &FoundTarget,
    keep: impl Fn(&Entry<T>) -> bool,
) -> Option<String> {
    let names = [&target.board, &target.chip];
    let names = names.into_iter().filter(|name| !name.is_empty());
    let mut known = names.filter_map(|name| list.get(&name.to_lowercase()));
    let known = known.find(|entry| keep(entry));
    let known = known.map(|entry| entry.key.clone());
    known.or_else(|| zephyr_board(list, &target.board, keep))
}

/// Zephyr writes `nucleo_f401re/stm32f401xe` for `NUCLEO-F401RE`.
fn zephyr_board<T: 'static>(
    list: &List<T>,
    board: &str,
    keep: impl Fn(&Entry<T>) -> bool,
) -> Option<String> {
    let plain = |name: &str| -> String {
        let letters = name.chars().filter(|c| c.is_alphanumeric());
        letters.collect::<String>().to_lowercase()
    };
    let wanted = plain(board);
    let is_it = |key: &str| plain(key.split('/').next().unwrap_or(key)) == wanted;
    let mut all = list.all().filter(|entry| is_it(&entry.key) && keep(entry));
    let first = all.next().filter(|_| !wanted.is_empty())?;
    // Several variants are a choice for the user.
    all.next().is_none().then(|| first.key.clone())
}

/// What to search for, so that the list is not empty: the exact name, or the
/// longest beginning that something has. `None` if `keep` leaves nothing.
pub fn query<T: 'static>(
    list: &mut List<T>,
    target: &FoundTarget,
    keep: impl Fn(&Entry<T>) -> bool,
) -> Option<String> {
    const SHORTEST: usize = 6;
    let device = target.device.split(['/', ' ', 'x']).next();
    for name in [&target.search, &target.chip, device.unwrap_or_default()] {
        let mut name = name.to_owned();
        while name.len() >= SHORTEST {
            list.filter(&name, &keep);
            if list.len() > 0 {
                return Some(name);
            }
            name.pop();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{entry, query};
    use crate::targets::{Entry, List};
    use client::FoundTarget;

    fn list(names: &[&str]) -> List<()> {
        let mut list = List::default();
        let one = |name: &&str| Entry::new((), (*name).into(), String::new(), "", "");
        list.set(names.iter().map(one).collect());
        list
    }

    fn f401() -> FoundTarget {
        FoundTarget {
            board: "NUCLEO-F401RE".into(),
            chip: "STM32F401RE".into(),
            device: "STM32F401xD/E".into(),
            search: "NUCLEO-F401RE".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_found_board_has_another_name_in_each_list() {
        let names = |names: &[&str]| entry(&list(names), &f401(), |_| true);
        assert_eq!(
            names(&["NUCLEO-F401RE", "STM32F401RE"]).unwrap(),
            "nucleo-f401re"
        );
        assert_eq!(names(&["STM32F401RE"]).unwrap(), "stm32f401re");
        assert_eq!(
            names(&["nucleo_f401re/stm32f401xe"]).unwrap(),
            "nucleo_f401re/stm32f401xe"
        );
        assert_eq!(names(&["nucleo_f411re"]), None);
        assert_eq!(names(&["nucleo_f401re/a", "nucleo_f401re/b"]), None);
        assert_eq!(
            entry(&list(&["", "x"]), &FoundTarget::default(), |_| true),
            None
        );
    }

    #[test]
    fn a_search_for_a_family_always_shows_something() {
        let found = FoundTarget {
            device: "nRF54L15".into(),
            search: "nRF54L15".into(),
            ..Default::default()
        };
        assert_eq!(
            query(&mut list(&["nRF54L15_M33"]), &found, |_| true).unwrap(),
            "nRF54L15"
        );
        assert_eq!(
            query(&mut list(&["nRF54L10_M33"]), &found, |_| true).unwrap(),
            "nRF54L1"
        );
        assert_eq!(
            query(&mut list(&["STM32F401RE"]), &f401(), |_| true).unwrap(),
            "STM32F401RE"
        );
    }
}
