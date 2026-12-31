//! Pictures and speed measurements of the real window.
//!
//! Run with `cargo run --release -p gui --features measure -- <folder>` and
//! set `BLINKWRIGHT_MEASURE` to the folder for the pictures.

use std::{
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{
        Theme, ThemeMode, WindowExt as _,
        input::{self, Position, Rope, RopeExt as _},
    },
    *,
};

use crate::{
    GoBack, GoForward, GoToFunction, OpenGuide, QuickOpen, SearchProject, ShowGit, ShowHistory,
    ToggleProblems, ToggleTerminal,
    debug::Tab,
    files,
    preferences::Page,
    register_hover,
    workbench::{Mode, Sheet, Side, Workbench},
};

const SETTLE: Duration = Duration::from_millis(400);
const DRAWS: usize = 500;
const RECORD: Duration = Duration::from_secs(5);

/// macOS draws no hidden window, and none at all while the screen is locked.
/// Drawing here keeps the pictures right in both cases.
fn draw(workbench: &Entity<Workbench>, cx: &mut AsyncWindowContext) -> Result<Duration> {
    cx.update(|window, cx| {
        // Plots move with the time.
        workbench.update(cx, |_, cx| cx.notify());
        window.refresh();
        let start = Instant::now();
        window.draw(cx).clear(cx);
        start.elapsed()
    })
}

/// Prints how fast the window is, and takes no pictures. Needs QEMU and
/// `firmware/demo`, best a copy, because it types into the first open file.
async fn speed(
    workbench: &Entity<Workbench>,
    cx: &mut AsyncWindowContext,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let wait = |cx: &AsyncWindowContext, time| cx.background_executor().timer(time);
    // The code index is read first.
    wait(cx, RECORD).await;
    println!("idle begins");
    wait(cx, RECORD * 2).await;
    println!("idle ends");

    cx.update(|window, cx| {
        workbench.update(cx, |this, cx| {
            let document = &this.documents[0];
            document.show(Position::new(45, 0), 0, window, cx);
            let editor = document.editor.clone();
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        });
    })?;
    draw(workbench, cx)?;
    let mut keys = Vec::new();
    for index in 0..DRAWS / 5 {
        let start = Instant::now();
        // Nothing is left, or the program could not be built.
        let key = Keystroke::parse(if index % 2 == 0 { "x" } else { "backspace" })?;
        cx.update(|window, cx| window.dispatch_keystroke(key, cx))?;
        draw(workbench, cx)?;
        keys.push(start.elapsed());
        wait(cx, Duration::from_millis(30)).await;
    }
    tell("a key until its frame is drawn", keys);

    let start = |cx: &mut AsyncWindowContext| {
        cx.update(|window, cx| workbench.update(cx, |this, cx| this.run_or_halt(window, cx)))
    };
    start(cx)?;
    let halted = |cx: &mut AsyncWindowContext| {
        cx.update(|_, cx| workbench.read(cx).session.read(cx).state().is_halted())
    };
    for _ in 0..600 {
        if halted(cx)? {
            break;
        }
        wait(cx, Duration::from_millis(50)).await;
    }
    if !halted(cx)? {
        return Err("the program was not started. Build it first".into());
    }
    start(cx)?;
    // The plots fill first.
    wait(cx, RECORD).await;
    println!("debugging begins");
    let before = cx.update(|window, _| window.frame_duration_snapshot())?;
    wait(cx, RECORD * 2).await;
    let after = cx.update(|window, _| window.frame_duration_snapshot())?;
    println!("debugging ends");
    for (name, mut new, old) in [
        (
            "frames on the screen, time to draw",
            after.draw_duration_histogram,
            before.draw_duration_histogram,
        ),
        (
            "frames on the screen, time between them",
            after.present_interval_histogram,
            before.present_interval_histogram,
        ),
    ] {
        new.subtract(&old).ok();
        let ms = |nanoseconds: u64| nanoseconds as f64 / 1e6;
        println!(
            "{name}: {} frames, median {:.2} ms, 99% {:.2} ms, max {:.2} ms",
            new.len(),
            ms(new.value_at_quantile(0.5)),
            ms(new.value_at_quantile(0.99)),
            ms(new.max()),
        );
    }
    let mut times = Vec::new();
    for _ in 0..DRAWS {
        times.push(draw(workbench, cx)?);
        wait(cx, Duration::from_millis(4)).await;
    }
    tell("the live view, drawn alone", times);
    Ok(())
}

fn tell(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let ms = |index: usize| times[index].as_secs_f64() * 1e3;
    let (middle, late) = (times.len() / 2, times.len() * 99 / 100);
    println!(
        "{what}: median {:.2} ms, 99% {:.2} ms",
        ms(middle),
        ms(late)
    );
}

/// GPUI cannot do it on Linux. This takes the window in front, with its shadow.
#[cfg(target_os = "linux")]
fn photograph(path: &std::path::Path) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut command = std::process::Command::new("gnome-screenshot");
    let status = command.arg("--window").arg("--file").arg(path).status();
    match status {
        Ok(status) if status.success() && path.is_file() => Ok(()),
        Ok(status) => Err(format!("gnome-screenshot: {status}").into()),
        Err(error) => Err(format!("Install gnome-screenshot for the pictures: {error}").into()),
    }
}

