use std::{
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use gpui_kit::{
    AppContext as _, Entity, ExternalPaths, FileDropEvent, InputEvent as _, Modifiers, MouseButton,
    MouseDownEvent, OwnedMenuItem, TestAppContext, VisualTestContext,
    component::{
        WindowExt as _,
        input::{InputState, Position},
    },
    point, px, size,
};

use super::{Mode, Workbench};
use crate::debug::Tab;

/// A copy of the demo project. The folder goes away with the value, and so does
/// the turn to use the emulated chip.
pub(crate) struct Project(pub(crate) PathBuf, Option<MutexGuard<'static, ()>>);

impl Project {
    pub(crate) fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("blinkwright-{name}-{}", std::process::id()));
        let source = root.join("firmware/demo/src");
        fs::create_dir_all(&source).unwrap();
        for (name, text) in [
            ("main.c", include_str!("../../../firmware/demo/src/main.c")),
            (
                "motor.c",
                include_str!("../../../firmware/demo/src/motor.c"),
            ),
            (
                "motor.h",
                include_str!("../../../firmware/demo/src/motor.h"),
            ),
        ] {
            fs::write(source.join(name), text).unwrap();
        }
        Self(dunce::canonicalize(root).unwrap(), None)
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.0.join("firmware/demo/src").join(name)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        if self.1.is_some() {
            // The test only ends when nothing arrives any more.
            let folder = self.0.join("firmware/demo");
            if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
                client.call(&api::Disconnect {}).ok();
            }
        }
        fs::remove_dir_all(&self.0).ok();
    }
}

pub(crate) fn open(
    project: &Project,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, VisualTestContext) {
    start(Some(project.0.join("firmware/demo")), None, cx)
}

pub(crate) fn start(
    folder: Option<PathBuf>,
    history: Option<PathBuf>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, VisualTestContext) {
    // The engine answers from its own threads.
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        // No server: its answers would arrive at random times.
        crate::preferences::init(None, cx);
        crate::updating::init(cx);
        crate::preferences::use_clangd(Path::new("/missing/clangd"), cx);
        crate::load_theme(cx);
        crate::bind_keys(cx);
    });
    let mut workbench = None;
    let window = cx.add_window(|window, cx| {
        use gpui_kit::AppContext as _;
        let view = cx.new(|cx| Workbench::new(folder, history, window, cx));
        workbench = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    (workbench.unwrap(), cx)
}

pub(crate) fn shortcut(key: &str) -> String {
    let main = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{main}-{key}")
}

pub(crate) fn focus_editor(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let editor = workbench.read(cx).documents[0].editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    });
}

fn breakpoint_rows(workbench: &Entity<Workbench>, cx: &VisualTestContext) -> Vec<usize> {
    workbench.read_with(cx, |workbench, cx| {
        let breakpoints = workbench.breakpoints.read(cx);
        breakpoints.iter().map(|(_, row, _)| row).collect()
    })
}

#[gpui_kit::test]
fn edits_and_saves_a_file(cx: &mut TestAppContext) {
    let project = Project::new("edit");
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("// edited ");
    assert!(workbench.read_with(&cx, |w, _| w.documents[0].modified));
    cx.simulate_keystrokes(&shortcut("s"));
    assert!(!workbench.read_with(&cx, |w, _| w.documents[0].modified));
    let saved = fs::read_to_string(project.file("main.c")).unwrap();
    assert!(saved.starts_with("// edited #include <stdint.h>\n"));
}

#[gpui_kit::test]
fn closing_a_changed_file_asks_first(cx: &mut TestAppContext) {
    let project = Project::new("close");
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes(&shortcut("w"));
    assert_eq!(workbench.read_with(&cx, |w, _| w.documents.len()), 1);
    let may_close =
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.window_may_close(window, cx)));
    assert!(!may_close);
}

/// Only on Linux the button belongs to the title bar and not to the system.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn the_close_button_asks_first(cx: &mut TestAppContext) {
    use gpui_kit::{Decorations, Tiling};
    let project = Project::new("close-button");
    let (workbench, mut cx) = open(&project, cx);
    let window = cx.update(|window, _| window.window_handle());
    // As in a maximized window. Around others lies a shadow.
    let tiling = Tiling::tiled();
    cx.simulate_window_decorations_change(window, Decorations::Client { tiling });
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("x");
    cx.run_until_parked();
    let width = cx.update(|window, _| window.viewport_size().width);
    cx.simulate_click(point(width - px(17.), px(17.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1, "it closed without a question");
    cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
}

/// The tabs of three files, and which one is in front.
fn tabs(workbench: &Entity<Workbench>, cx: &VisualTestContext) -> (Vec<String>, String) {
    workbench.read_with(cx, |w, _| {
        let names: Vec<_> = w.documents.iter().map(|d| d.name().to_string()).collect();
        let active = names[w.active].clone();
        (names, active)
    })
}

#[gpui_kit::test]
fn a_tab_can_be_dragged_to_another_place(cx: &mut TestAppContext) {
    let project = Project::new("drag-tab");
    let (workbench, mut cx) = open(&project, cx);
    workbench.update_in(&mut cx, |w, window, cx| {
        w.open(project.file("motor.c"), window, cx);
        w.open(project.file("motor.h"), window, cx);
    });
    cx.run_until_parked();
    let drag = |from: &'static str, to: &'static str, cx: &mut VisualTestContext| {
        let from = cx.debug_bounds(from).unwrap().center();
        let to = cx.debug_bounds(to).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for place in [from + point(px(8.), px(0.)), to] {
            cx.simulate_mouse_move(place, MouseButton::Left, Modifiers::default());
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    drag("tab-2", "tab-0", &mut cx);
    let expected = ["motor.h", "main.c", "motor.c"].map(String::from).to_vec();
    assert_eq!(tabs(&workbench, &cx), (expected, "motor.h".into()));
    // The free space behind the tabs is the end.
    drag("tab-1", "after-tabs", &mut cx);
    let expected = ["motor.h", "motor.c", "main.c"].map(String::from).to_vec();
    assert_eq!(tabs(&workbench, &cx).0, expected);
}

#[gpui_kit::test]
fn closing_other_tabs_asks_once_and_keeps_this_one(cx: &mut TestAppContext) {
    let project = Project::new("close-others");
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("x");
    let paths = ["main.c", "motor.c"]
        .map(|name| project.file(name))
        .to_vec();
    workbench.update_in(&mut cx, |w, window, cx| {
        w.open(project.file("motor.c"), window, cx);
        w.open(project.file("motor.h"), window, cx);
        w.close_tabs(paths.clone(), window, cx);
    });
    assert_eq!(tabs(&workbench, &cx).0.len(), 3);
    cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
    cx.simulate_keystrokes(&shortcut("z"));
    cx.update(|window, cx| window.close_all_dialogs(cx));
    // Without changes there is nothing to ask.
    workbench.update_in(&mut cx, |w, window, cx| {
        w.close_tabs(vec![project.file("motor.c")], window, cx);
    });
    let left = ["main.c", "motor.h"].map(String::from).to_vec();
    assert_eq!(tabs(&workbench, &cx).0, left);
}

/// In full screen, macOS takes its buttons out of the window.
#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn the_name_moves_to_the_edge_in_full_screen(cx: &mut TestAppContext) {
    let project = Project::new("full-screen");
    let (_workbench, mut cx) = open(&project, cx);
    let places = |cx: &mut VisualTestContext| {
        let middle = cx.update(|window, _| window.viewport_size().width / 2.);
        let mode = cx.debug_bounds("mode").unwrap().center().x;
        let name = cx.debug_bounds("name").unwrap().left();
        (name, (mode - middle).abs() <= px(1.))
    };
    let change = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.toggle_fullscreen();
            // The system reports another size, the test platform does not.
            window.refresh();
            window.draw(cx).clear(cx);
        });
    };
    assert_eq!(places(&mut cx), (px(80.), true));
    change(&mut cx);
    assert_eq!(places(&mut cx), (px(12.), true));
    change(&mut cx);
    assert_eq!(places(&mut cx), (px(80.), true));
}

/// Windows moves the window with its title bar. If a press is not taken there,
/// it never tells that the mouse was released, and the button does nothing.
#[gpui_kit::test]
fn the_buttons_of_the_title_bar_take_the_press(cx: &mut TestAppContext) {
    let project = Project::new("title-bar");
    let (_workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    cx.run_until_parked();
    let taken = |name: &'static str, cx: &mut VisualTestContext| {
        let position = cx.debug_bounds(name).expect(name).center();
        cx.simulate_mouse_move(position, None, Modifiers::default());
        let press = MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        };
        cx.update(|window, cx| {
            !window
                .dispatch_event(press.to_platform_input(), cx)
                .propagate
        })
    };
    for name in ["title-target", "title-build", "title-upload", "title-run"] {
        assert!(taken(name, &mut cx), "{name}");
    }
}

#[gpui_kit::test]
fn typing_replaces_the_suggested_search(cx: &mut TestAppContext) {
    let project = Project::new("search-again");
    let (workbench, mut cx) = open(&project, cx);
    let field = |cx: &VisualTestContext| {
        let input = workbench.read_with(cx, |w, cx| w.search.read(cx).input.clone());
        input.read_with(cx, |input, _| input.value().to_string())
    };
    workbench.update_in(&mut cx, |w, window, cx| {
        let editor = w.documents[0].editor.clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(0..2, cx));
        w.search_project(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(field(&cx).len(), 2);
    cx.simulate_input("speed");
    assert_eq!(field(&cx), "speed");
    // The same without a selected word: the last search is replaced.
    workbench.update_in(&mut cx, |w, window, cx| {
        let editor = w.documents[0].editor.clone();
        editor.update(cx, |editor, cx| editor.set_selected_range(0..0, cx));
        w.search_project(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(field(&cx), "speed");
    cx.simulate_input("motor");
    assert_eq!(field(&cx), "motor");
}

#[gpui_kit::test]
fn folded_sections_of_the_debug_panel_stay_folded(cx: &mut TestAppContext) {
    let project = Project::new("folded");
    let history = project.0.join("settings/history.toml");
    let folder = project.0.join("firmware/demo");
    let (workbench, mut cx) = start(Some(folder), Some(history.clone()), cx);
    // The guide for a new project.
    cx.update(|window, cx| window.close_all_dialogs(cx));
    workbench.update(&mut cx, |w, cx| w.set_mode(Mode::Debug, cx));
    cx.run_until_parked();
    let watch = |cx: &mut VisualTestContext| {
        let place = cx.debug_bounds("section-watch").unwrap();
        cx.simulate_click(place.center(), Modifiers::default());
        cx.run_until_parked();
        settings::History::load(&history).folded_sections
    };
    assert_eq!(watch(&mut cx), ["watch"]);
    assert!(watch(&mut cx).is_empty());
}

#[gpui_kit::test]
fn a_segment_of_a_hex_file_leads_to_its_record(cx: &mut TestAppContext) {
    let project = Project::new("hex");
    let file = project.file("program.hex");
    let mut text = String::from(":020000040800F2\n");
    text.push_str(":0400100001020304E2\n:0100200007D8\n:00000001FF\n");
    fs::write(&file, text).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let row = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.documents[w.active].editor.read(cx).cursor_position().line
        })
    };
    workbench.update_in(&mut cx, |w, window, cx| {
        w.open(file.clone(), window, cx);
        crate::preview::show(&w.documents[w.active], window, cx);
    });
    cx.run_until_parked();
    let place = cx.debug_bounds("record-3").unwrap().center();
    cx.simulate_click(place, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(row(&cx), 2);
    cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));

    // An address in the middle of a record.
    workbench.update_in(&mut cx, |w, window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).default_value("0x08000012"));
        let snapshot = crate::preview::Snapshot::new(&w.documents[w.active], cx);
        cx.defer_in(window, move |_, window, cx| {
            snapshot.show_address(&input, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(row(&cx), 1);
}

#[gpui_kit::test]
fn the_chosen_application_is_remembered(cx: &mut TestAppContext) {
    let project = Project::new("application");
    let history = project.0.join("settings/history.toml");
    let file = project.file("motor.uvprojx");
    let program = project.file("uVision.app");
    fs::write(&file, "").unwrap();
    fs::write(&program, "").unwrap();
    let folder = project.0.join("firmware/demo");
    let (workbench, cx) = start(Some(folder), Some(history.clone()), cx);
    workbench.read_with(&cx, |w, _| {
        assert_eq!(w.open_external_label(&file), "Open in its application");
    });
    let mut cx = cx;
    workbench.update(&mut cx, |w, _| {
        w.remember_application(&file, program.clone());
        assert_eq!(w.open_external_label(&file), "Open in uVision");
    });
    let known = settings::History::load(&history).applications;
    assert_eq!(known.get("uvprojx"), Some(&program));
}

#[gpui_kit::test]
fn files_changed_outside_are_read_again(cx: &mut TestAppContext) {
    let project = Project::new("outside");
    let (workbench, mut cx) = open(&project, cx);
    fs::write(project.file("main.c"), "int other;\n").unwrap();
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.refresh(window, cx)));
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(w.documents[0].editor.read(cx).value(), "int other;\n");
        assert!(!w.documents[0].modified);
    });

    // Changes made here are never thrown away.
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("// mine ");
    fs::write(project.file("main.c"), "int third;\n").unwrap();
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.refresh(window, cx)));
    workbench.read_with(&cx, |w, cx| {
        assert!(w.documents[0].editor.read(cx).value().contains("// mine"));
        assert!(w.documents[0].modified);
    });
}

#[gpui_kit::test]
fn a_renamed_file_keeps_its_tab_and_breakpoints(cx: &mut TestAppContext) {
    let project = Project::new("rename");
    let (workbench, mut cx) = open(&project, cx);
    let (old, new) = (project.file("main.c"), project.file("app.c"));
    cx.update(|_, cx| {
        workbench.update(cx, |w, cx| {
            w.toggle_breakpoint(45, cx);
            crate::files::rename(&old, &new).unwrap();
            w.renamed(&old, &new, cx);
        });
    });
    cx.run_until_parked();
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(w.documents[0].path(), new);
        assert!(w.breakpoints.read(cx).in_file(&new).eq([(45, true)]));
        assert!(w.all_files.contains(&new) && !w.all_files.contains(&old));
    });
}

#[gpui_kit::test]
fn a_click_beside_the_line_sets_a_breakpoint(cx: &mut TestAppContext) {
    let project = Project::new("click");
    let (workbench, mut cx) = open(&project, cx);
    let row = workbench.read_with(&cx, |w, cx| {
        let bounds = w.documents[0].editor.read(cx).row_bounds(4);
        bounds.expect("the first lines are visible")
    });
    let place = point(row.left() + px(8.), row.center().y);
    cx.simulate_click(place, Modifiers::default());
    assert_eq!(breakpoint_rows(&workbench, &cx), [4]);
    cx.simulate_click(place, Modifiers::default());
    assert_eq!(breakpoint_rows(&workbench, &cx), [0; 0]);

    // A new line above moves it.
    cx.simulate_click(place, Modifiers::default());
    focus_editor(&workbench, &mut cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(breakpoint_rows(&workbench, &cx), [5]);
}

/// A project that runs the real demo program on the emulated chip. `None`
/// without QEMU or without a build of the demo.
pub(crate) fn debug_project(name: &str) -> Option<(Project, PathBuf)> {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo");
    let demo = dunce::canonicalize(demo).unwrap();
    let program = demo.join("build/motor-control.elf");
    if tools::find(tools::Tool::Emulator, None).is_none() || !program.is_file() {
        eprintln!("skipped: QEMU or the demo program is missing");
        return None;
    }
    let mut project = Project::new(name);
    // Several emulated chips at once keep all cores of a small computer busy,
    // and then the tests wait too long.
    static TURN: Mutex<()> = Mutex::new(());
    project.1 = Some(TURN.lock().unwrap_or_else(PoisonError::into_inner));
    let mut file = project::Project::default();
    file.target.chip = "STM32F407VG".into();
    file.debug.probe = "emulator".into();
    file.debug.watch = vec!["ticks_ms".into()];
    file.build.program = program.to_str().unwrap().into();
    let folder = project.0.join("firmware/demo");
    fs::remove_dir_all(folder.join("src")).unwrap();
    file.save(&folder).unwrap();
    Some((project, demo.join("src/main.c")))
}

/// Lets the engine work, which lives on real threads, until something is true.
pub(crate) fn wait(
    workbench: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Workbench, &gpui_kit::App) -> bool,
) {
    let begin = Instant::now();
    while !workbench.read_with(cx, |w, cx| done(w, cx)) {
        assert!(
            begin.elapsed() < Duration::from_secs(60),
            "waiting for {what}, {}",
            workbench.read_with(cx, |w, cx| format!("{:?}", w.session.read(cx).state()))
        );
        std::thread::sleep(Duration::from_millis(5));
        // `advance_clock` would run until nothing arrives any more.
        let clock = cx.dispatcher.scheduler().clock();
        clock.advance(Duration::from_millis(5));
        settle(cx);
    }
}

/// Like `run_until_parked`, but it ends also while a program runs. Its samples
/// can arrive faster than a slow computer draws them.
pub(crate) fn settle(cx: &VisualTestContext) {
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_millis(200) && cx.executor().tick() {}
}

/// Presses a key while the emulated chip can be running.
pub(crate) fn press(cx: &mut VisualTestContext, key: &'static str) {
    let key = gpui_kit::Keystroke::parse(key);
    let key = key.unwrap();
    cx.update(|window, cx| window.dispatch_keystroke(key, cx));
    settle(cx);
}

#[gpui_kit::test]
fn a_linker_map_shows_what_the_program_really_uses(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("measured-map") else {
        return;
    };
    let map = project.0.join("firmware/demo/firmware.map");
    let text = "Memory Configuration\n\n\
        Name             Origin             Length             Attributes\n\
        RAM              0x20000000         0x00020000         xrw\n\
        *default*        0x00000000         0xffffffff\n\n\
        Linker script and memory map\n\n\
        .data           0x20000000       0x10\n";
    fs::write(&map, text).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let shown = |cx: &mut VisualTestContext| {
        workbench.update_in(cx, |w, window, cx| {
            assert!(w.open(map.clone(), window, cx));
            crate::preview::show(&w.documents[w.active], window, cx);
        });
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(5));
            settle(cx);
            if cx.debug_bounds("measured").is_some() {
                return true;
            }
        }
        false
    };
    // Nothing runs, so there is nothing to measure, and no engine starts.
    assert!(!shown(&mut cx));
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        window.close_all_dialogs(cx);
        workbench.update(cx, |w, cx| w.run_or_halt(window, cx));
    });
    wait(&workbench, &mut cx, "the use of the stack", |w, cx| {
        w.session.read(cx).stack_use.is_some()
    });
    assert!(shown(&mut cx));
}

#[gpui_kit::test]
fn tells_who_else_halted_the_program(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("who") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.run_or_halt(window, cx));
    });
    wait(&workbench, &mut cx, "main", |w, cx| {
        w.session.read(cx).stop().is_some()
    });
    let other = client::Client::connect_existing(&project.0.join("firmware/demo"), |_| {}).unwrap();
    other.introduce("Helper");
    other.call(&api::Run {}).unwrap();
    other.call(&api::Pause {}).unwrap();
    wait(&workbench, &mut cx, "the other's halt", |w, cx| {
        w.session.read(cx).stopped_by() == Some("Helper")
    });
    let expected = "Helper let the program run.\nHelper halted the program.";
    wait(&workbench, &mut cx, "the actions of the other", |w, cx| {
        w.session.read(cx).output.to_text().contains(expected)
    });

    // Its own halt needs no name.
    press(&mut cx, "f5");
    wait(&workbench, &mut cx, "running", |w, cx| {
        *w.session.read(cx).state() == api::State::Running
    });
    press(&mut cx, "f5");
    wait(&workbench, &mut cx, "its own halt", |w, cx| {
        let session = w.session.read(cx);
        session.stop().is_some_and(|stop| stop.by.is_some()) && session.stopped_by().is_none()
    });
}

