//! Two projects in two windows of one program.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{
    Action, AnyWeakEntity, AnyWindowHandle, Bounds, Entity, Modifiers, TestAppContext,
    VisualTestContext, WeakEntity, component::WindowExt as _, point, px, size,
};

use super::{
    NewWindow, OpenInNewWindow, Windows, bring_forward, close_all, open, open_from_outside, shifted,
};
use crate::{
    DebugMode, NewProject, OpenSettings, QuickOpen, Quit, SearchProject, ShowGit, ShowMemory,
    SplitEditor, ToggleProblems,
    assistant::State,
    debug::Tab,
    preferences::Page,
    updating::{self, Step},
    workbench::{
        Workbench,
        tests::{
            Project, debug_project, drop_on_window, focus_editor, press, remember, settle,
            shortcut, wait,
        },
    },
};

/// One window with the demo project, and the path of the other project.
fn begin(name: &str, cx: &mut TestAppContext) -> (Project, PathBuf, PathBuf) {
    begin_with(Project::new(name), cx)
}

fn begin_with(project: Project, cx: &mut TestAppContext) -> (Project, PathBuf, PathBuf) {
    let other = project.0.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("main.c"), "int other;\n").unwrap();
    let history = remember(&project, &["firmware/demo", "other"]);
    prepare(&history, cx);
    cx.update(|cx| {
        open(Some(project.0.join("firmware/demo")), cx);
        assert!(
            cx.global::<Windows>().has_first,
            "startup needs no later event"
        );
    });
    cx.run_until_parked();
    (project, other, history)
}

/// The program without a window.
fn prepare(history: &Path, cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::preferences::init(None, cx);
        crate::updating::init(cx);
        crate::preferences::use_clangd("/missing/clangd".as_ref(), cx);
        crate::load_theme(cx);
        crate::bind_keys(cx);
        super::init(Some(history.to_owned()), cx);
    });
}

/// The windows in the order in which they were opened.
fn all(cx: &TestAppContext) -> Vec<(AnyWindowHandle, WeakEntity<Workbench>, Option<PathBuf>)> {
    cx.read(|cx| {
        let all = cx.global::<Windows>().all.iter();
        all.map(|one| (one.window, one.workbench.clone(), one.folder.clone()))
            .collect()
    })
}

fn folders(cx: &TestAppContext) -> Vec<Option<PathBuf>> {
    all(cx).into_iter().map(|one| one.2).collect()
}

fn view(index: usize, cx: &TestAppContext) -> (Entity<Workbench>, VisualTestContext) {
    let (window, workbench, _) = all(cx).swap_remove(index);
    let context = VisualTestContext::from_window(window, cx);
    (workbench.upgrade().unwrap(), context)
}

type Command = fn() -> Box<dyn Action>;

/// The parts of a window, which end only when nobody has them any more.
struct Parts(Vec<(&'static str, AnyWeakEntity)>);

impl Parts {
    fn new(workbench: &Entity<Workbench>, cx: &VisualTestContext) -> Self {
        let mut parts = vec![("the window", workbench.downgrade().into())];
        workbench.read_with(cx, |w, _| {
            parts.push(("clangd", w.assistant.downgrade().into()));
            parts.push(("the session", w.session.downgrade().into()));
            parts.push(("the panel below", w.bottom.downgrade().into()));
            parts.push(("the terminal", w.shell.downgrade().into()));
            parts.push(("Git", w.git.downgrade().into()));
            for document in &w.documents {
                parts.push(("an editor", document.editor.downgrade().into()));
            }
        });
        Self(parts)
    }

    fn left(&self) -> Vec<&'static str> {
        let left = self.0.iter().filter(|(_, part)| part.upgrade().is_some());
        left.map(|(name, _)| *name).collect()
    }
}

/// Closes the window, and tells what is left of it.
fn close(
    workbench: Entity<Workbench>,
    mut window: VisualTestContext,
    cx: &mut TestAppContext,
) -> Vec<&'static str> {
    let parts = Parts::new(&workbench, &window);
    window.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.documents.iter_mut().for_each(|d| d.modified = false);
            w.close_window(window, cx);
        });
    });
    drop((workbench, window));
    // What is not held any more goes away at the end of an update.
    cx.update(|_| ());
    cx.run_until_parked();
    parts.left()
}

fn is_in_front(index: usize, cx: &TestAppContext) -> bool {
    let window = all(cx)[index].0;
    cx.read(|cx| cx.active_window()) == Some(window)
}