pub fn start(workbench: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    window.on_next_frame(|_, _| println!("first frame"));
    let Some(folder) = env::var_os("BLINKWRIGHT_MEASURE").map(PathBuf::from) else {
        return;
    };
    let workbench = workbench.clone();
    let run = async move |cx: &mut AsyncWindowContext| {
        let wait = |cx: &AsyncWindowContext, time| cx.background_executor().timer(time);
        let photograph_now = async |name: &str, cx: &mut AsyncWindowContext| {
            let path = folder.join(name).with_extension("png");
            // Panels slide in, and some views need a second frame.
            for _ in 0..40 {
                draw(&workbench, cx)?;
                wait(cx, Duration::from_millis(16)).await;
            }
            #[cfg(target_os = "linux")]
            {
                // `draw` shows nothing on the screen. The window must do it.
                cx.update(|window, _| window.refresh())?;
                wait(cx, SETTLE).await;
                photograph(&path)?;
            }
            #[cfg(not(target_os = "linux"))]
            cx.update(|window, _| window.render_to_image())??
                .save(path)?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        // With `BLINKWRIGHT_BOTH_THEMES`, each picture also in the other theme.
        let both = env::var_os("BLINKWRIGHT_BOTH_THEMES").is_some();
        let picture = async |name: &str, cx: &mut AsyncWindowContext| {
            photograph_now(name, cx).await?;
            if !both {
                return Ok(());
            }
            let now = cx.update(|_, cx| Theme::global(cx).mode)?;
            let other = match now {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            cx.update(|window, cx| Theme::change(other, Some(window), cx))?;
            photograph_now(&format!("{name}-other"), cx).await?;
            cx.update(|window, cx| Theme::change(now, Some(window), cx))?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let keys = |text: &'static str, cx: &mut AsyncWindowContext| {
            for key in text.split(' ') {
                // A key goes to what the last frame showed.
                draw(&workbench, cx)?;
                let key = Keystroke::parse(key).map_err(|error| error.to_string())?;
                cx.update(|window, cx| window.dispatch_keystroke(key, cx))?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let click = |button, position, cx: &mut AsyncWindowContext| {
            draw(&workbench, cx)?;
            cx.update(|window, cx| {
                let down = MouseDownEvent {
                    button,
                    position,
                    click_count: 1,
                    ..MouseDownEvent::default()
                };
                let up = MouseUpEvent {
                    button,
                    position,
                    click_count: 1,
                    ..MouseUpEvent::default()
                };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            })
        };
        let action = |action: Box<dyn Action>, cx: &mut AsyncWindowContext| {
            draw(&workbench, cx)?;
            cx.update(|window, cx| window.dispatch_action(action, cx))
        };
        if env::var_os("BLINKWRIGHT_ONBOARDING").is_some() {
            picture("welcome", cx).await?;
            if env::var_os("BLINKWRIGHT_MENU_BAR").is_some() {
                // The menu File, and the recent projects in it.
                for (name, at) in [
                    ("menu", point(px(205.), px(22.))),
                    ("recent", point(px(250.), px(142.))),
                ] {
                    let event = |down| {
                        let button = MouseButton::Left;
                        match down {
                            true => PlatformInput::MouseDown(MouseDownEvent {
                                button,
                                position: at,
                                click_count: 1,
                                ..Default::default()
                            }),
                            false => PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position: at,
                                click_count: 1,
                                ..Default::default()
                            }),
                        }
                    };
                    cx.update(|window, cx| {
                        window.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: at,
                                ..Default::default()
                            }),
                            cx,
                        );
                    })?;
                    draw(&workbench, cx)?;
                    if name == "menu" {
                        for down in [true, false] {
                            cx.update(|window, cx| {
                                window.dispatch_event(event(down), cx);
                            })?;
                        }
                    }
                    picture(name, cx).await?;
                }
                cx.update(|_, cx| cx.quit())?;
                return Ok(());
            }
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            picture("welcome-light", cx).await?;
            let position = point(px(300.), px(300.));
            let paths = ExternalPaths([folder.clone()].into_iter().collect());
            for event in [
                FileDropEvent::Entered { position, paths },
                FileDropEvent::Pending { position },
            ] {
                cx.update(|window, cx| {
                    window.dispatch_event(PlatformInput::FileDrop(event), cx);
                })?;
            }
            picture("drop", cx).await?;
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Exited), cx);
                Theme::change(ThemeMode::Dark, Some(window), cx);
            })?;
            let wizard = cx.update(|window, cx| {
                crate::wizard::open(
                    crate::wizard::Start::New,
                    Some(folder.clone()),
                    |_, _, _, _| {},
                    window,
                    cx,
                )
            })?;
            // The boards of Zephyr and the chips of all probes are read meanwhile.
            wait(cx, SETTLE * 10).await;
            picture("targets", cx).await?;
            for (theme, text, name) in [
                (ThemeMode::Dark, "nordic", "targets-nordic"),
                (ThemeMode::Light, "nordic", "targets-nordic-light"),
                (ThemeMode::Dark, "LPC1768", "targets-other"),
                (ThemeMode::Dark, "", "targets"),
            ] {
                cx.update(|window, cx| {
                    Theme::change(theme, Some(window), cx);
                    wizard.update(cx, |view, cx| view.search(text, window, cx));
                })?;
                picture(name, cx).await?;
            }
            assert!(
                cx.update(|_, cx| wizard.read(cx).step() == crate::wizard::Step::Target)?,
                "expected targets"
            );
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.select(project::starter("nucleo-f401re-hal").unwrap(), cx);
                    view.next(window, cx);
                })
            })?;
            picture("application", cx).await?;
            assert!(
                cx.update(|_, cx| wizard.read(cx).step() == crate::wizard::Step::Application)?,
                "expected application"
            );
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.next(window, cx);
                    view.sample(window, cx);
                })
            })?;
            picture("project", cx).await?;
            assert!(
                cx.update(|_, cx| wizard.read(cx).step() == crate::wizard::Step::Details)?,
                "expected project"
            );
            cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            picture("tools", cx).await?;
            assert!(
                cx.update(|_, cx| wizard.read(cx).step() == crate::wizard::Step::Review)?,
                "expected tools"
            );
            for (name, ask) in [("tools-missing", false), ("licence", true)] {
                cx.update(|_, cx| {
                    wizard.update(cx, |view, cx| view.tools_example(Some(ask), cx));
                })?;
                wait(cx, SETTLE * 6).await;
                picture(name, cx).await?;
            }
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("licence-light", cx).await?;
            cx.update(|_, cx| wizard.update(cx, |view, cx| view.tools_example(None, cx)))?;
            wait(cx, SETTLE * 2).await;
            picture("tools-light", cx).await?;
            // Any STM32 with the drivers of ST, and a light on a pin of choice.
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.go_back(window, cx);
                    view.search("g071rb", window, cx);
                    view.select(project::starter("stm32g071rb-hal").unwrap(), cx);
                    view.set_light("PA5", window, cx);
                });
            })?;
            for name in ["hal-targets", "hal-application", "hal-project"] {
                picture(name, cx).await?;
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            }
            wait(cx, SETTLE * 4).await;
            picture("hal-tools", cx).await?;
            cx.update(|window, cx| {
                Theme::change(ThemeMode::Dark, Some(window), cx);
                wizard.update(cx, |view, cx| view.go_back(window, cx));
            })?;
            for name in ["hal-targets", "hal-application", "hal-project"] {
                picture(&format!("{name}-dark"), cx).await?;
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            }
            // The boards of ST, and one with its light.
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.go_back(window, cx);
                    view.go_back(window, cx);
                    view.go_back(window, cx);
                    view.search("disco", window, cx);
                    view.select(project::starter("stm32f072b-disco-hal").unwrap(), cx);
                });
            })?;
            for name in ["board-targets", "board-application", "board-project"] {
                picture(&format!("{name}-dark"), cx).await?;
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            }
            wait(cx, SETTLE * 4).await;
            cx.update(|window, cx| {
                Theme::change(ThemeMode::Light, Some(window), cx);
                wizard.update(cx, |view, cx| view.go_back(window, cx));
            })?;
            for name in ["board-targets", "board-application", "board-project"] {
                picture(name, cx).await?;
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            }
            wait(cx, SETTLE * 4).await;
            // Chips from CubeMX: one that needs its window, and one that does not.
            for (chip, name) in [("STM32H745ZI", "cube-window"), ("STM32G071RB", "cube")] {
                cx.update(|window, cx| {
                    let chips = project::cube_chips();
                    let chosen = chips
                        .iter()
                        .find(|one| one.part == chip && one.board.is_empty())
                        .cloned();
                    wizard.update(cx, |view, cx| {
                        view.go_back(window, cx);
                        view.set_catalog(chips, cx);
                        view.choose_cube(chosen.expect("STM32CubeMX"), window, cx);
                    });
                })?;
                picture(&format!("{name}-targets"), cx).await?;
                for step in ["application", "project", "tools"] {
                    cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
                    wait(cx, SETTLE * 4).await;
                    picture(&format!("{name}-{step}"), cx).await?;
                    if step == "tools" {
                        cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
                        picture(&format!("{name}-{step}-light"), cx).await?;
                    }
                    if name == "cube-window" {
                        break;
                    }
                }
                cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
            }
            cx.update(|window, cx| {
                window.close_dialog(cx);
                let wizard = crate::wizard::open(
                    crate::wizard::Start::New,
                    Some(folder.clone()),
                    |_, _, _, _| {},
                    window,
                    cx,
                );
                wizard.update(cx, |view, cx| {
                    view.select(project::starter("zephyr").unwrap(), cx);
                    view.next(window, cx);
                    view.next(window, cx);
                    view.sample(window, cx);
                    assert!(view.step() == crate::wizard::Step::Details);
                });
            })?;
            picture("zephyr", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_SPEED").is_some() {
            speed(&workbench, cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(which) = env::var_os("BLINKWRIGHT_EMPTY") {
            // Needs firmware/demo and QEMU, or any project with `pages`, which
            // starts no program.
            let close = |cx: &mut AsyncWindowContext| {
                cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| {
                        while !this.documents.is_empty() {
                            this.close_tab(0, window, cx);
                        }
                    });
                })
            };
            wait(cx, SETTLE * 4).await;
            close(cx)?;
            for (mode, name) in [(Mode::Edit, "empty-edit"), (Mode::Debug, "empty-debug")] {
                cx.update(|_, cx| workbench.update(cx, |this, cx| this.set_mode(mode, cx)))?;
                for (theme, end) in [(ThemeMode::Light, "-light"), (ThemeMode::Dark, "")] {
                    cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                    picture(&format!("{name}{end}"), cx).await?;
                }
            }
            if which == "pages" {
                cx.update(|_, cx| cx.quit())?;
                return Ok(());
            }
            action(Box::new(crate::RunOrHalt), cx)?;
            wait(cx, SETTLE * 20).await;
            close(cx)?;
            picture("empty-halted", cx).await?;
            action(Box::new(crate::RunOrHalt), cx)?;
            wait(cx, SETTLE * 3).await;
            picture("empty-running", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_COST").is_some() {
            // Needs a folder with a repository, and builds of two commits.
            action(Box::new(crate::ShowSize), cx)?;
            wait(cx, SETTLE * 4).await;
            picture("git-size", cx).await?;
            cx.update(|window, cx| window.close_dialog(cx))?;
            action(Box::new(crate::RunOrHalt), cx)?;
            wait(cx, SETTLE * 20).await;
            action(Box::new(crate::IdentifyProgram), cx)?;
            wait(cx, SETTLE * 4).await;
            picture("git-chip", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(script) = env::var_os("BLINKWRIGHT_SCENES") {
            // A text file with one step in each line, see `scene`.
            let script = files::read(script.as_ref())?;
            let mut opened = SceneConnections::default();
            for line in script.lines().map(str::trim) {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                println!("{line}");
                if let Err(error) = scene(line, &workbench, &picture, &mut opened, cx).await {
                    println!("FAILED {line}: {error}");
                    break;
                }
            }
            workbench.update(cx, |this, cx| {
                this.session
                    .update(cx, |session, cx| opened.close(session, cx));
            });
            wait(cx, SETTLE * 3).await;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_BOARD").is_some() {
            // Needs firmware/boards/<board> and that board. Fails if a panel
            // does not show what it should. `no-serial` leaves out the serial port.
            let result = board(&workbench, &picture, cx).await;
            println!(
                "{}",
                result
                    .as_ref()
                    .map_or_else(|e| format!("FAILED {e}"), |()| "passed".into())
            );
            cx.update(|_, cx| {
                workbench.update(cx, |this, cx| {
                    this.session.update(cx, |session, cx| {
                        session.close_serial(cx);
                        session.disconnect(cx);
                    });
                });
            })?;
            wait(cx, SETTLE * 3).await;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_STACK").is_some() {
            // Needs a project that was built for a Cortex-M.
            action(Box::new(crate::ShowSize), cx)?;
            wait(cx, SETTLE * 4).await;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                let view = workbench.read(cx);
                let (sizes, folder) = (view.size.clone().unwrap(), view.folder.clone().unwrap());
                crate::size_view::open(sizes, folder, window, cx)
                    .update(cx, |view, cx| view.show(crate::size_view::Page::Stack, cx));
            })?;
            wait(cx, SETTLE).await;
            picture("firmware-stack", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(light) = env::var_os("BLINKWRIGHT_REGISTERS") {
            // Needs a copy of the demo with TIM2->CR1 in the third line of
            // src/timer.c.
            if light == "light" {
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            }
            action(Box::new(crate::RunOrHalt), cx)?;
            wait(cx, SETTLE * 20).await;
            action(Box::new(crate::RunOrHalt), cx)?;
            wait(cx, SETTLE * 2).await;
            let bottom = cx.update(|_, cx| workbench.read(cx).bottom.clone())?;
            bottom.update(cx, |bottom, cx| bottom.select(Tab::Variables, cx));
            wait(cx, SETTLE * 4).await;
            picture("variables", cx).await?;
            bottom.update(cx, |bottom, cx| bottom.select(Tab::Peripherals, cx));
            wait(cx, SETTLE * 3).await;
            let view = bottom.read_with(cx, |bottom, _| bottom.peripherals());
            view.update(cx, |view, cx| {
                view.add_group("Motor", Some("TIM2.CR1".into()), cx);
                view.toggle_member("Motor", "GPIOA.ODR", cx);
                view.toggle_member("Motor", "USART2.DR", cx);
                view.toggle_member("Motor", "TIM2.OLD", cx);
                view.show_group("Motor", cx);
                view.toggle("TIM2.CR1", cx);
            });
            wait(cx, SETTLE * 3).await;
            picture("register-group", cx).await?;
            cx.update(|window, cx| {
                let search = view.read(cx).search();
                search.update(cx, |search, cx| search.focus(window, cx));
                view.update(cx, |view, cx| view.show_register("TIM2.CR2", cx));
            })?;
            keys("t i m 2 . c r", cx)?;
            wait(cx, SETTLE * 3).await;
            picture("register-search", cx).await?;
            for (name, column) in [("register-hover", 10), ("field-hover", 22)] {
                cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| {
                        let file = this.folder.clone().unwrap().join("src/timer.c");
                        this.open_at(file, input::Position::new(2, column), 0, window, cx);
                    });
                })?;
                wait(cx, SETTLE * 3).await;
                action(Box::new(component::input::ShowHover), cx)?;
                wait(cx, SETTLE * 3).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(light) = env::var_os("BLINKWRIGHT_IMPORT") {
            if light == "light" {
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            }
            // Needs the folder of a project for another tool.
            let folder = cx.update(|_, cx| workbench.read(cx).folder.clone().unwrap())?;
            let found = project::import::inspect(&folder)?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                let project = workbench.read(cx).session.read(cx).project().clone();
                crate::import_view::open(project, found, window, cx);
            })?;
            wait(cx, SETTLE * 2).await;
            picture("import", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(light) = env::var_os("BLINKWRIGHT_MENUS") {
            // The button with all menus, in a window without room for them.
            if light == "light" {
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            }
            wait(cx, SETTLE * 4).await;
            picture("title-bar", cx).await?;
            let position = point(px(70.), px(22.));
            let button = MouseButton::Left;
            for down in [true, false] {
                let event = if down {
                    PlatformInput::MouseDown(MouseDownEvent {
                        button,
                        position,
                        click_count: 1,
                        ..Default::default()
                    })
                } else {
                    PlatformInput::MouseUp(MouseUpEvent {
                        button,
                        position,
                        click_count: 1,
                        ..Default::default()
                    })
                };
                cx.update(|window, cx| window.dispatch_event(event, cx))?;
            }
            wait(cx, SETTLE).await;
            keys("down right", cx)?;
            wait(cx, SETTLE).await;
            picture("menus", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(light) = env::var_os("BLINKWRIGHT_EVERYDAY") {
            // Needs a project with src/main.c, src/motor.c and an error that
            // clangd can correct.
            if light == "light" {
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            }
            wait(cx, SETTLE * 8).await;
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    let source = this.folder.clone().unwrap().join("src");
                    this.open(source.join("main.c"), window, cx);
                    this.open_beside(source.join("motor.c"), window, cx);
                });
            })?;
            action(Box::new(ToggleProblems), cx)?;
            wait(cx, SETTLE * 8).await;
            picture("split", cx).await?;
            action(Box::new(ToggleTerminal), cx)?;
            wait(cx, SETTLE * 6).await;
            keys("l s space - G space - l a enter", cx)?;
            wait(cx, SETTLE * 2).await;
            keys("g i t space s t a t u s enter", cx)?;
            wait(cx, SETTLE * 2).await;
            picture("terminal", cx).await?;
            action(Box::new(crate::ReplaceProject), cx)?;
            keys("m o t o r tab p u m p", cx)?;
            wait(cx, SETTLE * 4).await;
            picture("replace", cx).await?;
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    let problems = crate::problems::all(this.assistant.read(cx), &[]);
                    let mut problems = problems.into_iter();
                    let fix = problems.find(|(_, problem)| problem.message.contains("fix"));
                    if let Some((path, problem)) = fix {
                        this.open_at(path, problem.range.start, 0, window, cx);
                    }
                });
            })?;
            wait(cx, SETTLE).await;
            action(Box::new(input::ToggleCodeActions), cx)?;
            wait(cx, SETTLE * 3).await;
            picture("correction", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(answers) = env::var("BLINKWRIGHT_SIGN_IN") {
            // Needs a folder with a server that asks. The keys of each answer
            // are separated by `|`.
            wait(cx, SETTLE * 4).await;
            cx.update(|_, cx| {
                workbench.update(cx, |this, cx| this.git_do(crate::git::Action::Fetch, cx));
            })?;
            for (index, answer) in answers.split('|').enumerate() {
                wait(cx, SETTLE * 4).await;
                picture(&format!("git-sign-in-{index}"), cx).await?;
                keys(answer.to_owned().leak(), cx)?;
            }
            wait(cx, SETTLE * 4).await;
            picture("git-signed-in", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(light) = env::var_os("BLINKWRIGHT_GIT") {
            // Needs a folder with a repository, changes and branches.
            if light == "light" {
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            }
            wait(cx, SETTLE * 4).await;
            picture("git-files", cx).await?;
            action(Box::new(ShowGit), cx)?;
            wait(cx, SETTLE).await;
            let first = cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    let changes = this.git.read(cx).snapshot().changes.clone();
                    let modified = |c: &&git::Change| c.conflict || c.kind() == git::Kind::Modified;
                    let first = changes.iter().find(modified).cloned();
                    if let Some(change) = &first {
                        this.show_change(change, window, cx);
                    }
                    first
                })
            })?;
            wait(cx, SETTLE * 2).await;
            picture("git-changes", cx).await?;
            if first.is_some_and(|change| change.conflict) {
                cx.update(|_, cx| cx.quit())?;
                return Ok(());
            }
            action(Box::new(ShowHistory), cx)?;
            wait(cx, SETTLE * 2).await;
            cx.update(|_, cx| {
                workbench.update(cx, |this, cx| {
                    if let Some(Sheet::History(view)) = this.sheets.last() {
                        view.update(cx, |view, cx| view.select_row(1, cx));
                    }
                });
            })?;
            wait(cx, SETTLE).await;
            picture("git-history", cx).await?;
            // The button with the branch is in the title bar.
            let x = env::var("BLINKWRIGHT_BRANCH_X")
                .ok()
                .and_then(|x| x.parse().ok());
            let position = point(px(x.unwrap_or(330.)), px(20.));
            for down in [true, false] {
                cx.update(|window, cx| {
                    let button = MouseButton::Left;
                    let event = if down {
                        PlatformInput::MouseDown(MouseDownEvent {
                            position,
                            button,
                            click_count: 1,
                            ..Default::default()
                        })
                    } else {
                        PlatformInput::MouseUp(MouseUpEvent {
                            position,
                            button,
                            click_count: 1,
                            ..Default::default()
                        })
                    };
                    window.dispatch_event(event, cx);
                })?;
                draw(&workbench, cx)?;
            }
            picture("git-branches", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(names) = env::var("BLINKWRIGHT_DEVICES") {
            // Needs a built project of Zephyr, and two devices like `uart0 spi0`.
            let (first, second) = names.split_once(' ').unwrap_or((&names, &names));
            let view = cx.update(|window, cx| crate::devices_view::open(&workbench, window, cx))?;
            wait(cx, RECORD).await;
            picture("devices", cx).await?;
            cx.update(|_, cx| view.update(cx, |view, cx| view.example(first, false, cx)))?;
            wait(cx, SETTLE).await;
            picture("devices-one", cx).await?;
            if let Ok(part) = env::var("BLINKWRIGHT_PART") {
                for step in 0..3 {
                    cx.update(|window, cx| {
                        view.update(cx, |view, cx| view.add_example(step, &part, window, cx));
                    })?;
                    wait(cx, SETTLE * 6).await;
                    picture(&format!("devices-add-{step}"), cx).await?;
                }
            }
            cx.update(|_, cx| view.update(cx, |view, cx| view.example(second, true, cx)))?;
            wait(cx, RECORD).await;
            picture("devices-conflict", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("devices-light", cx).await?;
            cx.update(|window, cx| view.update(cx, |view, cx| view.review(window, cx)))?;
            wait(cx, SETTLE * 2).await;
            picture("devices-review", cx).await?;
            if env::var_os("BLINKWRIGHT_PART").is_some() {
                // Saves and builds, so the project must be a copy.
                keys("enter", cx)?;
                wait(cx, RECORD).await;
                picture("devices-saved", cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(board) = env::var("BLINKWRIGHT_PROFILES") {
            // Needs a project of Zephyr with this board. Adds two profiles.
            let view =
                cx.update(|window, cx| crate::profiles_view::open(&workbench, window, cx))?;
            wait(cx, RECORD).await;
            for (index, board) in [String::new(), board].into_iter().enumerate() {
                cx.update(|window, cx| view.update(cx, |view, cx| view.begin(window, cx)))?;
                wait(cx, RECORD).await;
                cx.update(|window, cx| {
                    view.update(cx, |view, cx| {
                        if !board.is_empty() {
                            view.set(Some(api::ProfileKind::Same), Some(board), window, cx);
                        }
                    });
                })?;
                wait(cx, SETTLE).await;
                picture(["profiles-new", "profiles-board"][index], cx).await?;
                cx.update(|window, cx| view.update(cx, |view, cx| view.add(true, window, cx)))?;
                wait(cx, RECORD).await;
            }
            picture("profiles", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("profiles-light", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(port) = env::var("BLINKWRIGHT_DEVICE") {
            // Updates what is at this port, so only for an emulated device.
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.update_device(window, cx));
            })?;
            wait(cx, RECORD).await;
            picture("device", cx).await?;
            let device = cx.update(|_, cx| workbench.read(cx).device.clone())?;
            let Some(device) = device else { return Ok(()) };
            if port.is_empty() {
                // Changes the options, so only for a copy.
                let bluetooth = env::var_os("BLINKWRIGHT_RADIO").is_some();
                cx.update(|window, cx| {
                    device.update(cx, |view, cx| view.prepare(bluetooth, window, cx));
                })?;
                wait(cx, RECORD).await;
                picture("device-prepared", cx).await?;
                cx.update(|_, cx| cx.quit())?;
                return Ok(());
            }
            let is_radio = port.starts_with("bluetooth:");
            cx.update(|_, cx| {
                device.update(cx, |view, cx| match is_radio {
                    // Without the names of what else is near.
                    true => view.found_nearby(crate::device_view::near(&port), cx),
                    false => view.use_port(&port, cx),
                })
            })?;
            wait(cx, SETTLE).await;
            picture("device-ready", cx).await?;
            cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(true));
                Theme::change(ThemeMode::Light, Some(window), cx);
            })?;
            wait(cx, SETTLE).await;
            picture("device-details-light", cx).await?;
            cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(false));
                Theme::change(ThemeMode::Dark, Some(window), cx);
                device.update(cx, |view, cx| view.send(cx));
            })?;
            for count in 0.. {
                wait(cx, Duration::from_millis(400)).await;
                if cx.update(|_, cx| device.read(cx).has_ended())? {
                    break;
                }
                if count < 4 {
                    picture(&format!("device-runs-{count}"), cx).await?;
                }
            }
            wait(cx, SETTLE).await;
            picture("device-done", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_TESTS").is_some() {
            // Needs a project of Zephyr. Writes a test if it has none, so only
            // for a copy.
            cx.update(|window, cx| workbench.update(cx, |this, cx| this.show_tests(window, cx)))?;
            wait(cx, RECORD).await;
            picture("tests", cx).await?;
            let tests = cx.update(|_, cx| workbench.read(cx).tests.clone())?;
            let Some(tests) = tests else { return Ok(()) };
            if !cx.update(|_, cx| tests.read(cx).has_tests())? {
                cx.update(|window, cx| tests.update(cx, |view, cx| view.create(window, cx)))?;
                wait(cx, RECORD).await;
                picture("tests-first", cx).await?;
            }
            // Writes the tests to the board of the project.
            if env::var_os("BLINKWRIGHT_REAL").is_some() {
                cx.update(|_, cx| tests.update(cx, |view, cx| view.use_device(cx)))?;
                wait(cx, SETTLE).await;
                picture("tests-device", cx).await?;
            }
            cx.update(|window, cx| tests.update(cx, |view, cx| view.run(window, cx)))?;
            wait(cx, SETTLE).await;
            picture("tests-run", cx).await?;
            while !cx.update(|_, cx| tests.read(cx).has_report())? {
                wait(cx, SETTLE).await;
            }
            wait(cx, SETTLE).await;
            picture("tests-done", cx).await?;
            cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(true));
                Theme::change(ThemeMode::Light, Some(window), cx);
            })?;
            wait(cx, SETTLE).await;
            picture("tests-details-light", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_IMAGES").is_some() {
            // Needs a project of Zephyr that is built. Makes a key, so only
            // for a copy.
            let view = cx.update(|window, cx| crate::images_view::open(&workbench, window, cx))?;
            wait(cx, RECORD).await;
            picture("images", cx).await?;
            cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(true));
                window.refresh();
            })?;
            wait(cx, SETTLE).await;
            picture("images-details", cx).await?;
            cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(false));
                Theme::change(ThemeMode::Light, Some(window), cx);
            })?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("images-light", cx).await?;
            cx.update(|window, cx| view.update(cx, |view, cx| view.ask_key(window, cx)))?;
            wait(cx, SETTLE).await;
            picture("images-key", cx).await?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                view.update(cx, |view, cx| view.create_key(window, cx));
            })?;
            wait(cx, RECORD).await;
            picture("images-key-made", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_PARTITIONS").is_some() {
            // Needs a built project of Zephyr for a board with partitions.
            let view =
                cx.update(|window, cx| crate::partitions_view::open(&workbench, window, cx))?;
            wait(cx, RECORD).await;
            picture("partitions", cx).await?;
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let page = crate::partitions_view::Page::Resize("storage_partition".into());
                    view.go(page, window, cx);
                    view.set_size(64 * 1024, window, cx);
                });
            })?;
            wait(cx, SETTLE).await;
            picture("partitions-size", cx).await?;
            cx.update(|_, cx| view.update(cx, |view, cx| view.apply(cx)))?;
            wait(cx, RECORD).await;
            picture("partitions-changed", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("partitions-light", cx).await?;
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let memory = view.main_memory();
                    view.go(crate::partitions_view::Page::Add(memory), window, cx);
                });
            })?;
            wait(cx, SETTLE).await;
            picture("partitions-add", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(name) = env::var("BLINKWRIGHT_NAMES") {
            // The arrows and the lists of functions. `name` is a function.
            let letters: Vec<_> = name.chars().map(String::from).collect();
            let letters: &'static str = letters.join(" ").leak();
            for (mode, end) in [(ThemeMode::Dark, ""), (ThemeMode::Light, "-light")] {
                cx.update(|window, cx| {
                    Theme::change(mode, Some(window), cx);
                    workbench.update(cx, |this, cx| {
                        let source = this.folder.clone().unwrap_or_default().join("src");
                        for (file, row) in [("main.c", 3), ("motor.c", 14), ("main.c", 38)] {
                            let start = Position::new(row, 0);
                            this.open_at(source.join(file), start, 0, window, cx);
                        }
                    });
                })?;
                wait(cx, SETTLE * 6).await;
                action(Box::new(GoBack), cx)?;
                wait(cx, SETTLE * 2).await;
                picture(&format!("arrows{end}"), cx).await?;
                action(Box::new(GoForward), cx)?;
                wait(cx, SETTLE * 2).await;
                action(Box::new(GoToFunction), cx)?;
                wait(cx, SETTLE * 6).await;
                picture(&format!("functions{end}"), cx).await?;
                keys("escape", cx)?;
                wait(cx, SETTLE).await;
                action(Box::new(QuickOpen), cx)?;
                wait(cx, SETTLE).await;
                keys(letters, cx)?;
                wait(cx, SETTLE * 6).await;
                picture(&format!("names{end}"), cx).await?;
                keys("escape", cx)?;
                wait(cx, SETTLE).await;
                action(Box::new(SearchProject), cx)?;
                wait(cx, SETTLE).await;
                keys(letters, cx)?;
                wait(cx, SETTLE * 6).await;
                picture(&format!("search-names{end}"), cx).await?;
                // Who calls `clamp`, and that no code calls an interrupt.
                for (name, file, row) in [("callers", "motor.c", 8), ("nobody", "main.c", 20)] {
                    cx.update(|window, cx| {
                        workbench.update(cx, |this, cx| {
                            let source = this.folder.clone().unwrap_or_default().join("src");
                            let start = Position::new(row, 4);
                            this.open_at(source.join(file), start, 0, window, cx);
                            this.find_callers(window, cx);
                        });
                    })?;
                    wait(cx, SETTLE * 6).await;
                    picture(&format!("{name}{end}"), cx).await?;
                }
            }
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.ask_for_long_paths(window, cx));
            })?;
            wait(cx, SETTLE * 4).await;
            picture("long-paths-light", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_LOCKED").is_some() {
            // Needs a chip of Nordic that is locked. It stays so.
            for (mode, end) in [(ThemeMode::Dark, ""), (ThemeMode::Light, "-light")] {
                cx.update(|window, cx| {
                    Theme::change(mode, Some(window), cx);
                    window.close_dialog(cx);
                    workbench.update(cx, |this, cx| this.attach(window, cx));
                })?;
                wait(cx, RECORD * 5).await;
                picture(&format!("locked{end}"), cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(version) = env::var("BLINKWRIGHT_DRIVERS") {
            // Needs a copy of a project with ST's HAL, and changes its drivers.
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.open_settings(Page::Drivers, window, cx));
            })?;
            wait(cx, RECORD * 4).await;
            for (mode, end) in [(ThemeMode::Dark, ""), (ThemeMode::Light, "-light")] {
                cx.update(|window, cx| Theme::change(mode, Some(window), cx))?;
                wait(cx, SETTLE * 2).await;
                picture(&format!("drivers{end}"), cx).await?;
            }
            let folder = cx.update(|_, cx| workbench.read(cx).folder.clone())?;
            let folder = folder.ok_or("open a project")?;
            let own = client::drivers::inspect(&folder).ok_or("no drivers")?;
            let changed = client::drivers::Own::Files(vec!["stm32_hal.c".into()]);
            for (name, own_changes) in [
                ("ask", client::drivers::Own::None),
                ("ask-changed", changed),
            ] {
                for (mode, end) in [(ThemeMode::Light, "-light"), (ThemeMode::Dark, "")] {
                    let versions = client::drivers::versions(&folder);
                    cx.update(|window, cx| {
                        window.close_all_dialogs(cx);
                        Theme::change(mode, Some(window), cx);
                        let view = cx.new(|cx| {
                            crate::preferences::DriversView::new(folder.clone(), own.clone(), cx)
                        });
                        view.update(cx, |view, cx| {
                            view.show(own_changes.clone(), versions, cx);
                            view.ask(&version, window, cx);
                        });
                    })?;
                    wait(cx, SETTLE * 4).await;
                    picture(&format!("drivers-{name}{end}"), cx).await?;
                }
            }
            keys("enter", cx)?;
            wait(cx, RECORD * 12).await;
            picture("drivers-changed", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Ok(name) = env::var("BLINKWRIGHT_CONFIGURE") {
            // Needs a built project of Zephyr or ESP-IDF, and a switch in it.
            let system =
                cx.update(|_, cx| project::system(workbench.read(cx).folder.as_ref().unwrap()))?;
            let view =
                cx.update(|window, cx| crate::config_view::open(&workbench, system, window, cx))?;
            wait(cx, RECORD).await;
            picture("config", cx).await?;
            cx.update(|window, cx| {
                view.update(cx, |view, cx| view.example(&name, window, cx));
            })?;
            wait(cx, RECORD).await;
            picture("config-search", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            wait(cx, SETTLE).await;
            picture("config-light", cx).await?;
            cx.update(|window, cx| view.update(cx, |view, cx| view.review(window, cx)))?;
            wait(cx, SETTLE * 2).await;
            picture("config-review", cx).await?;
            // Saves and builds, so the project must be a copy.
            keys("enter", cx)?;
            wait(cx, RECORD).await;
            picture("config-saved", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_OPTIONS").is_some() {
            // Needs a connected STM32. The emulated one has no option bytes.
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.run_or_halt(window, cx));
            })?;
            wait(cx, RECORD * 3).await;
            action(Box::new(crate::ReadOptionBytes), cx)?;
            wait(cx, SETTLE * 4).await;
            picture("options", cx).await?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                crate::option_view::offer_example(&workbench, window, cx);
            })?;
            wait(cx, SETTLE * 4).await;
            picture("options-choices", cx).await?;
            // These only ask. Nobody answers them.
            for (name, value) in [("BOR_LEV", 0), ("RDP", 0xBB)] {
                let change = api::OptionChange {
                    name: name.into(),
                    value,
                };
                cx.update(|window, cx| {
                    window.close_dialog(cx);
                    workbench.update(cx, |this, cx| this.plan_option(change, window, cx));
                })?;
                wait(cx, SETTLE * 4).await;
                picture(&format!("options-{name}"), cx).await?;
                cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(&format!("options-{name}-light"), cx).await?;
                cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
            }
            for light in [false, true] {
                let mode = if light {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                cx.update(|window, cx| {
                    window.close_dialog(cx);
                    Theme::change(mode, Some(window), cx);
                    workbench.update(cx, |this, cx| {
                        let (remote, branch) = ("origin".into(), "old-motor".into());
                        this.delete_remote_branch(remote, branch, window, cx);
                    });
                })?;
                wait(cx, SETTLE * 2).await;
                picture(&format!("question-branch-{mode:?}"), cx).await?;
            }
            cx.update(|window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| {
                    let file = this.folder.clone().unwrap().join("src/main.c");
                    this.delete(file, window, cx);
                });
            })?;
            wait(cx, SETTLE * 2).await;
            picture("question-trash", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_THREADS").is_some() {
            // Any project with FreeRTOS, Zephyr or ThreadX, instead of the demo.
            let run = |cx: &mut AsyncWindowContext| {
                cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| this.run_or_halt(window, cx));
                })
            };
            run(cx)?;
            wait(cx, RECORD * 3).await;
            run(cx)?;
            wait(cx, RECORD).await;
            run(cx)?;
            cx.update(|_, cx| {
                workbench.update(cx, |this, cx| {
                    this.bottom
                        .update(cx, |panel, cx| panel.select(Tab::Threads, cx));
                });
            })?;
            wait(cx, SETTLE).await;
            picture("threads", cx).await?;
            for shows in [true, false] {
                cx.update(|_, cx| {
                    let view = workbench.read(cx).bottom.read(cx).threads();
                    view.update(cx, |view, cx| view.show_objects(shows, cx));
                })?;
                wait(cx, SETTLE).await;
                if shows {
                    picture("objects", cx).await?;
                    if workbench.read_with(cx, |this, cx| {
                        let connection = this.session.read(cx).connection();
                        connection.is_some_and(|connection| connection.heap)
                    }) {
                        let show = |tab, cx: &mut AsyncWindowContext| {
                            workbench.update(cx, |this, cx| {
                                this.bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
                                this.bottom.read(cx).heap()
                            })
                        };
                        let view = show(Tab::Heap, cx);
                        wait(cx, SETTLE * 4).await;
                        picture("heap", cx).await?;
                        // Made up: what a program that is wrong would show.
                        view.update(cx, |view, cx| {
                            view.show(
                                |heap| {
                                    let bad = heap.blocks[1].address;
                                    heap.problem = Some(api::HeapProblem::Damaged {
                                        address: heap.blocks[2].address - 8,
                                        before: Some(bad),
                                    });
                                },
                                cx,
                            );
                        });
                        cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
                        picture("heap-damaged-light", cx).await?;
                        cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
                        show(Tab::Threads, cx);
                    }
                }
            }
            cx.update(|_, cx| {
                let view = workbench.read(cx).bottom.read(cx).threads();
                view.update(cx, |view, cx| view.choose_waiting(cx));
            })?;
            wait(cx, SETTLE).await;
            picture("threads-waiting", cx).await?;
            let timing = |cx: &mut AsyncWindowContext, made_up: Option<api::Timing>| {
                cx.update(|_, cx| {
                    let panel = workbench.read(cx).bottom.clone();
                    panel.update(cx, |panel, cx| match made_up {
                        Some(numbers) => {
                            panel.timing().update(cx, |view, cx| view.show(numbers, cx))
                        }
                        None => panel.select(Tab::Timing, cx),
                    });
                })
            };
            timing(cx, None)?;
            wait(cx, SETTLE).await;
            // Made-up numbers: an emulated chip has no SWO pin.
            timing(cx, Some(example()))?;
            picture("timing", cx).await?;
            println!("idle");
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_MEMORY").is_some() {
            for (file, picture_name) in [
                ("memory.ld", "memory-regions"),
                ("build/firmware.map", "linker-map"),
            ] {
                let memory = cx.update(|window, cx| {
                    workbench.update(cx, |view, cx| {
                        let path = view.folder.as_ref().unwrap().join(file);
                        assert!(view.open(path.clone(), window, cx));
                        let doc = &view.documents[view.active];
                        if file == "memory.ld" {
                            Some(crate::preview::memory::open(
                                crate::preview::Snapshot::new(doc, cx),
                                window,
                                cx,
                            ))
                        } else {
                            crate::preview::show(doc, window, cx);
                            None
                        }
                    })
                })?;
                wait(cx, SETTLE).await;
                picture(picture_name, cx).await?;
                assert!(cx.update(|window, cx| window.has_active_dialog(cx))?);
                if let Some(memory) = memory {
                    use crate::preview::memory::Page;
                    use project::linker::arrange::Side;
                    let region = |name: &str| name.to_owned();
                    for (page, size, name) in [
                        (Page::Heap, None, "heap-stack"),
                        (Page::Custom(None), None, "custom-section"),
                        (Page::Place, None, "placement"),
                        (Page::Split, None, "split"),
                        (Page::Exact(Some(region("FLASH"))), None, "exact"),
                        (Page::Resize(region("FLASH")), Some(200 * 1024), "resize"),
                        (
                            Page::Aside(region("FLASH"), Side::End),
                            Some(20 * 1024),
                            "space-end",
                        ),
                        (
                            Page::Aside(region("FLASH"), Side::Start),
                            Some(32 * 1024),
                            "space-start",
                        ),
                    ] {
                        cx.update(|window, cx| {
                            memory.update(cx, |v, cx| {
                                v.go(page, window, cx);
                                if let Some(size) = size {
                                    v.type_size(size, window, cx);
                                }
                            });
                        })?;
                        wait(cx, SETTLE).await;
                        picture(name, cx).await?;
                        if name == "space-start" {
                            cx.update(|window, cx| {
                                Theme::change(ThemeMode::Light, Some(window), cx)
                            })?;
                            picture("space-start-light", cx).await?;
                            cx.update(|window, cx| {
                                Theme::change(ThemeMode::Dark, Some(window), cx);
                                memory.update(cx, |v, cx| v.apply(window, cx))
                            })??;
                            continue;
                        }
                        keys("escape", cx)?;
                        wait(cx, SETTLE).await;
                        assert!(cx.update(|window, cx| window.has_active_dialog(cx))?);
                    }
                    assert!(cx.update(|_, cx| memory.read(cx).overview_visible())?);
                    picture("memory-back", cx).await?;
                    cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
                    picture("memory-light", cx).await?;
                    cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
                }
                cx.update(|window, cx| window.close_dialog(cx))?;
                wait(cx, SETTLE).await;
            }
            // The map with its details, and beside a newer one if it is given.
            let map = cx.update(|window, cx| {
                cx.set_global(crate::pages::Details(true));
                workbench.update(cx, |view, cx| {
                    let path = view.folder.as_ref().unwrap().join("build/firmware.map");
                    let snapshot = crate::preview::Snapshot::new(&view.documents[view.active], cx);
                    let text = files::read(&path).unwrap();
                    let blocks = project::preview::blocks(&path, &text).unwrap();
                    let session = view.session.clone();
                    crate::preview::map::open(snapshot, blocks, &session, window, cx)
                })
            })?;
            wait(cx, SETTLE).await;
            picture("linker-map-details", cx).await?;
            cx.update(|_, cx| cx.set_global(crate::pages::Details(false)))?;
            if let Some(newer) = env::var_os("BLINKWRIGHT_NEWER_MAP").map(PathBuf::from) {
                cx.update(|window, cx| {
                    map.update(cx, |map, cx| map.compare(newer, window, cx));
                })?;
                wait(cx, SETTLE * 2).await;
                picture("linker-map-compared", cx).await?;
            }
            cx.update(|window, cx| window.close_all_dialogs(cx))?;
            wait(cx, SETTLE).await;
            let build = cx.update(|window, cx| {
                workbench.update(cx, |view, cx| {
                    let path = view.folder.as_ref().unwrap().join("CMakeLists.txt");
                    assert!(view.open(path.clone(), window, cx));
                    let doc = &view.documents[view.active];
                    let options =
                        project::compiler::read(&path, &doc.editor.read(cx).value()).unwrap();
                    crate::preview::compiler::open(
                        crate::preview::Snapshot::new(doc, cx),
                        options,
                        window,
                        cx,
                    )
                })
            })?;
            picture("build-options", cx).await?;
            use crate::preview::compiler::Tab as BuildTab;
            for (tab, name) in [
                (BuildTab::Linker, "build-linker"),
                (BuildTab::Outputs, "build-outputs"),
            ] {
                cx.update(|window, cx| {
                    build.update(cx, |v, cx| {
                        v.sample_exports(window, cx);
                        v.show_tab(tab, cx);
                    })
                })?;
                picture(name, cx).await?;
            }
            cx.update(|window, cx| {
                build.update(cx, |v, cx| {
                    v.sample();
                    v.advance(window, cx).unwrap();
                })
            })?;
            picture("build-review", cx).await?;
            cx.update(|window, cx| window.close_dialog(cx))?;
            wait(cx, SETTLE).await;
            action(Box::new(crate::ShowSize), cx)?;
            wait(cx, SETTLE).await;
            picture("firmware-size", cx).await?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                let view = workbench.read(cx);
                let (sizes, folder) = (view.size.clone().unwrap(), view.folder.clone().unwrap());
                // Made-up numbers: the same build has not changed since.
                let mut full = (*sizes.report).clone();
                full.regions[0].used = full.regions[0].length / 100 * 94;
                full.regions[0].free = full.regions[0].length - full.regions[0].used;
                let sizes = crate::size_view::Sizes::after(Some(sizes), full, None);
                crate::size_view::open(sizes, folder, window, cx)
                    .update(cx, |view, cx| view.show(crate::size_view::Page::Files, cx));
            })?;
            picture("firmware-size-files", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            picture("firmware-size-light", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
            let folder = workbench.read_with(cx, |view, _| view.folder.clone().unwrap());
            use crate::plan_view::Page;
            let plan = client::build_plan::for_project(&folder)?;
            for (page, name) in [
                (Page::Steps, "build-plan"),
                (Page::Compiler, "build-plan-compiler"),
                (Page::Linker, "build-plan-linker"),
            ] {
                cx.update(|window, cx| {
                    window.close_dialog(cx);
                    crate::plan_view::open(plan.clone(), Some("src/main.c"), window, cx)
                        .update(cx, |view, cx| view.show_page(page, cx));
                })?;
                picture(name, cx).await?;
            }
            let image = project::export::Image::for_project(&folder)?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                crate::export_view::open(folder.clone(), image, window, cx)
                    .update(cx, |view, cx| view.choose_bin(cx));
            })?;
            picture("export-firmware", cx).await?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |view, cx| view.build(window, cx));
            })?;
            for _ in 0..100 {
                wait(cx, Duration::from_millis(100)).await;
                if cx.update(|_, cx| workbench.read(cx).session.read(cx).last_build().is_some())? {
                    break;
                }
            }
            wait(cx, SETTLE).await;
            picture("size-in-status-bar", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        let settings = async |cx: &mut AsyncWindowContext| {
            for (page, name) in [
                (Page::Appearance, "settings"),
                (Page::Editing, "settings-editing"),
                (Page::Assistance, "settings-assistance"),
                (Page::Tools, "settings-tools"),
                (Page::Assistants, "settings-assistants"),
                (Page::Target, "settings-target"),
                (Page::Memory, "settings-memory"),
                (Page::Options, "settings-options"),
                (Page::Devices, "settings-devices"),
                (Page::Probe, "settings-probe"),
                (Page::ExternalFlash, "settings-external-flash"),
                (Page::Build, "settings-build"),
            ] {
                cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| this.open_settings(page, window, cx));
                })?;
                wait(cx, SETTLE * 2).await;
                picture(name, cx).await?;
                if page == Page::Assistants {
                    // The level with the longest description. Only a Mac has the
                    // line about the command in terminals above it.
                    let y = if cfg!(target_os = "macos") {
                        539.
                    } else {
                        441.
                    };
                    click(MouseButton::Left, point(px(1130.), px(y)), cx)?;
                    picture("settings-assistants-change", cx).await?;
                }
                cx.update(|window, cx| window.close_dialog(cx))?;
                wait(cx, SETTLE).await;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        if let Some(file) = env::var_os("BLINKWRIGHT_PREVIEW") {
            // A map also shows what a stopped program uses.
            if env::var_os("BLINKWRIGHT_MEASURED").is_some() {
                cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| this.run_or_halt(window, cx));
                })?;
                until(&workbench, "stack", cx, |s| s.stack_use.is_some()).await?;
                cx.update(|_, cx| {
                    let session = workbench.read(cx).session.clone();
                    session.update(cx, |session, cx| session.measure_stack(cx));
                })?;
                until(&workbench, "measurement", cx, |s| {
                    s.stack_use.as_ref().is_some_and(|s| s.highest.is_some())
                })
                .await?;
            }
            for (theme, name) in [
                (ThemeMode::Light, "preview-light"),
                (ThemeMode::Dark, "preview"),
            ] {
                cx.update(|window, cx| {
                    Theme::change(theme, Some(window), cx);
                    window.close_dialog(cx);
                    workbench.update(cx, |this, cx| {
                        // A file of bytes opens its own dialog.
                        if this.open(PathBuf::from(&file), window, cx) {
                            crate::preview::show(&this.documents[this.active], window, cx);
                        }
                    });
                })?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_BUILD_ERRORS").is_some() {
            // Needs a project of Zephyr that cannot be built.
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    let folder = this.folder.clone().unwrap_or_default();
                    this.open(folder.join("prj.conf"), window, cx);
                    this.build(window, cx);
                })
            })?;
            wait(cx, SETTLE * 60).await;
            // The window shows the problems by itself.
            for (theme, name) in [
                (ThemeMode::Dark, "build-errors"),
                (ThemeMode::Light, "build-errors-light"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_ZEPHYR_HELP").is_some() {
            // Needs a project of Zephyr that was built, with mistakes in its files.
            for (file, typed, name) in [
                ("prj.conf", "g p i", "zephyr-options"),
                ("app.overlay", "& u a r", "zephyr-devices"),
            ] {
                let folder = cx.update(|window, cx| {
                    workbench.update(cx, |this, cx| {
                        let folder = this.folder.clone().unwrap_or_default();
                        this.open(folder.join(file), window, cx);
                        if file == "prj.conf" {
                            this.toggle_problems(cx);
                        }
                        folder
                    })
                })?;
                wait(cx, SETTLE * 12).await;
                let text = std::fs::read_to_string(folder.join(file)).unwrap_or_default();
                let end = text.len();
                cx.update(|window, cx| {
                    let editor = workbench.read(cx).front().map(|one| one.editor.clone());
                    if let Some(editor) = editor {
                        editor.update(cx, |editor, cx| {
                            editor.focus(window, cx);
                            let end = editor.text().offset_to_position(end);
                            editor.set_cursor_position(end, window, cx);
                        });
                    }
                })?;
                picture(&format!("{name}-problems"), cx).await?;
                keys(typed, cx)?;
                for theme in [ThemeMode::Dark, ThemeMode::Light] {
                    cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                    wait(cx, SETTLE * 2).await;
                    let light = if theme == ThemeMode::Light {
                        "-light"
                    } else {
                        ""
                    };
                    picture(&format!("{name}{light}"), cx).await?;
                }
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_PROBE_PAGE").is_some() {
            for (theme, name) in [
                (ThemeMode::Light, "probe-light"),
                (ThemeMode::Dark, "probe"),
            ] {
                cx.update(|window, cx| {
                    window.close_all_dialogs(cx);
                    Theme::change(theme, Some(window), cx);
                    workbench.update(cx, |this, cx| this.open_settings(Page::Probe, window, cx));
                })?;
                wait(cx, SETTLE * 6).await;
                picture(name, cx).await?;
                cx.update(|window, cx| {
                    window.close_all_dialogs(cx);
                    workbench.update(cx, |this, cx| this.open_settings(Page::Build, window, cx));
                })?;
                wait(cx, SETTLE * 4).await;
                picture(&name.replace("probe", "build"), cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_OWN_BOARD").is_some() {
            // Needs a project of Zephyr.
            let folder = cx.update(|_, cx| workbench.read(cx).folder.clone())?;
            let folder = folder.unwrap_or_default();
            let view = cx.update(|window, cx| {
                let current = "nrf52dk/nrf52832".to_owned();
                crate::own_board::open(folder, current, |_, _, _| {}, window, cx)
            })?;
            wait(cx, SETTLE * 10).await;
            for (theme, chip, name) in [
                (ThemeMode::Light, None, "own-board-light"),
                (ThemeMode::Dark, None, "own-board"),
                (
                    ThemeMode::Light,
                    Some("nRF52832_xxAA"),
                    "own-board-chip-light",
                ),
                (ThemeMode::Dark, Some("nRF52832_xxAA"), "own-board-chip"),
                (ThemeMode::Dark, Some("nrf52dk/nrf52832"), "own-board-copy"),
            ] {
                cx.update(|window, cx| {
                    Theme::change(theme, Some(window), cx);
                    view.update(cx, |view, cx| view.fill(chip, window, cx));
                })?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_BUILT").is_some() {
            // Needs a project of Zephyr that was built.
            for (theme, name) in [
                (ThemeMode::Light, "built-light"),
                (ThemeMode::Dark, "built"),
            ] {
                cx.update(|window, cx| {
                    Theme::change(theme, Some(window), cx);
                    workbench.update(cx, |this, cx| {
                        let folder = this.folder.clone().unwrap_or_default();
                        this.open(folder.join("build/zephyr/zephyr.dts"), window, cx);
                        this.expand(folder.join("build"), cx);
                    });
                })?;
                wait(cx, SETTLE * 2).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if let Some(file) = env::var_os("BLINKWRIGHT_CUBEMX") {
            for (theme, name) in [
                (ThemeMode::Light, "cubemx-light"),
                (ThemeMode::Dark, "cubemx"),
            ] {
                cx.update(|window, cx| {
                    Theme::change(theme, Some(window), cx);
                    window.close_dialog(cx);
                    workbench.update(cx, |this, cx| {
                        this.ask_to_generate(PathBuf::from(&file), window, cx);
                    });
                })?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            // The red button.
            click(MouseButton::Left, point(px(882.), px(360.)), cx)?;
            wait(cx, SETTLE).await;
            while cx.update(|_, cx| workbench.read(cx).generating)? {
                wait(cx, SETTLE).await;
            }
            wait(cx, SETTLE * 2).await;
            picture("cubemx-done", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_ANALYZE").is_some() {
            // Needs a project that was built, and clang-tidy.
            wait(cx, SETTLE * 4).await;
            match env::var("BLINKWRIGHT_ANALYZE").as_deref() {
                Ok("misra") => action(Box::new(crate::CheckMisra), cx)?,
                _ => action(Box::new(crate::AnalyzeCode), cx)?,
            }
            while cx.update(|_, cx| workbench.read(cx).analysis.is_running())? {
                wait(cx, SETTLE).await;
            }
            for (theme, name) in [
                (ThemeMode::Light, "analysis-light"),
                (ThemeMode::Dark, "analysis"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                picture(name, cx).await?;
            }
            action(Box::new(crate::ChooseMisraRules), cx)?;
            wait(cx, SETTLE).await;
            picture("misra-rules", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            picture("misra-rules-light", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_FIND").is_some() {
            // The boards that are connected now, in a new project.
            let wizard = cx.update(|window, cx| {
                let folder = env::temp_dir();
                let start = crate::wizard::Start::New;
                crate::wizard::open(start, Some(folder), |_, _, _, _| {}, window, cx)
            })?;
            wait(cx, SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| view.search("f401re", window, cx));
            })?;
            for (theme, end) in [(ThemeMode::Light, "-light"), (ThemeMode::Dark, "")] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(&format!("frameworks{end}"), cx).await?;
            }
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.search("", window, cx);
                    view.choose_framework(Some(crate::targets::Framework::Zephyr), window, cx);
                });
            })?;
            picture("framework-zephyr", cx).await?;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| view.choose_framework(None, window, cx));
            })?;
            picture("find-before", cx).await?;
            let finder = cx.update(|_, cx| {
                let finder = wizard.read(cx).finder().clone();
                finder.update(cx, |finder, cx| finder.search(cx));
                finder
            })?;
            while !cx.update(|_, cx| finder.read(cx).is_done())? {
                wait(cx, SETTLE).await;
            }
            for (theme, name) in [(ThemeMode::Dark, "find"), (ThemeMode::Light, "find-light")] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_SAMPLES").is_some() {
            let wizard = cx.update(|window, cx| {
                let folder = env::temp_dir();
                let start = crate::wizard::Start::New;
                crate::wizard::open(start, Some(folder), |_, _, _, _| {}, window, cx)
            })?;
            wait(cx, SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.search("nrf54l15dk/nrf54l15/cpuapp", window, cx);
                    view.show_samples("bluetooth", window, cx);
                });
            })?;
            wait(cx, SETTLE * 20).await;
            for (theme, name) in [
                (ThemeMode::Dark, "samples"),
                (ThemeMode::Light, "samples-light"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // The steps of a new project, once without and once with its output. The
        // value is a chip of STM32CubeMX, or the name of a board.
        if let Ok(wanted) = env::var("BLINKWRIGHT_MAKING") {
            let wizard = cx.update(|window, cx| {
                let start = crate::wizard::Start::New;
                workbench.update(cx, |this, cx| this.start_project(start, window, cx))
            })?;
            wait(cx, SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| match project::cube_chip(&wanted) {
                    Ok(chip) => view.choose_cube(chip, window, cx),
                    Err(_) => view.search(&wanted, window, cx),
                });
            })?;
            while cx.update(|_, cx| wizard.read(cx).step() != crate::wizard::Step::Review)? {
                cx.update(|window, cx| {
                    wizard.update(cx, |view, cx| {
                        view.sample(window, cx);
                        view.next(window, cx);
                    });
                })?;
                wait(cx, SETTLE * 2).await;
            }
            wait(cx, SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    let build = view.can_build(cx);
                    view.create(build, window, cx);
                });
            })?;
            let mut last = None;
            for number in 0..14 {
                let work = cx.update(|_, cx| wizard.read(cx).work())?;
                if work.is_none() || !cx.update(|window, cx| window.has_active_dialog(cx))? {
                    break;
                }
                if work != last {
                    println!("work {work:?} in picture {number}");
                    last = work;
                }
                let with_output = number % 2 == 1;
                cx.update(|_, cx| cx.set_global(crate::pages::Details(with_output)))?;
                picture(&format!("making-{number}"), cx).await?;
            }
            picture("making-end", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // The last page of a new project with ST's HAL. The value is the board.
        if let Ok(board) = env::var("BLINKWRIGHT_HAL") {
            let wizard = cx.update(|window, cx| {
                let folder = env::temp_dir();
                let start = crate::wizard::Start::New;
                crate::wizard::open(start, Some(folder), |_, _, _, _| {}, window, cx)
            })?;
            wait(cx, SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| view.search(&board, window, cx));
            })?;
            wait(cx, SETTLE * 4).await;
            picture("hal-board", cx).await?;
            while cx.update(|_, cx| wizard.read(cx).step() != crate::wizard::Step::Review)? {
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
                wait(cx, SETTLE * 2).await;
            }
            wait(cx, SETTLE * 10).await;
            for version in [None, Some("1.26.0")] {
                if let Some(version) = version {
                    cx.update(|_, cx| {
                        let tools = wizard.read(cx).tools.clone();
                        let tools = tools.expect("the last page has its tools");
                        tools.update(cx, |tools, cx| tools.use_version(version, cx));
                    })?;
                    wait(cx, SETTLE * 6).await;
                }
                for theme in [ThemeMode::Light, ThemeMode::Dark] {
                    cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                    wait(cx, SETTLE).await;
                    let theme = if theme == ThemeMode::Light {
                        "-light"
                    } else {
                        ""
                    };
                    let name = format!("hal{}{theme}", version.map_or("", |_| "-other"));
                    picture(&name, cx).await?;
                }
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // A new project for a board of Nordic. With an empty HOME as on a new
        // computer, where nothing is installed.
        if env::var_os("BLINKWRIGHT_FIRST").is_some() {
            let wizard = cx.update(|window, cx| {
                let folder = env::temp_dir();
                let start = crate::wizard::Start::New;
                crate::wizard::open(start, Some(folder), |_, _, _, _| {}, window, cx)
            })?;
            wait(cx, SETTLE * 10).await;
            picture("first-targets", cx).await?;
            for (text, name) in [("nrf54l15 dk", "first-board"), ("pico", "first-pico")] {
                cx.update(|window, cx| {
                    wizard.update(cx, |view, cx| view.search(text, window, cx));
                })?;
                picture(name, cx).await?;
            }
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.search("nrf54l15dk/nrf54l15/cpuapp", window, cx);
                    view.show_samples("", window, cx);
                    view.sample(window, cx);
                });
            })?;
            wait(cx, SETTLE * 10).await;
            picture("first-application", cx).await?;
            while cx.update(|_, cx| wizard.read(cx).step() != crate::wizard::Step::Review)? {
                cx.update(|window, cx| wizard.update(cx, |view, cx| view.next(window, cx)))?;
            }
            wait(cx, SETTLE * 20).await;
            for (theme, name) in [
                (ThemeMode::Dark, "first-tools"),
                (ThemeMode::Light, "first-tools-light"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_SDK").is_some() {
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.open_settings(Page::Target, window, cx));
            })?;
            wait(cx, SETTLE * 6).await;
            for (theme, name) in [(ThemeMode::Dark, "sdk"), (ThemeMode::Light, "sdk-light")] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // What a newer version looks like. Nothing is downloaded.
        if env::var_os("BLINKWRIGHT_UPDATE").is_some() {
            use crate::{updating, updating::Step};
            let release = updates::Release {
                version: "0.2.0".into(),
                notes: updates::PAGE.into(),
                packages: Default::default(),
            };
            for theme in [ThemeMode::Light, ThemeMode::Dark] {
                let name = |name: &str| match theme {
                    ThemeMode::Light => format!("{name}-light"),
                    ThemeMode::Dark => name.to_owned(),
                };
                let found = release.clone();
                cx.update(|window, cx| {
                    window.close_dialog(cx);
                    Theme::change(theme, Some(window), cx);
                    updating::tell_found(found, None, window, cx);
                })?;
                wait(cx, SETTLE).await;
                picture(&name("update-found"), cx).await?;
                cx.update(|window, cx| {
                    updating::tell_ready("0.2.0".into(), window, cx);
                })?;
                wait(cx, SETTLE).await;
                picture(&name("update-ready"), cx).await?;
                cx.update(|window, cx| {
                    window.clear_notifications(cx);
                    workbench.update(cx, |this, cx| {
                        this.open_settings(Page::Updates, window, cx);
                    });
                })?;
                for (step, file) in [
                    (Step::Newest, "update-newest"),
                    (Step::Found(release.clone(), None), "update-page"),
                    (
                        Step::Found(release.clone(), Some(updates::ByHand::NotInstalled)),
                        "update-by-hand",
                    ),
                ] {
                    cx.update(|_, cx| updating::set(step, cx))?;
                    wait(cx, SETTLE).await;
                    picture(&name(file), cx).await?;
                }
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // The copies of a tool, where the button of its line is.
        if let Ok(line) = env::var("BLINKWRIGHT_TOOL_VERSIONS") {
            let packages = line == "packages";
            let page = if packages {
                Page::Packages
            } else {
                Page::Tools
            };
            cx.update(|window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| this.open_settings(page, window, cx));
            })?;
            wait(cx, SETTLE * 6).await;
            // The archive controls are also available without installed versions.
            if line != "end" && !packages {
                click(MouseButton::Left, point(px(1125.), px(line.parse()?)), cx)?;
                for (theme, name) in [
                    (ThemeMode::Dark, "tool-versions"),
                    (ThemeMode::Light, "tool-versions-light"),
                ] {
                    cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                    wait(cx, SETTLE).await;
                    picture(name, cx).await?;
                }
                keys("escape", cx)?;
            }
            cx.update(|window, cx| {
                let down = ScrollEvent {
                    position: point(px(900.), px(500.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
                    ..ScrollEvent::default()
                };
                window.dispatch_event(PlatformInput::Scroll(down), cx);
            })?;
            for (theme, name) in [
                (ThemeMode::Light, "tools-end-light"),
                (ThemeMode::Dark, "tools-end"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_PACKAGES").is_some() {
            cx.update(|window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| {
                    this.open_settings(Page::Packages, window, cx)
                });
            })?;
            // The sizes come later, and an hourglass turns until then.
            picture("packages-busy", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Light, Some(window), cx))?;
            picture("packages-busy-light", cx).await?;
            cx.update(|window, cx| Theme::change(ThemeMode::Dark, Some(window), cx))?;
            wait(cx, Duration::from_secs(12)).await;
            for (theme, name) in [
                (ThemeMode::Light, "packages-light"),
                (ThemeMode::Dark, "packages"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            // The families of ST, and the versions of one of them.
            click(MouseButton::Left, point(px(1095.), px(557.)), cx)?;
            wait(cx, SETTLE).await;
            for (x, y, name) in [
                (1100., 647., "packages-families"),
                (1263., 702., "packages-family"),
            ] {
                cx.update(|window, cx| {
                    let over = MouseMoveEvent {
                        position: point(px(x), px(y)),
                        ..MouseMoveEvent::default()
                    };
                    window.dispatch_event(PlatformInput::MouseMove(over), cx);
                })?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            keys("escape", cx)?;
            keys("escape", cx)?;
            click(MouseButton::Left, point(px(560.), px(252.)), cx)?;
            // The versions of the first SDK, then the sections further down.
            click(MouseButton::Left, point(px(1069.), px(310.)), cx)?;
            wait(cx, SETTLE).await;
            picture("packages-versions", cx).await?;
            // The menu beside it opens under the pointer.
            cx.update(|window, cx| {
                let over = MouseMoveEvent {
                    position: point(px(1110.), px(539.)),
                    ..MouseMoveEvent::default()
                };
                window.dispatch_event(PlatformInput::MouseMove(over), cx);
            })?;
            wait(cx, SETTLE).await;
            picture("packages-earlier", cx).await?;
            cx.update(|window, cx| {
                window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)
            })?;
            click(MouseButton::Left, point(px(560.), px(252.)), cx)?;
            for (at, way) in [("packages-middle", -480.), ("packages-end", -3000.)] {
                cx.update(|window, cx| {
                    let scroll = ScrollEvent {
                        position: point(px(820.), px(500.)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(way))),
                        ..ScrollEvent::default()
                    };
                    window.dispatch_event(PlatformInput::Scroll(scroll), cx);
                })?;
                picture(at, cx).await?;
            }
            // The copies of the Pico SDK, which must be the only one.
            click(MouseButton::Left, point(px(1126.), px(573.)), cx)?;
            for (theme, name) in [
                (ThemeMode::Light, "packages-copies-light"),
                (ThemeMode::Dark, "packages-copies"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            keys("escape", cx)?;
            // The button that removes it. It asks, and with `remove`
            // it does it, so only with settings of its own.
            click(MouseButton::Left, point(px(1126.), px(628.)), cx)?;
            wait(cx, SETTLE).await;
            picture("packages-remove", cx).await?;
            if env::var_os("BLINKWRIGHT_PACKAGES").is_some_and(|value| value == "remove") {
                click(MouseButton::Left, point(px(916.), px(555.)), cx)?;
                wait(cx, Duration::from_secs(8)).await;
                picture("packages-removed", cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // Needs a project where something is missing.
        if env::var_os("BLINKWRIGHT_NEEDS").is_some() {
            wait(cx, SETTLE * 6).await;
            picture("needs-notice", cx).await?;
            cx.update(|window, cx| {
                window.close_dialog(cx);
                workbench.update(cx, |this, cx| this.open_settings(Page::Needs, window, cx));
            })?;
            wait(cx, SETTLE * 6).await;
            for (theme, name) in [
                (ThemeMode::Dark, "needs"),
                (ThemeMode::Light, "needs-light"),
            ] {
                cx.update(|window, cx| Theme::change(theme, Some(window), cx))?;
                wait(cx, SETTLE).await;
                picture(name, cx).await?;
            }
            // Really installs it, so only for a copy of a workspace or with
            // settings of its own. The value is the place of the button.
            let place = env::var("BLINKWRIGHT_NEEDS").unwrap_or_default();
            if let Some((x, y)) = place.split_once(',') {
                let place = point(px(x.parse()?), px(y.parse()?));
                click(MouseButton::Left, place, cx)?;
                wait(cx, Duration::from_secs(4)).await;
                picture("needs-installing", cx).await?;
                let begin = Instant::now();
                let problem = loop {
                    let (is_busy, problem) =
                        cx.update(|_, cx| crate::preferences::installing(cx))?;
                    if !is_busy {
                        break problem;
                    }
                    if begin.elapsed() > Duration::from_secs(20 * 60) {
                        break Some("it takes too long".into());
                    }
                    wait(cx, SETTLE).await;
                };
                println!("installed after {:?}, {problem:?}", begin.elapsed());
                wait(cx, SETTLE * 6).await;
                picture("needs-installed", cx).await?;
            }
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        if env::var_os("BLINKWRIGHT_SETTINGS").is_some() {
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    let folder = this.folder.clone().unwrap_or_default();
                    this.open(folder.join("src/motor.c"), window, cx);
                });
            })?;
            picture("edit", cx).await?;
            click(MouseButton::Right, point(px(270.), px(62.)), cx)?;
            picture("tab-menu", cx).await?;
            keys("escape", cx)?;
            settings(cx).await?;
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| this.open_settings(Page::Tools, window, cx));
            })?;
            wait(cx, SETTLE * 4).await;
            click(MouseButton::Left, point(px(1066.), px(238.)), cx)?;
            picture("settings-versions", cx).await?;
            keys("escape", cx)?;
            cx.update(|window, cx| {
                let down = ScrollEvent {
                    position: point(px(900.), px(500.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
                    ..ScrollEvent::default()
                };
                window.dispatch_event(PlatformInput::Scroll(down), cx);
            })?;
            wait(cx, SETTLE).await;
            picture("settings-tools-end", cx).await?;
            for (is_on, theme, name) in [
                (false, ThemeMode::Dark, "settings-analysis"),
                (true, ThemeMode::Dark, "settings-analysis-on"),
                (true, ThemeMode::Light, "settings-analysis-light"),
            ] {
                cx.update(|window, cx| {
                    window.close_all_dialogs(cx);
                    Theme::change(theme, Some(window), cx);
                    workbench.update(cx, |this, cx| {
                        this.project.update(cx, |file, cx| {
                            file.change(|project| project.analysis.switch_misra(is_on), cx);
                        });
                        this.open_settings(Page::Analysis, window, cx);
                    });
                })?;
                wait(cx, SETTLE * 2).await;
                picture(name, cx).await?;
            }
            cx.update(|window, cx| {
                window.close_all_dialogs(cx);
                workbench.update(cx, |this, cx| this.open_settings(Page::Tools, window, cx));
            })?;
            wait(cx, SETTLE * 4).await;
            cx.update(|window, cx| {
                let down = ScrollEvent {
                    position: point(px(900.), px(500.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-320.))),
                    ..ScrollEvent::default()
                };
                window.dispatch_event(PlatformInput::Scroll(down), cx);
            })?;
            wait(cx, SETTLE).await;
            picture("settings-tools-light", cx).await?;
            cx.update(|window, cx| window.close_all_dialogs(cx))?;
            wait(cx, SETTLE).await;
            action(Box::new(OpenGuide), cx)?;
            wait(cx, SETTLE * 2).await;
            picture("guide", cx).await?;
            cx.update(|_, cx| cx.quit())?;
            return Ok(());
        }
        // Enough for clangd to start and to check the file.
        wait(cx, SETTLE * 4).await;
        picture("edit", cx).await?;

        // Writes a line with an error, with the same keys a user would press.
        let path = cx.update(|window, cx| {
            workbench.update(cx, |this, cx| {
                let document = &this.documents[0];
                let end = Position::new(46, 40);
                document.show(end, 0, window, cx);
                document
                    .editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
                document.path()
            })
        })?;
        keys("enter m o t o r .", cx)?;
        wait(cx, SETTLE * 2).await;
        picture("edit-suggestions", cx).await?;
        keys("escape s p e e d ;", cx)?;
        action(Box::new(ToggleProblems), cx)?;
        wait(cx, SETTLE * 3).await;
        picture("edit-problems", cx).await?;
        action(Box::new(ToggleProblems), cx)?;
        cx.update(|window, cx| {
            let text = files::read(&path).unwrap_or_default();
            workbench.update(cx, |this, cx| {
                this.documents[0].reload(text, window, cx);
                this.send_all(cx);
            });
        })?;
        wait(cx, SETTLE).await;

        // Rests the pointer on a name, then jumps to where it is defined.
        let place = cx.update(|_, cx| {
            let this = workbench.read(cx);
            let row = this.documents[0].editor.read(cx).row_bounds(45)?;
            Some(point(row.left() + px(190.), row.center().y))
        })?;
        for position in place
            .into_iter()
            .flat_map(|p| [p, p + point(px(1.), px(0.))])
        {
            cx.update(|window, cx| {
                let event = MouseMoveEvent {
                    position,
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::MouseMove(event), cx);
            })?;
            wait(cx, SETTLE).await;
        }
        picture("edit-documentation", cx).await?;
        cx.update(|window, cx| {
            workbench.update(cx, |this, cx| {
                let document = &this.documents[0];
                document.show(Position::new(45, 14), 0, window, cx);
                let editor = document.editor.clone();
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            });
        })?;
        keys("f12", cx)?;
        wait(cx, SETTLE * 2).await;
        picture("edit-definition", cx).await?;
        action(Box::new(GoBack), cx)?;

        settings(cx).await?;
        action(Box::new(OpenGuide), cx)?;
        wait(cx, SETTLE * 2).await;
        picture("guide", cx).await?;
        cx.update(|window, cx| window.close_dialog(cx))?;
        wait(cx, SETTLE).await;
        action(Box::new(QuickOpen), cx)?;
        wait(cx, SETTLE).await;
        keys("m o", cx)?;
        wait(cx, SETTLE).await;
        picture("quick-open", cx).await?;
        keys("escape", cx)?;
        wait(cx, SETTLE).await;
        action(Box::new(SearchProject), cx)?;
        keys("s p e e d", cx)?;
        wait(cx, SETTLE).await;
        picture("search", cx).await?;

        let until = async |halted: bool, cx: &mut AsyncWindowContext| {
            for _ in 0..600 {
                let state = cx.update(|_, cx| {
                    let this = workbench.read(cx);
                    this.session.read(cx).state().clone()
                })?;
                if state.is_connected() && state.is_halted() == halted {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                draw(&workbench, cx)?;
                wait(cx, Duration::from_millis(50)).await;
            }
            Err("the program did not get there".into())
        };
        let run = |cx: &mut AsyncWindowContext| {
            cx.update(|window, cx| workbench.update(cx, |this, cx| this.run_or_halt(window, cx)))
        };
        cx.update(|_, cx| workbench.update(cx, |this, _| this.side = Side::Files))?;
        run(cx)?;
        until(true, cx).await?;
        run(cx)?;
        wait(cx, RECORD).await;
        picture("debug-running", cx).await?;

        let select = |tab, cx: &mut AsyncWindowContext| {
            cx.update(|_, cx| {
                workbench.update(cx, |this, cx| {
                    this.bottom.update(cx, |panel, cx| panel.select(tab, cx));
                });
            })
        };
        cx.update(|_, cx| workbench.update(cx, |this, cx| this.toggle_breakpoint(45, cx)))?;
        until(true, cx).await?;
        wait(cx, SETTLE).await;
        picture("debug-halted", cx).await?;
        select(Tab::Memory, cx)?;
        for _ in 0..2 {
            run(cx)?;
            wait(cx, SETTLE).await;
        }
        picture("debug-memory", cx).await?;
        select(Tab::Peripherals, cx)?;
        wait(cx, SETTLE).await;
        cx.update(|_, cx| {
            let view = workbench.read(cx).bottom.read(cx).peripherals();
            view.update(cx, |view, cx| view.show("USART2", cx));
        })?;
        wait(cx, SETTLE).await;
        cx.update(|_, cx| {
            let view = workbench.read(cx).bottom.read(cx).peripherals();
            view.update(cx, |view, cx| view.toggle("USART2.SR", cx));
        })?;
        picture("debug-peripherals", cx).await?;
        select(Tab::Program, cx)?;
        picture("debug-terminal", cx).await?;
        select(Tab::Plot, cx)?;

        cx.update(|window, cx| {
            Theme::change(ThemeMode::Light, Some(window), cx);
            workbench.update(cx, |this, cx| {
                this.set_mode(Mode::Debug, cx);
            });
        })?;
        wait(cx, SETTLE).await;
        picture("debug-light", cx).await?;
        cx.update(|_, cx| {
            workbench.update(cx, |this, cx| {
                this.session
                    .update(cx, |session, cx| session.disconnect(cx));
                this.set_mode(Mode::Edit, cx);
            });
        })?;
        // Long enough for the text cursor to stop blinking.
        wait(cx, Duration::from_secs(6)).await;
        println!("idle");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    window
        .spawn(cx, async move |cx| {
            if let Err(error) = run(cx).await {
                eprintln!("measurement failed: {error}");
                if env::var_os("BLINKWRIGHT_ONBOARDING").is_some() {
                    std::process::exit(1);
                }
            }
        })
        .detach();
}

type Outcome = std::result::Result<(), Box<dyn std::error::Error>>;

/// Waits until the session shows something.
async fn until(
    workbench: &Entity<Workbench>,
    what: &str,
    cx: &mut AsyncWindowContext,
    done: impl Fn(&crate::debug::Session) -> bool,
) -> Outcome {
    let begin = Instant::now();
    while !cx.update(|_, cx| done(workbench.read(cx).session.read(cx)))? {
        if begin.elapsed() > Duration::from_secs(20) {
            let state = cx.update(|_, cx| {
                let session = workbench.read(cx).session.read(cx);
                format!(
                    "{:?}, output: {}",
                    session.state(),
                    session.output.to_text()
                )
            })?;
            return Err(format!("{what}: {state}").into());
        }
        draw(workbench, cx)?;
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    println!("ok {what} after {:?}", begin.elapsed());
    Ok(())
}

// A second process can take pictures of the same project while the first debugs.
#[derive(Default)]
struct SceneConnections {
    debug: bool,
    serial: bool,
}

impl SceneConnections {
    fn close(self, session: &mut crate::debug::Session, cx: &mut Context<crate::debug::Session>) {
        if self.serial {
            session.close_serial(cx);
        }
        if self.debug {
            session.disconnect(cx);
        }
    }
}

/// One step of a script for pictures, such as `open src/main.c 42`, `debug`,
/// `tab Plot` or `picture plot`. `click` and `scroll` take a place in the window,
/// and `key` takes keys, such as `key shift-tab down enter`.
async fn scene(
    line: &str,
    workbench: &Entity<Workbench>,
    picture: &impl AsyncFn(&str, &mut AsyncWindowContext) -> Outcome,
    opened: &mut SceneConnections,
    cx: &mut AsyncWindowContext,
) -> Outcome {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let words: Vec<&str> = rest.split_whitespace().collect();
    let first = words.first().copied().unwrap_or_default();
    let session = cx.update(|_, cx| workbench.read(cx).session.clone())?;
    let bottom = cx.update(|_, cx| workbench.read(cx).bottom.clone())?;
    let folder = cx.update(|_, cx| workbench.read(cx).folder.clone().unwrap())?;
    let halted = |s: &crate::debug::Session| s.stop().is_some();
    let running = |s: &crate::debug::Session| *s.state() == api::State::Running;
    match verb {
        "picture" => picture(rest, cx).await?,
        "wait" => {
            // Plots need new frames, or their samples wait.
            let end = Instant::now() + Duration::from_secs_f64(rest.parse()?);
            while Instant::now() < end {
                draw(workbench, cx)?;
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
            }
        }
        "theme" => {
            let mode = match rest {
                "light" => ThemeMode::Light,
                _ => ThemeMode::Dark,
            };
            cx.update(|window, cx| Theme::change(mode, Some(window), cx))?;
        }
        "mode" => {
            let mode = match rest {
                "edit" => Mode::Edit,
                _ => Mode::Debug,
            };
            workbench.update(cx, |this, cx| this.set_mode(mode, cx));
        }
        "open" => {
            let row = words.get(1).map_or(Ok(1), |row| row.parse::<u32>())?;
            let path = dunce::canonicalize(folder.join(first))?;
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    this.open_at(path, Position::new(row - 1, 0), 0, window, cx);
                });
            })?;
        }
        "breakpoint" => {
            let row = first.parse::<usize>()? - 1;
            workbench.update(cx, |this, cx| this.toggle_breakpoint(row, cx));
        }
        "clear" => workbench.update(cx, |this, cx| {
            this.breakpoints.update(cx, |all, cx| {
                all.clear();
                cx.notify();
            });
        }),
        "debug" => {
            cx.update(|window, cx| {
                workbench.update(cx, |this, cx| {
                    opened.debug |= session.read(cx).state() == &api::State::Disconnected;
                    this.start_debugging(window, cx);
                    this.set_mode(Mode::Debug, cx);
                });
            })?;
            until(workbench, "main", cx, halted).await?;
        }
        "run" => {
            session.update(cx, |session, cx| session.run(cx));
            // It may stop again at once.
            if rest != "on" {
                until(workbench, "running", cx, running).await?;
            }
        }
        "halt" => {
            session.update(cx, |session, cx| session.halt(cx));
            until(workbench, "halted", cx, halted).await?;
        }
        "step" => {
            session.update(cx, |session, cx| session.step(api::StepKind::Over, cx));
            cx.background_executor().timer(RECORD).await;
        }
        "variable" => workbench.update(cx, |this, cx| {
            this.breakpoints.update(cx, |all, cx| {
                let new = api::Watchpoint {
                    expression: rest.into(),
                    access: api::Access::default(),
                    rule: api::Rule::default(),
                };
                all.set_variable(None, new);
                cx.notify();
            });
        }),
        "stopped" => until(workbench, "stopped", cx, halted).await?,
        "tab" => {
            let tab = crate::debug::tab(rest).ok_or("no such tab")?;
            bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
        }
        "assign" => {
            let value = words.get(1).ok_or("a value")?;
            session.update(cx, |session, cx| {
                session.assign(first.into(), (*value).into(), cx);
            });
        }
        "frame" => {
            let frame = rest.parse()?;
            session.update(cx, |session, cx| session.choose_frame(frame, cx));
        }
        "peripheral" | "register" | "row" => {
            let view = bottom.read_with(cx, |bottom, _| bottom.peripherals());
            let row = rest.parse().unwrap_or_default();
            view.update(cx, |view, cx| match verb {
                "register" => view.toggle(rest, cx),
                "row" => view.scroll_to(row),
                _ => view.show(rest, cx),
            });
        }
        "core" => {
            let index: usize = rest.parse()?;
            let ready = |s: &crate::debug::Session| s.cores().is_some();
            until(workbench, "the cores", cx, ready).await?;
            session.update(cx, |session, cx| {
                let core = session.cores().map(|all| all.cores[index].clone());
                if let Some(core) = core {
                    session.choose_core(&core, cx);
                }
            });
            cx.background_executor().timer(RECORD).await;
        }
        "objects" => {
            let view = bottom.read_with(cx, |bottom, _| bottom.threads());
            view.update(cx, |view, cx| view.show_objects(rest == "on", cx));
        }
        "timing" => {
            let view = bottom.read_with(cx, |bottom, _| bottom.timing());
            view.update(cx, |view, cx| view.start(cx));
        }
        "timeline" => {
            let length = first.parse()?;
            let names = words[1..].iter().map(|&name| name.to_owned()).collect();
            let view = bottom.read_with(cx, |bottom, _| bottom.timeline());
            view.update(cx, |view, cx| {
                view.set_length(length, cx);
                view.record(names, cx);
            });
        }
        "serial" => session.update(cx, |session, cx| {
            opened.serial |= session.serial().port.is_none();
            session.open_serial(cx);
        }),
        "devices" => {
            let view = cx.update(|window, cx| crate::devices_view::open(workbench, window, cx))?;
            cx.background_executor().timer(RECORD).await;
            if !first.is_empty() {
                let name = first.to_owned();
                view.update(cx, |view, cx| view.example(&name, false, cx));
            }
        }
        "size" => cx.update(|window, cx| {
            workbench.update(cx, |this, cx| this.show_size(window, cx));
        })?,
        "starter" => {
            // The list as it is found, and then the last page for the starter.
            let starter = project::starter(first)?;
            let words = words[1..].join(" ");
            let wizard = cx.update(|window, cx| {
                let start = crate::wizard::Start::New;
                crate::wizard::open(start, Some(folder), |_, _, _, _| {}, window, cx)
            })?;
            cx.background_executor().timer(SETTLE * 10).await;
            cx.update(|window, cx| {
                wizard.update(cx, |view, cx| {
                    view.search(&words, window, cx);
                    view.select(starter, cx);
                });
            })?;
            cx.background_executor().timer(SETTLE * 10).await;
            picture("new-project", cx).await?;
            while cx.update(|_, cx| wizard.read(cx).step() != crate::wizard::Step::Review)? {
                cx.update(|window, cx| {
                    wizard.update(cx, |view, cx| {
                        view.sample(window, cx);
                        view.next(window, cx);
                    })
                })?;
                cx.background_executor().timer(SETTLE).await;
            }
            cx.background_executor().timer(SETTLE * 10).await;
            picture("new-project-tools", cx).await?;
        }
        // Only the question. Nothing is erased.
        "erase" => cx.update(|window, cx| {
            workbench.update(cx, |this, cx| this.ask_to_erase(window, cx));
        })?,
        "close" => cx.update(|window, cx| window.close_all_dialogs(cx))?,
        "build-settings" => cx.update(|window, cx| {
            workbench.update(cx, |this, cx| this.open_settings(Page::Build, window, cx));
        })?,
        "click" | "scroll" => {
            let number = |index: usize| -> f32 {
                let word = words.get(index).and_then(|word| word.parse().ok());
                word.unwrap_or_default()
            };
            let position = point(px(number(0)), px(number(1)));
            draw(workbench, cx)?;
            let events = match verb {
                "scroll" => vec![PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-number(2)))),
                    ..ScrollEvent::default()
                })],
                _ => vec![
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        click_count: 1,
                        ..MouseDownEvent::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        click_count: 1,
                        ..MouseUpEvent::default()
                    }),
                ],
            };
            cx.update(|window, cx| {
                for event in events {
                    window.dispatch_event(event, cx);
                }
            })?;
        }
        "key" => {
            let system = cx.update(|_, cx| cx.platform_info().os)?;
            for word in words {
                draw(workbench, cx)?;
                let keystroke = Keystroke::parse_with_os(word, system)?;
                let up = PlatformInput::KeyUp(gpui_kit::KeyUpEvent {
                    keystroke: keystroke.clone(),
                });
                cx.update(|window, cx| {
                    window.dispatch_keystroke(keystroke, cx);
                    window.dispatch_event(up, cx);
                })?;
            }
        }
        "type" => {
            for letter in rest.chars() {
                draw(workbench, cx)?;
                let key = Keystroke {
                    key: letter.to_string(),
                    key_char: Some(letter.to_string()),
                    ..Keystroke::default()
                };
                cx.update(|window, cx| window.dispatch_keystroke(key, cx))?;
            }
        }
        _ => return Err("no such step".into()),
    }
    Ok(())
}