/// An assistant or the command line had connected the chip. The window did not
/// know which one it was, and had no tabs for what its pin SWO or its threads
/// tell.
#[gpui_kit::test]
fn knows_the_chip_that_another_program_connects(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("other-connects") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.run_or_halt(window, cx));
    });
    wait(&workbench, &mut cx, "main", |w, cx| {
        w.session.read(cx).stop().is_some()
    });
    let other = client::Client::connect_existing(&project.0.join("firmware/demo"), |_| {}).unwrap();
    other.call(&api::Disconnect {}).unwrap();
    wait(&workbench, &mut cx, "the end", |w, cx| {
        w.session.read(cx).connection().is_none()
    });
    other.call(&api::Connect { program: true }).unwrap();
    wait(&workbench, &mut cx, "the chip of the other", |w, cx| {
        let connection = w.session.read(cx).connection();
        connection.is_some_and(|connection| connection.core == "Cortex-M4")
    });
}

#[gpui_kit::test]
fn debugs_the_demo(cx: &mut TestAppContext) {
    let Some((project, main)) = debug_project("debug") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    let source = fs::read_to_string(&main).unwrap();
    let row = |text: &str| source.lines().position(|line| line.contains(text)).unwrap();
    let stop = row("motor_step(&motor");
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.open(main.clone(), window, cx);
            w.toggle_breakpoint(stop, cx);
            w.run_or_halt(window, cx);
        });
    });
    let halted = |row: usize| {
        move |w: &Workbench, _: &gpui_kit::App| {
            w.documents.first().and_then(|d| d.halted()) == Some(row)
        }
    };
    wait(
        &workbench,
        &mut cx,
        "main",
        halted(row("    board_init();")),
    );
    assert!(workbench.read_with(&cx, |w, _| w.mode == Mode::Debug));

    press(&mut cx, "f5");
    wait(&workbench, &mut cx, "breakpoint", halted(stop));
    wait(&workbench, &mut cx, "values", |w, cx| {
        let session = w.session.read(cx);
        let watched = session.watch.rows()[0].variable().is_some();
        let has_locals = !session.locals.rows().is_empty();
        watched && has_locals && session.frames.len() == 2 && session.registers.len() > 16
    });
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(w.cursor(cx), Some(Position::new(stop as u32, 0)));
        let locals = w.session.read(cx).locals.rows();
        assert!(locals.iter().any(|row| row.name == "now"));
    });

    press(&mut cx, "f10");
    let next = halted(row("pwm_set_duty(motor.duty)"));
    wait(&workbench, &mut cx, "step", next);

    // A changed value arrives in the program and comes back.
    cx.update(|_, cx| {
        workbench.update(cx, |w, cx| {
            w.toggle_breakpoint(stop, cx);
            w.session.update(cx, |session, cx| {
                session.assign("ticks_ms".into(), "777".into(), cx);
            });
        });
    });
    wait(&workbench, &mut cx, "assignment", |w, cx| {
        let rows = w.session.read(cx).watch.rows();
        rows[0].variable().is_some_and(|v| v.text == "777")
    });

    press(&mut cx, "f5");
    wait(&workbench, &mut cx, "samples", |w, cx| {
        let trace = w.session.read(cx).traces.get("ticks_ms");
        trace.is_some_and(|trace| trace.len() > 20)
    });
    let variables = workbench.read_with(&cx, |w, cx| w.bottom.read(cx).variables());
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            let bottom = &w.bottom;
            bottom.update(cx, |bottom, cx| bottom.select(Tab::Variables, cx));
        });
        let search = variables.read(cx).search();
        search.update(cx, |search, cx| search.set_value("TICKS", window, cx));
    });
    wait(&workbench, &mut cx, "static variables", |_, cx| {
        let view = variables.read(cx);
        view.names(cx) == ["ticks_ms"] && view.value("ticks_ms").is_some()
    });
    // Other packages, such as the Pico SDK, bring files of their own chips.
    let is_st = |file: &std::path::PathBuf| {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        name.to_uppercase().starts_with("STM32F4")
    };
    if tools::register_files().iter().any(is_st) {
        let peripherals = workbench.read_with(&cx, |w, cx| w.bottom.read(cx).peripherals());
        cx.update(|_, cx| {
            workbench.update(cx, |w, cx| {
                w.bottom
                    .update(cx, |bottom, cx| bottom.select(Tab::Peripherals, cx));
            });
            peripherals.update(cx, |view, cx| view.show("USART2", cx));
        });
        wait(&workbench, &mut cx, "registers", |_, cx| {
            let values = peripherals.read(cx).read_values();
            values.contains_key("USART2.SR") && !values.contains_key("USART2.DR")
        });
        cx.update(|window, cx| {
            peripherals.update(cx, |view, cx| {
                let search = view.search();
                search.update(cx, |search, cx| search.focus(window, cx));
                view.add_group("Motor", Some("TIM2.CR1".into()), cx);
                view.toggle_member("Motor", "USART2.SR", cx);
                view.toggle_member("Motor", "USART2.DR", cx);
                view.show_group("Motor", cx);
            });
        });
        for key in ["t", "i", "m", "2", ".", "c", "r"] {
            press(&mut cx, key);
        }
        wait(&workbench, &mut cx, "a group", |_, cx| {
            let values = peripherals.read(cx).read_values();
            let harmless = values.contains_key("USART2.SR") && !values.contains_key("USART2.DR");
            values.contains_key("TIM2.CR1") && harmless
        });
        wait(&workbench, &mut cx, "found registers", |_, cx| {
            peripherals
                .read(cx)
                .found()
                .iter()
                .any(|path| path == "TIM2.CR2")
        });
        cx.update(|_, cx| {
            peripherals.update(cx, |view, cx| view.read_by_hand("USART2.DR", cx));
        });
        wait(&workbench, &mut cx, "received data by hand", |_, cx| {
            peripherals.read(cx).read_values().contains_key("USART2.DR")
        });
    }

    // A breakpoint that is switched off keeps its place in the list only.
    let taken = |wanted: usize| {
        move |w: &Workbench, cx: &gpui_kit::App| {
            let slots = w.session.read(cx).slots;
            slots.is_some_and(|slots| slots.lines_used == wanted)
        }
    };
    let enable = |enabled: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            workbench.update(cx, |w, cx| {
                w.breakpoints.update(cx, |breakpoints, cx| {
                    breakpoints.set_enabled(&main, stop, enabled);
                    cx.notify();
                });
            });
        });
    };
    cx.update(|_, cx| workbench.update(cx, |w, cx| w.toggle_breakpoint(stop, cx)));
    wait(&workbench, &mut cx, "a stop", halted(stop));
    enable(false, &mut cx);
    wait(&workbench, &mut cx, "a free place", taken(0));
    let listed = workbench.read_with(&cx, |w, cx| {
        let breakpoints = w.breakpoints.read(cx);
        breakpoints.in_file(&main).collect::<Vec<_>>()
    });
    assert_eq!(listed, [(stop, false)]);
    enable(true, &mut cx);
    wait(&workbench, &mut cx, "a taken place", taken(1));

    press(&mut cx, "shift-f5");
    wait(&workbench, &mut cx, "the end", |w, cx| {
        *w.session.read(cx).state() == api::State::Disconnected
    });
    assert_eq!(
        workbench.read_with(&cx, |w, _| w.documents[0].halted()),
        None
    );
}

#[gpui_kit::test]
fn writing_a_program_keeps_the_page(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("write") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    workbench.update(&mut cx, |w, cx| {
        assert!(w.mode == Mode::Edit);
        w.session
            .update(cx, |session, cx| session.write_program(cx));
    });
    wait(&workbench, &mut cx, "the program", |w, cx| {
        assert!(w.mode == Mode::Edit);
        !w.session.read(cx).is_writing()
    });
}

/// The answer can arrive before the events, so only they can tell what follows.
#[gpui_kit::test]
fn only_debugging_opens_its_page(cx: &mut TestAppContext) {
    let (workbench, mut cx) = open(&Project::new("purpose"), cx);
    for (debugs, mode) in [(false, Mode::Edit), (true, Mode::Debug)] {
        let action = "Connecting".into();
        let event = api::Event::State(api::State::Busy { action, debugs });
        workbench.update(&mut cx, |w, cx| {
            w.session
                .update(cx, |session, cx| session.receive(event, cx));
        });
        assert!(workbench.read_with(&cx, |w, _| w.mode == mode));
    }
}

#[gpui_kit::test]
fn the_halted_line_stays_in_view_beside_the_debugger(cx: &mut TestAppContext) {
    let project = Project::new("view");
    let lines: Vec<_> = (1..=200).map(|line| format!("int v{line};")).collect();
    fs::write(project.file("main.c"), lines.join("\n")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let rows = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            let editor = w.documents[w.active].editor.read(cx);
            editor.visible_row_range().unwrap()
        })
    };
    cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
    cx.run_until_parked();
    // Still seen without the panels of the debugger.
    let row = rows(&cx).end - 3;
    let place = api::Location {
        file: project.file("main.c"),
        line: row as u32 + 1,
    };
    workbench.update_in(&mut cx, |w, window, cx| {
        w.session
            .update(cx, |session, cx| session.show_stop(place, cx));
        w.mode = Mode::Debug;
        w.show_halted_line(window, cx);
    });
    cx.run_until_parked();
    assert!(!rows(&cx).contains(&row), "{:?} {row}", rows(&cx));
    for _ in 0..3 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    assert!(rows(&cx).contains(&row), "{:?} {row}", rows(&cx));
}

#[gpui_kit::test]
fn the_buttons_of_a_breakpoint_appear_under_the_pointer(cx: &mut TestAppContext) {
    let project = Project::new("point-buttons");
    let (workbench, mut cx) = open(&project, cx);
    cx.simulate_resize(gpui_kit::size(px(1200.), px(900.)));
    workbench.update_in(&mut cx, |w, window, cx| {
        w.breakpoints.update(cx, |breakpoints, cx| {
            breakpoints.toggle(&project.file("main.c"), 3);
            cx.notify();
        });
        w.mode = Mode::Debug;
        window.close_all_dialogs(cx);
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.debug_bounds("point-0").unwrap().center();
    assert!(cx.debug_bounds("point-buttons-0").is_none());
    cx.simulate_mouse_move(row, None, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("point-buttons-0").is_some());
}

#[gpui_kit::test]
fn stops_by_rules_and_variables(cx: &mut TestAppContext) {
    let Some((project, main)) = debug_project("rules") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    let source = fs::read_to_string(&main).unwrap();
    let row = source.lines().position(|l| l.contains("motor_step(&motor"));
    let row = row.unwrap();
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.open(main.clone(), window, cx);
            w.breakpoints.update(cx, |breakpoints, cx| {
                let rule = api::Rule {
                    message: "now {now}".into(),
                    ..api::Rule::default()
                };
                breakpoints.set_rule(&main, row, rule);
                let watchpoint = api::Watchpoint {
                    expression: "ticks_ms".into(),
                    access: api::Access::Change,
                    rule: api::Rule {
                        // On a busy computer, 30 can come before the line above.
                        condition: "ticks_ms >= 30 && motor.integral > 0".into(),
                        ..api::Rule::default()
                    },
                };
                breakpoints.set_variable(None, watchpoint);
                cx.notify();
            });
            w.run_or_halt(window, cx);
        });
    });
    let stopped = |reason: api::Reason| {
        move |w: &Workbench, cx: &gpui_kit::App| {
            let session = w.session.read(cx);
            session.stop().is_some_and(|stop| stop.reason == reason)
        }
    };
    wait(&workbench, &mut cx, "main", stopped(api::Reason::Start));
    press(&mut cx, "f5");
    wait(
        &workbench,
        &mut cx,
        "the variable",
        stopped(api::Reason::Watchpoint),
    );
    workbench.read_with(&cx, |w, cx| {
        let session = w.session.read(cx);
        let stop = session.stop().unwrap();
        let [explanation] = &stop.explanation[..] else {
            panic!("{:?}", stop.explanation);
        };
        let numbers = explanation.strip_prefix("ticks_ms changed from ");
        let (old, new) = numbers.and_then(|both| both.split_once(" to ")).unwrap();
        let [old, new] = [old, new].map(|number| number.parse::<u32>().unwrap());
        assert!(new >= 30 && new == old + 1, "{explanation}");
        let log = session.log.to_text();
        assert!(log.lines().any(|line| line.starts_with("now ")), "{log}");
    });

    // The dialogs show what is set.
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.edit_breakpoint(row, window, cx);
        });
    });
    settle(&cx);
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        window.close_dialog(cx);
        workbench.update(cx, |w, cx| w.stop_at_variable(window, cx));
    });
    settle(&cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn marks_lines_without_code(cx: &mut TestAppContext) {
    let Some((project, main)) = debug_project("marks") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.open(main.clone(), window, cx);
            w.toggle_breakpoint(0, cx);
        });
    });
    // Known from the compiled program, without a connection to a chip.
    wait(&workbench, &mut cx, "the state", |w, cx| {
        let state = w.breakpoints.read(cx).state(&main, 0);
        state == Some(&api::BreakpointState::NoCode)
    });
}

#[gpui_kit::test]
fn a_saved_state_opens_without_the_chip(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("saved") else {
        return;
    };
    let file = project.0.join("crash.bwstate");
    let (workbench, mut cx) = open(&project, cx);
    let session = workbench.read_with(&cx, |w, _| w.session.clone());
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
    let halted = |w: &Workbench, cx: &gpui_kit::App| w.session.read(cx).state().is_halted();
    wait(&workbench, &mut cx, "main", halted);
    cx.update(|_, cx| session.update(cx, |session, cx| session.save_state(file.clone(), cx)));
    wait(&workbench, &mut cx, "the file", |_, _| {
        file.metadata().is_ok_and(|file| file.len() > 1000)
    });
    cx.update(|_, cx| session.update(cx, |session, cx| session.disconnect(cx)));
    wait(&workbench, &mut cx, "the end", |w, cx| {
        *w.session.read(cx).state() == api::State::Disconnected
    });
    cx.update(|_, cx| session.update(cx, |session, cx| session.open_state(file.clone(), cx)));
    wait(&workbench, &mut cx, "the saved state", |w, cx| {
        let connection = w.session.read(cx).connection();
        halted(w, cx) && connection.is_some_and(|connection| connection.saved)
    });
}

#[gpui_kit::test]
fn debugging_needs_a_chip(cx: &mut TestAppContext) {
    let project = Project::new("setup");
    let (workbench, mut cx) = open(&project, cx);
    cx.simulate_keystrokes("f5");
    cx.run_until_parked();
    // The guide opens instead.
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(*w.session.read(cx).state(), api::State::Disconnected);
    });
}

#[gpui_kit::test]
fn checking_versions_shows_the_whole_error(cx: &mut TestAppContext) {
    let project = Project::new("lock-error");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("blinkwright.lock"), "format = [").unwrap();
    fs::write(folder.join("CMakeLists.txt"), "project(demo)").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.open_settings(crate::preferences::Page::Needs, window, cx)
        });
    });
    cx.run_until_parked();
    let button = cx.debug_bounds("Check versions").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    let result = cx.debug_bounds("lock-result").unwrap();
    let viewport = cx.debug_bounds("settings-viewport").unwrap();
    assert!(
        result.bottom() <= viewport.bottom(),
        "{result:?} in {viewport:?}"
    );
}

#[gpui_kit::test]
fn every_settings_page_opens(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("settings");
    let (workbench, mut cx) = open(&project, cx);
    for page in Page::USER.into_iter().chain(Page::PROJECT) {
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.open_settings(page, window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx), "{page:?}");
            window.close_dialog(cx);
        });
        cx.run_until_parked();
    }
}

/// A long text pushed the choice beside it out of the page, so nobody could go
/// back to another one. In a narrow window, each text is long.
#[gpui_kit::test]
fn a_long_description_leaves_its_control_in_place(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let (workbench, mut cx) = start(None, None, cx);
    cx.simulate_resize(size(px(760.), px(700.)));
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Assistants, window, cx));
    });
    cx.run_until_parked();
    let levels = "control of What it may do";
    let before = cx.debug_bounds(levels).unwrap();
    let last = point(before.right() - px(20.), before.center().y);
    cx.simulate_click(last, Modifiers::default());
    cx.run_until_parked();
    let after = cx.debug_bounds(levels).unwrap();
    assert_eq!(after.right(), before.right());
    assert_eq!(after.size.width, before.size.width);
    let others = cx.debug_bounds("control of Your assistant").unwrap();
    assert_eq!(after.right(), others.right());
}

/// Presses and releases keys, as a hand does. Where the Tab key stops is known
/// only after a picture, and a control reacts when the key is released.
pub(crate) fn type_keys(keys: &'static str, cx: &mut VisualTestContext) {
    for key in keys.split(' ') {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
        cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    }
    cx.run_until_parked();
}

/// The Tab key reaches the list of pages, and Enter belongs to what has the focus.
#[gpui_kit::test]
fn the_settings_need_no_mouse(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("settings-keys");
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Appearance, window, cx));
    });
    cx.run_until_parked();
    let is_open = |cx: &mut VisualTestContext| cx.update(|w, cx| w.has_active_dialog(cx));
    let shows = |name: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(name).is_some();
    assert!(shows("page-Appearance", &mut cx));
    // A page begins with the focus on one of its controls. The list and the
    // colours stand before it.
    type_keys("shift-tab shift-tab down enter", &mut cx);
    assert!(shows("page-Editing", &mut cx), "the arrow and Enter choose");
    type_keys("up space", &mut cx);
    assert!(shows("page-Appearance", &mut cx));

    // The colours come next. Enter closed the page there.
    let theme = |cx: &mut VisualTestContext| cx.update(|_, cx| crate::preferences::get(cx).theme);
    let before = theme(&mut cx);
    type_keys("tab right enter", &mut cx);
    assert!(is_open(&mut cx));
    assert_ne!(theme(&mut cx), before);
    type_keys("escape", &mut cx);
    assert!(!is_open(&mut cx));
}

/// The Tab key went on to fields below the visible part, and nobody saw them.
#[gpui_kit::test]
fn a_page_scrolls_to_what_the_tab_key_reaches(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("settings-scroll");
    let (workbench, mut cx) = open(&project, cx);
    cx.simulate_resize(gpui_kit::size(px(960.), px(600.)));
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Build, window, cx));
    });
    cx.run_until_parked();
    let is_seen = |cx: &mut VisualTestContext| {
        let page = cx.debug_bounds("settings-viewport").unwrap();
        let field = cx.debug_bounds("field-Stop at").unwrap();
        page.top() <= field.top() && field.bottom() <= page.bottom()
    };
    assert!(!is_seen(&mut cx), "the window is too large for this test");
    let was_reached = (0..12).any(|_| {
        type_keys("tab", &mut cx);
        is_seen(&mut cx)
    });
    assert!(was_reached);
}

/// Its tools were cut off, and the address had no room at all.
#[gpui_kit::test]
fn all_tools_of_the_memory_fit_into_a_small_window(cx: &mut TestAppContext) {
    let project = Project::new("narrow-memory");
    let (workbench, mut cx) = open(&project, cx);
    workbench.update_in(&mut cx, |w, window, cx| {
        w.mode = Mode::Debug;
        window.close_all_dialogs(cx);
        let bottom = w.bottom.clone();
        bottom.update(cx, |bottom, cx| bottom.select(Tab::Memory, cx));
        cx.notify();
    });
    for width in [960., 1214., 1600.] {
        cx.simulate_resize(gpui_kit::size(px(width), px(600.)));
        cx.run_until_parked();
        let address = cx.debug_bounds("memory-address").unwrap();
        assert!(address.size.width >= px(200.), "{address:?} at {width}");
        for tool in [
            "memory-Search",
            "memory-Fill",
            "memory-Save",
            "memory-Compare",
            "memory-Check flash",
        ] {
            let tool = cx.debug_bounds(tool).expect(tool);
            assert!(tool.right() <= px(width), "{tool:?} at {width}");
            assert!(tool.bottom() <= px(600.), "{tool:?} at {width}");
        }
    }
}