fn asks(index: usize, cx: &TestAppContext) -> bool {
    let (_, mut cx) = view(index, cx);
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn two_projects_are_open_beside_each_other(cx: &mut TestAppContext) {
    let (project, other, history) = begin("two-windows", cx);
    let demo = project.0.join("firmware/demo");
    let (first, mut window) = view(0, cx);
    window.simulate_keystrokes(&shortcut("shift-n"));
    window.run_until_parked();
    assert_eq!(folders(cx), [Some(demo.clone()), None]);

    window.dispatch_action(OpenInNewWindow(other.clone()));
    window.run_until_parked();
    let shown = [Some(demo.clone()), None, Some(other.clone())];
    assert_eq!(folders(cx), shown);
    let (third, _) = view(2, cx);
    let file = |workbench: &Entity<Workbench>| {
        workbench.read_with(cx, |w, _| w.documents[0].path().to_owned())
    };
    assert_eq!(file(&first), project.file("main.c"));
    assert_eq!(file(&third), other.join("main.c"));
    // Both are remembered, although each window has its own list.
    let known = settings::History::load(&history).folders;
    assert!(known.contains(&demo) && known.contains(&other), "{known:?}");
}

#[test]
fn a_new_window_shows_that_there_is_another() {
    let bounds = |x: f32, y: f32, width: f32, height: f32| {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    };
    let screen = bounds(0., 33., 1512., 886.);
    // The first window has the whole height of this screen.
    let second = shifted(bounds(36., 33., 1440., 886.), screen);
    assert_eq!(second, bounds(68., 65., 1440., 854.));
    let third = shifted(second, screen);
    assert_eq!(third, bounds(100., 97., 1412., 822.));
    // After many windows, it begins again at the top.
    let small = bounds(700., 300., 960., 600.);
    assert_eq!(shifted(small, screen), bounds(0., 33., 960., 600.));
}

/// As after an update, when none of them is on the screen yet.
#[gpui_kit::test]
fn windows_that_open_together_do_not_hide_each_other(cx: &mut TestAppContext) {
    let (_project, other, _) = begin("together", cx);
    let third = other.with_file_name("third");
    fs::create_dir_all(&third).unwrap();
    cx.update(|cx| {
        open(Some(other), cx);
        open(Some(third), cx);
        open(None, cx);
    });
    cx.run_until_parked();
    let mut places = Vec::new();
    for index in 0..4 {
        let (_, mut window) = view(index, cx);
        places.push(window.update(|window, _| window.bounds().origin));
    }
    let is_alone = |place| places.iter().filter(|other| *other == place).count() == 1;
    assert!(places.iter().all(is_alone), "{places:?}");
}

#[gpui_kit::test]
fn a_project_has_only_one_window(cx: &mut TestAppContext) {
    let (project, other, _) = begin("one-window", cx);
    let demo = project.0.join("firmware/demo");
    let (_, mut window) = view(0, cx);
    window.dispatch_action(OpenInNewWindow(other.clone()));
    window.run_until_parked();

    // From the menu, and also from the page of the other window.
    window.dispatch_action(OpenInNewWindow(demo.clone()));
    window.run_until_parked();
    assert_eq!(folders(cx), [Some(demo.clone()), Some(other.clone())]);
    assert!(is_in_front(0, cx));
    let (first, mut window) = view(0, cx);
    window.update(|window, cx| {
        first.update(cx, |w, cx| w.switch_folder(other.clone(), window, cx));
    });
    window.run_until_parked();
    assert_eq!(folders(cx), [Some(demo.clone()), Some(other)]);
    assert!(is_in_front(1, cx));

    // A window can open its own project again.
    let own = view(0, cx).1.update(|window, _| window.window_handle());
    assert!(!cx.update(|cx| bring_forward(&demo, Some(own.window_id()), cx)));
}

#[gpui_kit::test]
fn a_missing_project_opens_no_empty_window(cx: &mut TestAppContext) {
    let (project, ..) = begin("missing-window", cx);
    let (_, mut window) = view(0, cx);
    window.dispatch_action(OpenInNewWindow(project.0.join("gone")));
    window.run_until_parked();
    assert_eq!(folders(cx).len(), 1);
    let told = window.update(|window, cx| window.notifications(cx).len());
    assert_eq!(told, 1);
}

fn from_outside(paths: &[&Path], cx: &mut TestAppContext) {
    let paths = paths.iter().map(|path| path.to_path_buf()).collect();
    cx.update(|cx| open_from_outside(paths, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_folder_on_the_icon_takes_no_window_from_a_project(cx: &mut TestAppContext) {
    let (project, other, _) = begin("icon", cx);
    let demo = project.0.join("firmware/demo");
    from_outside(&[&other], cx);
    let both = [Some(demo.clone()), Some(other.clone())];
    assert_eq!(folders(cx), both);
    // One that is open already only comes to the front.
    from_outside(&[&demo], cx);
    assert_eq!(folders(cx), both);
    assert!(is_in_front(0, cx));

    // The start page has nothing to lose, also behind another window.
    let third = project.0.join("third");
    let fourth = project.0.join("fourth");
    fs::create_dir(&third).unwrap();
    fs::create_dir(&fourth).unwrap();
    cx.update(|cx| open(None, cx));
    cx.run_until_parked();
    from_outside(&[&demo], cx);
    from_outside(&[&third, &fourth], cx);
    let all = [demo, other, third, fourth].map(Some);
    assert_eq!(folders(cx), all);
}

/// Who chooses a board there would lose what is chosen.
#[gpui_kit::test]
fn a_folder_on_the_icon_does_not_disturb_a_new_project(cx: &mut TestAppContext) {
    let (project, other, _) = begin("icon-wizard", cx);
    cx.update(|cx| open(None, cx));
    cx.run_until_parked();
    let mut window = view(1, cx).1;
    window.dispatch_action(NewProject);
    window.run_until_parked();
    assert!(asks(1, cx));
    from_outside(&[&other], cx);
    let demo = project.0.join("firmware/demo");
    assert_eq!(folders(cx), [Some(demo), None, Some(other)]);
}

#[gpui_kit::test]
fn a_folder_that_starts_the_program_is_not_lost(cx: &mut TestAppContext) {
    let project = Project::new("icon-start");
    let demo = project.0.join("firmware/demo");
    prepare(&remember(&project, &["firmware/demo"]), cx);
    // The system names it before there is a window.
    from_outside(&[&demo], cx);
    assert!(folders(cx).is_empty());
    cx.update(|cx| open(None, cx));
    cx.run_until_parked();
    assert_eq!(folders(cx), [Some(demo)]);
}

#[gpui_kit::test]
fn a_file_from_outside_opens_in_the_window_of_its_project(cx: &mut TestAppContext) {
    let (project, other, _) = begin("icon-file", cx);
    cx.update(|cx| open(Some(other.clone()), cx));
    cx.run_until_parked();
    // The test platform brings no new window to the front by itself.
    from_outside(&[&other], cx);
    assert!(is_in_front(1, cx));
    from_outside(&[&project.file("motor.c")], cx);
    let (first, _) = view(0, cx);
    let front = first.read_with(cx, |w, _| w.front().unwrap().path());
    assert_eq!(front, project.file("motor.c"));
    assert!(is_in_front(0, cx));
    assert_eq!(folders(cx).len(), 2);
}

/// Its session with the chip would end.
#[gpui_kit::test]
fn a_folder_dropped_on_a_project_opens_beside_it(cx: &mut TestAppContext) {
    let (project, other, _) = begin("drop-beside", cx);
    let demo = project.0.join("firmware/demo");
    let (first, mut window) = view(0, cx);
    focus_editor(&first, &mut window);
    window.simulate_input("x");
    // A hand moves the pointer before. Without it, GPUI finds nothing below it.
    window.simulate_mouse_move(point(px(200.), px(300.)), None, Modifiers::default());
    drop_on_window(std::slice::from_ref(&other), &mut window);
    assert_eq!(folders(cx), [Some(demo), Some(other)]);
    assert!(!asks(0, cx), "nothing is lost, so nothing is asked");
}

/// What still holds a closed window would keep its connection to the engine and
/// its clangd too.
#[gpui_kit::test]
fn a_closed_window_leaves_nothing(cx: &mut TestAppContext) {
    let (_project, other, _) = begin("closed-window", cx);
    let used: [(&str, &[Command]); 9] = [
        ("nothing", &[]),
        ("the debug page", &[|| Box::new(DebugMode)]),
        (
            "the memory",
            &[|| Box::new(DebugMode), || Box::new(ShowMemory)],
        ),
        ("Git", &[|| Box::new(ShowGit)]),
        ("the search", &[|| Box::new(SearchProject)]),
        ("the palette", &[|| Box::new(QuickOpen)]),
        ("the settings", &[|| Box::new(OpenSettings)]),
        ("a new project", &[|| Box::new(NewProject)]),
        (
            "two files",
            &[|| Box::new(SplitEditor), || Box::new(ToggleProblems)],
        ),
    ];
    let mut kept = Vec::new();
    for (name, actions) in used {
        cx.update(|cx| open(Some(other.clone()), cx));
        cx.run_until_parked();
        let (second, mut window) = view(1, cx);
        for action in actions {
            window.update(|window, cx| window.dispatch_action(action(), cx));
            window.run_until_parked();
        }
        let left = close(second, window, cx);
        assert_eq!(folders(cx).len(), 1, "{name}");
        if !left.is_empty() {
            kept.push((name, left));
        }
    }
    assert!(kept.is_empty(), "left after closing: {kept:?}");
}

/// Also not what waits for the next word of clangd.
#[gpui_kit::test]
fn a_closed_window_ends_its_clangd(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is missing");
        return;
    };
    let (_project, other, _) = begin("closed-clangd", cx);
    cx.update(|cx| {
        crate::preferences::use_clangd(&clangd, cx);
        open(Some(other), cx);
    });
    cx.run_until_parked();
    let (second, mut window) = view(1, cx);
    focus_editor(&second, &mut window);
    window.simulate_input("int x = ;");
    wait(&second, &mut window, "clangd", |w, cx| {
        w.assistant.read(cx).problems().count() > 0
    });
    let left = close(second, window, cx);
    assert!(left.is_empty(), "{left:?}");
}

/// On Linux, the system holds the text that was clicked last.
#[gpui_kit::test]
fn clangd_ends_with_its_window_also_if_somebody_holds_the_text(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is missing");
        return;
    };
    let (_project, other, _) = begin("held-clangd", cx);
    cx.update(|cx| {
        crate::preferences::use_clangd(&clangd, cx);
        open(Some(other), cx);
    });
    cx.run_until_parked();
    let (second, window) = view(1, cx);
    let assistant = second.read_with(&window, |w, _| w.assistant.clone());
    let runs = |cx: &TestAppContext| assistant.read_with(cx, |a, _| a.state() == State::Running);
    assert!(runs(cx));
    close(second, window, cx);
    assert!(!runs(cx));
}

/// Of the chip, of clangd or of the pages of the debugger, nothing holds it either.
#[gpui_kit::test]
fn a_closed_window_leaves_nothing_after_debugging(cx: &mut TestAppContext) {
    let Some((project, main)) = debug_project("closed-debugger") else {
        return;
    };
    let (_project, other, _) = begin_with(project, cx);
    cx.update(|cx| open(Some(other), cx));
    cx.run_until_parked();
    let (first, mut window) = view(0, cx);
    window.update(|window, cx| {
        first.update(cx, |w, cx| {
            w.open(main, window, cx);
            w.run_or_halt(window, cx);
        });
    });
    wait(&first, &mut window, "main", |w, _| {
        w.documents.first().is_some_and(|d| d.halted().is_some())
    });
    press(&mut window, "f5");
    wait(&first, &mut window, "samples", |w, cx| {
        let trace = w.session.read(cx).traces.get("ticks_ms");
        trace.is_some_and(|trace| trace.len() > 20)
    });
    let tabs = [
        Tab::Variables,
        Tab::Assembly,
        Tab::Memory,
        Tab::Peripherals,
        Tab::Timeline,
        Tab::Timing,
        Tab::Accesses,
        Tab::Program,
        Tab::Serial,
        Tab::Output,
        Tab::Plot,
    ];
    for tab in tabs {
        first.update(&mut window, |w, cx| {
            w.bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
        });
        settle(&window);
    }
    let left = close(first, window, cx);
    assert!(left.is_empty(), "{left:?}");
}

/// Somebody else is a second Blinkwright, or an editor.
#[gpui_kit::test]
fn the_last_window_that_saves_does_not_win(cx: &mut TestAppContext) {
    let (project, other, history) = begin("saves", cx);
    let demo = project.0.join("firmware/demo");
    let (first, mut window) = view(0, cx);
    let elsewhere = project.0.join("elsewhere");
    let mut known = settings::History::load(&history);
    known.add_folder(elsewhere.clone());
    known.projects_folder = Some(project.0.clone());
    known.save(&history).unwrap();
    window.update(|window, cx| {
        first.update(cx, |w, cx| w.switch_folder(other.clone(), window, cx));
    });
    window.run_until_parked();
    let now = settings::History::load(&history);
    assert_eq!(now.folders, [other, elsewhere, demo]);
    assert_eq!(now.projects_folder, Some(project.0.clone()));

    let file = project.0.join("settings/settings.toml");
    window.update(|_, cx| crate::preferences::init(Some(file.clone()), cx));
    let mut theirs = window.update(|_, cx| crate::preferences::get(cx).clone());
    theirs.editor.font_size = 19;
    theirs.save(&file).unwrap();
    window.update(|window, cx| {
        crate::preferences::change(window, cx, |s| s.theme = settings::Theme::Light);
    });
    let now = settings::Settings::load(&file).unwrap();
    assert_eq!(
        (now.editor.font_size, now.theme),
        (19, settings::Theme::Light)
    );
    // What cannot be read is not taken over.
    fs::write(&file, "font_size = [").unwrap();
    window.update(crate::preferences::read_again);
    let kept = window.update(|_, cx| crate::preferences::get(cx).editor.font_size);
    assert_eq!(kept, 19);
}

#[gpui_kit::test]
fn quitting_asks_in_each_window(cx: &mut TestAppContext) {
    let (project, other, _) = begin("quit-windows", cx);
    let (first, mut window) = view(0, cx);
    window.dispatch_action(OpenInNewWindow(other.clone()));
    window.run_until_parked();
    focus_editor(&first, &mut window);
    window.simulate_input("x");
    drop(first);

    // The window in front has nothing to save, the one behind it does.
    window.dispatch_action(Quit);
    window.run_until_parked();
    assert_eq!(folders(cx).len(), 2, "a window closed before the answer");
    assert!(asks(0, cx) && !asks(1, cx));
    assert!(is_in_front(0, cx));

    let mut window = view(0, cx).1;
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert_eq!(folders(cx).len(), 2, "who cancels goes on");

    let (first, mut window) = view(0, cx);
    window.simulate_keystrokes(&shortcut("s"));
    window.run_until_parked();
    drop(first);
    drop(window);
    cx.update(close_all);
    cx.run_until_parked();
    assert!(folders(cx).is_empty());
    let saved = fs::read_to_string(project.file("main.c")).unwrap();
    assert!(saved.starts_with('x'));
}

#[gpui_kit::test]
fn an_update_opens_all_projects_again(cx: &mut TestAppContext) {
    let (project, other, history) = begin("update-windows", cx);
    let (_, mut window) = view(0, cx);
    window.dispatch_action(OpenInNewWindow(other.clone()));
    window.dispatch_action(NewWindow);
    window.run_until_parked();
    let others = window.update(|window, cx| super::other_projects(window, cx));
    assert_eq!(others, std::slice::from_ref(&other));
    let gone = project.0.join("gone");
    cx.update(|cx| super::open_again_later(vec![other.clone(), gone], cx));
    assert_eq!(super::closed_by_an_update(Some(&history)), [other]);
    // Only once, and the recent projects are still there.
    assert!(super::closed_by_an_update(Some(&history)).is_empty());
    assert!(!settings::History::load(&history).folders.is_empty());
}

/// The page has the focus then, and not what is behind it.
#[gpui_kit::test]
fn restarts_for_an_update_from_its_page(cx: &mut TestAppContext) {
    let (_project, ..) = begin("restart-from-page", cx);
    let (workbench, mut window) = view(0, cx);
    window.update(|window, cx| {
        updating::set(Step::Ready("9.0.0".into()), cx);
        workbench.update(cx, |w, cx| w.open_settings(Page::Updates, window, cx));
    });
    window.run_until_parked();
    let button = window.debug_bounds("restart-to-update").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    drop((workbench, window));
    // If another project of this computer is at work, a message tells it.
    let is_answered = |cx: &mut TestAppContext| {
        folders(cx).is_empty() || {
            let mut window = view(0, cx).1;
            window.update(|window, cx| !window.notifications(cx).is_empty())
        }
    };
    let begin = Instant::now();
    while !is_answered(cx) {
        assert!(begin.elapsed() < Duration::from_secs(20), "nothing happens");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn tells_the_news_of_an_update_at_the_start(cx: &mut TestAppContext) {
    let (_project, other, _) = begin("news-window", cx);
    // As the program does it: right after it asked for a window.
    let news = updates::News::Returned("9.0.0".into());
    cx.update(|cx| {
        open(Some(other), cx);
        crate::updating::start(Some(news), cx);
    });
    // The clock stands still, so nobody asks GitHub.
    cx.run_until_parked();
    let told = |index| {
        let mut window = view(index, cx).1;
        window.update(|window, cx| window.notifications(cx).len())
    };
    assert_eq!(told(0) + told(1), 1, "one window tells it, not each");
}
