//! The start page, recent projects, and folders that are dropped on the program.

use std::path::{Path, PathBuf};

use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{
    assets::IconName as Symbol,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        kbd::Kbd,
        notification::Notification,
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use settings::History;

use crate::{
    OpenFolder, assets,
    windows::{self, OpenInNewWindow},
    wizard::Start,
    workbench::Workbench,
};

/// Opens a project that was open before.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = blinkwright, no_json)]
pub struct OpenRecent(pub PathBuf);

actions!(blinkwright, [ClearRecent]);

const COLUMN: Pixels = px(400.);

#[derive(Clone, Copy)]
enum Go {
    Start(Start),
    Open,
    Clone,
}

const ACTIONS: [(Symbol, &str, &str, Go); 5] = [
    (
        Symbol::FileCode,
        "New project",
        "Choose a chip or board and a compatible application.",
        Go::Start(Start::New),
    ),
    (
        Symbol::FolderOpen,
        "Open or import",
        "A folder, or a project of CubeMX, CubeIDE, Keil or IAR.",
        Go::Open,
    ),
    (
        Symbol::GitBranch,
        "Clone a repository",
        "Copy a project from GitHub or another Git server.",
        Go::Clone,
    ),
    (
        Symbol::CircuitBoard,
        "Board examples",
        "Browse examples for development boards.",
        Go::Start(Start::Examples),
    ),
    (
        Symbol::Play,
        "Try the emulator",
        "Debug a motor controller in QEMU without hardware.",
        Go::Start(Start::Demo),
    ),
];

/// A page in the middle of its place, which scrolls if that is too small.
pub(crate) fn centered(id: &'static str, page: impl IntoElement, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .bg(cx.theme().background)
        .overflow_y_scroll()
        .child(
            v_flex()
                .min_h_full()
                .w_full()
                .p_5()
                .items_center()
                .justify_center()
                .child(page),
        )
}

pub(crate) fn logo(cx: &App) -> Img {
    let logo = if cx.theme().is_dark() {
        assets::LOGO_DARK
    } else {
        assets::LOGO_LIGHT
    };
    // The picture has a margin of its own.
    img(logo).w(px(274.)).h(px(72.)).ml(px(-11.))
}

pub(crate) fn column(title: &'static str, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    v_flex()
        .w(COLUMN)
        .gap_2()
        .child(div().text_sm().text_color(muted).child(title))
}

/// Something that the user can start here, with its shortcut.
pub(crate) fn card(
    id: impl Into<ElementId>,
    icon: Symbol,
    label: impl IntoElement,
    hint: impl IntoElement,
    shortcut: Option<Box<dyn Action>>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.sidebar_accent);
    let id = id.into();
    h_flex()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .w_full()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .cursor_pointer()
        .hover(move |v| v.bg(hover))
        .child(Icon::new(icon).text_color(theme.primary))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_sm()
                .child(label)
                .child(div().text_xs().text_color(muted).child(hint)),
        )
        .children(shortcut.map(Shortcut))
        .child(Icon::new(IconName::ChevronRight).small().text_color(muted))
}

/// The keys of an action, as the user can have changed them.
#[derive(IntoElement)]
struct Shortcut(Box<dyn Action>);

impl RenderOnce for Shortcut {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        div().children(Kbd::global_binding_for_action(self.0.as_ref(), window))
    }
}