/// The switch also changes the options of the program, and takes them back.
#[gpui_kit::test]
fn the_radio_stays_alive_with_one_switch(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("keep-radio");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    fs::write(folder.join("prj.conf"), "CONFIG_BT=y\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Build, window, cx));
    });
    cx.run_until_parked();
    // Only a J-Link can do it.
    assert!(cx.debug_bounds("keep-radio").is_none());
    cx.update(|_, cx| {
        let project = workbench.read(cx).project.clone();
        project.update(cx, |file, cx| {
            file.change(|project| project.debug.probe = "jlink".into(), cx);
        });
    });
    cx.run_until_parked();
    let options = || fs::read_to_string(folder.join("prj.conf")).unwrap();
    for on in [true, false] {
        let place = cx.debug_bounds("keep-radio").unwrap().center();
        cx.simulate_click(place, Modifiers::none());
        wait(&workbench, &mut cx, "the project", |workbench, cx| {
            workbench.project.read(cx).get().debug.keep_radio == on
        });
        cx.run_until_parked();
        assert_eq!(options().contains("CONFIG_SEGGER_DEBUGMON=y"), on);
    }
    assert_eq!(options(), "CONFIG_BT=y\n");
}

/// Commands are typed as in a terminal, and run only after they were allowed.
#[gpui_kit::test]
fn commands_of_a_build_wait_until_they_are_allowed(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("build-commands");
    let folder = project.0.join("firmware/demo");
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Build, window, cx));
    });
    cx.run_until_parked();
    let click = |name: &'static str, cx: &mut VisualTestContext| {
        let place = cx.debug_bounds(name).expect(name).center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    };
    assert!(cx.debug_bounds("save-hooks").is_none());
    click("command-add-0", &mut cx);
    // An empty line is no change.
    assert!(cx.debug_bounds("command-remove-0-0").is_some());
    assert!(cx.debug_bounds("save-hooks").is_none());
    cx.simulate_input("git \"a b\" c");
    cx.run_until_parked();
    assert!(cx.debug_bounds("save-hooks").is_some());
    click("command-add-0", &mut cx);
    click("command-remove-0-1", &mut cx);
    assert!(cx.debug_bounds("command-remove-0-0").is_some());

    // Only with a folder for the settings that is not the one of the user.
    if std::env::var_os("BLINKWRIGHT_CONFIG").is_some() {
        let stored = || settings::hooks::Hooks::load(&folder).unwrap();
        assert!(stored().before.is_empty());
        click("save-hooks", &mut cx);
        assert!(cx.debug_bounds("save-hooks").is_none());
        let programs = stored().before.programs();
        assert!(Path::new(&programs[0].args[0]).is_absolute());
        assert_eq!(programs[0].args[1..], ["a b", "c"]);
        // Nothing gets lost on the way to the text and back.
        click("commands-as-text", &mut cx);
        click("commands-as-text", &mut cx);
        assert!(cx.debug_bounds("save-hooks").is_none());
    }
    click("command-remove-0-0", &mut cx);
    assert!(cx.debug_bounds("command-remove-0-0").is_none());
}

/// Empty sections are one line until somebody wants to see them.
#[gpui_kit::test]
fn a_linker_map_hides_empty_sections_and_compares(cx: &mut TestAppContext) {
    let project = Project::new("map-view");
    let folder = project.0.join("firmware/demo");
    let text = "Memory Configuration\n\nName Origin Length Attributes\n\
        FLASH 0x08000000 0x10000 xr\n*default* 0x0 0xffffffff\n\n\
        Linker script and memory map\n\n\
        .text 0x08000000 0x100\n.empty 0x08000100 0x0\n";
    let (old, new) = (folder.join("old.map"), folder.join("new.map"));
    fs::write(&old, text).unwrap();
    fs::write(&new, text.replace("0x100\n", "0x180\n")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let view = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(old.clone(), window, cx));
            let snapshot = crate::preview::Snapshot::new(&w.documents[w.active], cx);
            let blocks = project::preview::blocks(&old, text).unwrap();
            crate::preview::map::open(snapshot, blocks, &w.session.clone(), window, cx)
        })
    });
    cx.run_until_parked();
    let height = |cx: &mut VisualTestContext| cx.debug_bounds("page").unwrap().size.height;
    let before = height(&mut cx);
    let fold = cx
        .debug_bounds("fold-0")
        .expect("one line for all empty sections");
    cx.simulate_click(fold.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(height(&mut cx) > before);

    view.update_in(&mut cx, |view, window, cx| {
        view.compare(new.clone(), window, cx)
    });
    cx.run_until_parked();
    assert!(view.read_with(&cx, |view, _| view.is_comparing()));
    // Escape leads back to the map first.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!view.read_with(&cx, |view, _| view.is_comparing()));
    cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
}

#[test]
fn finds_the_expression_at_the_cursor() {
    let text = "x = motor.pid[2].gain + y;";
    assert_eq!(super::expression_at(text, 6), "motor");
    assert_eq!(super::expression_at(text, 18), "motor.pid[2].gain");
    assert_eq!(super::expression_at(text, 0), "x");
}

#[gpui_kit::test]
fn going_back_returns_to_the_last_place(cx: &mut TestAppContext) {
    let project = Project::new("back");
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.documents[0].show(Position::new(20, 4), 0, window, cx);
            w.open_at(project.file("motor.h"), Position::new(2, 0), 0, window, cx);
            assert_eq!(w.active, 1);
            w.go_back(window, cx);
            assert_eq!(w.active, 0);
            assert_eq!(w.cursor(cx), Some(Position::new(20, 4)));
            w.go_forward(window, cx);
            assert_eq!(w.active, 1);
            assert_eq!(w.cursor(cx), Some(Position::new(2, 0)));
        });
    });
    // The same with the mouse, and a click on a tab is also a way to a place.
    let click = |name: &'static str, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let at = cx.debug_bounds(name).unwrap().center();
        cx.simulate_click(at, Modifiers::none());
    };
    let active = |cx: &VisualTestContext| workbench.read_with(cx, |w, _| w.active);
    click("tab-0", &mut cx);
    assert_eq!(active(&cx), 0);
    click("go-back", &mut cx);
    assert_eq!(active(&cx), 1);
    click("go-forward", &mut cx);
    assert_eq!(active(&cx), 0);
}

/// Only a build that Windows stops shows the button, and nothing changes in
/// Windows before the user has answered.
#[gpui_kit::test]
fn offers_long_paths_only_when_they_help(cx: &mut TestAppContext) {
    let project = Project::new("long-paths");
    let (workbench, mut cx) = open(&project, cx);
    let build = |can_allow_long_paths, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let session = workbench.read(cx).session.clone();
            let report = api::BuildReport {
                success: false,
                cancelled: false,
                seconds: 1.,
                problems: Vec::new(),
                can_allow_long_paths,
            };
            session.update(cx, |session, cx| session.show_build(report, cx));
        });
        cx.run_until_parked();
        cx.debug_bounds("allow-long-paths")
    };
    assert!(build(false, &mut cx).is_none());
    let button = build(true, &mut cx).unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

/// A locked chip is erased only after a question, which comes by itself.
#[gpui_kit::test]
fn asks_before_it_unlocks_a_chip(cx: &mut TestAppContext) {
    let project = Project::new("locked");
    let (workbench, mut cx) = open(&project, cx);
    let locked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let session = workbench.read(cx).session.clone();
            session.update(cx, |_, cx| cx.emit(crate::debug::SessionEvent::Locked));
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.has_active_dialog(cx))
    };
    assert!(locked(&mut cx));
}

#[gpui_kit::test]
fn shows_assembly_memory_and_stack(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("tools") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    let bottom = workbench.read_with(&cx, |w, _| w.bottom.clone());
    let select = |tab, cx: &mut VisualTestContext| {
        cx.update(|_, cx| bottom.update(cx, |bottom, cx| bottom.select(tab, cx)));
    };
    select(Tab::Assembly, &mut cx);
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
    wait(&workbench, &mut cx, "assembly", |_, cx| {
        bottom.read(cx).assembly().read(cx).function() == Some("main")
    });
    wait(&workbench, &mut cx, "the stack", |w, cx| {
        let stack = &w.session.read(cx).stack_use;
        stack.as_ref().is_some_and(|stack| stack.used.is_some())
    });
    cx.update(|_, cx| {
        workbench.update(cx, |w, cx| {
            w.session
                .update(cx, |session, cx| session.measure_stack(cx));
        });
    });
    wait(&workbench, &mut cx, "the highest use", |w, cx| {
        let stack = &w.session.read(cx).stack_use;
        stack.as_ref().is_some_and(|stack| stack.highest.is_some())
    });

    select(Tab::Memory, &mut cx);
    let memory = bottom.read_with(&cx, |bottom, _| bottom.memory());
    wait(&workbench, &mut cx, "memory", |_, cx| {
        memory.read(cx).memory.is_some()
    });
    let first_bytes = memory.read_with(&cx, |view, _| {
        let page = view.memory.as_ref().unwrap();
        assert_eq!(page.address, 0x2000_0000);
        page.data[..8].to_vec()
    });
    // The program keeps the name of its RTT channel in RAM or flash.
    cx.update(|_, cx| {
        memory.update(cx, |memory, cx| {
            memory.find("0x08000000".into(), b"motor control".to_vec(), cx);
        });
    });
    wait(&workbench, &mut cx, "the text", |_, cx| {
        let memory = memory.read(cx);
        memory.found.is_some()
            && memory
                .memory
                .as_ref()
                .is_some_and(|m| m.address > 0x0800_0000)
    });
    // The row before the start of RAM is unreadable.
    cx.update(|_, cx| {
        memory.update(cx, |memory, cx| {
            memory.find("0x20000000".into(), first_bytes, cx);
        });
    });
    wait(&workbench, &mut cx, "the first row of RAM", |_, cx| {
        let view = memory.read(cx);
        view.found == Some((0x2000_0000, 8))
            && view
                .memory
                .as_ref()
                .is_some_and(|page| page.address == 0x2000_0000)
    });
    cx.update(|_, cx| {
        memory.update(cx, |memory, cx| {
            memory.show("&motor".into(), cx);
            memory.show_variables(true, cx);
        });
    });
    wait(&workbench, &mut cx, "the variables in memory", |_, cx| {
        let cells = &memory.read(cx).cells;
        let motor = cells.iter().filter(|cell| cell.name.starts_with("motor."));
        motor.count() > 3
    });
    cx.update(|_, cx| {
        memory.update(cx, |memory, cx| {
            let (address, file) = (String::new(), None);
            memory.compare(api::CompareMemory { address, file }, cx);
        });
    });
    wait(&workbench, &mut cx, "the comparison", |_, cx| {
        let result = &memory.read(cx).comparison;
        result.as_ref().is_some_and(|r| r.differences.is_empty())
    });
}

#[gpui_kit::test]
fn tells_once_why_the_serial_port_does_not_open(cx: &mut TestAppContext) {
    let project = Project::new("no-serial");
    let folder = project.0.join("firmware/demo");
    let mut file = project::Project::default();
    file.debug.port = "socket://127.0.0.1:1".into();
    file.save(&folder).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let (session, told) = (workbench.read(cx).session.clone(), told.clone());
        cx.subscribe(&session, move |_, event, _| {
            if let crate::debug::SessionEvent::Failed(why) = event {
                told.borrow_mut().push(why.to_string());
            }
        })
        .detach();
    });
    let mut press = |what: &str, count: usize| {
        cx.update(|_, cx| {
            let session = workbench.read(cx).session.clone();
            session.update(cx, |session, cx| session.open_serial(cx));
        });
        wait(&workbench, &mut cx, what, |_, _| {
            told.borrow().len() == count
        });
    };
    // The event and the answer tell it, and the user reads it once.
    press("the first failure", 1);
    press("the second failure", 2);
    // No port can be chosen, which only the answer tells.
    std::fs::write(folder.join("blinkwright.toml"), "[debug").unwrap();
    press("the failure without an event", 3);
}

/// A socket takes the place of the board.
#[gpui_kit::test]
fn talks_over_the_serial_port(cx: &mut TestAppContext) {
    let project = Project::new("serial");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut file = project::Project::default();
    file.target.chip = "ESP32-C3".into();
    file.debug.port = format!("socket://{}", listener.local_addr().unwrap());
    file.save(&project.0.join("firmware/demo")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|_, cx| {
        workbench.update(cx, |w, cx| {
            w.show_serial(cx);
            w.session.update(cx, |session, cx| session.open_serial(cx));
        });
    });
    wait(&workbench, &mut cx, "the port", |w, cx| {
        w.session.read(cx).serial().port.is_some()
    });
    let (mut board, _) = listener.accept().unwrap();
    board.write_all(b"ready\n").unwrap();
    wait(&workbench, &mut cx, "text", |w, cx| {
        w.session.read(cx).serial_text.to_text() == "ready"
    });
    cx.update(|_, cx| {
        let session = workbench.read(cx).session.clone();
        session.update(cx, |session, cx| session.send_serial("go\n".into(), cx));
    });
    cx.run_until_parked();
    let mut sent = [0; 3];
    board.read_exact(&mut sent).unwrap();
    assert_eq!(&sent, b"go\n");

    // Another speed counts at once, also for a port that is open.
    cx.update(|_, cx| {
        let session = workbench.read(cx).session.clone();
        let change = |project: &mut project::Project| {
            project.debug.baud = 9600;
            project.debug.format = "7E1".into();
        };
        crate::debug::change_port(&session, change, cx);
    });
    wait(&workbench, &mut cx, "the new speed", |w, cx| {
        let state = w.session.read(cx).serial();
        state.port.is_some() && state.baud == 9600 && state.format == "7E1"
    });
    let (mut board, _) = listener.accept().unwrap();
    board.write_all(b"slow\n").unwrap();
    wait(&workbench, &mut cx, "text at the new speed", |w, cx| {
        w.session.read(cx).serial_text.to_text().ends_with("slow")
    });

    // A closed port stays closed.
    cx.update(|_, cx| {
        let session = workbench.read(cx).session.clone();
        session.update(cx, |session, cx| session.close_serial(cx));
    });
    wait(&workbench, &mut cx, "the end", |w, cx| {
        w.session.read(cx).serial().port.is_none()
    });
    cx.update(|_, cx| {
        let session = workbench.read(cx).session.clone();
        crate::debug::change_port(&session, |project| project.debug.baud = 19_200, cx);
    });
    cx.run_until_parked();
    assert!(workbench.read_with(&cx, |w, cx| w.session.read(cx).serial().port.is_none()));
}

/// Zephyr projects have a board in place of the chip.
#[gpui_kit::test]
fn a_zephyr_project_needs_a_board(cx: &mut TestAppContext) {
    let project = Project::new("zephyr");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.simulate_keystrokes("f5");
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    cx.update(|window, cx| {
        window.close_all_dialogs(cx);
        workbench.update(cx, |w, cx| {
            w.project.update(cx, |file, cx| {
                file.change(|project| project.target.board = "bbc_microbit".into(), cx);
            });
            w.open_settings(crate::preferences::Page::Target, window, cx);
        });
    });
    cx.run_until_parked();
    let saved = fs::read_to_string(folder.join(project::FILE_NAME)).unwrap();
    assert!(saved.contains("board = \"bbc_microbit\""));
}

#[gpui_kit::test]
fn adds_and_uses_a_build_profile_of_zephyr(cx: &mut TestAppContext) {
    let project = Project::new("profiles");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    fs::write(folder.join("prj.conf"), "").unwrap();
    let file = "[target]\nboard = \"nrf52840dk/nrf52840\"\n";
    fs::write(folder.join(project::FILE_NAME), file).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let view = cx.update(|window, cx| crate::profiles_view::open(&workbench, window, cx));
    // Until then its buttons are off, and `add` does nothing.
    wait(&workbench, &mut cx, "the profiles", |_, cx| {
        view.read(cx).is_ready()
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.begin(window, cx);
            let kind = Some(api::ProfileKind::Same);
            view.set(kind, Some("bbc_microbit".into()), window, cx);
            view.add(true, window, cx);
        });
    });
    // The engine answers from its own thread.
    let wait_for = |board: &'static str, cx: &mut VisualTestContext| {
        wait(&workbench, cx, board, |w, cx| {
            let project = w.project.read(cx).get().clone();
            project.with_profile().target.board == board
        });
    };
    wait_for("bbc_microbit", &mut cx);
    assert!(folder.join("bbc_microbit.conf").is_file());
    cx.update(|window, cx| {
        crate::profiles_view::choose(&workbench, "standard".into(), window, cx);
    });
    wait_for("nrf52840dk/nrf52840", &mut cx);
}

#[gpui_kit::test]
fn shows_the_programs_of_a_zephyr_build(cx: &mut TestAppContext) {
    let project = Project::new("images");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    let write = |name: &str, text: &str| {
        let file = folder.join("build").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "domains.yaml",
        "default: app\ndomains:\n  - name: app\n  - name: net\n",
    );
    write(
        "app/zephyr/.config",
        "CONFIG_BOARD_TARGET=\"nrf5340dk/nrf5340/cpuapp\"\nCONFIG_BOOTLOADER_MCUBOOT=y\n\
         CONFIG_MCUBOOT_SIGNATURE_KEY_FILE=\"/mcuboot/root-rsa-2048.pem\"\n",
    );
    write(
        "net/zephyr/.config",
        "CONFIG_BOARD_TARGET=\"nrf5340dk/nrf5340/cpunet\"\n",
    );
    let (workbench, mut cx) = open(&project, cx);
    let view = cx.update(|window, cx| crate::images_view::open(&workbench, window, cx));
    wait(&workbench, &mut cx, "the images", |_, cx| {
        view.read(cx).has_images()
    });
    cx.run_until_parked();
    let page = |cx: &mut VisualTestContext| cx.debug_bounds("page").is_some();
    let question = |cx: &mut VisualTestContext| cx.debug_bounds("question").is_some();
    assert!(page(&mut cx) && !question(&mut cx));
    // The question takes the place of the page, and Escape leads back.
    cx.update(|window, cx| view.update(cx, |view, cx| view.ask_key(window, cx)));
    cx.run_until_parked();
    assert!(!page(&mut cx) && question(&mut cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(page(&mut cx) && !question(&mut cx));
}

#[gpui_kit::test]
fn an_update_that_fails_can_be_sent_again(cx: &mut TestAppContext) {
    let project = Project::new("device-page");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| workbench.update(cx, |this, cx| this.update_device(window, cx)));
    cx.run_until_parked();
    let view = workbench.read_with(&cx, |this, _| this.device.clone().unwrap());
    wait(&workbench, &mut cx, "the ports", |_, cx| {
        view.read(cx).is_ready()
    });
    assert!(cx.debug_bounds("page").is_some());
    // Nobody listens there.
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.use_port("socket://127.0.0.1:1", cx);
            view.send(cx);
        });
    });
    wait(&workbench, &mut cx, "the answer", |_, cx| {
        view.read(cx).has_ended()
    });
    assert!(cx.debug_bounds("page").is_some());
}

#[gpui_kit::test]
fn only_a_clear_device_is_chosen_over_bluetooth(cx: &mut TestAppContext) {
    let project = Project::new("nearby");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| workbench.update(cx, |this, cx| this.update_device(window, cx)));
    cx.run_until_parked();
    let view = workbench.read_with(&cx, |this, _| this.device.clone().unwrap());
    wait(&workbench, &mut cx, "the ports", |_, cx| {
        view.read(cx).is_ready()
    });
    let mut chosen = |all| {
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.use_port("the cable", cx);
                view.found_nearby(all, cx);
                view.port().to_owned()
            })
        })
    };
    let one = crate::device_view::near("bluetooth:heart");
    assert_eq!(chosen(one.clone()), "bluetooth:heart");
    let two = [one.clone(), crate::device_view::near("bluetooth:other")].concat();
    assert_eq!(chosen(two), "the cable");
    assert_eq!(chosen(one[1..].to_vec()), "the cable");
}

