//! The menus at the left and the options at the right.

use api::{Config, ConfigChange, ConfigEntry, ConfigKind};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        switch::Switch,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{ConfigView, Filter, MOST_ROWS, changes::concerns, key};
use crate::{debug::mono, preferences::controls::muted};

/// Words instead of the letters of Kconfig.
pub(super) fn spoken(value: &str) -> String {
    match value {
        "y" => "on".into(),
        "n" | "" => "off".into(),
        other => other.into(),
    }
}

/// `SHELL` can be switched on. `BT || WIFI` needs a decision.
fn is_name(condition: &str) -> bool {
    condition
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

impl ConfigView {
    pub(super) fn menus(&self, config: &Config, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut paths: Vec<&[String]> = Vec::new();
        for entry in &config.entries {
            for depth in 1..=entry.menu.len() {
                let path = &entry.menu[..depth];
                let above = &path[..depth - 1];
                if self.menu.starts_with(above) && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        let all = self.menu_item(&[], "All menus", cx);
        let items = paths.into_iter().map(|path| {
            let name = path.last().map_or("", |name| short(name));
            self.menu_item(path, name, cx)
        });
        let items: Vec<_> = items.collect();
        v_flex()
            .id("config-menus")
            .w(px(260.))
            .flex_none()
            .p_2()
            .gap(px(1.))
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll()
            .child(all)
            .children(items)
    }

    fn menu_item(&self, path: &[String], name: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let is_chosen = self.menu == path;
        let hover = cx.theme().sidebar_accent;
        let path = path.to_vec();
        div()
            .id(SharedString::from(format!("menu-{}", path.join("/"))))
            .flex_none()
            .py_1()
            .pr_2()
            .pl(px(8. + 14. * path.len().saturating_sub(1) as f32))
            .rounded(px(5.))
            .text_sm()
            .truncate()
            .cursor_pointer()
            .hover(|item| item.bg(hover))
            .when(is_chosen, |item| {
                item.bg(hover).font_weight(FontWeight::SEMIBOLD)
            })
            .child(name.to_owned())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.menu.clone_from(&path);
                this.open = None;
                cx.notify();
            }))
    }

    fn is_changed(&self, entry: &ConfigEntry) -> bool {
        self.changes.iter().any(|change| concerns(change, entry))
    }

    pub(super) fn rows(&self, config: &Config, cx: &mut Context<Self>) -> Stateful<Div> {
        let words = self.words(cx);
        let is_wanted = |entry: &&ConfigEntry| {
            let is_here = !words.is_empty() || entry.menu.starts_with(&self.menu);
            is_here
                && entry.matches(&words)
                && match self.filter {
                    Filter::All => true,
                    Filter::Own => entry.own || self.is_changed(entry),
                    Filter::Changed => self.is_changed(entry),
                }
        };
        let mut found: Vec<_> = config.entries.iter().filter(is_wanted).collect();
        if !words.is_empty() {
            found.sort_by_key(|entry| distance(entry, &words));
        }
        let mut list = v_flex()
            .id("config-rows")
            .flex_1()
            .min_w_0()
            .px_5()
            .pb_4()
            .overflow_y_scroll();
        let mut menu: Option<&[String]> = None;
        for entry in found.iter().take(MOST_ROWS) {
            if menu != Some(&entry.menu) {
                menu = Some(&entry.menu);
                list = list.child(headline(&entry.menu));
            }
            list = list.child(self.row(entry, cx));
        }
        if found.len() > MOST_ROWS {
            let more = found.len() - MOST_ROWS;
            list = list.child(muted(format!("{more} more. Search, or choose a menu."), cx).pt_4());
        }
        let others: Vec<_> = match (words.is_empty(), self.filter) {
            (false, Filter::All) => config.unavailable.iter().collect(),
            _ => Vec::new(),
        };
        if found.is_empty() && others.is_empty() {
            let text = match self.filter {
                Filter::Changed => "Nothing is changed yet.",
                Filter::Own => "The project sets nothing here. All values are the usual ones.",
                Filter::All => "No option found. Try another word.",
            };
            list = list.child(muted(text, cx).pt_4());
        }
        if !others.is_empty() {
            list = list
                .child(headline(&["Not available yet".to_owned()]))
                .children(others.into_iter().map(|entry| self.locked(entry, cx)));
        }
        list
    }

    fn row(&self, entry: &ConfigEntry, cx: &mut Context<Self>) -> Div {
        let key = key(entry).to_owned();
        let is_open = self.open.as_ref() == Some(&key);
        let is_changed = self.is_changed(entry);
        let primary = cx.theme().primary;
        let undo = {
            let entry = entry.clone();
            Button::new(SharedString::from(format!("undo-{key}")))
                .ghost()
                .xsmall()
                .icon(IconName::Undo)
                .tooltip("Back to the saved value")
                .on_click(cx.listener(move |this, _, _, cx| this.undo(&entry, cx)))
        };
        let name = key.clone();
        let line = h_flex()
            .min_h(px(44.))
            .gap_3()
            .child(
                v_flex()
                    .id(SharedString::from(format!("open-{key}")))
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    .cursor_pointer()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .child(div().truncate().child(entry.prompt.clone()))
                            .when(entry.own && !is_changed, |line| {
                                line.child(badge("set here", cx.theme().muted_foreground))
                            })
                            .when(is_changed, |line| line.child(badge("changed", primary)))
                            .when(!entry.fixed_by.is_empty(), |line| {
                                let text = format!("needed by {}", entry.fixed_by.join(", "));
                                line.child(muted(text, cx).truncate())
                            }),
                    )
                    .when(!entry.name.is_empty(), |text| {
                        text.child(
                            div()
                                .font_family(mono(cx))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .truncate()
                                .child(entry.name.clone()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let is_open = this.open.as_ref() == Some(&name);
                        this.open = (!is_open).then(|| name.clone());
                        cx.notify();
                    })),
            )
            .when(is_changed, |line| line.child(undo))
            .child(self.control(entry, cx));
        v_flex()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(is_changed, |row| {
                row.bg(primary.opacity(0.08)).px_2().rounded(px(4.))
            })
            .child(line)
            .when(is_open, |row| row.child(explanation(entry, cx)))
    }

    fn control(&self, entry: &ConfigEntry, cx: &mut Context<Self>) -> AnyElement {
        let key = key(entry).to_owned();
        let id = SharedString::from(format!("value-{key}"));
        match entry.kind {
            ConfigKind::Switch => Switch::new(id)
                .checked(entry.value == "y")
                .disabled(!entry.fixed_by.is_empty())
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    let value = if *on { "y" } else { "n" };
                    this.change(vec![one(&key, value)], &[], cx);
                }))
                .into_any_element(),
            ConfigKind::Choice => self.possibilities(id, entry, cx),
            _ => {
                if let Some((name, input)) = &self.editing
                    && *name == key
                {
                    return div()
                        .w(px(200.))
                        .child(Input::new(input).small())
                        .into_any_element();
                }
                let shown = match entry.value.as_str() {
                    "" => "empty".to_owned(),
                    value => value.to_owned(),
                };
                let entry = entry.clone();
                Button::new(id)
                    .outline()
                    .small()
                    .max_w(px(240.))
                    .child(div().font_family(mono(cx)).truncate().child(shown))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit(&entry, window, cx);
                    }))
                    .into_any_element()
            }
        }
    }

    fn possibilities(
        &self,
        id: SharedString,
        entry: &ConfigEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut options = entry.options.iter();
        let chosen = options.find(|option| option.name == entry.value);
        let label = chosen.map_or("none", |option| option.prompt.as_str());
        let (view, entry) = (cx.weak_entity(), entry.clone());
        Button::new(id)
            .outline()
            .small()
            .max_w(px(300.))
            .dropdown_caret(true)
            .child(div().truncate().child(label.to_owned()))
            .dropdown_menu(move |mut menu, _, _| {
                let names: Vec<_> = entry.options.iter().map(|o| o.name.clone()).collect();
                for option in &entry.options {
                    let (view, names) = (view.clone(), names.clone());
                    let name = option.name.clone();
                    let item = PopupMenuItem::new(option.prompt.clone())
                        .checked(option.name == entry.value)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| {
                                this.change(vec![one(&name, "y")], &names, cx);
                            })
                            .ok();
                        });
                    menu = menu.item(item);
                }
                menu
            })
            .into_any_element()
    }

    /// An option that needs others. If they are known, one click is enough.
    fn locked(&self, entry: &ConfigEntry, cx: &mut Context<Self>) -> Div {
        let needs = entry.needs.clone();
        let can_help = !needs.is_empty() && needs.iter().all(|one| is_name(one));
        h_flex()
            .flex_none()
            .min_h(px(44.))
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    .child(div().text_sm().truncate().child(entry.prompt.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .child(
                                div()
                                    .font_family(mono(cx))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .text_color(cx.theme().warning)
                                    .child(format!("Needs {}", needs.join(" and "))),
                            ),
                    ),
            )
            .when(can_help, |row| {
                let label = match needs.as_slice() {
                    [one] => format!("Turn on {one}"),
                    all => format!("Turn on these {}", all.len()),
                };
                row.child(
                    Button::new(SharedString::from(format!("unlock-{}", key(entry))))
                        .small()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let new = needs.iter().map(|name| one(name, "y")).collect();
                            this.change(new, &[], cx);
                        })),
                )
            })
    }
}

