//! The windows of the program. Each shows one project, and has a connection of
//! its own to the engine of that project.

#[cfg(feature = "measure")]
use std::env;
use std::path::{Path, PathBuf};

use futures_channel::mpsc::UnboundedReceiver;
use gpui_kit::{
    component::{TitleBar, WindowExt as _},
    *,
};
use settings::History;

use crate::{Quit, RestartToUpdate, preferences, updating, workbench::Workbench};

actions!(
    blinkwright,
    [
        /// Shows the start page in another window.
        NewWindow,
        MinimizeWindow,
        ZoomWindow,
    ]
);

/// Opens a project beside the one that is open here.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = blinkwright, no_json)]
pub struct OpenInNewWindow(pub PathBuf);

const SMALLEST: Size<Pixels> = size(px(960.), px(600.));

/// Enough to see the title of the window below.
const STEP: Pixels = px(32.);

#[derive(Default)]
struct Windows {
    /// The first one stands in the middle, each other beside the one in front.
    has_first: bool,
    /// The place of the newest one, until it is on the screen. Several can open
    /// at once, such as after an update.
    opening: Option<Bounds<Pixels>>,
    /// Where each window remembers the recent projects, if anywhere.
    history: Option<PathBuf>,
    /// What came from the system before the first window was there.
    waiting: Vec<PathBuf>,
    all: Vec<Shown>,
}

impl Global for Windows {}

#[derive(Clone)]
struct Shown {
    window: AnyWindowHandle,
    workbench: WeakEntity<Workbench>,
    folder: Option<PathBuf>,
}

pub fn init(history: Option<PathBuf>, cx: &mut App) {
    cx.set_global(Windows {
        history,
        ..Windows::default()
    });
    cx.on_window_closed(|cx, closed| {
        cx.global_mut::<Windows>()
            .all
            .retain(|one| one.window.window_id() != closed);
    })
    .detach();
    // For all windows, whatever has the focus in them.
    cx.on_action(|_: &NewWindow, cx| open(None, cx));
    cx.on_action(|new: &OpenInNewWindow, cx| {
        let folder = new.0.clone();
        if folder.is_dir() {
            return open(Some(folder), cx);
        }
        // Tells there that the folder is gone, without an empty window.
        cx.defer(move |cx| {
            in_front(cx, |this, window, cx| this.open_recent(&folder, window, cx));
        });
    });
    // Its button is also in a page, which keeps actions from the window behind it.
    cx.on_action(|_: &RestartToUpdate, cx| {
        cx.defer(|cx| in_front(cx, |this, window, cx| this.restart_to_update(window, cx)));
    });
    cx.on_action(|_: &MinimizeWindow, cx| with_front(cx, Window::minimize_window));
    cx.on_action(|_: &ZoomWindow, cx| with_front(cx, Window::zoom_window));
    cx.on_action(|_: &Quit, cx| {
        updating::forget_restart(cx);
        close_all(cx);
    });
    if cfg!(target_os = "macos") {
        cx.set_dock_menu(vec![MenuItem::action("New Window", NewWindow)]);
    }
}

fn with_front(cx: &mut App, what: fn(&Window)) {
    // The window that sent the action is still at work.
    cx.defer(move |cx| {
        if let Some(window) = front(cx) {
            window.update(cx, |_, window, _| what(window)).ok();
        }
    });
}

/// Opens a window. A project that has one already is only brought to the front.
pub fn open(folder: Option<PathBuf>, cx: &mut App) {
    if folder
        .as_deref()
        .is_some_and(|folder| bring_forward(folder, None, cx))
    {
        return;
    }
    // At startup there is no event to flush a deferred action. In particular,
    // a window must open even when the update check never runs.
    if !cx.global::<Windows>().has_first {
        return open_beside(folder, cx);
    }
    // The window that sent the action is still at work, but tells its place.
    cx.defer(move |cx| open_beside(folder, cx));
}

