//! The menu with the versions of an SDK, the same wherever one is installed.

use std::{path::Path, rc::Rc};

use gpui_kit::{
    component::menu::{PopupMenu, PopupMenuItem},
    *,
};

pub type Pick = Rc<dyn Fn(&str, &mut App)>;

/// Who brought a copy says more than its path, which the pages show for the one
/// that is used. Only an unknown place needs its `folder`.
pub fn copy_label(version: &str, copy: &Path, folder: &Path) -> String {
    match tools::origin(copy) {
        Some(origin) => format!("{version}   {origin}"),
        None => format!("{version}   {}", folder.display()),
    }
}

/// The versions of ST's drivers for one family, the recommended one first.
pub fn drivers_menu(
    menu: PopupMenu,
    versions: &[String],
    recommended: &str,
    is_there: impl Fn(&str) -> bool,
    pick: &Pick,
) -> PopupMenu {
    let new = |version: &String| {
        let (pick, own) = (pick.clone(), version.clone());
        let more = match (version == recommended, is_there(version)) {
            (true, _) => "   recommended",
            (_, true) => "   installed",
            _ => "",
        };
        PopupMenuItem::new(format!("{version}{more}")).on_click(move |_, _, cx| pick(&own, cx))
    };
    let (best, others): (Vec<_>, Vec<_>) = versions.iter().partition(|one| *one == recommended);
    let menu = menu.scrollable(true).max_h(px(320.));
    best.into_iter()
        .chain(others)
        .map(new)
        .fold(menu, PopupMenu::item)
}

/// The last release of each series is what most people want. The others are one
/// step further, for projects that need exactly one of them.
pub fn versions_menu(
    mut menu: PopupMenu,
    ids: &[String],
    pick: &Pick,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut is_first = true;
    for kind in ["ncs-", "zephyr-"] {
        let own = ids.iter().filter(|id| id.starts_with(kind)).cloned();
        let (last, earlier): (Vec<_>, Vec<_>) = own.partition(|id| is_last(id));
        if last.is_empty() && earlier.is_empty() {
            continue;
        }
        if !is_first {
            menu = menu.separator();
        }
        is_first = false;
        for id in last {
            menu = menu.item(item(id, pick));
        }
        if !earlier.is_empty() {
            let pick = pick.clone();
            let name = match kind {
                "ncs-" => "Earlier releases of the nRF Connect SDK",
                _ => "Earlier releases of Zephyr",
            };
            menu = menu.submenu(name, window, cx, move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                let items = earlier.iter().map(|id| item(id.clone(), &pick));
                items.fold(menu, PopupMenu::item)
            });
        }
    }
    menu
}

fn item(id: String, pick: &Pick) -> PopupMenuItem {
    let pick = pick.clone();
    PopupMenuItem::new(tools::zephyr_name(&id)).on_click(move |_, _, cx| pick(&id, cx))
}

/// Of its series, also if a newer one is installed already.
fn is_last(id: &str) -> bool {
    let all = tools::sdks();
    let same = all
        .iter()
        .find(|one| tools::series(one) == tools::series(id));
    same.is_some_and(|one| one == id)
}

#[cfg(test)]
mod tests {
    use super::is_last;

    #[test]
    fn only_the_last_release_of_a_series_stands_first() {
        let last: Vec<_> = tools::sdks().into_iter().filter(|id| is_last(id)).collect();
        assert!(last.contains(&"ncs-3.4.3".into()) && last.contains(&"zephyr-4.4.3".into()));
        assert!(!is_last("ncs-3.4.2"));
        assert_eq!(last.len(), 12);
    }
}
