use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

use super::*;

fn screen_of(bytes: &[u8]) -> Screen {
    let size = Size {
        columns: 20,
        lines: 3,
    };
    let mut term = Term::new(
        Config::default(),
        &size,
        alacritty_terminal::event::VoidListener,
    );
    Processor::<StdSyncHandler>::new().advance(&mut term, bytes);
    Screen::read(&term)
}

#[test]
fn colors_and_wide_characters_keep_their_columns() {
    let screen =
        screen_of("a\x1b[1;31mred\x1b[0m\x1b[7mx\x1b[0m\r\n日e\u{301}z\x1b[38;5;196m!".as_bytes());
    let runs = &screen.lines[0];
    let texts: Vec<_> = runs
        .iter()
        .map(|run| (run.column, run.text.as_str()))
        .collect();
    assert_eq!(texts, [(0, "a"), (1, "red"), (4, "x")]);
    assert_eq!(runs[1].style.text, Color::Theme(1));
    assert!(runs[1].style.bold);
    assert_eq!(runs[2].style.text, Color::Background);
    assert_eq!(runs[2].style.background, Color::Text);

    let runs = &screen.lines[1];
    let places: Vec<_> = runs.iter().map(|run| (run.column, run.columns)).collect();
    assert_eq!(places, [(0, 2), (2, 1), (3, 1), (4, 1)]);
    assert_eq!(runs[3].style.text, Color::Rgb(255, 0, 0));
    assert!(screen.lines[2].is_empty());
    let cursor = screen.cursor.unwrap();
    assert_eq!((cursor.line, cursor.column), (1, 5));
}

#[test]
fn earlier_lines_stay_in_the_history() {
    let screen = screen_of(b"1\r\n2\r\n3\r\n4\r\n5");
    assert_eq!(screen.text(), "3\n4\n5");
    assert_eq!((screen.history, screen.scrolled), (2, 0));
}

#[test]
fn the_command_line_is_found_in_an_app_and_beside_the_window() {
    let root = env::temp_dir().join(format!("blinkwright-helpers-{}", std::process::id()));
    let end = env::consts::EXE_SUFFIX;
    let write = |path: String| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    };
    // Without helpers, the window must not take itself for the command line.
    let app = write(format!("Contents/MacOS/Blinkwright{end}"));
    assert_eq!(command_line(&app), None);
    let helper = write(format!("Contents/Helpers/blinkwright{end}"));
    assert_eq!(command_line(&app).as_deref(), helper.parent());

    let window = write(format!("folder/blinkwright-gui{end}"));
    assert_eq!(command_line(&window), None);
    write(format!("folder/blinkwright{end}"));
    assert_eq!(command_line(&window).as_deref(), window.parent());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
mod real_shell {
    use std::{
        sync::mpsc::{Receiver, channel},
        time::{Duration, Instant},
    };

    use super::*;

    fn start() -> (Terminal, Receiver<Event>) {
        let (sender, events) = channel();
        // Without the settings of the user, which could print anything.
        let shell = tty::Shell::new("/bin/sh".into(), Vec::new());
        let folder = dunce::canonicalize(env::temp_dir()).unwrap();
        let terminal = Terminal::start_program(Some(shell), &folder, move |event| {
            sender.send(event).ok();
        });
        (terminal.unwrap(), events)
    }