/// Goes through the debug view with a real board, and looks at the values.
async fn board(
    workbench: &Entity<Workbench>,
    picture: &impl AsyncFn(&str, &mut AsyncWindowContext) -> Outcome,
    cx: &mut AsyncWindowContext,
) -> Outcome {
    let session = cx.update(|_, cx| workbench.read(cx).session.clone())?;
    let bottom = cx.update(|_, cx| workbench.read(cx).bottom.clone())?;
    let folder = cx.update(|_, cx| workbench.read(cx).folder.clone().unwrap())?;
    let names = Names::of(&folder);
    let main = dunce::canonicalize(folder.join(names.main))?;
    let text = files::read(&main)?;
    let row = text.lines().position(|line| line.contains(names.line));
    let row = row.ok_or("main.c has no such line")?;
    let stopped = |reason: api::Reason| {
        move |s: &crate::debug::Session| s.stop().is_some_and(|stop| stop.reason == reason)
    };
    let running = |s: &crate::debug::Session| *s.state() == api::State::Running;

    cx.update(|window, cx| {
        workbench.update(cx, |this, cx| {
            this.open(main.clone(), window, cx);
            // One that an interrupted run has left would be removed by this.
            this.breakpoints.update(cx, |all, _| all.clear());
            this.toggle_breakpoint(row, cx);
            this.run_or_halt(window, cx);
        });
    })?;
    until(workbench, "main", cx, stopped(api::Reason::Start)).await?;
    session.update(cx, |session, cx| session.run(cx));
    until(
        workbench,
        "breakpoint",
        cx,
        stopped(api::Reason::Breakpoint),
    )
    .await?;
    until(workbench, "frames, locals and registers", cx, |s| {
        s.frames.len() >= 2 && !s.locals.rows().is_empty() && s.registers.len() > 16
    })
    .await?;
    picture("board-breakpoint", cx).await?;
    if names.options {
        cx.update(|window, cx| window.dispatch_action(Box::new(crate::ReadOptionBytes), cx))?;
        cx.background_executor().timer(SETTLE * 6).await;
        picture("board-options", cx).await?;
        cx.update(|window, cx| window.close_dialog(cx))?;
    }
    session.update(cx, |session, cx| session.step(api::StepKind::Into, cx));
    until(workbench, "step into a function", cx, |s| {
        s.stop().is_some_and(|stop| {
            stop.reason == api::Reason::Step && stop.function.as_deref() == Some(names.function)
        })
    })
    .await?;
    session.update(cx, |session, cx| session.step(api::StepKind::Out, cx));
    until(workbench, "step out", cx, |s| {
        s.stop()
            .is_some_and(|stop| stop.function.as_deref() == Some(names.caller))
    })
    .await?;
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Assembly, cx));
    cx.background_executor().timer(SETTLE * 2).await;
    picture("board-assembly", cx).await?;

    // What changes until the next stop is marked.
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Memory, cx));
    let memory = bottom.read_with(cx, |bottom, _| bottom.memory());
    memory.update(cx, |memory, cx| {
        memory.show(format!("&{}", names.variable), cx)
    });
    cx.background_executor().timer(SETTLE * 3).await;
    session.update(cx, |session, cx| session.run(cx));
    cx.background_executor().timer(SETTLE).await;
    until(
        workbench,
        "breakpoint again",
        cx,
        stopped(api::Reason::Breakpoint),
    )
    .await?;
    cx.background_executor().timer(SETTLE * 3).await;
    picture("board-memory-marks", cx).await?;

    let enable = |enabled: bool, cx: &mut AsyncWindowContext| {
        cx.update(|_, cx| {
            workbench.update(cx, |this, cx| {
                this.breakpoints.update(cx, |all, cx| {
                    all.set_enabled(&main, row, enabled);
                    cx.notify();
                });
            });
        })
    };
    enable(false, cx)?;
    session.update(cx, |session, cx| session.run(cx));
    cx.background_executor().timer(SETTLE * 3).await;
    if !session.read_with(cx, |session, _| running(session)) {
        return Err("a breakpoint that is switched off stops the program".into());
    }
    enable(true, cx)?;
    until(
        workbench,
        "breakpoint switched on again",
        cx,
        stopped(api::Reason::Breakpoint),
    )
    .await?;
    registers(workbench, names, picture, cx).await?;

    cx.update(|_, cx| workbench.update(cx, |this, cx| this.toggle_breakpoint(row, cx)))?;
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Plot, cx));
    session.update(cx, |session, cx| session.run(cx));
    until(workbench, "live values", cx, |s| {
        s.traces
            .get(names.value)
            .is_some_and(|trace| trace.len() > 1000)
    })
    .await?;
    // Until then the pause before the start counts too.
    cx.background_executor().timer(Duration::from_secs(1)).await;
    let rate = session.read_with(cx, |session, _| session.rate);
    println!("ok {rate:.0} samples per second");
    picture("board-plot", cx).await?;
    for (tab, name) in [
        (Tab::Variables, "board-variables"),
        (Tab::Memory, "board-memory"),
        (Tab::Peripherals, "board-peripherals"),
    ] {
        bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
        cx.background_executor().timer(SETTLE * 3).await;
        if tab == Tab::Peripherals {
            let timer = names.timer.split('.').next().unwrap_or_default();
            let view = bottom.read_with(cx, |bottom, _| bottom.peripherals());
            view.update(cx, |view, cx| view.show(timer, cx));
            cx.background_executor().timer(SETTLE * 2).await;
        }
        picture(name, cx).await?;
    }

    bottom.update(cx, |bottom, cx| bottom.select(Tab::Memory, cx));
    let memory = bottom.read_with(cx, |bottom, _| bottom.memory());
    memory.update(cx, |memory, cx| memory.show_variables(true, cx));
    cx.background_executor().timer(SETTLE * 3).await;
    let named = memory.read_with(cx, |memory, _| {
        memory.cells.iter().any(|cell| cell.name == names.value)
    });
    if !named {
        return Err(format!("the memory does not show {}", names.value).into());
    }
    picture("board-memory-variables", cx).await?;

    // Not every probe is connected to the serial port of its board.
    if env::var("BLINKWRIGHT_BOARD").is_ok_and(|value| value == "no-serial") {
        println!("skipped the serial port");
    } else {
        bottom.update(cx, |bottom, cx| bottom.select(Tab::Serial, cx));
        session.update(cx, |session, cx| session.open_serial(cx));
        until(workbench, "serial text", cx, |s| {
            s.serial_text.to_text().contains(names.serial)
        })
        .await?;
        session.update(cx, |session, cx| session.send_serial("x".into(), cx));
        until(workbench, "serial answer", cx, |s| {
            s.serial_text.to_text().contains("got x")
        })
        .await?;
        picture("board-serial", cx).await?;
    }

    let other = client::Client::connect_existing(&folder, |_| {})?;
    other.introduce("Helper");
    other.request(&api::Pause {}, |_| {});
    until(workbench, "halt by another client", cx, |s| {
        s.stopped_by() == Some("Helper")
    })
    .await?;
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Output, cx));
    picture("board-who", cx).await?;

    session.update(cx, |session, cx| {
        session.assign("$pc".into(), "0xF0000000".into(), cx);
        session.run(cx);
    });
    until(workbench, "crash", cx, |s| {
        s.stop()
            .is_some_and(|stop| stop.reason == api::Reason::Fault && !stop.explanation.is_empty())
    })
    .await?;
    picture("board-crash", cx).await?;
    if names.saves {
        saved_state(workbench, picture, cx).await?;
    } else {
        session.update(cx, |session, cx| session.disconnect(cx));
        until(workbench, "end", cx, |s| {
            *s.state() == api::State::Disconnected
        })
        .await?;
    }
    session.update(cx, |session, cx| session.connect(true, cx));
    until(workbench, "restart", cx, stopped(api::Reason::Start)).await?;
    if session.read_with(cx, |session, _| session.stop().is_some()) {
        session.update(cx, |session, cx| session.run(cx));
    }
    until(workbench, "running again", cx, running).await?;
    let timed = session.read_with(cx, |s, _| s.connection().is_some_and(|c| c.swo));
    if timed {
        bottom.update(cx, |bottom, cx| {
            bottom.select(Tab::Timing, cx);
            bottom.timing().update(cx, |timing, cx| timing.start(cx));
        });
        cx.background_executor().timer(SETTLE * 5).await;
        picture("board-timing", cx).await?;
        bottom.update(cx, |bottom, cx| {
            bottom.select(Tab::Accesses, cx);
            bottom.accesses().update(cx, |accesses, cx| {
                accesses.record(vec!["wave.level".into(), "ticks_ms".into()], cx);
            });
        });
        cx.background_executor().timer(SETTLE * 5).await;
        picture("board-accesses", cx).await?;
        bottom.update(cx, |bottom, cx| {
            bottom.select(Tab::Timeline, cx);
            bottom.timeline().update(cx, |timeline, cx| {
                timeline.set_length(0.01, cx);
                timeline.record(vec!["wave.level".into(), "average".into()], cx);
            });
        });
        cx.background_executor().timer(SETTLE * 5).await;
        picture("board-timeline", cx).await?;
        let view = bottom.read_with(cx, |bottom, _| bottom.timeline());
        let seconds = view.read_with(cx, |view, _| view.received());
        println!("ok {seconds:.1} s in the timeline");
        if seconds < 1.0 {
            return Err("the timeline received nothing".into());
        }
    }
    // The program was built, so the editor must not find errors in it.
    let errors = cx.update(|_, cx| {
        let assistant = workbench.read(cx).assistant.read(cx);
        let all = assistant.problems();
        let all = all.filter(|(_, one)| {
            one.severity == Some(language::lsp_types::DiagnosticSeverity::ERROR)
        });
        let all = all.map(|(path, one)| format!("{}: {}", path.display(), one.message));
        all.collect::<Vec<_>>()
    })?;
    if !errors.is_empty() {
        return Err(format!("the editor shows errors: {errors:#?}").into());
    }
    println!("ok no errors in the editor");
    let Some(script) = names.script else {
        return Ok(());
    };
    let script = dunce::canonicalize(folder.join(script))?;
    cx.update(|window, cx| {
        workbench.update(cx, |this, cx| {
            this.set_mode(Mode::Edit, cx);
            this.open(script, window, cx);
        });
    })?;
    cx.background_executor().timer(SETTLE).await;
    picture("board-linker-script", cx).await?;
    if env::var_os("BLINKWRIGHT_ERASE").is_some() {
        erase(workbench, picture, cx).await?;
    }
    Ok(())
}

