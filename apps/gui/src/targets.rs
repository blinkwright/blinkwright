//! A long list of chips and boards: the manufacturers at the left, and the
//! chosen one's families at the right. A new project and the settings of a
//! project show the same list.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use gpui_kit::{
    component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, tooltip::Tooltip, v_flex},
    prelude::FluentBuilder as _,
    *,
};

use crate::preferences::controls::muted;

/// All rows are equally high, so that thousands of them scroll quickly.
const ROW: Pixels = px(44.);
const OTHER: &str = "Other";

/// What the projects for a target are built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Framework {
    Hal,
    Zephyr,
    EspIdf,
    Pico,
    BareMetal,
}

impl Framework {
    pub const ALL: [Self; 5] = [
        Self::Hal,
        Self::Zephyr,
        Self::EspIdf,
        Self::Pico,
        Self::BareMetal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hal => "STM32 HAL",
            Self::Zephyr => "Zephyr",
            Self::EspIdf => "ESP-IDF",
            Self::Pico => "Pico SDK",
            Self::BareMetal => "Bare metal",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Hal => "ST's own drivers, without an operating system",
            Self::Zephyr => "An operating system with drivers for boards of many manufacturers",
            Self::EspIdf => "Espressif's drivers and operating system for the ESP32",
            Self::Pico => "The drivers of Raspberry Pi for its own chips",
            Self::BareMetal => "Only your code and the registers of the chip",
        }
    }

    fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::Hal => theme.blue,
            Self::Zephyr => theme.chart_2,
            Self::EspIdf => theme.chart_3,
            Self::Pico => theme.chart_1,
            Self::BareMetal => theme.muted_foreground,
        }
    }

    fn label(self, cx: &App) -> Div {
        let color = self.color(cx);
        div()
            .flex_none()
            .px(px(6.))
            .rounded(px(4.))
            .bg(color.opacity(0.14))
            .text_xs()
            .text_color(color)
            .child(self.name())
    }
}

type Choose<T> = dyn Fn(&Entry<T>, &mut Window, &mut App);
type ChooseMaker = dyn Fn(Option<SharedString>, &mut Window, &mut App);

#[derive(Clone)]
pub struct Entry<T> {
    pub item: T,
    /// The same in all sources, in small letters.
    pub key: String,
    pub name: SharedString,
    pub about: SharedString,
    pub maker: SharedString,
    pub family: SharedString,
    /// Lower ones stand first in their family.
    pub rank: u8,
    /// Families with more of it stand first, such as those on many boards.
    pub weight: u32,
    /// Shown as coloured labels. Empty if the list is for a project that exists.
    pub frameworks: Vec<Framework>,
    /// What the search looks through, in small letters.
    text: String,
}

impl<T> Entry<T> {
    pub fn new(item: T, name: String, about: String, maker: &str, family: &str) -> Self {
        let text = format!("{name} {about} {maker} {family}").to_lowercase();
        Self {
            item,
            key: name.to_lowercase(),
            name: name.into(),
            about: about.into(),
            maker: if maker.is_empty() { OTHER } else { maker }
                .to_owned()
                .into(),
            family: family.to_owned().into(),
            rank: 0,
            weight: 0,
            frameworks: Vec::new(),
            text,
        }
    }

    pub fn keyed(mut self, key: &str) -> Self {
        self.key = key.to_lowercase();
        self
    }

    pub fn ranked(mut self, rank: u8) -> Self {
        self.rank = rank;
        self
    }

    pub fn weighing(mut self, weight: u32) -> Self {
        self.weight = weight;
        self
    }

    pub fn on(mut self, framework: Framework) -> Self {
        self.add(framework);
        self
    }

    /// The search finds it by this name too.
    fn add(&mut self, framework: Framework) {
        if !self.frameworks.contains(&framework) {
            self.frameworks.push(framework);
            self.frameworks.sort();
            self.text.push(' ');
            self.text.push_str(&framework.name().to_lowercase());
        }
    }

    /// Further words that lead to it.
    pub fn also(mut self, words: &str) -> Self {
        self.text.push(' ');
        self.text.push_str(&words.to_lowercase());
        self
    }

