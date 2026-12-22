//! The start page, recent projects, and folders that are dropped on the program.

use std::path::{Path, PathBuf};

use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{
    assets::IconName as Symbol,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{OpenFolder, assets, led::led, wizard::Start, workbench::Workbench};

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

impl Workbench {
    /// Without a project the start page, else what to do before a file is open.
    pub(crate) fn welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = if self.folder.is_some() {
            self.empty_workspace(cx).into_any_element()
        } else {
            self.start_page(cx).into_any_element()
        };
        div()
            .id("welcome")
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
            .into_any_element()
    }

    fn start_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let logo = if theme.is_dark() {
            assets::LOGO_DARK
        } else {
            assets::LOGO_LIGHT
        };
        let recent = self.recent(cx);
        let column = |title: &'static str| {
            v_flex()
                .w(COLUMN)
                .gap_2()
                .child(div().text_sm().text_color(muted).child(title))
        };
        let hint = div()
            .py_3()
            .text_sm()
            .text_color(muted)
            .child("You can also drop a folder on this window.");
        let projects = column("Recent projects").map(|list| {
            if recent.is_empty() {
                list.child(
                    div()
                        .py_3()
                        .text_sm()
                        .child("Projects that you open appear here."),
                )
            } else {
                list.children(recent)
            }
        });
        let projects = projects.child(hint);
        v_flex()
            .gap_5()
            .child(
                v_flex()
                    // The picture has a margin of its own.
                    .child(img(logo).w(px(262.)).h(px(72.)).ml(px(-11.)))
                    .child(
                        div()
                            .text_color(muted)
                            .child("Build and debug embedded firmware."),
                    ),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap_8()
                    .child(column("Start").children(self.start_actions(cx)))
                    .child(projects),
            )
    }

    fn empty_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, accent) = (theme.muted_foreground, theme.primary);
        let recent = self.recent(cx);
        v_flex()
            .w(px(490.))
            .max_w_full()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .text_2xl()
                    .child(led(16., accent, true))
                    .child("Workspace"),
            )
            .child(
                div()
                    .text_sm()
                    .pb_3()
                    .text_color(muted)
                    .child("Select a file in the sidebar or start another project."),
            )
            .children(self.start_actions(cx))
            .when(!recent.is_empty(), |page| {
                page.child(
                    div()
                        .pt_3()
                        .text_sm()
                        .text_color(muted)
                        .child("Recent projects"),
                )
            })
            .children(recent)
    }

    fn start_actions(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let theme = cx.theme();
        let (muted, accent) = (theme.muted_foreground, theme.primary);
        let (hover, border) = (theme.sidebar_accent, theme.border);
        let action = |(index, (icon, label, hint, go)): (usize, (Symbol, &'static str, _, Go))| {
            h_flex()
                .id(("start", index))
                .w_full()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .hover(move |v| v.bg(hover))
                .child(Icon::new(icon).text_color(accent))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(label)
                        .child(div().text_xs().text_color(muted).child(hint)),
                )
                .child(Icon::new(IconName::ChevronRight).small().text_color(muted))
                .on_click(cx.listener(move |this, _, window, cx| match go {
                    Go::Start(start) => {
                        this.start_project(start, window, cx);
                    }
                    Go::Open => this.choose_folder(&OpenFolder, window, cx),
                    Go::Clone => this.clone_repository(window, cx),
                }))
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
        let mut items: Vec<_> = self
            .recent_folders()
            .map(|folder| {
                let (name, place) = name_and_place(&folder);
                MenuItem::action(format!("{name} — {place}"), OpenRecent(folder))
            })
            .collect();
        let empty = items.is_empty();
        if !empty {
            items.push(MenuItem::separator());
            items.push(MenuItem::action("Clear This List", ClearRecent));
        }
        let recent = Menu::new("Open Recent").items(items).disabled(empty);
        cx.set_menus(crate::menus(recent));
        if let Some(bar) = &self.menu_bar {
            let menus = cx.get_menus().unwrap_or_default();
            component::GlobalState::global_mut(cx).set_app_menus(menus);
            bar.update(cx, |bar, cx| bar.reload(cx));
        }
    }

    pub(crate) fn save_history(&self) {
        if let Some(path) = &self.history_path {
            // Only the list of recent folders would be lost.
            self.history.save(path).ok();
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
        self.history.folders.retain(|known| known != folder);
        self.recent_changed(cx);
    }

    /// The open project stays in the list for the next start.
    pub(crate) fn clear_recent(&mut self, cx: &mut Context<Self>) {
        let open = self.folder.clone();
        self.history
            .folders
            .retain(|known| Some(known) == open.as_ref());
        self.recent_changed(cx);
    }

    fn recent_changed(&mut self, cx: &mut Context<Self>) {
        self.save_history();
        self.show_menus(cx);
        cx.notify();
    }

    /// Opens what was dropped on the window or on the icon of the program.
    pub(crate) fn open_dropped(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut folders = paths.iter().filter(|path| path.is_dir());
        if let Some(folder) = folders.next() {
            if folders.next().is_some() {
                let (name, _) = name_and_place(folder);
                let message = format!("One project can be open at a time. {name} was opened.");
                window.push_notification(Notification::info(message), cx);
            }
            return self.switch_folder(folder.clone(), window, cx);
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
pub fn drop_area(cx: &mut Context<Workbench>) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .absolute()
        .inset_0()
        .invisible()
        .drag_over::<ExternalPaths>(|area, _, _, _| area.visible())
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
                        .child("A folder opens as the project, a file in the editor."),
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

pub fn open_from_the_system(
    mut paths: UnboundedReceiver<Vec<PathBuf>>,
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) {
    let workbench = workbench.downgrade();
    window
        .spawn(cx, async move |cx| {
            while let Ok(paths) = paths.recv().await {
                let opened = workbench.update_in(cx, |this, window, cx| {
                    window.activate_window();
                    this.open_dropped(&paths, window, cx);
                });
                if opened.is_err() {
                    return;
                }
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::{name_and_place, paths};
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
        assert_eq!(paths(&urls), [Path::new("/tmp/my motor")]);
    }
}