/// Shows the question, erases the chip, and writes the program again.
async fn erase(
    workbench: &Entity<Workbench>,
    picture: &impl AsyncFn(&str, &mut AsyncWindowContext) -> Outcome,
    cx: &mut AsyncWindowContext,
) -> Outcome {
    let folder = cx.update(|_, cx| workbench.read(cx).folder.clone().unwrap())?;
    let chip = project::Project::load(&folder)?.chip(&folder);
    for (theme, name) in [
        (ThemeMode::Light, "board-erase-light"),
        (ThemeMode::Dark, "board-erase"),
    ] {
        cx.update(|window, cx| {
            Theme::change(theme, Some(window), cx);
            window.close_dialog(cx);
            workbench.update(cx, |this, cx| this.ask_to_erase(window, cx));
        })?;
        cx.background_executor().timer(SETTLE * 4).await;
        picture(name, cx).await?;
    }
    cx.update(|window, cx| {
        window.close_dialog(cx);
        workbench.update(cx, |this, cx| this.erase_chip(chip, window, cx));
    })?;
    until(workbench, "erased", cx, |s| {
        *s.state() == api::State::Disconnected
    })
    .await?;
    picture("board-erased", cx).await?;
    cx.update(|window, cx| {
        workbench.update(cx, |this, cx| this.attach(window, cx));
    })?;
    until(workbench, "an empty chip", cx, |s| {
        s.stop()
            .is_some_and(|stop| stop.explanation.iter().any(|line| line.contains("empty")))
    })
    .await?;
    picture("board-empty", cx).await
}