#[gpui_kit::test]
fn a_failed_test_leads_to_its_line(cx: &mut TestAppContext) {
    use api::{ProjectTest, ProjectTests, SourceLine, TestBoard, TestCounts, TestOutcome};
    let project = Project::new("tests-page");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let board = TestBoard {
        name: "mps2/an386".into(),
        runs: true,
        real: false,
        note: String::new(),
    };
    let place = SourceLine {
        file: "src/motor.c".into(),
        line: 5,
    };
    let known = ProjectTests {
        tests: vec![ProjectTest {
            name: "app.first".into(),
            folder: "tests/first".into(),
        }],
        board: Some(board.clone()),
        problem: String::new(),
        boards: vec![board.name.clone()],
        device: Some("nrf52dk/nrf52832".into()),
    };
    let report = api::TestReport {
        success: false,
        cancelled: false,
        seconds: 1.,
        counts: TestCounts {
            failed: 1,
            ..TestCounts::default()
        },
        suites: vec![api::TestSuite {
            name: "app.first".into(),
            board: board.name.clone(),
            outcome: TestOutcome::Failed,
            reason: "one is not two".into(),
            place: Some(place.clone()),
            build_seconds: 1.,
            run_seconds: 0.,
            cases: Vec::new(),
            log: String::new(),
        }],
        board,
        problem: String::new(),
        output: "twister-out".into(),
    };
    let show = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| workbench.update(cx, |this, cx| this.show_tests(window, cx)));
        cx.run_until_parked();
        workbench.read_with(cx, |this, _| this.tests.clone().unwrap())
    };
    let view = show(&mut cx);
    cx.update(|_, cx| view.update(cx, |view, cx| view.show_for_test(known, report, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("page").is_some());
    cx.update(|window, cx| view.update(cx, |view, cx| view.show(&place, window, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("page").is_none());
    workbench.read_with(&cx, |this, cx| {
        let document = &this.documents[this.active];
        assert!(document.path().ends_with("src/motor.c"));
        assert_eq!(document.editor.read(cx).cursor_position().line, 4);
    });
    // The results wait for the next look.
    assert_eq!(show(&mut cx), view);
    assert!(view.read_with(&cx, |view, _| view.is_ready()));
}

#[gpui_kit::test]
fn a_project_opens_as_it_was_left(cx: &mut TestAppContext) {
    let project = Project::new("desk");
    let folder = project.0.join("firmware/demo");
    let history = project.0.join("settings/history.toml");
    let rule = api::Rule {
        condition: "count > 3".into(),
        ..Default::default()
    };
    let (first, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        first.update(cx, |w, cx| {
            // Tests have no history of their own.
            w.set_history(history.clone());
            w.open_at(project.file("motor.c"), Position::new(4, 2), 0, window, cx);
            w.open(project.file("motor.h"), window, cx);
            w.open(project.file("motor.c"), window, cx);
            w.toggle_breakpoint(7, cx);
            w.breakpoints.update(cx, |breakpoints, _| {
                breakpoints.set_rule(&project.file("main.c"), 9, rule.clone());
                breakpoints.set_enabled(&project.file("motor.c"), 7, false);
            });
            assert!(w.window_may_close(window, cx));
        });
    });
    fs::remove_file(project.file("motor.h")).unwrap();

    let second = cx.update(|window, cx| {
        use gpui_kit::AppContext as _;
        cx.new(|cx| Workbench::new(Some(folder), Some(history), window, cx))
    });
    second.read_with(&cx, |w, cx| {
        let files: Vec<_> = w.documents.iter().map(|d| d.path()).collect();
        assert_eq!(files, [project.file("main.c"), project.file("motor.c")]);
        assert_eq!(w.active, 1);
        assert_eq!(w.cursor(cx), Some(Position::new(4, 2)));
        let breakpoints = w.breakpoints.read(cx);
        assert_eq!(breakpoints.rule(&project.file("main.c"), 9), Some(&rule));
        let off: Vec<_> = breakpoints.in_file(&project.file("motor.c")).collect();
        assert_eq!(off, [(7, false)]);
    });
}

/// With the real clangd. Skipped on computers without it.
#[gpui_kit::test]
fn renames_a_name_in_all_files(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let project = Project::new("rename");
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        crate::preferences::use_clangd(&clangd, cx);
        workbench.update(cx, |w, cx| {
            w.open(project.file("motor.c"), window, cx);
            w.open(project.file("main.c"), window, cx);
            let folder = w.folder.clone().unwrap();
            w.assistant.update(cx, |a, cx| a.start(&folder, cx));
            let source = w.documents[w.active].editor.read(cx).value();
            let row = source.lines().position(|l| l.contains("motor_step(&motor"));
            let line = source.lines().nth(row.unwrap()).unwrap();
            let column = line.find("motor_step").unwrap() as u32 + 3;
            let start = Position::new(row.unwrap() as u32, column);
            w.documents[w.active].show(start, 0, window, cx);
            w.find_uses(window, cx);
        });
    });
    wait(&workbench, &mut cx, "uses", |w, cx| {
        w.search.read(cx).hits() >= 2
    });

    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            let offset = w.documents[w.active].editor.read(cx).selected_range().start;
            let path = project.file("main.c");
            w.start_rename(
                &path,
                offset,
                "motor_step".into(),
                "motor_turn".into(),
                window,
                cx,
            );
        });
    });
    wait(&workbench, &mut cx, "the new name", |w, _| {
        fs::read_to_string(w.documents[w.active].path())
            .unwrap()
            .contains("motor_turn(&motor")
    });
    for name in ["main.c", "motor.c", "motor.h"] {
        let text = fs::read_to_string(project.file(name)).unwrap();
        assert!(
            text.contains("motor_turn") && !text.contains("motor_step"),
            "{name}"
        );
    }
    assert!(workbench.read_with(&cx, |w, _| w.documents.iter().all(|d| !d.modified)));

    cx.update(|window, cx| workbench.update(cx, |w, cx| w.go_to_symbol(window, cx)));
    let begin = Instant::now();
    while !cx.update(|window, cx| window.has_active_dialog(cx)) {
        assert!(begin.elapsed() < Duration::from_secs(60), "no outline");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }

    // The search tells where a function is made, not only where it stands.
    cx.update(|window, cx| window.close_dialog(cx));
    let is_made =
        |one: &crate::names::Symbol| one.name == "motor_turn" && one.path.ends_with("motor.c");
    let begin = Instant::now();
    let mut asked = None;
    while !workbench.read_with(&cx, |w, cx| w.search.read(cx).names().iter().any(is_made)) {
        assert!(begin.elapsed() < Duration::from_secs(60), "no function");
        // clangd answers from its old index until it has read the new files,
        // which takes a while on a busy computer. So ask again.
        if asked.is_none_or(|at: Instant| at.elapsed() > Duration::from_secs(2)) {
            asked = Some(Instant::now());
            cx.update(|window, cx| {
                let search = workbench.read(cx).search.clone();
                search.update(cx, |search, cx| {
                    search.focus("motor_turn".into(), window, cx)
                });
            });
        }
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn shows_the_function_around_the_cursor_and_who_calls_it(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let project = Project::new("callers");
    let (workbench, mut cx) = open(&project, cx);
    let go = |file: &str, text: &str, cx: &mut VisualTestContext| {
        let path = project.file(file);
        let source = fs::read_to_string(&path).unwrap();
        let row = source.lines().position(|line| line.contains(text));
        let row = row.unwrap_or_else(|| panic!("no {text} in {file}"));
        let line = source.lines().nth(row).unwrap();
        let start = Position::new(row as u32, line.find(text).unwrap() as u32);
        cx.update(|window, cx| {
            workbench.update(cx, |w, cx| w.open_at(path, start, 0, window, cx));
        });
        row as u32
    };
    let is_in = |name: Option<&'static str>, cx: &mut VisualTestContext| {
        wait(&workbench, cx, name.unwrap_or("no function"), |w, cx| {
            w.current_function(cx).map(|one| one.name.as_str()) == name
        });
    };
    let calls = |expected: &[(&str, &[u32])], cx: &mut VisualTestContext| {
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.find_callers(window, cx)));
        wait(&workbench, cx, &format!("{expected:?}"), |w, cx| {
            let callers = w.search.read(cx).callers();
            let callers = callers
                .iter()
                .map(|(name, rows)| (name.as_str(), &rows[..]));
            callers.eq(expected.iter().copied())
        });
    };
    cx.update(|window, cx| {
        crate::preferences::use_clangd(&clangd, cx);
        workbench.update(cx, |w, cx| {
            let folder = w.folder.clone().unwrap();
            w.assistant.update(cx, |a, cx| a.start(&folder, cx));
            w.open(project.file("main.c"), window, cx);
        });
    });

    // On the name of a function in another file, which is not open.
    let row = go("main.c", "motor_step(&motor", &mut cx);
    is_in(Some("main"), &mut cx);
    calls(&[("main", &[row])], &mut cx);

    // Somewhere in a function: the one around the cursor counts.
    let first = go("motor.c", "clamp(motor->integral", &mut cx);
    go("motor.c", "return low", &mut cx);
    is_in(Some("clamp"), &mut cx);
    calls(&[("motor_step", &[first, first + 1])], &mut cx);

    go("motor.c", "#define KP", &mut cx);
    is_in(None, &mut cx);

    // The chip calls it, and no code. A variable is not called either.
    go("main.c", "ticks_ms++", &mut cx);
    calls(&[], &mut cx);
    wait(&workbench, &mut cx, "the end", |w, cx| {
        w.search.read(cx).nobody_calls().as_deref() == Some("SysTick_Handler")
    });
}

/// Needs a project for QEMU with FreeRTOS and the program `build/tasks.elf`.
#[gpui_kit::test]
fn shows_the_threads(cx: &mut TestAppContext) {
    let Some(folder) = std::env::var_os("BLINKWRIGHT_THREADS").map(PathBuf::from) else {
        eprintln!("skipped: BLINKWRIGHT_THREADS names no project");
        return;
    };
    let project = Project::new("threads");
    let mut file = project::Project::load(&folder).unwrap();
    let program = folder.join("build/tasks.elf");
    file.build.program = program.to_str().unwrap().into();
    let own = project.0.join("firmware/demo");
    fs::remove_dir_all(own.join("src")).unwrap();
    file.save(&own).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let halted = |w: &Workbench, cx: &gpui_kit::App| w.session.read(cx).state().is_halted();
    let running =
        |w: &Workbench, cx: &gpui_kit::App| *w.session.read(cx).state() == api::State::Running;
    let press = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
    };
    press(&mut cx);
    wait(&workbench, &mut cx, "main", halted);
    press(&mut cx);
    wait(&workbench, &mut cx, "the program", running);
    std::thread::sleep(Duration::from_secs(1));
    press(&mut cx);
    wait(&workbench, &mut cx, "a stop", halted);
    let show = |tab: Tab, cx: &mut VisualTestContext| {
        workbench.update(cx, |w, cx| {
            w.bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
        });
    };
    show(Tab::Threads, &mut cx);
    let view = workbench.read_with(&cx, |w, cx| w.bottom.read(cx).threads());
    wait(&workbench, &mut cx, "threads", |_, cx| {
        view.read(cx).list().is_some() && view.read(cx).objects().is_some()
    });
    let threads = view.read_with(&cx, |view, _| view.list().unwrap().threads.clone());
    for thread in &threads {
        let stack = thread.stack.unwrap();
        // What the code can need is never less than what it did use.
        assert!(
            stack.needed.unwrap() >= stack.highest.unwrap(),
            "{thread:?}"
        );
    }
    let worker = threads.iter().find(|one| one.name == "worker").unwrap();
    assert!(!worker.stack.unwrap().needs_more && !worker.stack.unwrap().is_too_small());
    let objects = view.read_with(&cx, |view, _| view.objects().unwrap().clone());
    // Kind, name, state and who waits, as `src/main.c` made them.
    let seen = |name: Option<&str>| {
        let object = objects
            .objects
            .iter()
            .find(|one| one.name.as_deref() == name);
        let object = object.unwrap_or_else(|| panic!("no {name:?} in {objects:?}"));
        let waiting = object.waiting.iter().map(|one| one.name.as_str());
        let waiting: Vec<_> = waiting.collect();
        (object.kind.text(), object.state(None), waiting.join(" "))
    };
    let is = |kind, state: &str, waiting: &str| (kind, state.to_owned(), waiting.to_owned());
    assert_eq!(seen(Some("bus.ready[1]")), is("semaphore", "3 of 5", ""));
    assert_eq!(
        seen(Some("bus.lock")),
        is("mutex", "taken by parked", "waiter")
    );
    assert_eq!(seen(Some("once")), is("timer", "stopped, once, tick", ""));
    assert_eq!(seen(None), is("queue", "0 of 2", "reader"));
    assert_eq!(seen(Some("numbers")).0, "queue");
    let beat = seen(Some("beat")).1;
    assert!(beat.ends_with("every 50 ticks, tick"), "{beat}");
    show(Tab::Heap, &mut cx);
    let heap = workbench.read_with(&cx, |w, cx| w.bottom.read(cx).heap());
    wait(&workbench, &mut cx, "the heap", |_, cx| {
        !heap.read(cx).heaps().is_empty()
    });
    let found = heap.read_with(&cx, |view, _| view.heaps()[0].clone());
    assert_eq!(
        (found.name.as_str(), found.problem),
        ("FreeRTOS heap_4", None)
    );
    let has = |owner: &str| {
        let mut owners = found.blocks.iter().filter_map(|one| one.owner.as_deref());
        assert!(
            owners.any(|one| one == owner),
            "no {owner}: {:?}",
            found.blocks
        );
    };
    has("stack of worker");
    has("task worker");
    has("queue numbers");
    has("mutex bus.lock");
    show(Tab::Threads, &mut cx);
    view.update(&mut cx, |view, cx| view.choose_waiting(cx));
    wait(&workbench, &mut cx, "another thread", |w, cx| {
        let session = w.session.read(cx);
        let chosen = view
            .read(cx)
            .list()
            .is_some_and(|list| list.selected.is_some());
        // The editor shows the line of the task, not one of the system.
        let place = session
            .frames
            .get(session.frame())
            .and_then(|f| f.location.clone());
        chosen && place.is_some_and(|place| place.file.ends_with("src/main.c"))
    });
    press(&mut cx);
    wait(&workbench, &mut cx, "the program again", running);
}

#[gpui_kit::test]
fn recovers_without_replacing_the_source(cx: &mut TestAppContext) {
    let project = Project::new("recover");
    let (workbench, mut cx) = open(&project, cx);
    let history = project.0.join("settings/history.toml");
    cx.update(|_, cx| workbench.update(cx, |w, _| w.set_history(history.clone())));
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("// unsaved ");
    cx.run_until_parked();
    cx.executor()
        .advance_clock(super::SEND_AFTER + Duration::from_millis(10));
    cx.run_until_parked();
    let copy = workbench.read_with(&cx, |w, _| w.recovery_file().unwrap());
    assert!(
        fs::read_to_string(&copy)
            .unwrap()
            .starts_with("// unsaved ")
    );
    assert!(
        !fs::read_to_string(project.file("main.c"))
            .unwrap()
            .starts_with("// unsaved ")
    );
    // Another window leaves the text to the one that has it.
    let next = cx.update(|window, cx| {
        use gpui_kit::AppContext as _;
        cx.new(|cx| {
            Workbench::new(
                Some(project.0.join("firmware/demo")),
                Some(history),
                window,
                cx,
            )
        })
    });
    next.read_with(&cx, |w, _| {
        assert_eq!(w.recovery_file(), Some(copy.clone()));
        assert!(w.modified().is_empty());
    });
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.save(window, cx)));
    assert!(!copy.exists());
}

#[cfg(unix)]
#[gpui_kit::test]
fn cancel_build_stops_debug_before_programming(cx: &mut TestAppContext) {
    let project = Project::new("cancel-build");
    let folder = project.0.join("firmware/demo");
    let mut config = project::Project::default();
    config.target.chip = "STM32F407VG".into();
    config.debug.probe = "emulator".into();
    config.build.command = "touch building; sleep 20".into();
    config.save(&folder).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
    wait(&workbench, &mut cx, "running compiler", |_, _| {
        folder.join("building").exists()
    });
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::CancelBuild), cx));
    wait(&workbench, &mut cx, "cancelled build", |w, cx| {
        let session = w.session.read(cx);
        session
            .last_build()
            .is_some_and(|r| r.cancelled && !r.success)
            && !session.is_busy()
    });
    assert!(workbench.read_with(&cx, |w, cx| *w.session.read(cx).state()
        == api::State::Disconnected));
}

#[cfg(unix)]
#[gpui_kit::test]
fn shows_and_cancels_a_build_that_began_before_the_window(cx: &mut TestAppContext) {
    let project = Project::new("earlier-build");
    let folder = project.0.join("firmware/demo");
    let mut config = project::Project::default();
    config.build.command = "touch building; sleep 20".into();
    config.save(&folder).unwrap();
    let served = dunce::canonicalize(&folder).unwrap();
    std::thread::spawn(move || engine::serve(&served));
    let begin = Instant::now();
    while engine::connect_socket(&folder).is_err() && begin.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    // The window that began the build was closed.
    let earlier = client::Client::connect_existing(&folder, |_| {}).unwrap();
    earlier.request(&api::RunBuild {}, |_| {});
    while !folder.join("building").exists() {
        assert!(begin.elapsed() < Duration::from_secs(10), "no build");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(earlier);

    let (workbench, mut cx) = open(&project, cx);
    wait(&workbench, &mut cx, "the earlier build", |w, cx| {
        w.session.read(cx).is_building()
    });
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::CancelBuild), cx));
    wait(&workbench, &mut cx, "its end", |w, cx| {
        let session = w.session.read(cx);
        !session.is_busy() && session.last_build().is_some_and(|report| report.cancelled)
    });
}

#[gpui_kit::test]
fn wizard_suggests_only_board_ids_from_the_selected_workspace(cx: &mut TestAppContext) {
    let project = Project::new("nordic-wizard");
    let board = project.0.join("zephyr/boards/nordic/dk");
    fs::create_dir_all(&board).unwrap();
    fs::create_dir_all(project.0.join(".west")).unwrap();
    fs::write(project.0.join(".west/config"), "").unwrap();
    fs::write(project.0.join("zephyr/VERSION"), "VERSION_MAJOR = 4").unwrap();
    fs::write(board.join("dk.yaml"), "identifier: dk/nrf52840").unwrap();
    fs::write(board.join("other.yaml"), "identifier: other/nrf5340").unwrap();
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        crate::wizard::open(
            crate::wizard::Start::New,
            Some(project.0.clone()),
            |_, _, _, _| {},
            window,
            cx,
        )
    });
    cx.run_until_parked();
    wizard.read_with(&cx, |w, _| {
        let names = w.target_names();
        for board in ["dk", "other"] {
            assert!(names.iter().any(|name| name == board), "{names:?}");
        }
    });
    cx.simulate_input("nrf52840");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    cx.simulate_input("nordicTest");
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
    cx.run_until_parked();
    let created = project.0.join("nordicTest");
    assert!(created.join("CMakeLists.txt").is_file());
    assert_eq!(
        project::Project::load(&created).unwrap().target.board,
        "dk/nrf52840"
    );
}