/// The option with exactly this name comes first, then those that start so.
fn distance(entry: &ConfigEntry, words: &str) -> u8 {
    let words = words.to_lowercase();
    let words = words.strip_prefix("config_").unwrap_or(&words);
    let texts = [&entry.name, &entry.prompt].map(|text| text.to_lowercase());
    if texts.iter().any(|text| text == words) {
        0
    } else if texts.iter().any(|text| text.starts_with(words)) {
        1
    } else {
        2
    }
}

/// Zephyr adds the folder of a module, which only matters on this computer.
fn short(menu: &str) -> &str {
    match menu.split_once(" (") {
        Some((name, place)) if place.contains(['/', '\\']) => name,
        _ => menu,
    }
}

fn one(name: &str, value: &str) -> ConfigChange {
    ConfigChange {
        name: name.into(),
        value: value.into(),
    }
}

fn headline(menu: &[String]) -> Div {
    div()
        .flex_none()
        .pt_4()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            menu.iter()
                .map(|name| short(name))
                .collect::<Vec<_>>()
                .join("  ›  "),
        )
}

pub(crate) fn badge(text: &'static str, color: Hsla) -> Div {
    div()
        .flex_none()
        .px_1()
        .rounded(px(3.))
        .border_1()
        .border_color(color.opacity(0.6))
        .text_xs()
        .text_color(color)
        .child(text)
}