/// Saves the crash, and opens it without the chip.
async fn saved_state(
    workbench: &Entity<Workbench>,
    picture: &impl AsyncFn(&str, &mut AsyncWindowContext) -> Outcome,
    cx: &mut AsyncWindowContext,
) -> Outcome {
    let session = cx.update(|_, cx| workbench.read(cx).session.clone())?;
    let bottom = cx.update(|_, cx| workbench.read(cx).bottom.clone())?;
    let crash = session.read_with(cx, |session, _| session.stop().cloned());
    let file = env::temp_dir().join(format!("blinkwright-board-{}.bwstate", std::process::id()));
    session.update(cx, |session, cx| {
        session.save_state(file.clone(), cx);
        session.disconnect(cx);
    });
    until(workbench, "end", cx, |s| {
        *s.state() == api::State::Disconnected
    })
    .await?;
    session.update(cx, |session, cx| session.open_state(file.clone(), cx));
    until(workbench, "saved state", cx, |s| {
        s.connection().is_some_and(|one| one.saved) && s.registers.len() > 16
    })
    .await?;
    let opened = session.read_with(cx, |session, _| session.stop().cloned());
    let explained = |stop: &Option<api::Stop>| stop.as_ref().map(|one| one.explanation.clone());
    if explained(&crash) != explained(&opened) {
        return Err(format!("{crash:?} became {opened:?}").into());
    }
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Peripherals, cx));
    cx.background_executor().timer(SETTLE * 3).await;
    picture("board-saved-state", cx).await?;
    std::fs::remove_file(&file)?;
    Ok(())
}