#[gpui_kit::test]
fn offers_the_chips_of_cubemx(cx: &mut TestAppContext) {
    let project = Project::new("cube-wizard");
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        crate::wizard::open(
            crate::wizard::Start::New,
            Some(project.0.clone()),
            |_, _, _, _| {},
            window,
            cx,
        )
    });
    cx.run_until_parked();
    let chip = |part: &str, package: &str, asks| project::CubeChip {
        board: String::new(),
        board_file: Default::default(),
        part: part.into(),
        reference: format!("{part}{package}x"),
        package: package.into(),
        core: "Cortex-M0+".into(),
        flash_kib: 128,
        ram_kib: 36,
        tool: project::CubeTool::CubeMx,
        asks,
    };
    let chips = vec![
        chip("STM32F401RE", "T", false),
        chip("STM32G071RB", "I", false),
        chip("STM32G071RB", "T", false),
        chip("STM32H745ZI", "T", true),
        project::CubeChip {
            board: "NUCLEO-G071RB".into(),
            ..chip("STM32G071RB", "T", false)
        },
    ];
    wizard.update(&mut cx, |w, cx| w.set_catalog(chips, cx));
    let next = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
        wizard.read_with(cx, |w, _| w.step())
    };
    let search = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| wizard.update(cx, |w, cx| w.go_back(window, cx)));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        cx.simulate_input(text);
        cx.run_until_parked();
    };
    // CubeMX has to ask, so there is no way on.
    search("h745", &mut cx);
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    // Two packages of one chip are one target.
    search("stm32g071rb", &mut cx);
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    assert_eq!(wizard.read_with(&cx, |w, _| w.packages().len()), 2);
    // A board has only one package, and its light is known.
    search("nucleo-g071rb", &mut cx);
    let names = wizard.read_with(&cx, |w, _| w.target_names());
    let is_board = |name: &&String| *name == "NUCLEO-G071RB";
    assert_eq!(names.iter().filter(is_board).count(), 1, "{names:?}");
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    let packages = wizard.read_with(&cx, |w, _| w.packages());
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].board, "NUCLEO-G071RB");
    search("STM32H745ZI", &mut cx);
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    search("stm32g071rb", &mut cx);
    assert!(next(&mut cx) == crate::wizard::Step::Application);
    assert!(next(&mut cx) == crate::wizard::Step::Details);
    // Without CubeMX it gets the drivers of ST, and a light on a pin of choice.
    cx.simulate_input("blinker");
    for (pin, is_right) in [("PA13", false), ("pb3", true)] {
        cx.update(|window, cx| wizard.update(cx, |w, cx| w.set_light(pin, window, cx)));
        let expected = if is_right {
            crate::wizard::Step::Review
        } else {
            crate::wizard::Step::Details
        };
        assert!(next(&mut cx) == expected, "{pin}");
    }
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
    cx.run_until_parked();
    let main = fs::read_to_string(project.0.join("blinker/src/main.c")).unwrap();
    assert!(main.contains("HAL_GPIO_TogglePin(GPIOB"), "{main}");
}

#[gpui_kit::test]
fn a_starter_stays_the_first_choice_for_its_chip(cx: &mut TestAppContext) {
    let project = Project::new("cube-starter");
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        crate::wizard::open(
            crate::wizard::Start::New,
            Some(project.0.clone()),
            |_, _, _, _| {},
            window,
            cx,
        )
    });
    cx.run_until_parked();
    let chip = project::CubeChip {
        board: String::new(),
        board_file: Default::default(),
        part: "STM32F401RE".into(),
        reference: "STM32F401RETx".into(),
        package: "T".into(),
        core: "Cortex-M4".into(),
        flash_kib: 512,
        ram_kib: 96,
        tool: project::CubeTool::CubeMx,
        asks: false,
    };
    wizard.update(&mut cx, |w, cx| w.set_catalog(vec![chip], cx));
    cx.simulate_input("stm32f401re");
    cx.run_until_parked();
    let names = wizard.read_with(&cx, |w, _| w.target_names());
    assert_eq!(
        names.iter().filter(|name| *name == "STM32F401RE").count(),
        1
    );
}

#[gpui_kit::test]
fn reviews_tools_before_creating_a_project(cx: &mut TestAppContext) {
    let project = Project::new("review-starter");
    let (workbench, mut cx) = open(&project, cx);
    let view = workbench.clone();
    let wizard = cx.update(|window, cx| {
        crate::wizard::open(
            crate::wizard::Start::New,
            Some(project.0.clone()),
            move |path, build, window, cx| {
                assert!(build.is_none());
                view.update(cx, |w, cx| w.switch_folder(path, window, cx));
            },
            window,
            cx,
        )
    });
    cx.run_until_parked();
    cx.simulate_input("qemu");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    cx.simulate_input("demoTest");
    let folder = project.0.join("demoTest");
    assert!(!folder.exists());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!folder.exists());
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
    cx.run_until_parked();
    assert!(folder.join("src/main.c").is_file());
    // The box for Git is ticked, because no other repository is around.
    assert!(folder.join(".git").is_dir() && folder.join(".gitattributes").is_file());
    assert_eq!(
        workbench.read_with(&cx, |w, _| w.folder.clone()),
        Some(folder)
    );
}

/// The page stays with the reason, and does not have to be filled in again.
#[cfg(unix)]
#[gpui_kit::test]
fn a_project_that_was_not_created_can_be_tried_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let project = Project::new("again");
    let place = project.0.join("place");
    fs::create_dir(&place).unwrap();
    let allow = |rights| fs::set_permissions(&place, fs::Permissions::from_mode(rights)).unwrap();
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        let start = crate::wizard::Start::Demo;
        let wizard = crate::wizard::open(start, Some(place.clone()), |_, _, _, _| {}, window, cx);
        wizard.update(cx, |w, _| w.without_git());
        wizard
    });
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    allow(0o500);
    if fs::write(place.join("probe"), "").is_ok() {
        return eprintln!("skipped: an administrator may write everywhere");
    }
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
    cx.run_until_parked();
    allow(0o700);
    assert_eq!(wizard.read_with(&cx, |w, _| w.work()), Some(0));
    let again = cx.debug_bounds("making-again").unwrap().center();
    cx.simulate_click(again, Modifiers::default());
    cx.run_until_parked();
    assert!(place.join("motor-demo/src/main.c").is_file());
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn cubemx_waits_for_confirmation_and_reloads_the_project(cx: &mut TestAppContext) {
    let project = Project::new("cubemx");
    let folder = project.0.join("firmware/demo");
    fs::write(folder.join("motor.ioc"), "Mcu.CPN=STM32F401RET6").unwrap();
    fs::write(folder.join("CMakeLists.txt"), "project(motor)").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let file = workbench.read_with(&cx, |w, cx| w.session.read(cx).project().clone());
    assert!(!folder.join("blinkwright.toml").exists());
    file.update(&mut cx, |p, cx| p.import_cube("STM32F401RE", cx));
    file.read_with(&cx, |p, _| {
        assert!(p.exists());
        assert_eq!(p.get().target.chip, "STM32F401RE");
    });
}

#[gpui_kit::test]
fn imports_a_project_after_a_look_at_it(cx: &mut TestAppContext) {
    let project = Project::new("import");
    let folder = project.0.join("firmware/demo");
    let keil = r"<Project><Target><TargetName>Flash</TargetName><Device>STM32F103C8</Device>
<OutputDirectory>.\out\</OutputDirectory><OutputName>motor</OutputName></Target></Project>";
    fs::write(folder.join("motor.uvprojx"), keil).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let file = workbench.read_with(&cx, |w, cx| w.session.read(cx).project().clone());
    let view = cx.update(|window, cx| {
        let found = project::import::inspect(&folder).unwrap();
        assert!(crate::import_view::offers(&found, file.read(cx)));
        crate::import_view::open(file.clone(), found, window, cx)
    });
    cx.run_until_parked();
    assert!(!folder.join("blinkwright.toml").exists());
    assert!(view.update(&mut cx, |view, cx| view.import(cx)));
    file.read_with(&cx, |file, _| {
        assert_eq!(file.get().target.chip, "STM32F103C8");
        assert_eq!(file.get().build.program, "out/motor.axf");
        let found = project::import::inspect(&folder).unwrap();
        assert!(!crate::import_view::offers(&found, file));
    });
}

/// It lies above everything, so it covered the dialog.
#[gpui_kit::test]
fn a_dialog_and_a_dragged_file_hide_the_help_of_the_editor(cx: &mut TestAppContext) {
    use gpui_kit::{
        App, Result, Task, Window,
        component::input::{HoverProvider, Rope},
    };
    use language::lsp_types;
    struct Help;
    impl HoverProvider for Help {
        fn hover(
            &self,
            _: &Rope,
            _: usize,
            _: &mut Window,
            _: &mut App,
        ) -> Task<Result<Option<lsp_types::Hover>>> {
            let text = lsp_types::MarkedString::String("help".into());
            Task::ready(Ok(Some(lsp_types::Hover {
                contents: lsp_types::HoverContents::Scalar(text),
                range: None,
            })))
        }
    }
    let project = Project::new("hover");
    let (workbench, mut cx) = open(&project, cx);
    let editor = workbench.read_with(&cx, |w, _| w.documents[w.active].editor.clone());
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.lsp_mut().hover_provider = Some(std::rc::Rc::new(Help));
            editor.show_hover(window, cx);
        });
    });
    cx.run_until_parked();
    let is_shown =
        |cx: &VisualTestContext| editor.read_with(cx, |editor, _| editor.hover_popover().is_some());
    assert!(is_shown(&cx));
    // A file that is dragged into the window.
    let position = gpui_kit::point(gpui_kit::px(300.), gpui_kit::px(300.));
    let paths = gpui_kit::ExternalPaths([project.file("main.c")].into_iter().collect());
    cx.simulate_event(gpui_kit::FileDropEvent::Entered { position, paths });
    cx.simulate_event(gpui_kit::FileDropEvent::Pending { position });
    cx.run_until_parked();
    assert!(!is_shown(&cx));
    cx.simulate_event(gpui_kit::FileDropEvent::Exited);
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.show_hover(window, cx)));
    cx.run_until_parked();
    assert!(is_shown(&cx));
    cx.update(|window, cx| crate::pages::open(window, cx, |dialog, _, _| dialog));
    cx.run_until_parked();
    assert!(!is_shown(&cx));
}

#[gpui_kit::test]
fn binary_pages_do_not_create_editable_documents(cx: &mut TestAppContext) {
    let project = Project::new("bytes");
    let path = project.file("firmware.bin");
    fs::write(&path, [0x41; 512]).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            let count = w.documents.len();
            assert!(!w.open(path.clone(), window, cx));
            assert_eq!(w.documents.len(), count);
            assert!(window.has_active_dialog(cx));
        })
    });
    cx.run_until_parked();
    assert_eq!(fs::read(path).unwrap(), [0x41; 512]);
}

#[gpui_kit::test]
fn creates_and_builds_the_emulated_starter_without_debugging(cx: &mut TestAppContext) {
    let project = Project::new("build-starter");
    let (workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.start_project(crate::wizard::Start::Demo, window, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    assert!(wizard.read_with(&cx, |w, _| w.step() == crate::wizard::Step::Review));
    if !wizard.read_with(&cx, |w, cx| w.can_build(cx)) {
        return eprintln!("skipped: missing build tools");
    }
    cx.update(|window, cx| {
        wizard.update(cx, |w, cx| {
            // Builds in a repository are noted in the folder of the user.
            w.without_git();
            w.create(true, window, cx);
        });
    });
    cx.run_until_parked();
    // The same page shows the build, and is gone after it. On a slow computer,
    // the build can be over before the window has nothing left to do.
    assert!(wizard.read_with(&cx, |w, _| w.work() == Some(1)));
    let is_over = workbench.read_with(&cx, |w, cx| w.session.read(cx).last_build().is_some());
    assert!(is_over || cx.debug_bounds("making-show").is_some());
    wait(&workbench, &mut cx, "first build", |w, cx| {
        w.session.read(cx).last_build().is_some()
    });
    wait(&workbench, &mut cx, "the end of the page", |w, cx| {
        !w.session.read(cx).is_building()
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    wait(&workbench, &mut cx, "the firmware size", |w, _| {
        w.size.is_some()
    });
    workbench.read_with(&cx, |w, cx| {
        let session = w.session.read(cx);
        let size = &w.size.as_ref().unwrap().report;
        assert!(size.flash > 0 && size.summary().contains("RAM"), "{size:?}");
        assert!(session.last_build().unwrap().success);
        assert_eq!(*session.state(), api::State::Disconnected);
        assert_eq!(
            w.folder.as_ref().unwrap(),
            &project.0.join("firmware/motor-demo")
        );
    });
}

#[gpui_kit::test]
fn memory_region_changes_are_undoable_and_reject_a_stale_file(cx: &mut TestAppContext) {
    let project = Project::new("memory-region");
    let path = project.file("memory.ld");
    let script = include_str!("../../../firmware/demo/stm32f407.ld");
    fs::write(&path, script).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let mut snapshot = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(path.clone(), window, cx));
            crate::preview::Snapshot::new(&w.documents[w.active], cx)
        })
    });
    cx.update(|window, cx| {
        let draft =
            project::preview::linker_draft(&path, script, "FLASH", "0x08004000", "1008K").unwrap();
        snapshot.replace(draft, window, cx).unwrap()
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let w = workbench.read(cx);
        let doc = &w.documents[w.active];
        assert!(doc.modified);
        assert!(doc.editor.read(cx).value().contains("1008K"));
        doc.editor
            .clone()
            .update(cx, |editor, cx| editor.focus(window, cx));
    });
    cx.simulate_keystrokes(&shortcut("z"));
    cx.run_until_parked();
    assert!(workbench.read_with(
        &cx,
        |w, cx| w.documents[w.active].editor.read(cx).value().as_ref() == script
    ));
    let mut snapshot = cx.update(|_, cx| {
        let w = workbench.read(cx);
        crate::preview::Snapshot::new(&w.documents[w.active], cx)
    });
    fs::write(&path, "external changes").unwrap();
    cx.update(|window, cx| assert!(snapshot.replace(script.into(), window, cx).is_err()));
    assert_eq!(fs::read_to_string(path).unwrap(), "external changes");
}

#[gpui_kit::test]
fn memory_dialog_returns_to_overview_and_edits_only_when_told(cx: &mut TestAppContext) {
    use crate::preview::{
        Snapshot,
        memory::{self, Page},
    };
    let project = Project::new("memory-back");
    let folder =
        project::create_project(&project.0.join("firmware/demo"), "device", "stm32f407vg").unwrap();
    let path = folder.join("memory.ld");
    let original = fs::read_to_string(&path).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let dialog = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(path.clone(), window, cx));
            memory::open(Snapshot::new(&w.documents[w.active], cx), window, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| dialog.update(cx, |v, cx| v.go(Page::Heap, window, cx)));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        assert!(dialog.read(cx).overview_visible());
        dialog.update(cx, |v, cx| {
            v.go(Page::Split, window, cx);
            v.type_size(1024, window, cx);
        });
        // The picture shows it, and the file is still as it was.
        let view = workbench.read(cx);
        assert_eq!(
            view.documents[view.active].editor.read(cx).value().as_ref(),
            original
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        dialog.update(cx, |v, cx| {
            v.apply(window, cx).unwrap();
            assert!(v.overview_visible());
        });
        let view = workbench.read(cx);
        assert!(
            view.documents[view.active]
                .editor
                .read(cx)
                .value()
                .contains("RAM2 (rw)")
        );
        assert!(window.has_active_dialog(cx));
    });
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[gpui_kit::test]
fn build_options_review_returns_to_form_and_applies_once(cx: &mut TestAppContext) {
    use crate::preview::{Snapshot, compiler};
    let project = Project::new("build-options");
    let folder =
        project::create_project(&project.0.join("firmware/demo"), "device", "stm32f407vg").unwrap();
    let path = folder.join("CMakeLists.txt");
    let source = fs::read_to_string(&path).unwrap();
    let options = project::compiler::read(&path, &source).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let dialog = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(path.clone(), window, cx));
            compiler::open(
                Snapshot::new(&w.documents[w.active], cx),
                options,
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        dialog.update(cx, |v, cx| {
            v.sample();
            v.advance(window, cx).unwrap();
        })
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        dialog.update(cx, |v, cx| v.advance(window, cx).unwrap());
        assert!(window.has_active_dialog(cx));
        let current = |cx: &gpui_kit::App| {
            let w = workbench.read(cx);
            w.documents[w.active].editor.read(cx).value()
        };
        assert_eq!(current(cx).as_ref(), source);
        dialog.update(cx, |v, cx| v.advance(window, cx).unwrap());
        assert_eq!(current(cx).matches("-flto").count(), 2);
        assert!(current(cx).contains("-Os"));
        assert!(!window.has_active_dialog(cx));
    });
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[gpui_kit::test]
fn build_options_show_the_page_with_the_mistake(cx: &mut TestAppContext) {
    use crate::preview::{
        Snapshot,
        compiler::{self, Tab},
    };
    let project = Project::new("build-exports");
    let folder =
        project::create_project(&project.0.join("firmware/demo"), "device", "stm32f401cc").unwrap();
    let path = folder.join("CMakeLists.txt");
    let options = project::compiler::read(&path, &fs::read_to_string(&path).unwrap()).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let dialog = cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(path.clone(), window, cx));
            let snapshot = Snapshot::new(&w.documents[w.active], cx);
            compiler::open(snapshot, options, window, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        dialog.update(cx, |v, cx| {
            for (tab, name) in [(Tab::Outputs, "../app"), (Tab::Outputs, "app.hex")] {
                v.show_tab(Tab::Compiler, cx);
                v.type_text(tab, name, window, cx);
                assert!(v.advance(window, cx).is_err());
                assert_eq!(v.tab(), tab);
            }
            v.type_text(Tab::Outputs, "app-1.0", window, cx);
            v.type_text(Tab::Linker, "--gc-sections", window, cx);
            assert!(v.advance(window, cx).is_err());
            assert_eq!(v.tab(), Tab::Linker);
            v.type_text(Tab::Linker, "-Wl,--no-warn-rwx-segments", window, cx);
            v.advance(window, cx).unwrap();
            v.advance(window, cx).unwrap();
        });
        let w = workbench.read(cx);
        let text = w.documents[w.active].editor.read(cx).value();
        assert!(text.contains("BYPRODUCTS app-1.0.hex app-1.0.bin"));
        assert!(text.contains("-Wl,--no-warn-rwx-segments"));
    });
}

#[gpui_kit::test]
fn files_of_a_zephyr_build_are_only_to_look_at(cx: &mut TestAppContext) {
    let project = Project::new("built-files");
    let folder = project.0.join("firmware/demo");
    let result = folder.join("build/zephyr/zephyr.dts");
    fs::create_dir_all(result.parent().unwrap()).unwrap();
    fs::write(folder.join("build/compile_commands.json"), "[]").unwrap();
    fs::write(&result, "/ { };\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let shown = workbench.read_with(&cx, |w, _| {
        let last = w.tree_items.last().unwrap();
        (last.label.to_string(), w.all_files.contains(&result))
    });
    assert_eq!(shown, ("Zephyr (read only)".into(), false));
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| assert!(w.open(result.clone(), window, cx)));
    });
    cx.run_until_parked();
    cx.simulate_input("wrong");
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.edit_lines(crate::line_edits::LineCommand::Duplicate, window, cx);
        });
    });
    let text = workbench.read_with(&cx, |w, cx| {
        let document = w.front().unwrap();
        assert!(!document.modified);
        document.editor.read(cx).value().to_string()
    });
    assert_eq!(text, "/ { };\n");
}