    fn fits(&self, words: &[&str]) -> bool {
        words.iter().all(|word| self.text.contains(word))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    /// Above entries that are offered first.
    Title(&'static str),
    /// Names the family of the entry that follows.
    Family(usize),
    Entry(usize),
}

/// Where somebody reads in the list.
pub struct Place {
    key: String,
    /// What is offered first stands in its family again.
    twins: usize,
    above: Pixels,
}

pub struct List<T> {
    entries: Rc<Vec<Entry<T>>>,
    rows: Rc<Vec<Row>>,
    makers: Vec<(SharedString, usize)>,
    /// `None` shows all.
    maker: Option<SharedString>,
    found: usize,
    /// Keys that stand above all others, until somebody searches.
    first: Vec<(&'static str, Vec<String>)>,
    scroll: UniformListScrollHandle,
}

/// Those that most people look for, then the others by name.
fn place(maker: &str) -> (usize, String) {
    let first = tools::FIRST_MAKERS.iter().position(|one| *one == maker);
    let last = if [OTHER, tools::GENERIC_MAKER].contains(&maker) {
        9
    } else {
        8
    };
    (first.unwrap_or(last), maker.to_lowercase())
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self {
            entries: Rc::default(),
            rows: Rc::default(),
            makers: Vec::new(),
            maker: None,
            found: 0,
            first: Vec::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }
}

impl<T: 'static> List<T> {
    /// Of two entries with the same key the first one stays, for all frameworks.
    pub fn sorted(entries: Vec<Entry<T>>) -> Vec<Entry<T>> {
        let mut frameworks = HashMap::<_, BTreeSet<_>>::new();
        for entry in &entries {
            let all = frameworks.entry(entry.key.clone()).or_default();
            all.extend(entry.frameworks.iter().copied());
        }
        let mut entries = entries;
        entries.retain_mut(|entry| match frameworks.remove(&entry.key) {
            Some(all) => {
                for framework in all {
                    entry.add(framework);
                }
                true
            }
            None => false,
        });
        let mut weights = HashMap::<_, u32>::new();
        for entry in &entries {
            let family = (entry.maker.clone(), entry.family.clone());
            *weights.entry(family).or_default() += entry.weight;
        }
        entries.sort_by_cached_key(|entry| {
            let family = (entry.maker.clone(), entry.family.clone());
            let weight = Reverse(weights[&family]);
            let own = (entry.rank, entry.key.clone());
            (place(&entry.maker), weight, entry.family.to_string(), own)
        });
        entries
    }

    /// Takes what [`List::sorted`] returned. [`List::filter`] has to follow.
    pub fn set(&mut self, entries: Vec<Entry<T>>) {
        self.entries = Rc::new(entries);
    }

    /// Shows these above all others. [`List::filter`] has to follow.
    pub fn offer(&mut self, first: Vec<(&'static str, Vec<String>)>) {
        self.first = first;
    }

    /// The titles and entries at the top, of those that the filters leave.
    fn offered(&self, keep: impl Fn(&Entry<T>) -> bool) -> Vec<Row> {
        let mut rows = Vec::new();
        for (title, keys) in &self.first {
            let places = keys.iter().filter_map(|key| self.place_of(key));
            let kept = places.filter(|index| keep(&self.entries[*index]));
            let kept: Vec<_> = kept.map(Row::Entry).collect();
            if !kept.is_empty() {
                rows.push(Row::Title(title));
                rows.extend(kept);
            }
        }
        rows
    }

    fn place_of(&self, key: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.key == key)
    }

    /// What stands at the upper edge, if somebody has scrolled.
    pub fn place(&self) -> Option<Place> {
        let above = -self.scroll.0.borrow().base_handle.offset().y;
        if above <= px(0.) {
            return None;
        }
        let first = (above / ROW) as usize;
        let mut rows = self.rows.iter().enumerate().skip(first);
        let (row, key) = rows.find_map(|(row, _)| Some((row, self.key_in(row)?)))?;
        let twins = (0..row).filter(|row| self.key_in(*row) == Some(key));
        Some(Place {
            key: key.to_owned(),
            twins: twins.count(),
            above: above - ROW * row as f32,
        })
    }

    /// Keeps the same line there after the list has become longer, or somebody
    /// would click on another one than they see.
    pub fn go_to(&self, place: &Place) {
        let is_it = |row: &usize| self.key_in(*row) == Some(&place.key);
        let rows: Vec<_> = (0..self.rows.len()).filter(is_it).collect();
        if let Some(row) = rows.get(place.twins).or(rows.last()) {
            let handle = &self.scroll.0.borrow().base_handle;
            let above = (ROW * *row as f32 + place.above).max(px(0.));
            handle.set_offset(point(handle.offset().x, -above));
        }
    }

    fn key_in(&self, row: usize) -> Option<&str> {
        match self.rows.get(row)? {
            Row::Entry(index) => Some(&self.entries[*index].key),
            Row::Family(_) | Row::Title(_) => None,
        }
    }

    pub fn choose_maker(&mut self, maker: Option<SharedString>) {
        self.maker = maker;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn filter(&mut self, query: &str, keep: impl Fn(&Entry<T>) -> bool) {
        let query = query.trim().to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        let fits = |entry: &Entry<T>| entry.fits(&words) && keep(entry);
        let entries = self.entries.iter().enumerate();
        let mut found: Vec<_> = entries.filter(|(_, entry)| fits(entry)).collect();
        let mut makers = BTreeMap::new();
        for (_, entry) in &found {
            let count = makers.entry(place(&entry.maker));
            count.or_insert((entry.maker.clone(), 0)).1 += 1;
        }
        self.makers = makers.into_values().collect();
        // A search can lead to another manufacturer than the chosen one.
        if let Some(maker) = self.shown_maker() {
            found.retain(|(_, entry)| entry.maker == maker);
        }
        self.found = found.len();
        // Who types a whole name wants only this one.
        let exact = |entry: &Entry<T>| !query.is_empty() && entry.key == query;
        let mut rows: Vec<_> = found
            .iter()
            .filter(|(_, entry)| exact(entry))
            .map(|(index, _)| Row::Entry(*index))
            .collect();
        if query.is_empty() && self.maker.is_none() {
            rows = self.offered(&keep);
        }
        let mut last = None;
        for (index, entry) in found.iter().filter(|(_, entry)| !exact(entry)) {
            let family = (&entry.maker, &entry.family);
            if last != Some(family) {
                rows.push(Row::Family(*index));
                last = Some(family);
            }
            rows.push(Row::Entry(*index));
        }
        self.rows = Rc::new(rows);
    }

    fn shown_maker(&self) -> Option<SharedString> {
        let chosen = self.maker.as_ref()?;
        let is_there = self.makers.iter().any(|(maker, _)| maker == chosen);
        is_there.then(|| chosen.clone())
    }

    pub fn len(&self) -> usize {
        self.found
    }

    /// The only entry that is left, or the one with exactly this name. A search
    /// for a chip also shows the boards with it.
    pub fn only(&self, query: &str) -> Option<&Entry<T>> {
        let query = query.trim();
        let exact = |entry: &&Entry<T>| entry.name.eq_ignore_ascii_case(query);
        let only = self.shown().next().filter(|_| self.found == 1);
        only.or_else(|| self.shown().find(exact))
    }

    pub fn shown(&self) -> impl Iterator<Item = &Entry<T>> {
        self.rows.iter().filter_map(|row| match row {
            Row::Entry(index) => self.entries.get(*index),
            Row::Family(_) | Row::Title(_) => None,
        })
    }

    pub fn all(&self) -> impl Iterator<Item = &Entry<T>> {
        self.entries.iter()
    }

    pub fn get(&self, key: &str) -> Option<&Entry<T>> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// Brings the chosen one into view.
    pub fn reveal(&self, key: &str) {
        let is_it = |row: &Row| matches!(row, Row::Entry(i) if self.entries[*i].key == key);
        if let Some(index) = self.rows.iter().position(is_it) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
    }

    /// `chosen` is a key.
    pub fn view(
        &self,
        chosen: &str,
        on_maker: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
        on_choose: impl Fn(&Entry<T>, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Div {
        h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .gap_3()
            .child(self.makers(Rc::new(on_maker), cx))
            .child(self.rows(chosen.to_lowercase(), Rc::new(on_choose), cx))
    }

    fn makers(&self, choose: Rc<ChooseMaker>, cx: &App) -> Stateful<Div> {
        let shown = self.shown_maker();
        let all = self.makers.iter().map(|(_, count)| count).sum();
        let lines = std::iter::once((None, all)).chain(
            self.makers
                .iter()
                .map(|(maker, count)| (Some(maker.clone()), *count)),
        );
        let (accent, primary) = (cx.theme().sidebar_accent, cx.theme().primary);
        v_flex()
            .id("makers")
            .w(px(192.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(cx.theme().border)
            .pr_2()
            .children(lines.enumerate().map(|(index, (maker, count))| {
                let is_chosen = maker == shown;
                let choose = choose.clone();
                let name = maker.clone().unwrap_or("All manufacturers".into());
                h_flex()
                    .id(("maker", index))
                    .role(Role::RadioButton)
                    .aria_label(name.clone())
                    .aria_toggled(is_chosen.into())
                    .flex_none()
                    .h(px(28.))
                    .px_2()
                    .gap_2()
                    .rounded(px(6.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .hover(|line| line.bg(accent))
                    .when(is_chosen, |line| {
                        line.bg(primary.opacity(0.12))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .child(div().flex_1().truncate().child(name))
                    .child(muted(count.to_string(), cx).flex_none())
                    .on_click(move |_, window, cx| choose(maker.clone(), window, cx))
            }))
    }

    fn rows(&self, chosen: String, choose: Rc<Choose<T>>, cx: &App) -> Div {
        let (entries, rows) = (self.entries.clone(), self.rows.clone());
        let names_maker = self.shown_maker().is_none();
        let list = uniform_list("targets", rows.len(), move |range, _, cx| {
            range
                .map(|row| match rows[row] {
                    Row::Title(title) => heading(title.into(), cx),
                    Row::Family(index) => family(&entries[index], names_maker, cx),
                    Row::Entry(index) => {
                        let is_chosen = entries[index].key == chosen;
                        let (entries, choose) = (entries.clone(), choose.clone());
                        let line = line(row, &entries[index], is_chosen, cx);
                        line.on_click(move |_, window, cx| choose(&entries[index], window, cx))
                            .into_any_element()
                    }
                })
                .collect::<Vec<_>>()
        });
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(self.found == 0, |list| {
                list.child(muted("Nothing found. Try fewer letters.", cx).p_2())
            })
            .child(list.flex_1().track_scroll(&self.scroll))
    }
}

fn family<T>(entry: &Entry<T>, names_maker: bool, cx: &App) -> AnyElement {
    let name = match (names_maker, entry.family.is_empty()) {
        (_, true) => entry.maker.to_string(),
        (true, false) => format!("{} · {}", entry.maker, entry.family),
        (false, false) => entry.family.to_string(),
    };
    heading(name.into(), cx)
}

fn heading(name: SharedString, cx: &App) -> AnyElement {
    h_flex()
        .h(ROW)
        .items_end()
        .px_3()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(name)
        .into_any_element()
}

fn line<T>(row: usize, entry: &Entry<T>, is_chosen: bool, cx: &App) -> Stateful<Div> {
    let (hover, primary) = (cx.theme().sidebar_accent, cx.theme().primary);
    let about = entry.about.clone();
    h_flex()
        .id(("target", row))
        .role(Role::RadioButton)
        .aria_label(entry.name.clone())
        .aria_description(about.clone())
        .aria_toggled(is_chosen.into())
        .w_full()
        .h(ROW)
        .px_3()
        .gap_3()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|line| line.bg(hover))
        .when(is_chosen, |line| line.bg(primary.opacity(0.12)))
        .child(div().flex_none().size(px(16.)).when(is_chosen, |mark| {
            mark.child(Icon::new(IconName::Check).small().text_color(primary))
        }))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_sm()
                .child(div().truncate().child(entry.name.clone()))
                .when(!about.is_empty(), |text| {
                    text.child(muted(about.clone(), cx).truncate())
                }),
        )
        .children(entry.frameworks.iter().map(|one| one.label(cx)))
        // Names of catalogs and their versions do not fit into a line.
        .when(about.len() > 60, |line| {
            line.tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
        })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px};

    use super::{Entry, List, ROW, Row};

    fn list() -> List<u8> {
        let entry = |name: &str, about: &str, maker: &str| {
            let family = tools::family(name);
            Entry::new(0, name.into(), about.into(), maker, &family)
        };
        let entries = vec![
            entry("LPC1768", "", "NXP"),
            entry("STM32F407VG", "", "STMicroelectronics"),
            entry("nRF54L15_M33", "", "Nordic Semiconductor"),
            entry("nRF52840_xxAA", "", "Nordic Semiconductor"),
            entry("nRF52840 DK", "nrf52840dk/nrf52840", "Nordic Semiconductor").ranked(1),
            entry("NRF52840_XXAA", "a second one", "Nordic Semiconductor"),
            entry("Cortex-M4", "", tools::GENERIC_MAKER),
        ];
        let mut list = List::default();
        list.set(List::sorted(entries));
        list
    }

    fn names(list: &List<u8>) -> Vec<&str> {
        list.shown().map(|entry| entry.name.as_ref()).collect()
    }

    #[test]
    fn puts_manufacturers_and_families_in_order() {
        let mut list = list();
        list.filter("", |_| true);
        let makers: Vec<_> = list.makers.iter().map(|(m, n)| (m.as_ref(), *n)).collect();
        assert_eq!(
            makers,
            [
                ("Nordic Semiconductor", 3),
                ("STMicroelectronics", 1),
                ("NXP", 1),
                (tools::GENERIC_MAKER, 1)
            ]
        );
        assert_eq!(names(&list)[..2], ["nRF52840_xxAA", "nRF52840 DK"]);
        assert_eq!(list.rows[0], Row::Family(0));
        list.choose_maker(Some("NXP".into()));
        list.filter("", |_| true);
        assert_eq!(names(&list), ["LPC1768"]);
    }

    #[test]
    fn a_longer_list_keeps_the_line_that_is_read() {
        let mut list = list();
        list.offer(vec![("First", vec!["lpc1768".into()])]);
        list.filter("", |_| true);
        assert!(list.place().is_none(), "nobody has scrolled");
        let at = |list: &List<u8>, name: &str| {
            let is_it = |row: &usize| list.key_in(*row) == Some(name);
            (0..list.rows.len()).filter(is_it).collect::<Vec<_>>()
        };
        let scroll = |list: &List<u8>, row: usize| {
            let above = ROW * row as f32 + px(7.);
            let handle = &list.scroll.0.borrow().base_handle;
            handle.set_offset(point(px(0.), -above));
        };
        let seen = |list: &List<u8>| -list.scroll.0.borrow().base_handle.offset().y;
        for twin in [0, 1] {
            let mut list = self::list();
            list.offer(vec![("First", vec!["lpc1768".into()])]);
            list.filter("", |_| true);
            let before = at(&list, "lpc1768")[twin];
            scroll(&list, before);
            let place = list.place().unwrap();
            let new = Entry::new(
                0,
                "nRF52811".into(),
                String::new(),
                "Nordic Semiconductor",
                "",
            );
            let mut entries: Vec<_> = list.all().cloned().collect();
            entries.push(new);
            list.set(List::sorted(entries));
            list.offer(vec![
                ("Lately", vec!["nrf52811".into()]),
                ("First", vec!["lpc1768".into()]),
            ]);
            list.filter("", |_| true);
            list.go_to(&place);
            let after = at(&list, "lpc1768")[twin];
            assert!(after > before);
            assert_eq!(seen(&list), ROW * after as f32 + px(7.));
        }
    }

    #[test]
    fn a_search_leaves_the_chosen_manufacturer_if_it_has_nothing() {
        let mut list = list();
        list.choose_maker(Some("NXP".into()));
        list.filter("f407", |_| true);
        assert_eq!(list.only("").unwrap().name, "STM32F407VG");
        list.filter("nordic 840", |_| true);
        assert_eq!(list.len(), 2);
        list.filter("nrf52840 dk", |_| true);
        assert_eq!(list.rows[..], [Row::Entry(1)]);
        list.filter("", |_| false);
        assert!(names(&list).is_empty() && list.only("").is_none());
    }
}