impl Workbench {
    pub(crate) fn welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.start_page(cx).into_any_element();
        centered("welcome", page, cx).into_any_element()
    }

    fn start_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let recent = self.recent(cx);
        let hint = div()
            .py_3()
            .text_sm()
            .text_color(muted)
            .child("You can also drop a folder on this window.");
        let projects = column("Recent projects", cx).map(|list| {
            if recent.is_empty() {
                list.child(
                    div()
                        .py_3()
                        .text_sm()
                        .child("Projects that you open appear here."),
                )
            } else {
                // Without a height of its own, it gets that of the other column.
                let rows = v_flex()
                    .absolute()
                    .inset_0()
                    .child(v_flex().gap_2().children(recent).overflow_y_scrollbar());
                list.child(div().relative().flex_1().min_h_0().child(rows))
            }
        });
        let projects = projects.child(hint);
        v_flex()
            .gap_5()
            .child(
                v_flex().child(logo(cx)).child(
                    div()
                        .text_color(muted)
                        .child("Build and debug embedded firmware."),
                ),
            )
            .child(
                h_flex()
                    .items_stretch()
                    .gap_8()
                    .child(column("Start", cx).children(self.start_actions(cx)))
                    .child(projects),
            )
    }

    fn start_actions(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let action = |(index, (icon, label, hint, go)): (usize, (_, _, &'static str, Go))| {
            card(("start", index), icon, label, hint, None, cx).on_click(cx.listener(
                move |this, _, window, cx| match go {
                    Go::Start(start) => {
                        this.start_project(start, window, cx);
                    }
                    Go::Open => this.choose_folder(&OpenFolder, window, cx),
                    Go::Clone => this.clone_repository(window, cx),
                },
            ))
        };
        ACTIONS.into_iter().enumerate().map(action).collect()
    }

    /// One line for each project that was open before.
    fn recent(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.sidebar_accent);
        let row = |(index, folder): (usize, PathBuf)| {
            let (name, place) = name_and_place(&folder);
            let removed = folder.clone();
            h_flex()
                .id(("recent", index))
                .debug_selector(move || format!("recent-{index}"))
                .group("recent")
                .w_full()
                .gap_3()
                .px_3()
                .py_1p5()
                .rounded_lg()
                .cursor_pointer()
                .hover(move |row| row.bg(hover))
                .child(Icon::new(IconName::Folder).small().text_color(muted))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(div().truncate().child(name))
                        .child(
                            // The end of a path tells more than its start.
                            div()
                                .truncate()
                                .text_ellipsis_start()
                                .text_xs()
                                .text_color(muted)
                                .child(place),
                        ),
                )
                .child(
                    div()
                        .invisible()
                        .group_hover("recent", |button| button.visible())
                        .child(
                            Button::new(("forget", index))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip("Remove from this list. The project stays on the disk")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.forget(&removed, cx);
                                })),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_recent(&folder, window, cx);
                }))
        };
        self.recent_folders().enumerate().map(row).collect()
    }

    fn recent_folders(&self) -> impl Iterator<Item = PathBuf> {
        let mut folders = self.history.folders.clone();
        folders.retain(|folder| Some(folder) != self.folder.as_ref());
        folders.into_iter()
    }

    /// Brings the menus up to date with the recent projects.
    pub(crate) fn show_menus(&mut self, cx: &mut Context<Self>) {
        let title = |folder: &Path| {
            let (name, place) = name_and_place(folder);
            format!("{name} — {place}")
        };
        let mut items: Vec<_> = self
            .recent_folders()
            .map(|folder| MenuItem::action(title(&folder), OpenRecent(folder)))
            .collect();
        let empty = items.is_empty();
        if !empty {
            let others = self
                .recent_folders()
                .map(|folder| MenuItem::action(title(&folder), OpenInNewWindow(folder)));
            items.push(MenuItem::separator());
            items.push(MenuItem::submenu(
                Menu::new("In a New Window").items(others),
            ));
            items.push(MenuItem::action("Clear This List", ClearRecent));
        }
        let recent = Menu::new("Open Recent").items(items).disabled(empty);
        self.menus_have_misra = self.wants_misra(cx);
        cx.set_menus(crate::menus(recent, self.menus_have_misra));
        if let Some(bar) = &self.menu_bar {
            let menus = cx.get_menus().unwrap_or_default();
            component::GlobalState::global_mut(cx).set_app_menus(menus);
            bar.update(cx, |bar, cx| bar.reload(cx));
        }
    }

    /// Reads what other windows have remembered, changes it, and saves it.
    pub(crate) fn change_history(&mut self, change: impl FnOnce(&mut History)) {
        self.read_history();
        change(&mut self.history);
        if let Some(path) = &self.history_path {
            // Only the list of recent folders would be lost.
            self.history.save(path).ok();
        }
    }

    pub(crate) fn read_history(&mut self) {
        let path = self.history_path.as_deref();
        if let Some(latest) = path.and_then(settings::read) {
            self.history = latest;
        }
    }

    pub(crate) fn open_recent(
        &mut self,
        folder: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if folder.is_dir() {
            return self.switch_folder(folder.to_owned(), window, cx);
        }
        let message = format!(
            "{} was not found. It was moved or deleted, or its disk is not connected. \
             Open it from its new place with File → Open Folder.",
            folder.display()
        );
        window.push_notification(Notification::warning(message), cx);
    }

    fn forget(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.change_history(|history| history.folders.retain(|known| known != folder));
        self.recent_changed(cx);
    }

    /// The open project stays in the list for the next start.
    pub(crate) fn clear_recent(&mut self, cx: &mut Context<Self>) {
        let open = self.folder.clone();
        self.change_history(|history| {
            let folders = &mut history.folders;
            folders.retain(|known| Some(known) == open.as_ref());
        });
        self.recent_changed(cx);
    }

    fn recent_changed(&mut self, cx: &mut Context<Self>) {
        self.show_menus(cx);
        cx.notify();
    }

    /// Opens what was dropped on the window. A project keeps its window, because
    /// its session with the chip would end: a folder then gets another one.
    pub(crate) fn open_dropped(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut folders = paths.iter().filter(|path| path.is_dir()).cloned();
        if paths.iter().any(|path| path.is_dir()) {
            if self.folder.is_none()
                && let Some(folder) = folders.next()
            {
                self.switch_folder(folder, window, cx);
            }
            for other in folders {
                cx.defer(move |cx| windows::open(Some(other), cx));
            }
            return;
        }
        for path in paths {
            // A file needs a project around it.
            if self.folder.is_none()
                && let Some(folder) = path.parent()
            {
                self.switch_folder(folder.to_owned(), window, cx);
            }
            self.open(path.clone(), window, cx);
        }
    }
}