/// The headers were not found until the window lost the focus once.
#[gpui_kit::test]
fn a_build_tells_clangd_where_the_headers_are(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let project = Project::new("first-build");
    let folder = project.0.join("firmware/demo");
    let (workbench, mut cx) = open(&project, cx);
    let knows = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| w.assistant.read(cx).knows_the_build())
    };
    cx.update(|_, cx| {
        crate::preferences::use_clangd(&clangd, cx);
        workbench.update(cx, |w, cx| {
            w.assistant.update(cx, |a, cx| a.start(&folder, cx));
        });
    });
    assert!(!knows(&cx));
    fs::create_dir_all(folder.join("build")).unwrap();
    fs::write(folder.join("build/compile_commands.json"), "[]").unwrap();
    cx.update(|_, cx| {
        let session = workbench.read(cx).session.clone();
        let report = api::BuildReport {
            success: true,
            cancelled: false,
            seconds: 1.,
            problems: Vec::new(),
            can_allow_long_paths: false,
        };
        session.update(cx, |_, cx| {
            cx.emit(crate::debug::SessionEvent::Built(report))
        });
    });
    cx.run_until_parked();
    assert!(knows(&cx));
}

/// The settings lead to the editor of the memory, and are back afterwards.
#[gpui_kit::test]
fn project_settings_return_after_the_memory_editor(cx: &mut TestAppContext) {
    use crate::preferences::Page;
    let project = Project::new("settings-memory");
    let folder = project.0.join("firmware/demo");
    let device = project::create_project(&folder, "device", "stm32f407vg").unwrap();
    fs::copy(device.join("memory.ld"), folder.join("memory.ld")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let look = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(150));
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.has_active_dialog(cx))
    };
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.open_settings(Page::Memory, window, cx));
    });
    cx.run_until_parked();
    let button = cx
        .debug_bounds("open-editor")
        .expect("the page of the memory");
    cx.simulate_click(button.center(), gpui_kit::Modifiers::default());
    assert!(look(&mut cx));
    assert!(cx.debug_bounds("open-editor").is_none());
    workbench.read_with(&cx, |w, _| {
        assert!(w.documents[w.active].is(&folder.join("memory.ld")));
    });
    cx.update(|window, cx| window.close_dialog(cx));
    assert!(look(&mut cx));
    assert!(cx.debug_bounds("open-editor").is_some());
    cx.update(|window, cx| window.close_dialog(cx));
    assert!(!look(&mut cx));
}

/// Only a project with the build lines of Blinkwright can change ST's drivers.
#[gpui_kit::test]
fn asks_before_it_changes_the_drivers_of_st(cx: &mut TestAppContext) {
    use crate::preferences::DriversView;
    use client::drivers::{self, Own, Versions};
    use gpui_kit::ParentElement as _;
    let project = Project::new("drivers-of-st");
    let folder = project.0.join("firmware/demo");
    assert!(drivers::inspect(&folder).is_none());
    let made = project::create_project(&folder, "hal", "stm32g071rb-hal").unwrap();
    let drivers = drivers::inspect(&made).expect("a project with the HAL");
    let old = drivers.version.clone();
    let (_workbench, mut cx) = open(&project, cx);
    let view = cx.update(|window, cx| {
        let view = cx.new(|cx| DriversView::new(made.clone(), drivers.clone(), cx));
        let shown = view.clone();
        crate::pages::open(window, cx, move |dialog, _, _| dialog.child(shown.clone()));
        view
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("newest-drivers").is_none());
    let versions = |newest: &str| Versions {
        drivers: drivers.clone(),
        versions: vec![newest.into(), old.clone()],
        problem: None,
    };
    view.update(&mut cx, |view, cx| {
        view.show(Own::None, Ok(versions("99.0.0")), cx);
    });
    cx.run_until_parked();
    let button = cx.debug_bounds("newest-drivers").expect("a newer version");
    cx.simulate_click(button.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    // Without an answer, nothing changes.
    assert_eq!(drivers::inspect(&made).unwrap().version, old);
    view.update(&mut cx, |view, cx| {
        view.show(Own::None, Err("no network".into()), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("newest-drivers").is_none());
}

/// CubeMX writes this file, and the button once refused it.
#[gpui_kit::test]
fn build_options_open_for_a_cubemx_project(cx: &mut TestAppContext) {
    let project = Project::new("cubemx-build-options");
    let folder = project.0.join("firmware/demo");
    let source = "project(sensor C ASM)\n\n# The program\nadd_executable(sensor)\nadd_subdirectory(cmake/stm32cubemx)\n";
    fs::write(folder.join("CMakeLists.txt"), source).unwrap();
    let (_workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::ShowBuildOptions), cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

/// Both start in the menu and need no engine.
#[gpui_kit::test]
fn build_commands_and_export_open_for_the_built_program(cx: &mut TestAppContext) {
    let project = Project::new("plan-actions");
    let folder = project.0.join("firmware/demo");
    let (workbench, mut cx) = open(&project, cx);
    let dialog = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    // Without a build command there is only a message.
    for ready in [false, true] {
        if ready {
            fs::write(folder.join("CMakeLists.txt"), "project(demo C)\n").unwrap();
        }
        cx.update(|window, cx| window.dispatch_action(Box::new(crate::ShowBuildPlan), cx));
        cx.run_until_parked();
        assert_eq!(dialog(&mut cx), ready);
    }
    cx.update(|window, cx| window.close_dialog(cx));
    cx.run_until_parked();
    // Nothing is built yet, so there is only a message.
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::ExportFirmware), cx));
    cx.run_until_parked();
    assert!(!dialog(&mut cx));

    let program = folder.join("small.hex");
    fs::write(&program, ":0400100001020304E2\n:00000001FF\n").unwrap();
    let image = project::export::Image::read(&[program]).unwrap();
    let view = cx.update(|window, cx| crate::export_view::open(folder.clone(), image, window, cx));
    cx.run_until_parked();
    let files = view.update(&mut cx, |view, cx| {
        view.choose_bin(cx);
        view.export(cx).unwrap()
    });
    assert_eq!(files.len(), 2);
    assert_eq!(fs::read(&files[1]).unwrap(), [1, 2, 3, 4]);
    assert!(files[0].starts_with(folder.join("export")));

    let source = |file: &str| client::build_plan::Source {
        file: file.into(),
        folder: folder.clone(),
        command: format!("gcc -c {file}"),
    };
    let plan = client::build_plan::Plan {
        steps: Vec::new(),
        folders: Vec::new(),
        variables: Vec::new(),
        sources: vec![source("src/board.c"), source("src/main.c")],
        link: None,
        notes: Vec::new(),
    };
    cx.update(|window, cx| {
        window.close_dialog(cx);
        let view = crate::plan_view::open(plan, Some("src/main.c"), window, cx);
        view.update(cx, |view, cx| {
            view.show_page(crate::plan_view::Page::Compiler, cx);
            assert_eq!(view.chosen_file(), Some("src/main.c"));
        });
    });
    cx.run_until_parked();
    drop(workbench);
}

#[gpui_kit::test]
fn firmware_size_leads_to_the_build_options(cx: &mut TestAppContext) {
    let project = Project::new("size-actions");
    let folder = project.0.join("firmware/demo");
    let device = project::create_project(&folder, "device", "stm32f401cc").unwrap();
    fs::copy(device.join("CMakeLists.txt"), folder.join("CMakeLists.txt")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    // Without a program there is nothing to show but a message.
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::ShowSize), cx));
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(workbench.read_with(&cx, |w, _| w.size.is_none()));
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::ShowBuildOptions), cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    workbench.read_with(&cx, |w, _| {
        assert!(w.documents[w.active].is(&folder.join("CMakeLists.txt")));
    });
}

/// The first window goes away without a chance to save, as in a crash.
#[gpui_kit::test]
fn unsaved_text_is_back_after_a_crash(cx: &mut TestAppContext) {
    let project = Project::new("crash");
    let history = project.0.join("settings/history.toml");
    // The window looks for the copies below the full path of the folder.
    let folder = dunce::canonicalize(project.0.join("firmware/demo")).unwrap();
    let main = project.file("main.c");
    let saved = fs::read_to_string(&main).unwrap();
    let copies = crate::desk::Desk::recovery(&history, &folder);
    let copy = |text: &str| {
        crate::recovery::Copy::new(&copies, &main, &saved, text).unwrap();
    };
    let text = |workbench: &Entity<Workbench>, cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            let document = &w.documents[w.active];
            assert!(document.is(&main));
            (
                document.modified,
                document.editor.read(cx).value().to_string(),
            )
        })
    };
    let lost = format!("// unsaved\n{saved}");
    copy(&lost);
    let (workbench, mut cx) = start(Some(folder.clone()), Some(history.clone()), cx);
    assert_eq!(text(&workbench, &cx), (true, lost.clone()));
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        saved,
        "nothing is saved"
    );
    focus_editor(&workbench, &mut cx);
    cx.simulate_keystrokes(&shortcut("z"));
    assert_eq!(text(&workbench, &cx).1, saved);
    let redo = if cfg!(target_os = "macos") {
        "cmd-shift-z"
    } else {
        "ctrl-y"
    };
    cx.simulate_keystrokes(redo);
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.save(window, cx)));
    assert_eq!(fs::read_to_string(&main).unwrap(), lost);
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 0);

    // A file that somebody changed since then stays as it is.
    copy("mine");
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.recover(window, cx)));
    let (modified, now) = text(&workbench, &cx);
    assert!(!modified && now == lost);
    workbench.read_with(&cx, |w, _| assert!(w.has_other_copies()));
}

#[gpui_kit::test]
fn folds_blocks_and_opens_them_for_a_jump(cx: &mut TestAppContext) {
    let project = Project::new("fold");
    let code = "int a(void)\n{\n    int x = 1;\n    x++;\n    return x;\n}\n\nint b;\n";
    fs::write(project.file("main.c"), code).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    wait(&workbench, &mut cx, "the blocks", |w, cx| {
        !w.documents[0].editor.read(cx).fold_candidates().is_empty()
    });
    let line = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.documents[0].editor.read(cx).cursor_position().line
        })
    };
    let show = |line: u32, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let place = Position::new(line, 0);
            workbench.update(cx, |w, cx| w.documents[0].show(place, 0, window, cx));
        });
    };
    show(3, &mut cx);
    let fold = shortcut("alt-[");
    cx.simulate_keystrokes(&fold);
    let first = line(&cx);
    assert!(first <= 1, "the cursor stays visible");
    // The hidden lines are skipped.
    cx.simulate_keystrokes("down");
    let next = if first == 0 { 1 } else { 5 };
    assert_eq!(line(&cx), next);
    cx.simulate_keystrokes("down");
    assert!(line(&cx) >= 5);

    show(3, &mut cx);
    assert_eq!(line(&cx), 3, "a jump opens the block");
    cx.simulate_keystrokes("down");
    assert_eq!(line(&cx), 4);

    cx.update(|window, cx| window.dispatch_action(Box::new(crate::FoldAll), cx));
    cx.run_until_parked();
    assert!(line(&cx) <= 1);
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::UnfoldAll), cx));
    cx.run_until_parked();
    show(1, &mut cx);
    cx.simulate_keystrokes("down");
    assert_eq!(line(&cx), 2);
}

#[gpui_kit::test]
fn switches_between_markdown_and_its_preview(cx: &mut TestAppContext) {
    let project = Project::new("markdown");
    let notes = project.file("notes.md");
    let source = "# Pins\n\n- **PA5** is the LED\n";
    fs::write(&notes, source).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let shown = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    for _ in 0..2 {
        cx.update(|window, cx| {
            workbench.update(cx, |w, cx| {
                w.open(notes.clone(), window, cx);
                crate::preview::show(&w.documents[w.active], window, cx);
            });
        });
        cx.run_until_parked();
        assert!(shown(&mut cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!shown(&mut cx));
    }
    workbench.read_with(&cx, |w, cx| {
        let document = &w.documents[w.active];
        assert!(document.is(&notes) && !document.modified);
        assert_eq!(document.editor.read(cx).value(), source);
    });
}

/// Notices have no place before the window is complete, and ended the program.
#[gpui_kit::test]
fn starts_with_unsaved_copies(cx: &mut TestAppContext) {
    let project = Project::new("start-recovery");
    let history = project.0.join("settings/history.toml");
    let (workbench, mut cx) = open(&project, cx);
    let copies = workbench.update(&mut cx, |w, _| {
        w.set_history(history.clone());
        w.recovery_folder().unwrap()
    });
    fs::create_dir_all(&copies).unwrap();
    fs::write(copies.join("main.c.txt"), "int unsaved;\n").unwrap();
    let folder = project.0.join("firmware/demo");
    let mut next = None;
    let window = cx.cx.add_window(|window, cx| {
        use gpui_kit::AppContext as _;
        let view = cx.new(|cx| Workbench::new(Some(folder), Some(history), window, cx));
        next = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), &cx.cx);
    cx.run_until_parked();
    next.unwrap().read_with(&cx, |w, _| {
        assert!(w.recovery_file().is_some() && !w.documents.is_empty());
    });
}

#[gpui_kit::test]
fn shortcuts_change_whole_lines(cx: &mut TestAppContext) {
    let project = Project::new("line-keys");
    fs::write(project.file("main.c"), "a;\nb;\nc;\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    let text = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.documents[w.active].editor.read(cx).value().to_string()
        })
    };
    cx.simulate_keystrokes(&format!("{} alt-down {}", shortcut("/"), shortcut("d")));
    assert_eq!(text(&cx), "b;\n// a;\n// a;\nc;\n");
    cx.simulate_keystrokes("alt-up alt-up");
    assert_eq!(text(&cx), "// a;\nb;\n// a;\nc;\n");
    // Each command is one step back.
    for _ in 0..5 {
        cx.simulate_keystrokes(&shortcut("z"));
    }
    assert_eq!(text(&cx), "a;\nb;\nc;\n");
}

#[gpui_kit::test]
fn replaces_in_open_and_closed_files(cx: &mut TestAppContext) {
    let project = Project::new("replace-all");
    fs::write(project.file("main.c"), "int velox;\n").unwrap();
    fs::write(project.file("a.c"), "Velox = velox + 1; // velox\n").unwrap();
    fs::write(project.file("b.c"), "velox();\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    // The search knows the text that is not saved yet.
    cx.simulate_input("velox ");
    cx.simulate_keystrokes(&shortcut("shift-h"));
    cx.simulate_input("velox");
    cx.run_until_parked();
    workbench.update(&mut cx, |w, cx| {
        w.search.update(cx, |search, cx| {
            assert_eq!(search.hits(), 6);
            search.leave_out_file("b.c", cx);
            assert_eq!(search.hits(), 5);
        });
    });
    cx.simulate_keystrokes("tab");
    cx.simulate_input("rpm");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    // One file is not open, so there is a question first.
    let read = |name: &str| fs::read_to_string(project.file(name)).unwrap();
    assert_eq!(read("a.c"), "Velox = velox + 1; // velox\n");
    type_keys("enter", &mut cx);
    assert_eq!(read("a.c"), "rpm = rpm + 1; // rpm\n");
    assert_eq!(read("b.c"), "velox();\n");
    workbench.read_with(&cx, |w, cx| {
        let text = w.documents[w.active].editor.read(cx).value();
        assert_eq!(text, "rpm int rpm;\n");
        assert_eq!(w.search.read(cx).hits(), 1);
    });
}

/// The first button of this question loses the changes.
#[gpui_kit::test]
fn enter_saves_the_changes_before_a_file_closes(cx: &mut TestAppContext) {
    let project = Project::new("enter-saves");
    fs::write(project.file("main.c"), "int main;\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("x");
    workbench.update_in(&mut cx, |w, window, cx| w.close_tab(0, window, cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    type_keys("enter", &mut cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    let text = fs::read_to_string(project.file("main.c")).unwrap();
    assert_eq!(text, "xint main;\n");
}

#[gpui_kit::test]
fn enter_answers_only_when_nothing_is_lost(cx: &mut TestAppContext) {
    use crate::question::{Answer, Question, Tone};
    let project = Project::new("question");
    fs::write(project.file("main.c"), "int main;\n").unwrap();
    let (_, mut cx) = open(&project, cx);
    let answered = std::rc::Rc::new(std::cell::Cell::new(0));
    for tone in [Tone::Warning, Tone::Danger] {
        let count = answered.clone();
        let answer: Answer = Box::new(move |_, _| count.set(count.get() + 1));
        cx.update(|window, cx| {
            let question = Question::new("Go on?").note(tone, "Look", "");
            question.ask(vec![("Go on", answer)], window, cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        type_keys("enter", &mut cx);
        assert_eq!(answered.get(), 1, "{tone:?}");
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    }
}

/// With the real clang-tidy. Skipped on computers without it.
#[gpui_kit::test]
fn lists_what_the_analysis_finds(cx: &mut TestAppContext) {
    if tools::clang_tidy(None).is_none() {
        eprintln!("skipped: clang-tidy is not installed");
        return;
    }
    let project = Project::new("analysis");
    let build = project.0.join("firmware/demo/build");
    let main = project.file("main.c");
    let source =
        "int get(int *p)\n{\n    if (p == 0) {\n        return *p;\n    }\n    return 1;\n}\n";
    fs::write(&main, source).unwrap();
    fs::create_dir(&build).unwrap();
    fs::write(build.join("CMakeCache.txt"), "").unwrap();
    let call = serde_json::json!([{"directory": build, "file": main, "command": "cc -c main.c"}]);
    fs::write(build.join("compile_commands.json"), call.to_string()).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::AnalyzeCode), cx));
    wait(&workbench, &mut cx, "the end", |w, _| {
        !w.analysis.is_running()
    });
    let found = workbench.read_with(&cx, |w, cx| {
        assert!(w.lower == crate::workbench::Lower::Problems);
        w.found_problems(cx)
    });
    let [problem] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!((problem.line, problem.error), (4, false));
    assert!(
        problem
            .message
            .contains("[clang-analyzer-core.NullDereference]")
    );

    // What was found in an older text is gone after the next build.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&main, source.replace("*p", "0")).unwrap();
    workbench.update(&mut cx, |w, cx| {
        w.analysis.leave_out_changed();
        assert!(w.found_problems(cx).is_empty());
    });
}

/// Some systems have only one that is too old, such as 2.14 of Strawberry Perl.
fn cppcheck_knows_misra() -> bool {
    let version = |program| {
        let output = std::process::Command::new(program)
            .arg("--version")
            .output();
        let text = String::from_utf8(output.ok()?.stdout).ok()?;
        let mut parts = text.split_whitespace().last()?.split('.');
        let mut number = || parts.next()?.parse::<u32>().ok();
        Some((number()?, number()?))
    };
    tools::cppcheck().and_then(version) >= Some((2, 18))
}

/// With the real Cppcheck. Skipped on computers without it.
#[gpui_kit::test]
fn lists_the_misra_rules_that_are_not_kept(cx: &mut TestAppContext) {
    if !cppcheck_knows_misra() {
        eprintln!("skipped: Cppcheck is not installed or too old");
        return;
    }
    let project = Project::new("misra");
    let folder = project.0.join("firmware/demo");
    let build = folder.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("CMakeCache.txt"), "").unwrap();
    let sources = [
        ("a.c", "extern int value;\nint value = 010;\n"),
        (
            "b.c",
            "// cppcheck-suppress misra-c2012-7.1\nstatic int other = 010;\n",
        ),
    ];
    let calls = sources.map(|(name, text)| {
        let file = project.file(name);
        fs::write(&file, text).unwrap();
        serde_json::json!({"directory": build, "file": file, "command": "cc -c x.c"})
    });
    let calls = serde_json::to_string(&calls).unwrap();
    fs::write(build.join("compile_commands.json"), calls).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    // Without a wish for it, no menu names it. The settings switch it on.
    let has_menu = |cx: &VisualTestContext| {
        let menus = cx.read(|cx| cx.get_menus().unwrap());
        let menu = menus.into_iter().find(|menu| menu.name == "Project");
        menu.unwrap().items.iter().any(
            |item| matches!(item, OwnedMenuItem::Action { name, .. } if name.contains("MISRA")),
        )
    };
    assert!(!has_menu(&cx));
    let file = workbench.read_with(&cx, |w, _| w.project.clone());
    file.update(&mut cx, |file, cx| {
        file.change(|project| project.analysis.switch_misra(true), cx);
    });
    cx.run_until_parked();
    assert!(has_menu(&cx));
    file.update(&mut cx, |file, cx| {
        let all = |project: &mut project::Project| project.analysis.misra_profile = "all".into();
        file.change(all, cx);
    });
    let check = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(crate::CheckMisra), cx));
        wait(&workbench, cx, "the end", |w, _| !w.analysis.is_running());
        let found = workbench.read_with(cx, |w, cx| w.found_problems(cx));
        let found = found.into_iter().map(|problem| {
            let name = problem.file.file_name().unwrap().to_string_lossy();
            (name.into_owned(), problem.line, problem.message)
        });
        found.collect::<Vec<_>>()
    };
    let octal = |(name, line, text): &(String, u32, String)| {
        (name.as_str(), *line) == ("a.c", 2) && text.contains("7.1 (Required): an octal number")
    };
    let found = check(&mut cx);
    assert!(found.iter().any(octal), "{found:?}");
    // Cppcheck does not know this new rule yet.
    let is_new = |(name, line, text): &(String, u32, String)| {
        (name.as_str(), *line) == ("a.c", 1) && text.contains("MISRA 8.19")
    };
    assert!(found.iter().any(is_new), "{found:?}");
    let in_b = |(name, _, text): &(String, u32, String)| name == "b.c" && text.contains("7.1");
    assert!(!found.iter().any(in_b), "a comment allows it");

    // An older edition does not have it.
    let settings = folder.join("blinkwright.toml");
    let text = fs::read_to_string(&settings).unwrap();
    let older = text.replace("[analysis]\n", "[analysis]\nmisra = \"2012\"\n");
    assert_ne!(older, text);
    fs::write(&settings, older).unwrap();
    assert!(!check(&mut cx).iter().any(is_new));

    // The project can switch a rule off.
    let project_file = workbench.read_with(&cx, |w, _| w.project.clone());
    let view = cx.update(|window, cx| crate::misra_view::open(project_file, window, cx));
    cx.run_until_parked();
    view.update_in(&mut cx, |view, window, cx| {
        view.switch("7.1", false, window, cx)
    });
    let text = fs::read_to_string(&settings).unwrap();
    assert!(text.contains("misra_off = [\"7.1\"]"), "{text}");
    assert!(!check(&mut cx).iter().any(octal));
    let choice = client::analysis::choose_misra(
        &folder,
        &client::analysis::MisraChange {
            on: vec!["7.1".into()],
            ..Default::default()
        },
    );
    assert!(choice.unwrap().misra_off.is_empty());
    assert!(check(&mut cx).iter().any(octal));

    // A project can allow exceptions, and can have the texts of the rules.
    fs::write(folder.join("misra-suppressions.txt"), "misra-c2012-7.1\n").unwrap();
    assert!(!check(&mut cx).iter().any(octal));
    fs::remove_file(folder.join("misra-suppressions.txt")).unwrap();
    let texts = "Appendix A Summary of guidelines\nRule 7.1 Required\nText of the rule\n";
    fs::write(folder.join("misra-rules.txt"), texts).unwrap();
    let found = check(&mut cx);
    let has_text = |(.., text): &(String, u32, String)| text.contains("Text of the rule");
    assert!(found.iter().any(has_text), "{found:?}");
}

/// With the real clangd. Skipped on computers without it.
#[gpui_kit::test]
fn applies_a_correction_of_clangd(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let project = Project::new("correct");
    let broken = "int speed_rpm;\nint get(void)\n{\n    return speed_rpn;\n}\n";
    fs::write(project.file("main.c"), broken).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        crate::preferences::use_clangd(&clangd, cx);
        workbench.update(cx, |w, cx| {
            let folder = w.folder.clone().unwrap();
            w.assistant.update(cx, |a, cx| a.start(&folder, cx));
            w.send_all(cx);
            // Anywhere in the line.
            w.documents[w.active].show(Position::new(3, 0), 0, window, cx);
        });
    });
    focus_editor(&workbench, &mut cx);
    wait(&workbench, &mut cx, "the problem", |w, cx| {
        w.assistant.read(cx).problems().count() > 0
    });
    let text = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            w.documents[w.active].editor.read(cx).value().to_string()
        })
    };
    let corrected = broken.replace("rpn", "rpm");
    let begin = Instant::now();
    loop {
        cx.simulate_keystrokes(&shortcut("."));
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
        cx.simulate_keystrokes("enter");
        if text(&cx) == corrected {
            break;
        }
        // The menu was not open yet, so this was only a new line.
        cx.simulate_keystrokes(&shortcut("z"));
        assert!(begin.elapsed() < Duration::from_secs(60), "{}", text(&cx));
    }
    cx.simulate_keystrokes(&shortcut("z"));
    assert_eq!(text(&cx), broken);
}