    fn wait(terminal: &Terminal, text: &str) -> Screen {
        let begin = Instant::now();
        loop {
            let screen = terminal.screen();
            if screen.text().contains(text) {
                return screen;
            }
            let late = begin.elapsed() > Duration::from_secs(10);
            assert!(!late, "waiting for {text}: {}", screen.text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_real_shell_answers_and_ends() {
        let (terminal, events) = start();
        terminal.resize(Size {
            columns: 61,
            lines: 9,
        });
        // The results differ from the command, which is on the screen too.
        terminal.write("echo \"size $(stty size)\"; echo in $PWD; echo $((40+2))è\r".as_bytes());
        let screen = wait(&terminal, "42è");
        assert!(screen.text().contains("size 9 61"), "{}", screen.text());
        let folder = dunce::canonicalize(env::temp_dir()).unwrap();
        let first = format!("in {}", folder.display());
        let first: String = first.chars().take(40).collect();
        assert!(screen.text().contains(&first), "{}", screen.text());

        let line = screen
            .lines
            .iter()
            .position(|runs| runs.first().is_some_and(|run| run.text.starts_with("42")));
        let place = Place {
            line: line.unwrap(),
            column: 1,
            right: false,
        };
        terminal.select(place, Select::Words);
        assert_eq!(terminal.selected().as_deref(), Some("42è"));

        // Ctrl-C stops a program, not the shell.
        terminal.write(&b"sleep 60\r"[..]);
        std::thread::sleep(Duration::from_millis(200));
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert!(terminal.key("c", control));
        terminal.write(&b"echo again $((50+5))\r"[..]);
        wait(&terminal, "again 55");
        terminal.write(&b"exit\r"[..]);
        let end = Instant::now() + Duration::from_secs(10);
        while events.recv_timeout(end - Instant::now()).unwrap() != Event::Ended {}
    }

    #[test]
    fn closing_ends_the_shell_and_what_runs_in_it() {
        let (terminal, _events) = start();
        terminal.write(&b"echo pid $$ end\r"[..]);
        // The command itself is on the screen too, and the prompt can come after
        // it, in front of the answer.
        let number = |text: &str| {
            let mut parts = text.split("pid ").skip(1);
            parts.find_map(|part| part.split_once(" end")?.0.parse::<u32>().ok())
        };
        let begin = Instant::now();
        let pid = loop {
            let text = terminal.screen().text();
            if let Some(pid) = number(&text) {
                break pid;
            }
            assert!(
                begin.elapsed() < Duration::from_secs(10),
                "no number: {text}"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        let alive = || {
            let status = std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status();
            status.unwrap().success()
        };
        assert!(alive());
        drop(terminal);
        let begin = Instant::now();
        while alive() {
            assert!(begin.elapsed() < Duration::from_secs(10), "still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(windows)]
mod shell_of_windows {
    use std::{
        fs,
        path::PathBuf,
        sync::mpsc::{Receiver, channel},
        time::{Duration, Instant},
    };

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn folder() -> PathBuf {
        dunce::canonicalize(env::temp_dir()).unwrap()
    }

    fn start() -> (Terminal, Receiver<Event>) {
        let (sender, events) = channel();
        // Without commands that the user lets every shell run.
        let shell = tty::Shell::new("cmd.exe".into(), vec!["/D".into(), "/Q".into()]);
        let terminal = Terminal::start_program(Some(shell), &folder(), move |event| {
            sender.send(event).ok();
        });
        (terminal.unwrap(), events)
    }

    fn until(what: &str, terminal: &Terminal, done: impl Fn() -> bool) {
        let begin = Instant::now();
        while !done() {
            let late = begin.elapsed() > LONG;
            assert!(!late, "waiting for {what}: {}", terminal.screen().text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_real_shell_answers_and_ends() {
        let (terminal, events) = start();
        terminal.resize(Size {
            columns: 100,
            lines: 12,
        });
        let has = |text: &str| terminal.screen().text().contains(text);
        // The result differs from the command, which is on the screen too.
        terminal.write("set /a 40+2 & echo è in %CD%\r".as_bytes());
        let answer = format!("42è in {}", folder().display());
        until("the answer", &terminal, || has(&answer));

        // Ctrl-C stops a program, not the shell.
        terminal.write(&b"ping -n 60 127.0.0.1\r"[..]);
        until("the program", &terminal, || has("127.0.0.1:"));
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert!(terminal.key("c", control));
        terminal.write(&b"set /a 50+5 & echo again\r"[..]);
        until("the shell", &terminal, || has("55again"));
        terminal.write(&b"exit\r"[..]);
        let end = Instant::now() + LONG;
        while events.recv_timeout(end - Instant::now()).unwrap() != Event::Ended {}
    }

    #[test]
    fn closing_ends_the_shell_and_what_runs_in_it() {
        let name = format!("blinkwright-terminal-{}.txt", std::process::id());
        let output = folder().join(&name);
        let (terminal, _events) = start();
        terminal.write(format!("ping -n 60 127.0.0.1 > {name}\r").into_bytes());
        let has_text = || fs::metadata(&output).is_ok_and(|data| data.len() > 0);
        until("the program", &terminal, has_text);
        // Windows removes no file that a program writes to.
        assert!(fs::remove_file(&output).is_err());
        drop(terminal);
        let begin = Instant::now();
        while fs::remove_file(&output).is_err() {
            assert!(begin.elapsed() < LONG, "still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