/// What the board programs contain that the window is tried with.
struct Names {
    main: &'static str,
    /// Of the source, where the breakpoint is, and the function that it calls.
    line: &'static str,
    function: &'static str,
    caller: &'static str,
    /// It has a member that changes.
    variable: &'static str,
    value: &'static str,
    /// What finds only one variable, and its name.
    filter: (&'static str, &'static str),
    /// Printed again and again.
    serial: &'static str,
    /// The chip has option bytes, and its state can be saved.
    options: bool,
    saves: bool,
    script: Option<&'static str>,
    /// One that is not zero while the timer runs, and others.
    timer: &'static str,
    others: &'static [&'static str],
    /// Received data, on the chips that have it.
    received: &'static [&'static str],
    search: &'static str,
    code: &'static str,
}

impl Names {
    fn of(folder: &std::path::Path) -> &'static Self {
        if folder.ends_with("nrf52dk") {
            &NORDIC
        } else if folder.ends_with("pico") {
            &PICO
        } else if folder.join("prj.conf").is_file() {
            &ZEPHYR
        } else if folder.join("sdkconfig").is_file() {
            &ESP32
        } else {
            &STM32
        }
    }
}

const STM32: Names = Names {
    main: "../common/main.c",
    line: "average = smooth(",
    function: "smooth",
    caller: "main",
    variable: "wave",
    value: "wave.level",
    filter: ("TICKS", "ticks_ms"),
    serial: "second ",
    options: true,
    saves: true,
    script: Some("../common/memory.ld.in"),
    timer: "TIM2.CR1",
    others: &["TIM2.CNT", "USART2.CR1"],
    received: &["USART2.DR", "USART1.RDR"],
    search: "tim2.cr",
    code: "TIM2->CR1",
};