#[gpui_kit::test]
fn two_files_stay_side_by_side(cx: &mut TestAppContext) {
    let project = Project::new("split");
    let (workbench, mut cx) = open(&project, cx);
    let history = project.0.join("settings/history.toml");
    let (main, motor, board) = ("main.c", "motor.c", "motor.h");
    let shown = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, _| {
            let name = |index: usize| w.documents[index].name().to_string();
            (name(w.active), w.beside().map(name), w.right)
        })
    };
    let is = |front: &str, beside: &str, right| (front.into(), Some(beside.into()), right);
    workbench.update_in(&mut cx, |w, window, cx| {
        w.set_history(history.clone());
        w.open(project.file(board), window, cx);
        w.open(project.file(main), window, cx);
        w.open_beside(project.file(motor), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&cx), is(motor, main, true));
    // Commands mean the one with the cursor, and both keep their places.
    cx.simulate_input("// here\n");
    let index = workbench.read_with(&cx, |w, _| w.beside().unwrap());
    workbench.update(&mut cx, |w, cx| w.activate(index, cx));
    assert_eq!(shown(&cx), is(main, motor, false));
    assert!(workbench.read_with(&cx, |w, _| w.modified().len()) == 1);
    // Another file takes the place of the one in front.
    workbench.update_in(&mut cx, |w, window, cx| {
        w.open(project.file(board), window, cx);
    });
    assert_eq!(shown(&cx), is(board, motor, false));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();

    let folder = project.0.join("firmware/demo");
    let next = cx.update(|window, cx| {
        use gpui_kit::AppContext as _;
        cx.new(|cx| Workbench::new(Some(folder), Some(history), window, cx))
    });
    cx.run_until_parked();
    next.read_with(&cx, |w, _| {
        assert!(w.documents[w.active].is(&project.file(board)));
        assert!(w.documents[w.beside().unwrap()].is(&project.file(motor)));
    });
    workbench.update_in(&mut cx, |w, window, cx| w.close_tab(w.active, window, cx));
    cx.run_until_parked();
    assert_eq!(shown(&cx), (motor.into(), None, false));
}

#[gpui_kit::test]
fn the_terminal_gets_all_keys(cx: &mut TestAppContext) {
    let project = Project::new("terminal");
    let (workbench, mut cx) = open(&project, cx);
    focus_editor(&workbench, &mut cx);
    let text = |w: &Workbench, cx: &gpui_kit::App| w.shell.read(cx).text();
    cx.simulate_keystrokes("alt-f12");
    wait(&workbench, &mut cx, "a prompt", |w, cx| {
        !text(w, cx).is_empty()
    });
    // Plain, so that the settings of the user do not matter.
    let (shell, sum, exits) = if cfg!(windows) {
        ("cmd /d /q /k echo on %OS%", "set /a 40+2 & echo in %CD%", 2)
    } else {
        ("exec /bin/sh", "echo $((40+2))in $PWD", 1)
    };
    cx.simulate_input(shell);
    cx.simulate_keystrokes("enter");
    // PowerShell would take the first letters that belong to the next shell.
    wait(&workbench, &mut cx, "the plain shell", |w, cx| {
        !cfg!(windows) || text(w, cx).contains("on Windows_NT")
    });
    cx.simulate_input(sum);
    cx.simulate_keystrokes("enter");
    wait(&workbench, &mut cx, "the answer", |w, cx| {
        text(w, cx).lines().any(|line| line.contains("42in "))
    });
    // Outside of macOS, the component library copies with Ctrl-C everywhere.
    // What waits tells itself that it has begun. If the shell did, Ctrl-C could
    // come before that program, which then runs on.
    let (long, begun, after) = if cfg!(windows) {
        // In each language, only an answer has a colon behind the address.
        let long = "ping -n 100 127.0.0.1";
        (long, "127.0.0.1:", "set /a 50+3 & echo stopped")
    } else {
        let long = "sh -c 'echo $((1+1))begun; exec sleep 100'";
        (long, "2begun", "echo $((50+3))stopped")
    };
    for (typed, seen) in [(long, begun), (after, "53stopped")] {
        cx.simulate_input(typed);
        cx.simulate_keystrokes("enter");
        wait(&workbench, &mut cx, seen, |w, cx| {
            text(w, cx).lines().any(|line| line.contains(seen))
        });
        cx.simulate_keystrokes("ctrl-c");
    }
    // Both would leave the terminal, if the window took them.
    let erase = if cfg!(windows) { "escape" } else { "ctrl-u" };
    cx.simulate_keystrokes(&format!("tab shift-tab {erase}"));
    cx.update(|window, cx| assert!(workbench.read(cx).shell.read(cx).is_focused(window)));
    for _ in 0..exits {
        cx.simulate_input("exit");
        cx.simulate_keystrokes("enter");
    }
    workbench.read_with(&cx, |w, _| assert!(w.modified().is_empty()));

    cx.simulate_keystrokes("alt-f12");
    workbench.read_with(&cx, |w, _| assert!(w.lower == super::Lower::Closed));
    cx.simulate_input("x");
    workbench.read_with(&cx, |w, _| assert_eq!(w.modified().len(), 1));
}

/// Nobody clicks on the terminal again: it stays in view.
#[gpui_kit::test]
fn the_terminal_follows_to_the_next_project(cx: &mut TestAppContext) {
    let project = Project::new("next-terminal");
    let other = project.0.join("other");
    fs::create_dir(&other).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let has_prompt = |w: &Workbench, cx: &gpui_kit::App| !w.shell.read(cx).text().trim().is_empty();
    cx.simulate_keystrokes("alt-f12");
    wait(&workbench, &mut cx, "a prompt", has_prompt);
    cx.dispatch_action(crate::start::OpenRecent(other.clone()));
    workbench.read_with(&cx, |w, _| assert_eq!(w.folder, Some(other)));
    wait(&workbench, &mut cx, "the next prompt", has_prompt);
}

#[gpui_kit::test]
fn what_one_project_needs_is_not_told_in_the_next(cx: &mut TestAppContext) {
    let project = Project::new("old-needs");
    let other = project.0.join("other");
    fs::create_dir(&other).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let told = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        // It fades away.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update(|window, cx| window.notifications(cx).len())
    };
    workbench.update_in(&mut cx, |w, window, cx| {
        w.tell_needs(&["Zephyr workspace".into()], window, cx);
    });
    assert_eq!(told(&mut cx), 1);
    cx.dispatch_action(crate::start::OpenRecent(other));
    assert_eq!(told(&mut cx), 0);
}

/// The demo has no channel for text that comes from outside.
#[gpui_kit::test]
fn a_line_that_the_program_cannot_get_is_kept(cx: &mut TestAppContext) {
    let Some((project, _)) = debug_project("unsent-line") else {
        return;
    };
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
    wait(&workbench, &mut cx, "main", |w, cx| {
        matches!(w.session.read(cx).state(), api::State::Halted(_))
    });
    cx.update(|window, cx| {
        let bottom = workbench.read(cx).bottom.clone();
        bottom.update(cx, |bottom, cx| {
            bottom.select(Tab::Program, cx);
            bottom.write_line("faster", window, cx);
        });
    });
    press(&mut cx, "enter");
    wait(&workbench, &mut cx, "the answer", |w, cx| {
        w.bottom.read(cx).unsent(cx).1.is_some()
    });
    workbench.read_with(&cx, |w, cx| {
        let (line, why) = w.bottom.read(cx).unsent(cx);
        assert_eq!(line, "faster");
        assert_eq!(why, Some("The program has no RTT input."));
    });
}

/// Remembers folders of a project as opened before, the last one first.
pub(crate) fn remember(project: &Project, folders: &[&str]) -> PathBuf {
    let path = project.0.join("settings/history.toml");
    let mut history = settings::History::default();
    for folder in folders.iter().rev() {
        history.add_folder(project.0.join(folder));
    }
    // The guide would cover the window.
    history.without_guide = history.folders.clone();
    history.save(&path).unwrap();
    path
}

/// What the menu File → Open Recent offers.
fn recent_menu(cx: &VisualTestContext) -> Vec<String> {
    let menus = cx.read(|cx| cx.get_menus().unwrap());
    let file = menus.into_iter().find(|menu| menu.name == "File").unwrap();
    let mut items = file.items.into_iter();
    let recent = items.find_map(|item| match item {
        OwnedMenuItem::Submenu(menu) if menu.name == "Open Recent" => Some(menu),
        _ => None,
    });
    let names = recent.unwrap().items.into_iter().map(|item| match item {
        OwnedMenuItem::Action { name, .. } => name,
        OwnedMenuItem::Submenu(menu) => menu.name.to_string(),
        _ => "-".into(),
    });
    names.collect()
}

pub(crate) fn drop_on_window(paths: &[PathBuf], cx: &mut VisualTestContext) {
    let position = point(px(300.), px(300.));
    let paths = ExternalPaths(paths.iter().cloned().collect());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn starts_with_the_recent_projects(cx: &mut TestAppContext) {
    let project = Project::new("start");
    let other = project.0.join("other");
    fs::create_dir(&other).unwrap();
    let history = remember(&project, &["firmware/demo", "gone", "other"]);
    let (workbench, mut cx) = start(None, Some(history.clone()), cx);
    // The last project does not open by itself.
    assert!(workbench.read_with(&cx, |w, _| w.folder.is_none()));
    let menu = recent_menu(&cx);
    assert!(menu[0].starts_with("demo — "), "{menu:?}");
    assert_eq!(menu.len(), 6);
    assert_eq!(menu[3..], ["-", "In a New Window", "Clear This List"]);

    // A folder that is not there changes nothing.
    let gone = project.0.join("gone");
    cx.dispatch_action(crate::start::OpenRecent(gone));
    assert!(workbench.read_with(&cx, |w, _| w.folder.is_none()));
    cx.dispatch_action(crate::start::OpenRecent(other.clone()));
    assert_eq!(
        workbench.read_with(&cx, |w, _| w.folder.clone()),
        Some(other.clone())
    );
    // The open project is not offered.
    assert!(
        !recent_menu(&cx)
            .iter()
            .any(|name| name.starts_with("other"))
    );

    cx.dispatch_action(crate::start::ClearRecent);
    assert!(recent_menu(&cx).is_empty());
    assert_eq!(settings::History::load(&history).folders, [other]);
}

#[gpui_kit::test]
fn opens_a_dropped_folder(cx: &mut TestAppContext) {
    let project = Project::new("drop");
    let (workbench, mut cx) = start(None, None, cx);
    let demo = project.0.join("firmware/demo");
    drop_on_window(std::slice::from_ref(&demo), &mut cx);
    let folder = |cx: &VisualTestContext| workbench.read_with(cx, |w, _| w.folder.clone());
    assert_eq!(folder(&cx), Some(demo.clone()));

    // A file opens in the project, whose unsaved text is kept.
    drop_on_window(&[project.file("motor.c")], &mut cx);
    let front = workbench.read_with(&cx, |w, _| w.front().unwrap().path());
    assert_eq!(front, project.file("motor.c"));
    assert_eq!(folder(&cx), Some(demo));
}

#[gpui_kit::test]
fn offers_the_last_file_and_how_to_debug(cx: &mut TestAppContext) {
    let project = Project::new("empty");
    let (workbench, mut cx) = open(&project, cx);
    let first = workbench.read_with(&cx, |w, _| w.documents[0].path());
    let click = |name: &'static str, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let place = cx.debug_bounds(name);
        let place = place.unwrap_or_else(|| panic!("{name} is not on the page"));
        cx.simulate_click(place.center(), Modifiers::default());
        cx.run_until_parked();
    };
    cx.simulate_keystrokes(&shortcut("w"));
    assert!(workbench.read_with(&cx, |w, _| w.documents.is_empty()));
    click("open-file-0", &mut cx);
    assert_eq!(
        workbench.read_with(&cx, |w, _| w.documents[0].path()),
        first
    );

    // Debugging has no file list, and this project has no chip yet.
    cx.simulate_keystrokes(&shortcut("w"));
    cx.simulate_keystrokes(&shortcut("2"));
    assert!(cx.debug_bounds("open-file-0").is_none());
    assert!(cx.debug_bounds("start-debugging").is_none());
    click("debug-settings", &mut cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn opens_the_cmake_project_of_cubemx2(cx: &mut TestAppContext) {
    let project = Project::new("cubemx2");
    let root = project.0.join("hello");
    let export = root.join("hello_cmake");
    for (name, text) in [
        ("../hello.ioc2", "device: STM32C5A3ZGT6"),
        (".settings/exported-files.json", r#"{"files": []}"#),
        ("cmake/target.cmake", "set(CMSIS_Dname STM32C5A3ZGT6)"),
        ("CMakeLists.txt", "project(hello)"),
    ] {
        let path = export.join(name);
        fs::create_dir_all(&export).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let (workbench, mut cx) = start(None, None, cx);
    drop_on_window(&[root], &mut cx);
    workbench.read_with(&cx, |w, _| {
        assert_eq!(w.folder.as_deref(), Some(export.as_path()));
        assert_eq!(w.history.folders, [export]);
    });
}

#[gpui_kit::test]
fn a_board_from_a_chip_is_added_to_the_project(cx: &mut TestAppContext) {
    let project = Project::new("own-board");
    let folder = project.0.join("firmware/demo");
    let lists = "cmake_minimum_required(VERSION 3.20)\nfind_package(Zephyr REQUIRED)\n";
    fs::write(folder.join("CMakeLists.txt"), lists).unwrap();
    // Zephyr is found around the project, so none has to be installed.
    fs::create_dir_all(project.0.join(".west")).unwrap();
    fs::write(project.0.join(".west/config"), "").unwrap();
    fs::create_dir_all(project.0.join("zephyr")).unwrap();
    fs::write(project.0.join("zephyr/VERSION"), "VERSION_MAJOR = 4\n").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let place = folder.clone();
    let view = cx.update(|window, cx| {
        let workbench = workbench.clone();
        let on_created = move |_, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let file = workbench.read(cx).project.clone();
            file.update(cx, |file, cx| file.reload(cx));
        };
        crate::own_board::open(place, String::new(), on_created, window, cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.fill(Some("nRF52832_xxAA"), window, cx);
            view.create(window, cx);
        });
    });
    cx.run_until_parked();
    let board = workbench.read_with(&cx, |w, cx| w.project.read(cx).get().target.board.clone());
    assert_eq!(board, "my_sensor/nrf52832");
    let tree = fs::read_to_string(folder.join("boards/my_sensor/my_sensor_nrf52832.dts")).unwrap();
    assert!(tree.contains("gpios = <&gpio0 17 GPIO_ACTIVE_LOW>;"));
    assert!(
        fs::read_to_string(folder.join("CMakeLists.txt"))
            .unwrap()
            .contains("BOARD_ROOT")
    );
}

#[gpui_kit::test]
fn edit_and_debug_stay_in_the_middle_of_the_window(cx: &mut TestAppContext) {
    let project = Project::new("middle");
    let (_workbench, mut cx) = open(&project, cx);
    for width in [px(1100.), px(1440.), crate::layout::ALL_MENUS, px(2200.)] {
        cx.simulate_resize(gpui_kit::size(width, px(800.)));
        cx.run_until_parked();
        let mode = cx.debug_bounds("mode").expect("a project is open");
        let off = (mode.center().x - width / 2.).abs();
        assert!(off <= px(1.), "{off:?} beside the middle of {width:?}");
    }
    assert_eq!(cx.window_title().as_deref(), Some("demo – Blinkwright"));
}

/// An SDK has thousands of files, and an old computer needs seconds for them.
#[gpui_kit::test]
fn a_new_project_shows_boards_before_the_sdks_are_read(cx: &mut TestAppContext) {
    let project = Project::new("boards-at-once");
    let board = project.0.join("zephyr/boards/nordic/nrf52840dk");
    fs::create_dir_all(&board).unwrap();
    fs::create_dir_all(project.0.join(".west")).unwrap();
    fs::write(project.0.join(".west/config"), "").unwrap();
    fs::write(project.0.join("zephyr/VERSION"), "VERSION_MAJOR = 4").unwrap();
    let id = "nrf52840dk/nrf52840";
    fs::write(board.join("dk.yaml"), format!("identifier: {id}")).unwrap();
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        let (start, folder) = (crate::wizard::Start::New, Some(project.0.clone()));
        let wizard = crate::wizard::open(start, folder, |_, _, _, _| {}, window, cx);
        wizard.update(cx, |wizard, cx| {
            let names = wizard.target_names();
            assert!(
                names.len() > 2000,
                "{} without a look at any file",
                names.len()
            );
            assert!(names.iter().any(|name| name == "nRF52840 DK"));
            // Who is quick chooses before the list is complete.
            wizard.choose_board(id, window, cx);
            assert!(wizard.board().unwrap().to_install);
        });
        wizard
    });
    cx.run_until_parked();
    wizard.read_with(&cx, |wizard, _| {
        assert_eq!(wizard.chosen(), id, "the choice stays");
        let board = wizard.board().unwrap();
        assert!(!board.to_install, "the SDK here has it");
        assert!(!board.has_led, "as its own files say");
    });
}