/// Takes files from outside, and covers the window while they are above it.
pub fn drop_area(has_project: bool, cx: &mut Context<Workbench>) -> impl IntoElement {
    let theme = cx.theme();
    let what_happens = match has_project {
        true => "A folder opens in a new window, a file in the editor.",
        false => "A folder opens as the project, a file in the editor.",
    };
    div()
        .absolute()
        .inset_0()
        .invisible()
        .drag_over::<ExternalPaths>(|area, _, _, _| area.visible())
        .on_drag_move::<ExternalPaths>(cx.listener(|this, _, _, cx| this.hide_help(cx)))
        .on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
            this.open_dropped(dropped.paths(), window, cx);
        }))
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.background.opacity(0.95))
        .border_2()
        .border_color(theme.primary)
        .child(
            v_flex()
                .items_center()
                .gap_3()
                .child(
                    Icon::new(IconName::FolderOpen)
                        .size(px(40.))
                        .text_color(theme.primary),
                )
                .child(div().text_xl().child("Drop to open"))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(what_happens),
                ),
        )
}

/// The name of a folder, and where it is, with `~` for the home folder.
fn name_and_place(folder: &Path) -> (String, String) {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    let place = folder.parent().unwrap_or(folder);
    let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
    let short = home.and_then(|home| Some(Path::new("~").join(place.strip_prefix(home).ok()?)));
    let place = short.as_deref().unwrap_or(place).display().to_string();
    let place = place.trim_end_matches(std::path::MAIN_SEPARATOR);
    let place = if place.is_empty() { "/" } else { place };
    (name.to_string_lossy().into_owned(), place.to_owned())
}

/// What macOS gives to the program: folders dropped on its icon, or `open -a`.
pub fn folders_from_the_system(application: &Application) -> UnboundedReceiver<Vec<PathBuf>> {
    let (sender, receiver) = unbounded();
    application.on_open_urls(move |urls| {
        sender.unbounded_send(paths(&urls)).ok();
    });
    receiver
}

fn paths(urls: &[String]) -> Vec<PathBuf> {
    urls.iter()
        .filter_map(|url| url::Url::parse(url).ok()?.to_file_path().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::name_and_place;
    use std::path::Path;

    #[test]
    fn shortens_the_home_folder() {
        let home = std::env::home_dir().unwrap();
        let (name, place) = name_and_place(&home.join("work").join("motor"));
        assert_eq!(name, "motor");
        assert_eq!(Path::new(&place), Path::new("~").join("work"));
        assert_eq!(name_and_place(&home.join("motor")).1, "~");
    }

    #[cfg(unix)]
    #[test]
    fn reads_the_addresses_of_the_system() {
        let urls = ["file:///tmp/my%20motor/", "https://example.com/x"].map(String::from);
        assert_eq!(super::paths(&urls), [Path::new("/tmp/my motor")]);
    }
}