const NORDIC: Names = Names {
    timer: "TIMER0.INTENSET",
    others: &["TIMER0.CC0", "UART0.BAUDRATE"],
    received: &["UART0.RXD"],
    search: "timer0.pre",
    code: "NRF_TIMER0->INTENSET",
    options: false,
    ..STM32
};

const PICO: Names = Names {
    filter: ("TICKS_MS", "ticks_ms"),
    script: None,
    timer: "PWM.CH7_CSR",
    others: &["PWM.CH7_CTR", "UART0.UARTIBRD"],
    received: &["UART0.UARTDR"],
    search: "ch7_c",
    code: "PWM->CH7_CSR",
    options: false,
    ..STM32
};

/// The program for the nRF54L15-DK.
const ZEPHYR: Names = Names {
    main: "src/main.c",
    filter: ("TICKS_MS", "ticks_ms"),
    script: None,
    timer: "GLOBAL_TIMER20_S.INTENSET",
    others: &["GLOBAL_TIMER20_S.PRESCALER", "GLOBAL_UARTE20_S.BAUDRATE"],
    received: &[],
    search: "timer20.pre",
    code: "NRF_TIMER20->INTENSET",
    options: false,
    ..STM32
};

const ESP32: Names = Names {
    main: "main/main.c",
    line: "= rainbow(",
    function: "rainbow",
    caller: "app_main",
    variable: "light",
    value: "light.hue",
    filter: ("CRASH_NOW", "crash_now"),
    serial: "turn ",
    options: false,
    saves: false,
    script: None,
    timer: "GPIO.ENABLE",
    others: &["GPIO.OUT", "GPIO.STRAP"],
    received: &["UART0.FIFO"],
    search: "gpio.ena",
    code: "GPIO->ENABLE",
};