#[gpui_kit::test]
fn a_new_project_takes_the_connected_board(cx: &mut TestAppContext) {
    let project = Project::new("connected-board");
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        let start = crate::wizard::Start::New;
        crate::wizard::open(start, None, |_, _, _, _| {}, window, cx)
    });
    cx.run_until_parked();
    let find = |target: client::FoundTarget, cx: &mut gpui_kit::VisualTestContext| {
        let finder = wizard.read_with(cx, |wizard, _| wizard.finder().clone());
        finder.update(cx, |finder, cx| finder.show(Ok(vec![target]), cx));
        cx.run_until_parked();
        wizard.read_with(cx, |wizard, _| {
            (wizard.chosen().to_owned(), wizard.target_names())
        })
    };
    let target = client::FoundTarget {
        probe: "stlink:1".into(),
        board: "NUCLEO-F401RE".into(),
        chip: "STM32F401RE".into(),
        search: "NUCLEO-F401RE".into(),
        ..Default::default()
    };
    let (chosen, names) = find(target, &mut cx);
    assert_eq!(chosen, "nucleo-f401re", "{names:?}");
    let family = client::FoundTarget {
        probe: "stlink:2".into(),
        device: "STM32G47x/G48x".into(),
        search: "STM32G4".into(),
        ..Default::default()
    };
    let (chosen, names) = find(family, &mut cx);
    assert_eq!(chosen, "", "Another board is connected than the chosen one");
    assert!(names.iter().any(|name| name == "STM32G474RE"), "{names:?}");
}

/// With two probes, the first debugging would have to ask.
#[gpui_kit::test]
fn a_new_project_remembers_the_probe_of_the_found_board(cx: &mut TestAppContext) {
    let project = Project::new("found-probe");
    let (_workbench, mut cx) = open(&project, cx);
    let board = client::FoundTarget {
        probe: "stlink:1".into(),
        board: "NUCLEO-F401RE".into(),
        chip: "STM32F401RE".into(),
        search: "NUCLEO-F401RE".into(),
        ..Default::default()
    };
    let other = client::FoundTarget {
        probe: "jlink:2".into(),
        chip: "nRF52832_xxAA".into(),
        search: "nRF52832".into(),
        ..Default::default()
    };
    let cases = [
        ("only", vec![board.clone()], "auto"),
        ("both", vec![board.clone(), other], "stlink:1"),
    ];
    for (name, found, expected) in cases {
        let parent = Some(project.0.clone());
        let wizard = cx.update(|window, cx| {
            let start = crate::wizard::Start::New;
            crate::wizard::open(start, parent, |_, _, _, _| {}, window, cx)
        });
        cx.run_until_parked();
        wizard.update(&mut cx, |wizard, _| wizard.without_git());
        let finder = wizard.read_with(&cx, |wizard, _| wizard.finder().clone());
        finder.update(&mut cx, |finder, cx| {
            finder.show(Ok(found), cx);
            finder.pick(board.clone(), cx);
        });
        cx.run_until_parked();
        for step in 0..3 {
            cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
            cx.run_until_parked();
            if step == 1 {
                cx.simulate_input(name);
            }
        }
        cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
        cx.run_until_parked();
        let created = project::Project::load(&project.0.join(name)).unwrap();
        assert_eq!(created.debug.probe, expected, "{name}");
        assert_eq!(created.target.chip, "STM32F401RE");
    }
}

/// Who looked elsewhere would believe that the button did nothing.
#[gpui_kit::test]
fn an_error_stays_until_the_next_attempt_works(cx: &mut TestAppContext) {
    use crate::debug::SessionEvent;
    let project = Project::new("errors-stay");
    let (workbench, mut cx) = open(&project, cx);
    let session = workbench.read_with(&cx, |w, _| w.session.clone());
    let tell = |event, cx: &mut VisualTestContext| {
        session.update(cx, |_, cx| cx.emit(event));
        cx.run_until_parked();
        // Others leave after 5 seconds.
        for _ in 0..10 {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.notifications(cx).len())
    };
    let failed = |why: &str| SessionEvent::Failed(why.into());
    assert_eq!(tell(failed("The probe is in use"), &mut cx), 1);
    assert_eq!(tell(failed("The probe is in use"), &mut cx), 1);
    assert_eq!(tell(failed("Choose a probe"), &mut cx), 1);
    // The engine also says that no chip is connected, before or after that.
    assert_eq!(tell(SessionEvent::Place, &mut cx), 1);
    assert_eq!(tell(SessionEvent::Written, &mut cx), 0);

    assert_eq!(tell(failed("Choose a probe"), &mut cx), 1);
    session.update(&mut cx, |session, cx| {
        let place = api::Location {
            file: project.0.join("main.c"),
            line: 1,
        };
        session.show_stop(place, cx);
    });
    assert_eq!(tell(SessionEvent::Place, &mut cx), 0);
}

/// The first function of the stack is the handler, which nobody looks for.
#[gpui_kit::test]
fn a_crash_opens_the_function_that_crashed(cx: &mut TestAppContext) {
    let project = Project::new("crash-line");
    let (workbench, mut cx) = open(&project, cx);
    let session = workbench.read_with(&cx, |w, _| w.session.clone());
    let place = api::Location {
        file: project.0.join("firmware/demo/src/main.c"),
        line: 3,
    };
    let stop = api::Stop {
        reason: api::Reason::Fault,
        address: 0x0800_0100,
        function: Some("crash".into()),
        location: Some(place.clone()),
        core: None,
        explanation: vec!["Access to an address where nothing answers".into()],
        frame: 1,
        inexact: true,
        by: None,
    };
    session.update(&mut cx, |session, cx| {
        session.receive(api::Event::State(api::State::Halted(stop)), cx);
        assert_eq!((session.frame(), session.place()), (1, Some(&place)));
        // The handler is one click away.
        session.choose_frame(0, cx);
        assert_eq!(session.frame(), 0);
        assert_ne!(session.place(), Some(&place));
    });
}

/// Somebody pulled the cable. The debugger ended, and only a line under the
/// output of the compiler told why.
#[gpui_kit::test]
fn a_lost_connection_is_told_until_the_next_one(cx: &mut TestAppContext) {
    let project = Project::new("lost-connection");
    let (workbench, mut cx) = open(&project, cx);
    let session = workbench.read_with(&cx, |w, _| w.session.clone());
    let notes_after = |event, cx: &mut VisualTestContext| {
        session.update(cx, |session, cx| session.receive(event, cx));
        // Others leave after 5 seconds.
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
        }
        cx.run_until_parked();
        cx.update(|window, cx| window.notifications(cx).len())
    };
    let state = api::Event::State;
    assert_eq!(notes_after(state(api::State::Running), &mut cx), 0);
    let lost = api::Event::Lost("the probe no longer answers".into());
    assert_eq!(notes_after(lost, &mut cx), 1);
    assert_eq!(notes_after(state(api::State::Disconnected), &mut cx), 1);
    assert_eq!(notes_after(state(api::State::Running), &mut cx), 0);
    // Who ends it on purpose needs no message.
    assert_eq!(notes_after(state(api::State::Disconnected), &mut cx), 0);
}

/// The bar keeps the focus by place. With one tab less, Enter opened another one
/// than the one that had it.
#[gpui_kit::test]
fn a_tab_that_leaves_does_not_move_the_focus_to_another(cx: &mut TestAppContext) {
    use crate::debug::Tab;
    let project = Project::new("tab-focus");
    let (workbench, mut cx) = open(&project, cx);
    let bottom = workbench.read_with(&cx, |w, _| w.bottom.clone());
    workbench.update(&mut cx, |w, cx| w.set_mode(super::Mode::Debug, cx));
    // It is there only for programs with threads, or while it is open.
    bottom.update(&mut cx, |bottom, cx| bottom.select(Tab::Threads, cx));
    cx.run_until_parked();
    let bar = bottom.read_with(&cx, |bottom, _| bottom.tab_focus().clone());
    cx.update(|window, cx| bar.focus(window, cx));
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    let focus = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| (bar.contains_focused(window, cx), bar.is_focused(window)))
    };
    assert_eq!(focus(&mut cx), (true, false), "a tab has the focus");
    bottom.update(&mut cx, |bottom, cx| bottom.select(Tab::Program, cx));
    cx.run_until_parked();
    assert_eq!(focus(&mut cx), (true, true));
    // The same tabs as before leave the focus alone.
    cx.simulate_keystrokes("tab");
    bottom.update(&mut cx, |bottom, cx| bottom.select(Tab::Serial, cx));
    cx.run_until_parked();
    assert_eq!(focus(&mut cx), (true, false));
}

/// A screen reader finds the lines of the lists, and can choose one.
#[gpui_kit::test]
fn a_screen_reader_can_choose_a_chip(cx: &mut TestAppContext) {
    let project = Project::new("screen-reader");
    let (_workbench, mut cx) = open(&project, cx);
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        let start = crate::wizard::Start::New;
        crate::wizard::open(start, None, |_, _, _, _| {}, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("stm32f401re");
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    for name in ["STM32F401RE", "NUCLEO-F401RE", "All"] {
        assert!(tree.contains(&format!("\"{name}\"")), "{name} in {tree}");
    }
    assert!(tree.to_lowercase().contains("radio"), "{tree}");
}

#[gpui_kit::test]
fn a_new_project_can_be_limited_to_one_framework(cx: &mut TestAppContext) {
    use crate::targets::Framework;
    let project = Project::new("framework");
    let (_workbench, mut cx) = open(&project, cx);
    let wizard = cx.update(|window, cx| {
        let start = crate::wizard::Start::New;
        crate::wizard::open(start, None, |_, _, _, _| {}, window, cx)
    });
    cx.run_until_parked();
    cx.simulate_input("stm32f401re");
    let limit = |framework, cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            wizard.update(cx, |wizard, cx| {
                wizard.choose_framework(framework, window, cx);
            });
        });
        wizard.read_with(cx, |wizard, _| (wizard.starter_id(), wizard.target_names()))
    };
    let chip = "STM32F401RE".to_owned();
    let (chosen, names) = limit(Some(Framework::Hal), &mut cx);
    assert_eq!((chosen, names.first()), (None, Some(&chip)));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| wizard.update(cx, |wizard, cx| wizard.go_back(window, cx)));
    let (chosen, names) = limit(Some(Framework::Hal), &mut cx);
    assert_eq!(chosen, Some("stm32f401re-hal"));
    // The board with this chip has no project without drivers.
    assert!(names.contains(&"NUCLEO-F401RE".to_owned()), "{names:?}");
    let (chosen, names) = limit(Some(Framework::BareMetal), &mut cx);
    assert_eq!((chosen, names), (Some("stm32f401re"), vec![chip]));
    // What is no longer shown is not chosen either.
    assert_eq!(limit(Some(Framework::EspIdf), &mut cx), (None, vec![]));
}

/// With the real clangd. Skipped on computers without it.
#[gpui_kit::test]
fn a_suggested_function_brings_its_parameters(cx: &mut TestAppContext) {
    let Some(clangd) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let project = Project::new("parameters");
    let source = "int send_text(int *port, const char *text, int size);\n\
                  int main(void) {\n    \n}\n";
    fs::write(project.file("main.c"), source).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        crate::preferences::use_clangd(&clangd, cx);
        workbench.update(cx, |w, cx| {
            w.open(project.file("main.c"), window, cx);
            let folder = w.folder.clone().unwrap();
            w.assistant.update(cx, |a, cx| a.start(&folder, cx));
            let document = &w.documents[w.active];
            document.show(Position::new(2, 4), 0, window, cx);
            document
                .editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        });
    });
    let line = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            let text = w.documents[w.active].editor.read(cx).value();
            text.lines().nth(2).unwrap().to_owned()
        })
    };
    let selected = |cx: &VisualTestContext| {
        workbench.read_with(cx, |w, cx| {
            let editor = w.documents[w.active].editor.read(cx);
            editor.selected_value().to_string()
        })
    };
    cx.simulate_input("send_te");
    // Until clangd has read the file, it only knows words.
    let begin = Instant::now();
    loop {
        assert!(begin.elapsed() < Duration::from_secs(60), "{}", line(&cx));
        std::thread::sleep(Duration::from_millis(100));
        cx.run_until_parked();
        let is_known = workbench.read_with(&cx, |w, cx| {
            let editor = w.documents[w.active].editor.read(cx);
            let items = &editor.completion_menu_state().items;
            items.iter().any(|item| item.label.contains("int *port"))
        });
        if is_known {
            break;
        }
        cx.simulate_keystrokes("escape");
        cx.dispatch_action(gpui_kit::component::input::ShowCompletions);
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let whole = "    send_text(int *port, const char *text, int size)";
    assert_eq!(line(&cx), whole);
    assert_eq!(selected(&cx), "int *port");
    cx.simulate_input("0");
    cx.simulate_keystrokes("tab");
    assert_eq!(selected(&cx), "const char *text");
    cx.simulate_keystrokes("tab");
    assert_eq!(selected(&cx), "int size");
    cx.simulate_input("5");
    cx.simulate_keystrokes("tab");
    cx.simulate_input(";");
    assert_eq!(line(&cx), "    send_text(0, const char *text, 5);");
    // Behind the call, the key indents as always.
    cx.simulate_keystrokes("tab");
    let indented = line(&cx);
    assert!(indented.ends_with(char::is_whitespace), "{indented:?}");
}

#[gpui_kit::test]
fn a_problem_waits_until_the_pointer_rests(cx: &mut TestAppContext) {
    use language::lsp_types::{Diagnostic, Range};
    let project = Project::new("problem");
    let (workbench, mut cx) = open(&project, cx);
    let editor = workbench.read_with(&cx, |w, _| w.documents[0].editor.clone());
    let show = |cx: &mut VisualTestContext| {
        let range = Range::new(Position::new(1, 0), Position::new(1, 40));
        let problem = Diagnostic::new_simple(range, "expected ';'".into());
        workbench.update(cx, |w, cx| {
            w.documents[0].show_problems([&problem].into_iter(), cx);
        });
        cx.run_until_parked();
    };
    fs::write(project.file("main.c"), "").unwrap();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_value(
                "int a;\nint a_long_line_with_a_mistake_in_the_middle\n",
                window,
                cx,
            );
        });
    });
    show(&mut cx);
    let line = editor.read_with(&cx, |editor, _| editor.row_bounds(1).unwrap());
    let at = |x: f32| point(line.left() + px(x), line.center().y);
    let is_shown = |cx: &VisualTestContext| {
        editor.read_with(cx, |editor, _| editor.diagnostic_popover().is_some())
    };
    let go = |x: f32, time: u64, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(at(x), None, Modifiers::none());
        assert!(!is_shown(cx) || time == 0);
        cx.executor().advance_clock(Duration::from_millis(time));
        cx.run_until_parked();
    };
    // A pointer on its way disturbs nobody.
    for x in [120., 130., 140., 150.] {
        go(x, 300, &mut cx);
        assert!(!is_shown(&cx));
    }
    go(152., 700, &mut cx);
    assert!(is_shown(&cx));
    // It stays while the pointer is on the same problem.
    go(156., 0, &mut cx);
    assert!(is_shown(&cx));
    // Who types does not want to read it.
    focus_editor(&workbench, &mut cx);
    cx.simulate_input("x");
    assert!(!is_shown(&cx));
    show(&mut cx);
    go(130., 300, &mut cx);
    cx.simulate_input("y");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!is_shown(&cx));
    // The pointer has left it before the time was over.
    show(&mut cx);
    go(130., 300, &mut cx);
    let above = point(at(130.).x, line.top() - px(4.));
    cx.simulate_mouse_move(above, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!is_shown(&cx));
}

#[gpui_kit::test]
fn new_projects_go_where_the_last_one_went(cx: &mut TestAppContext) {
    let project = Project::new("place");
    let history = remember(&project, &["firmware/demo"]);
    let place = project.0.join("mine");
    let (workbench, mut cx) = start(None, Some(history.clone()), cx);
    let mut remembered = settings::History::load(&history);
    // The folder that is suggested need not exist yet.
    let wizard = cx.update(|window, cx| {
        let start = crate::wizard::Start::Demo;
        let wizard = crate::wizard::open(start, Some(place.clone()), |_, _, _, _| {}, window, cx);
        wizard.update(cx, |w, _| w.without_git());
        workbench.update(cx, |w, cx| w.follow_wizard(&wizard, cx));
        wizard
    });
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.next(window, cx)));
    cx.run_until_parked();
    assert!(!place.exists());
    cx.update(|window, cx| wizard.update(cx, |w, cx| w.create(false, window, cx)));
    cx.run_until_parked();
    assert!(place.join("motor-demo/src/main.c").is_file());
    remembered.projects_folder = Some(place.clone());
    assert_eq!(settings::History::load(&history), remembered);
    let next = |cx: &VisualTestContext| workbench.read_with(cx, |w, _| w.place_for_projects());
    assert_eq!(next(&cx), Some(place.clone()));
    // A folder that is gone is not suggested again.
    fs::remove_dir_all(&place).unwrap();
    let home = std::env::home_dir().unwrap();
    assert_eq!(next(&cx), Some(home.join("blinkwright_projects")));
}

#[gpui_kit::test]
fn only_the_recent_projects_scroll(cx: &mut TestAppContext) {
    let project = Project::new("scroll");
    let names: Vec<String> = (0..10).map(|index| format!("project-{index}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let history = remember(&project, &names);
    let (_workbench, mut cx) = start(None, Some(history), cx);
    let top = |name, cx: &mut VisualTestContext| cx.debug_bounds(name).unwrap().top();
    let last = cx.debug_bounds("recent-9").unwrap();
    let first = cx.debug_bounds("recent-0").unwrap();
    let card = top("start-0", &mut cx);
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: first.center(),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(top("recent-9", &mut cx) < last.top());
    assert_eq!(top("start-0", &mut cx), card);
}