/// Joins lines that were broken for a terminal. Paragraphs and lists stay.
pub(crate) fn flowing(help: &str) -> String {
    let mut text = String::new();
    for line in help.lines().map(str::trim) {
        let is_item = line.starts_with(['-', '*', '•']);
        if line.is_empty() {
            text.push_str("\n\n");
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push(if is_item { '\n' } else { ' ' });
        }
        text.push_str(line);
    }
    text
}

fn explanation(entry: &ConfigEntry, cx: &App) -> Div {
    let help = match entry.help.is_empty() {
        true => "The system has no explanation for this option.".to_owned(),
        false => flowing(&entry.help),
    };
    let chosen = entry.options.iter().find(|o| o.name == entry.value);
    let chosen = chosen.filter(|option| !option.help.is_empty());
    v_flex()
        .pb_3()
        .gap_2()
        .text_sm()
        .child(help)
        .children(
            chosen
                .map(|option| div().child(format!("{}: {}", option.prompt, flowing(&option.help)))),
        )
        .children(
            entry
                .range
                .as_ref()
                .map(|(low, high)| muted(format!("From {low} to {high}"), cx)),
        )
        .when(!entry.fixed_by.is_empty(), |view| {
            view.child(muted(
                format!("Cannot be off: {} needs it.", entry.fixed_by.join(", ")),
                cx,
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::{ConfigEntry, ConfigKind, distance, flowing, is_name, short};

    #[test]
    fn puts_the_best_match_first() {
        let entry = |name: &str, prompt: &str| ConfigEntry {
            name: name.into(),
            prompt: prompt.into(),
            menu: Vec::new(),
            kind: ConfigKind::Switch,
            value: "n".into(),
            help: String::new(),
            range: None,
            options: Vec::new(),
            own: false,
            fixed_by: Vec::new(),
            needs: Vec::new(),
        };
        assert_eq!(distance(&entry("SHELL", "Shell"), "CONFIG_SHELL"), 0);
        assert_eq!(distance(&entry("SHELL_STACK", "Stack"), "shell"), 1);
        assert_eq!(distance(&entry("GPIO_SHELL", "GPIO Shell"), "shell"), 2);
    }

    #[test]
    fn keeps_paragraphs_and_lists_of_explanations() {
        let help = "Checks\nmacros:\n- ONE\n  and more\n- TWO\n\nSlow.";
        let wanted = "Checks macros:\n- ONE and more\n- TWO\n\nSlow.";
        assert_eq!(flowing(help), wanted);
    }

    #[test]
    fn leaves_folders_out_of_menus() {
        assert_eq!(short("cmsis_6 (/home/me/cmsis_6)"), "cmsis_6");
        assert_eq!(short("Converter (ADC) drivers"), "Converter (ADC) drivers");
        assert!(is_name("BT_LL2") && !is_name("BT || WIFI"));
    }
}