/// Own groups, search, marks, and registers that change when they are read.
async fn registers(
    workbench: &Entity<Workbench>,
    names: &Names,
    picture: &impl AsyncFn(&str, &mut AsyncWindowContext) -> Outcome,
    cx: &mut AsyncWindowContext,
) -> Outcome {
    let bottom = cx.update(|_, cx| workbench.read(cx).bottom.clone())?;
    let session = cx.update(|_, cx| workbench.read(cx).session.clone())?;
    bottom.update(cx, |bottom, cx| bottom.select(Tab::Peripherals, cx));
    let view = bottom.read_with(cx, |bottom, _| bottom.peripherals());
    view.update(cx, |view, cx| {
        view.add_group("Board", Some(names.timer.into()), cx);
        for register in names.others.iter().chain(names.received) {
            view.toggle_member("Board", register, cx);
        }
        view.show_group("Board", cx);
    });
    cx.background_executor().timer(SETTLE * 3).await;
    session.update(cx, |session, cx| session.step(api::StepKind::Over, cx));
    cx.background_executor().timer(SETTLE * 3).await;
    let values = view.read_with(cx, |view, _| view.read_values().clone());
    if values.get(names.timer).is_none_or(|value| *value == 0) {
        return Err(format!("the timer does not run: {values:?}").into());
    }
    if names.received.iter().any(|name| values.contains_key(*name)) {
        return Err("received data was read without a question".into());
    }
    view.update(cx, |view, cx| {
        for register in names.received {
            view.read_by_hand(register, cx);
        }
    });
    cx.background_executor().timer(SETTLE * 3).await;
    let values = view.read_with(cx, |view, _| view.read_values().clone());
    let has_received = names.received.iter().any(|name| values.contains_key(*name));
    if !names.received.is_empty() && !has_received {
        return Err("the button Read shows no received data".into());
    }
    if has_received {
        println!("ok received data only by hand");
    }
    picture("board-register-group", cx).await?;
    cx.update(|window, cx| {
        let search = view.read(cx).search();
        search.update(cx, |search, cx| search.set_value(names.search, window, cx));
    })?;
    cx.background_executor().timer(SETTLE * 3).await;
    picture("board-register-search", cx).await?;
    cx.update(|window, cx| {
        let search = view.read(cx).search();
        search.update(cx, |search, cx| search.set_value("", window, cx));
    })?;
    // The user keeps the groups that were there.
    view.update(cx, |view, cx| {
        view.change_groups(|groups| groups.retain(|group| group.name != "Board"), cx);
    });

    bottom.update(cx, |bottom, cx| bottom.select(Tab::Variables, cx));
    let variables = bottom.read_with(cx, |bottom, _| bottom.variables());
    let filter = |text: &'static str, cx: &mut AsyncWindowContext| {
        cx.update(|window, cx| {
            let search = variables.read(cx).search();
            search.update(cx, |search, cx| search.set_value(text, window, cx));
        })
    };
    let (text, only) = names.filter;
    filter(text, cx)?;
    cx.background_executor().timer(SETTLE * 2).await;
    let (shown, value) =
        variables.read_with(cx, |view, cx| (view.names(cx), view.value(only).is_some()));
    if shown != [only] || !value {
        return Err(format!("the filter shows {shown:?}").into());
    }
    filter("", cx)?;
    // The code of the board writes numbers, not names of registers.
    let code = Rope::from(names.code);
    let hint = cx.update(|_, cx| {
        register_hover::explain(&session.downgrade(), &code, names.code.len() - 1, cx)
    })?;
    let hint = hint.ok_or("no register at the cursor")?.await;
    if !hint.as_ref().is_some_and(|hint| hint.contains("Now `0x")) {
        return Err(format!("the hint has no value: {hint:?}").into());
    }
    println!("ok marks, groups, search, filter and hints");
    Ok(())
}

fn example() -> api::Timing {
    let function = |name: &str, share| api::FunctionTime {
        name: name.into(),
        location: Some(api::Location {
            file: "src/main.c".into(),
            line: 12,
        }),
        share,
    };
    let interrupt = |number, name: &str, per_second: f32, average_us: f32| api::InterruptTime {
        number,
        name: name.into(),
        count: per_second as u32 * 4,
        per_second,
        shortest_us: average_us * 0.8,
        average_us,
        longest_us: average_us * 2.6,
        share: per_second * average_us / 1e6,
    };
    api::Timing {
        active: false,
        core_clock_hz: 168_000_000,
        bits_per_second: 2_000_000,
        seconds: 4.0,
        samples: 40_000,
        lost: 0,
        sleep: 0.62,
        functions: vec![function("scale", 0.21), function("xQueueReceive", 0.09)],
        interrupts: vec![
            interrupt(44, "TIM2_IRQHandler", 10_000., 4.2),
            interrupt(15, "SysTick", 1000., 1.9),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::SceneConnections;

    #[gpui_kit::test]
    fn an_observing_scene_leaves_the_debugger_connected(cx: &mut gpui_kit::TestAppContext) {
        use crate::workbench::tests::{debug_project, open, wait};
        use std::{cell::Cell, rc::Rc};

        let Some((project, _)) = debug_project("scene-observer") else {
            return;
        };
        let (workbench, mut cx) = open(&project, cx);
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.run_or_halt(window, cx)));
        wait(&workbench, &mut cx, "main", |w, cx| {
            w.session.read(cx).stop().is_some()
        });
        let connected = Rc::new(Cell::new(None));
        let answer = connected.clone();
        cx.update(|_, cx| {
            let session = workbench.read(cx).session.clone();
            session.update(cx, |session, cx| {
                SceneConnections::default().close(session, cx);
                session.ask(
                    api::GetStatus {},
                    move |_, reply, _| {
                        answer.set(Some(reply.unwrap().state.is_connected()));
                    },
                    cx,
                );
            });
        });
        wait(&workbench, &mut cx, "status", |_, _| {
            connected.get().is_some()
        });
        assert_eq!(connected.get(), Some(true));
    }
}