fn open_beside(folder: Option<PathBuf>, cx: &mut App) {
    let beside = beside_newest(cx);
    let windows = cx.global_mut::<Windows>();
    let is_first = !std::mem::replace(&mut windows.has_first, true);
    let history = windows.history.clone();
    let options = options(is_first, beside, cx);
    let place = options.window_bounds.map(|bounds| bounds.get_bounds());
    cx.global_mut::<Windows>().opening = place;
    gpui_kit::open_window(options, cx, move |window, cx| {
        let windows = cx.global_mut::<Windows>();
        if windows.opening == place {
            windows.opening = None;
        }
        let workbench = cx.new(|cx| Workbench::new(folder, history, window, cx));
        ask_before_closing(&workbench, window, cx);
        preferences::apply_theme(window, cx);
        #[cfg(feature = "measure")]
        if is_first {
            crate::measure::start(&workbench, window, cx);
        }
        workbench
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}

/// A window of the same size, but smaller where the screen ends. Exactly above
/// the other one, it would look as if the project had gone.
fn beside_newest(cx: &mut App) -> Option<Bounds<Pixels>> {
    if let Some(opening) = cx.global::<Windows>().opening {
        let screen = cx.primary_display()?.visible_bounds();
        return Some(shifted(opening, screen));
    }
    let place = front(cx)?.update(cx, |_, window, cx| {
        let screen = window.display(cx)?.visible_bounds();
        match window.window_bounds() {
            WindowBounds::Windowed(front) => Some(shifted(front, screen)),
            // The system puts a window beside one that fills the screen.
            _ => None,
        }
    });
    place.ok().flatten()
}

fn shifted(front: Bounds<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let origin = front.origin + point(STEP, STEP);
    let room = screen.bottom_right() - origin;
    let size = front.size.min(&size(room.x, room.y));
    if size.width < SMALLEST.width || size.height < SMALLEST.height {
        return Bounds::new(screen.origin, front.size);
    }
    Bounds::new(origin, size)
}

fn options(is_first: bool, beside: Option<Bounds<Pixels>>, cx: &App) -> WindowOptions {
    let initial_size = size(px(1440.), px(900.));
    #[cfg(feature = "measure")]
    let initial_size = if env::var_os("BLINKWRIGHT_COMPACT").is_some() {
        size(px(960.), px(600.))
    } else {
        initial_size
    };
    let bounds = match is_first {
        true => Some(Bounds::centered(None, initial_size, cx)),
        false => beside,
    };
    WindowOptions {
        window_bounds: bounds.map(WindowBounds::Windowed),
        window_min_size: Some(SMALLEST),
        // Linux finds the name and the icon with it, see `xtask/src/package`.
        app_id: Some("com.blinkwright.app".into()),
        // Covered windows are not drawn, so a measured one stays on top.
        #[cfg(feature = "measure")]
        kind: WindowKind::PopUp,
        ..TitleBar::window_options()
    }
}

fn ask_before_closing(workbench: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let view = workbench.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        updating::forget_restart(cx);
        view.update(cx, |this, cx| this.window_may_close(window, cx))
            .unwrap_or(true)
    });
}

/// A window begins, and will show this project. Tests may have none of this.
pub fn add(folder: Option<&Path>, window: &Window, cx: &mut Context<Workbench>) {
    if !cx.has_global::<Windows>() {
        return;
    }
    let shown = Shown {
        window: window.window_handle(),
        workbench: cx.weak_entity(),
        folder: folder.map(crate::workbench::real_folder),
    };
    let windows = cx.global_mut::<Windows>();
    windows.all.push(shown);
    let waiting = std::mem::take(&mut windows.waiting);
    if !waiting.is_empty() {
        // The window is not complete yet.
        cx.defer(|cx| open_from_outside(waiting, cx));
    }
}

/// The window has another project now.
pub fn shows(folder: &Path, window: &Window, cx: &mut App) {
    if !cx.has_global::<Windows>() {
        return;
    }
    let id = window.window_handle().window_id();
    let mut all = cx.global_mut::<Windows>().all.iter_mut();
    if let Some(one) = all.find(|one| one.window.window_id() == id) {
        one.folder = Some(folder.to_owned());
    }
}

/// Shows the window that has this project, if it is another one than `own`. Two
/// windows would change the same files.
pub fn bring_forward(folder: &Path, own: Option<WindowId>, cx: &mut App) -> bool {
    if !cx.has_global::<Windows>() {
        return false;
    }
    let folder = crate::workbench::real_folder(folder);
    let mut all = cx.global::<Windows>().all.iter();
    let found =
        all.find(|one| one.folder.as_ref() == Some(&folder) && Some(one.window.window_id()) != own);
    let Some(window) = found.map(|one| one.window) else {
        return false;
    };
    // The caller can hold the window.
    cx.defer(move |cx| {
        window
            .update(cx, |_, window, _| window.activate_window())
            .ok();
    });
    true
}

/// The window in front, or any other, for what belongs to the whole program.
pub fn front(cx: &App) -> Option<AnyWindowHandle> {
    let first = || cx.windows().first().copied();
    cx.active_window().or_else(first)
}

/// The projects of all windows but this one.
pub fn other_projects(window: &Window, cx: &App) -> Vec<PathBuf> {
    let own = window.window_handle().window_id();
    let all = cx.try_global::<Windows>().map(|windows| &windows.all);
    let others = all.into_iter().flatten();
    let others = others.filter(|one| one.window.window_id() != own);
    others.filter_map(|one| one.folder.clone()).collect()
}

/// Leaves a note for the next start.
pub fn open_again_later(folders: Vec<PathBuf>, cx: &App) {
    let path = cx.try_global::<Windows>();
    let Some(path) = path.and_then(|windows| windows.history.as_deref()) else {
        return;
    };
    if !folders.is_empty() {
        let mut history: History = settings::read(path).unwrap_or_default();
        history.open_again = folders;
        history.save(path).ok();
    }
}

/// The projects of the other windows that an update has closed. Only one start
/// opens them.
pub fn closed_by_an_update(history: Option<&Path>) -> Vec<PathBuf> {
    let Some((path, mut history)) =
        history.and_then(|path| Some((path, settings::read::<History>(path)?)))
    else {
        return Vec::new();
    };
    let mut folders = std::mem::take(&mut history.open_again);
    if !folders.is_empty() {
        history.save(path).ok();
    }
    folders.retain(|folder| folder.is_dir());
    folders
}

/// Does something in the window in front, or in the newest one.
fn in_front(cx: &mut App, what: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>)) {
    let Some(windows) = cx.try_global::<Windows>() else {
        return;
    };
    let front = front(cx);
    let one = windows.all.iter().find(|one| Some(one.window) == front);
    if let Some(one) = one.or(windows.all.last()).cloned() {
        one.update(cx, what);
    }
}

impl Shown {
    fn update<T>(
        &self,
        cx: &mut App,
        what: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>) -> T,
    ) -> Option<T> {
        let done = self.window.update(cx, |_, window, cx| {
            let view = &self.workbench;
            view.update(cx, |this, cx| what(this, window, cx)).ok()
        });
        done.ok().flatten()
    }

    /// It shows the start page, and nobody makes a new project in it.
    fn is_free(&self, cx: &mut App) -> bool {
        let is_free = |_: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>| {
            !window.has_active_dialog(cx)
        };
        self.folder.is_none() && self.update(cx, is_free) == Some(true)
    }
}

/// Closes all windows. If files in one are not saved, it asks and the others
/// wait, so that who cancels can go on.
pub fn close_all(cx: &mut App) {
    // The caller can hold one of them.
    cx.defer(|cx| {
        let Some(windows) = cx.try_global::<Windows>() else {
            return;
        };
        let mut all = windows.all.clone();
        let front = cx.active_window();
        all.sort_by_key(|one| Some(one.window) != front);
        for one in &all {
            let asks = one.window.update(cx, |_, window, cx| {
                let view = &one.workbench;
                view.update(cx, |this, cx| this.asks_before_quitting(window, cx))
            });
            if matches!(asks, Ok(Ok(true))) {
                return;
            }
        }
        for one in &all {
            let closed = one.window.update(cx, |_, window, cx| {
                let view = &one.workbench;
                view.update(cx, |this, cx| this.window_may_close(window, cx))
                    .ok();
                window.remove_window();
            });
            closed.ok();
        }
        if all.is_empty() {
            cx.quit();
        }
    });
}

/// Follows what the system gives to the program.
pub fn open_from_the_system(mut paths: UnboundedReceiver<Vec<PathBuf>>, cx: &App) {
    cx.spawn(async move |cx| {
        while let Ok(paths) = paths.recv().await {
            cx.update(|cx| open_from_outside(paths, cx));
        }
    })
    .detach();
}

/// Opens what was dropped on the icon, or named at the start. No window loses
/// its project for that: a folder gets a window without one, or a new one.
pub fn open_from_outside(paths: Vec<PathBuf>, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    if windows.all.is_empty() {
        return windows.waiting.extend(paths);
    }
    for path in paths {
        if path.is_dir() {
            open_folder(path, cx);
        } else {
            open_file(path, cx);
        }
    }
}

fn open_folder(folder: PathBuf, cx: &mut App) {
    if bring_forward(&folder, None, cx) {
        return;
    }
    match free(cx) {
        Some(one) => {
            one.update(cx, |this, window, cx| {
                window.activate_window();
                this.switch_folder(folder, window, cx);
            });
        }
        None => open(Some(folder), cx),
    }
}

/// The window in front if it has no project, or another one like that.
fn free(cx: &mut App) -> Option<Shown> {
    let front = front(cx);
    let mut all = cx.global::<Windows>().all.clone();
    all.sort_by_key(|one| Some(one.window) != front);
    all.into_iter().find(|one| one.is_free(cx))
}

/// In the window with the project around it, or in the one in front.
fn open_file(path: PathBuf, cx: &mut App) {
    let path = dunce::canonicalize(&path).unwrap_or(path);
    let all = cx.global::<Windows>().all.iter();
    let around = all.filter_map(|one| {
        let folder = one.folder.as_ref()?;
        let depth = folder.components().count();
        path.starts_with(folder).then_some((depth, one))
    });
    let around = around.max_by_key(|(depth, _)| *depth);
    let around = around.map(|(_, one)| one.clone());
    let show = |this: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>| {
        window.activate_window();
        this.open_dropped(&[path], window, cx);
    };
    match around {
        Some(one) => {
            one.update(cx, show);
        }
        None => in_front(cx, show),
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
