//! The window with a real repository.

use std::{fs, path::PathBuf, process::Command, time::Duration};

use git::Kind;
use gpui_kit::{
    Entity, TestAppContext, VisualTestContext,
    component::{
        WindowExt as _,
        diff::{DiffConflictResolution, DiffLinePosition, DiffSide},
    },
};

use super::{Action, Compare, Conflict, Subject, Target};
use crate::workbench::{
    Sheet, Side, Workbench,
    tests::{Project, open},
};

fn run(project: &Project, arguments: &[&str]) -> String {
    let folder = project.0.join("firmware/demo");
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    text
}

/// A repository with one commit and no changes.
fn repository(name: &str) -> Project {
    let project = Project::new(name);
    run(&project, &["init", "--quiet", "--initial-branch=main"]);
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.com"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        run(&project, &["config", key, value]);
    }
    run(&project, &["add", "."]);
    run(&project, &["commit", "--quiet", "--message", "First"]);
    project
}

fn replace(project: &Project, name: &str, old: &str, new: &str) {
    let text = fs::read_to_string(project.file(name)).unwrap();
    assert!(text.contains(old), "{old}");
    fs::write(project.file(name), text.replacen(old, new, 1)).unwrap();
}

fn refresh(workbench: &Entity<Workbench>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| workbench.update(cx, |w, cx| w.refresh(window, cx)));
    cx.run_until_parked();
}

fn act(workbench: &Entity<Workbench>, action: Action, cx: &mut VisualTestContext) {
    cx.update(|_, cx| workbench.update(cx, |w, cx| w.git_do(action, cx)));
    cx.run_until_parked();
}

fn kinds(workbench: &Entity<Workbench>, cx: &VisualTestContext) -> Vec<(String, Kind)> {
    workbench.read_with(cx, |w, cx| {
        let changes = w.git.read(cx).snapshot().changes.clone();
        changes
            .iter()
            .map(|c| (c.path.display().to_string(), c.kind()))
            .collect()
    })
}

fn compare(
    workbench: &Entity<Workbench>,
    path: &str,
    cx: &mut VisualTestContext,
) -> Entity<Compare> {
    let view = begin_to_compare(workbench, path, cx);
    cx.run_until_parked();
    view
}

fn begin_to_compare(
    workbench: &Entity<Workbench>,
    path: &str,
    cx: &mut VisualTestContext,
) -> Entity<Compare> {
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            w.compare(Subject::Working(path.into()), window, cx)
        });
    });
    workbench.read_with(cx, |w, _| match &w.sheets[w.sheet.unwrap()] {
        Sheet::Compare(view) => view.clone(),
        _ => panic!("expected a comparison"),
    })
}

#[gpui_kit::test]
fn files_and_lines_show_what_has_changed(cx: &mut TestAppContext) {
    let project = repository("git-marks");
    fs::write(project.file("new.c"), "int fresh;\n").unwrap();
    fs::write(project.0.join("firmware/demo/.gitignore"), "*.log\n").unwrap();
    fs::write(project.file("old.log"), "x").unwrap();
    let (workbench, mut cx) = open(&project, cx);
    assert_eq!(
        kinds(&workbench, &cx),
        [
            (".gitignore".into(), Kind::New),
            ("src/new.c".into(), Kind::New)
        ]
    );
    workbench.read_with(&cx, |w, cx| {
        let git = w.git.read(cx);
        assert_eq!(git.branch_name(), "main");
        assert_eq!(git.mark(&project.file("new.c")), Some(Kind::New));
        assert_eq!(git.mark(&project.file("main.c")), None);
        assert!(git.mark(&project.0.join("firmware/demo/src")).is_some());
        assert!(git.is_ignored(&project.file("old.log")));
        assert!(w.documents[0].changes().is_empty());
    });

    // The editor compares while typing, before the file is saved.
    cx.update(|window, cx| {
        let editor = workbench.read(cx).documents[0].editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    });
    cx.simulate_input("// mine ");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    workbench.read_with(&cx, |w, _| {
        let changes = w.documents[0].changes();
        assert_eq!((changes.len(), changes[0].new.clone()), (1, 0..1));
    });

    cx.update(|window, cx| workbench.update(cx, |w, cx| w.save_all(window, cx)));
    cx.run_until_parked();
    assert!(kinds(&workbench, &cx).contains(&("src/main.c".into(), Kind::Modified)));
}

/// Two quick clicks at one place must not choose a file that moved there.
#[gpui_kit::test]
fn a_chosen_new_file_stays_where_it_is(cx: &mut TestAppContext) {
    let project = repository("git-place");
    for name in ["a.c", "b.c"] {
        fs::write(project.file(name), "int fresh;\n").unwrap();
    }
    replace(&project, "motor.c", "#include", "// first\n#include");
    let (workbench, mut cx) = open(&project, cx);
    let titles =
        |cx: &VisualTestContext| workbench.read_with(cx, |w, cx| w.git_panel.read(cx).titles());
    let before = titles(&cx);
    assert_eq!(before, [("Changes", 1), ("New files", 2)]);
    run(&project, &["add", "src/b.c"]);
    refresh(&workbench, &mut cx);
    let kinds = kinds(&workbench, &cx);
    assert!(
        kinds.contains(&("src/b.c".into(), Kind::Added)),
        "{kinds:?}"
    );
    assert_eq!(titles(&cx), before);
}

/// An empty page looks broken, and bars that only flash disturb.
#[gpui_kit::test]
fn a_slow_comparison_tells_that_it_reads(cx: &mut TestAppContext) {
    let project = repository("git-slow");
    replace(&project, "motor.c", "#include", "// first\n#include");
    let (workbench, mut cx) = open(&project, cx);
    let view = begin_to_compare(&workbench, "src/motor.c", &mut cx);
    view.update(&mut cx, |view, _| view.never_loads());
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-comes").is_none());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-comes").is_some());
    refresh(&workbench, &mut cx);
    assert!(cx.debug_bounds("code-comes").is_none());
    view.read_with(&cx, |view, _| assert_eq!(view.hunks().len(), 1));
}

/// To choose a change once moved the page back to the first one.
#[gpui_kit::test]
fn a_comparison_stays_at_its_place(cx: &mut TestAppContext) {
    let project = repository("git-scroll");
    let mut lines: Vec<_> = (1..=4000).map(|n| format!("int v{n};")).collect();
    let write = |lines: &[String]| fs::write(project.file("long.c"), lines.join("\n")).unwrap();
    write(&lines);
    run(&project, &["add", "."]);
    run(&project, &["commit", "--quiet", "--message", "Long"]);
    // What has not changed is folded, so only many changes need more than a page.
    for line in lines.iter_mut().skip(19).step_by(20) {
        line.push_str(" // new");
    }
    write(&lines);
    let (workbench, mut cx) = open(&project, cx);
    let view = compare(&workbench, "src/long.c", &mut cx);
    let state = view.read_with(&cx, |view, _| view.state().clone());
    let top = |cx: &VisualTestContext| {
        let line = state.read_with(cx, |state, _| state.top_visible_line(DiffSide::Modified));
        line.map_or(0, |line| line.line())
    };
    state.update(&mut cx, |state, cx| {
        state.scroll_to_line(DiffLinePosition::new("file", DiffSide::Modified, 2000), cx);
    });
    cx.run_until_parked();
    let place = top(&cx);
    assert!((1990..=2000).contains(&place), "{place}");
    view.update(&mut cx, |view, cx| view.toggle(99, cx));
    cx.run_until_parked();
    assert!(view.read_with(&cx, |view, _| view.hunks()[99].1));
    assert_eq!(top(&cx), place);

    // Other lines come at the change that was looked at.
    lines[3990].push_str(" // newer");
    write(&lines);
    refresh(&workbench, &mut cx);
    assert_eq!(view.read_with(&cx, |view, _| view.hunks().len()), 201);
    let place = top(&cx);
    assert!((1990..=2000).contains(&place), "{place}");
}

#[gpui_kit::test]
fn commits_only_the_chosen_change(cx: &mut TestAppContext) {
    let project = repository("git-part");
    replace(&project, "motor.c", "#include", "// first\n#include");
    let text = fs::read_to_string(project.file("motor.c")).unwrap();
    fs::write(project.file("motor.c"), format!("{text}// last\n")).unwrap();
    let (workbench, mut cx) = open(&project, cx);
    let view = compare(&workbench, "src/motor.c", &mut cx);
    let chosen = |cx: &VisualTestContext| -> Vec<bool> {
        view.read_with(cx, |view, _| {
            view.hunks().iter().map(|(_, chosen)| *chosen).collect()
        })
    };
    assert_eq!(chosen(&cx), [false, false]);
    view.update(&mut cx, |view, cx| view.toggle(1, cx));
    cx.run_until_parked();
    assert_eq!(chosen(&cx), [false, true]);

    // The panel commits what is chosen, and nothing else.
    let panel = workbench.read_with(&cx, |w, _| w.git_panel.clone());
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let message = panel.message().clone();
            message.update(cx, |message, cx| message.set_value("Last line", window, cx));
            panel.commit(false, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(run(&project, &["log", "-1", "--format=%s"]), "Last line\n");
    let committed = run(&project, &["show", "HEAD:src/motor.c"]);
    assert!(committed.ends_with("// last\n") && !committed.contains("// first"));
    panel.read_with(&cx, |panel, cx| {
        assert_eq!(panel.message().read(cx).value(), "")
    });
    assert_eq!(chosen(&cx), [false]);

    // Undoing the other one goes through the editor.
    cx.update(|window, cx| view.update(cx, |view, cx| view.undo(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        fs::read_to_string(project.file("motor.c")).unwrap(),
        committed
    );
    assert!(kinds(&workbench, &cx).is_empty());
    workbench.read_with(&cx, |w, _| {
        assert!(matches!(w.sheet, Some(0)), "the comparison stays in front");
    });
}

#[gpui_kit::test]
fn switching_a_branch_changes_the_open_files(cx: &mut TestAppContext) {
    let project = repository("git-switch");
    run(&project, &["switch", "--quiet", "--create", "side"]);
    fs::write(project.file("side.c"), "int side;\n").unwrap();
    replace(&project, "main.c", "#include", "// side\n#include");
    run(&project, &["add", "."]);
    run(&project, &["commit", "--quiet", "--message", "Side"]);
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| {
            assert!(w.open(project.file("side.c"), window, cx));
            assert!(w.open(project.file("main.c"), window, cx));
        });
    });
    act(
        &workbench,
        Action::Switch(Target::Branch("main".into())),
        &mut cx,
    );
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(w.git.read(cx).branch_name(), "main");
        let names: Vec<_> = w.documents.iter().map(|d| d.path()).collect();
        assert_eq!(
            names,
            [project.file("main.c")],
            "the other branch has no side.c"
        );
        assert!(!w.documents[0].editor.read(cx).value().contains("// side"));
        assert!(w.documents[0].changes().is_empty());
    });
}

#[gpui_kit::test]
fn a_conflict_is_resolved_and_the_merge_finished(cx: &mut TestAppContext) {
    let project = repository("git-conflict");
    run(&project, &["switch", "--quiet", "--create", "side"]);
    replace(
        &project,
        "motor.h",
        "#ifndef MOTOR_H",
        "#ifndef MOTOR_H // side",
    );
    run(
        &project,
        &["commit", "--quiet", "--all", "--message", "Side"],
    );
    run(&project, &["switch", "--quiet", "main"]);
    replace(
        &project,
        "motor.h",
        "#ifndef MOTOR_H",
        "#ifndef MOTOR_H // main",
    );
    run(
        &project,
        &["commit", "--quiet", "--all", "--message", "Main"],
    );
    let (workbench, mut cx) = open(&project, cx);
    act(&workbench, Action::Merge("side".into()), &mut cx);
    let change = workbench.read_with(&cx, |w, cx| {
        assert!(w.side == Side::Git);
        let changes = &w.git.read(cx).snapshot().changes;
        changes.iter().find(|c| c.conflict).cloned().unwrap()
    });
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.show_change(&change, window, cx));
    });
    cx.run_until_parked();
    let view: Entity<Conflict> = workbench.read_with(&cx, |w, _| match &w.sheets[0] {
        Sheet::Conflict(view) => view.clone(),
        _ => panic!("expected a conflict"),
    });
    view.read_with(&cx, |view, _| {
        assert_eq!(view.path(), &PathBuf::from("src/motor.h"))
    });
    // Nothing happens before every place is decided.
    cx.update(|window, cx| view.update(cx, |view, cx| view.finish(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        workbench.read_with(&cx, |w, cx| w.git.read(cx).snapshot().conflicts()),
        1
    );
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.resolve_all(DiffConflictResolution::Incoming, cx);
            view.finish(window, cx);
        });
    });
    cx.run_until_parked();
    let text = fs::read_to_string(project.file("motor.h")).unwrap();
    assert!(text.contains("// side") && !text.contains("<<<<") && !text.contains("// main"));
    workbench.read_with(&cx, |w, cx| {
        assert_eq!(w.git.read(cx).snapshot().conflicts(), 0);
        assert!(w.sheets.is_empty());
    });
    let operation = git::Operation::Merge;
    cx.update(|window, cx| {
        workbench.update(cx, |w, cx| w.proceed(operation, "Join".into(), window, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        run(&project, &["log", "-1", "--format=%s|%p"])
            .matches(' ')
            .count(),
        1
    );
    assert_eq!(
        workbench.read_with(&cx, |w, cx| w.git.read(cx).snapshot().operation),
        None
    );
}

#[gpui_kit::test]
fn history_opens_what_a_commit_changed(cx: &mut TestAppContext) {
    let project = repository("git-history");
    replace(&project, "motor.c", "#include", "// second\n#include");
    run(
        &project,
        &["commit", "--quiet", "--all", "--message", "Second"],
    );
    let (workbench, mut cx) = open(&project, cx);
    let history = |file: Option<PathBuf>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| workbench.update(cx, |w, cx| w.show_history(file, window, cx)));
        cx.run_until_parked();
        workbench.read_with(cx, |w, cx| match &w.sheets[w.sheet.unwrap()] {
            Sheet::History(view) => view
                .read(cx)
                .commits()
                .iter()
                .map(|c| c.subject.clone())
                .collect::<Vec<_>>(),
            _ => panic!("expected the history"),
        })
    };
    // The cursor is in the editor, which the tab hides.
    cx.update(|window, cx| {
        let editor = workbench.read(cx).documents[0].editor.clone();
        editor.update(cx, |editor, cx| editor.focus(window, cx));
    });
    assert_eq!(history(None, &mut cx), ["Second", "First"]);
    assert_eq!(history(Some(project.file("main.c")), &mut cx), ["First"]);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    workbench.read_with(&cx, |w, _| {
        assert_eq!(w.sheets.len(), 1, "one tab for the history")
    });

    // Closing goes back to the file.
    let close = if cfg!(target_os = "macos") {
        "cmd-w"
    } else {
        "ctrl-w"
    };
    cx.simulate_keystrokes(close);
    workbench.read_with(&cx, |w, _| {
        assert!(w.sheets.is_empty());
        assert_eq!(w.documents.len(), 1);
    });
}

#[gpui_kit::test]
fn a_repository_with_programs_asks_first(cx: &mut TestAppContext) {
    let project = repository("git-trust");
    let proof = project.0.join("proof");
    run(
        &project,
        &[
            "config",
            "core.fsmonitor",
            &format!("touch '{}'", proof.display()),
        ],
    );
    run(
        &project,
        &[
            "config",
            "filter.x.clean",
            &format!("touch '{}'; cat", proof.display()),
        ],
    );
    fs::write(
        project.0.join("firmware/demo/.gitattributes"),
        "*.c filter=x\n",
    )
    .unwrap();
    replace(&project, "main.c", "#include", "// x\n#include");
    let (workbench, mut cx) = open(&project, cx);
    refresh(&workbench, &mut cx);
    let view = compare(&workbench, "src/main.c", &mut cx);
    view.read_with(&cx, |view, _| {
        assert!(matches!(view.subject(), Subject::Working(_)))
    });
    act(
        &workbench,
        Action::Stage(vec!["src/main.c".into()]),
        &mut cx,
    );
    assert!(!proof.exists(), "a program ran without a question");
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn a_folder_without_git_offers_a_repository(cx: &mut TestAppContext) {
    let project = Project::new("git-none");
    let (workbench, mut cx) = open(&project, cx);
    workbench.read_with(&cx, |w, cx| {
        let git = w.git.read(cx);
        // A temporary folder can be inside no other repository.
        assert!(git.is_known() && git.repository().is_none());
    });
    act(&workbench, Action::Create, &mut cx);
    workbench.read_with(&cx, |w, cx| {
        assert!(w.git.read(cx).repository().is_some());
        assert!(w.side == Side::Git);
    });
    // What the build makes does not belong into it.
    let files = kinds(&workbench, &cx);
    assert_eq!((files.len(), files[0].0.as_str()), (4, ".gitignore"));
}

#[gpui_kit::test]
fn asks_before_a_private_key_is_committed(cx: &mut TestAppContext) {
    let project = repository("git-key");
    fs::write(
        project.0.join("firmware/demo/signing.pem"),
        "-----BEGIN PRIVATE KEY-----\nAAAA\n",
    )
    .unwrap();
    let (workbench, mut cx) = open(&project, cx);
    act(
        &workbench,
        Action::Stage(vec!["signing.pem".into()]),
        &mut cx,
    );
    let commit = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            workbench.update(cx, |w, cx| {
                w.commit("Next".into(), false, false, window, cx)
            });
        });
        cx.run_until_parked();
    };
    commit(&mut cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(run(&project, &["log", "-1", "--format=%s"]), "First\n");
    // Nothing is asked without the key.
    cx.update(|window, cx| window.close_dialog(cx));
    act(
        &workbench,
        Action::Unstage(vec!["signing.pem".into()]),
        &mut cx,
    );
    replace(&project, "main.c", "#include", "// x\n#include");
    refresh(&workbench, &mut cx);
    commit(&mut cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(run(&project, &["log", "-1", "--format=%s"]), "Next\n");
}

#[gpui_kit::test]
fn a_commit_in_a_terminal_shows_up_by_itself(cx: &mut TestAppContext) {
    let project = repository("git-terminal");
    let (workbench, mut cx) = open(&project, cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    run(&project, &["switch", "--quiet", "--create", "side"]);
    let branch =
        |cx: &VisualTestContext| workbench.read_with(cx, |w, cx| w.git.read(cx).branch_name());
    assert_eq!(branch(&cx), "main");
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(branch(&cx), "side");
}

#[gpui_kit::test]
fn changes_of_cubemx_are_apart_from_own_ones(cx: &mut TestAppContext) {
    let project = repository("git-cubemx");
    let ioc = project.0.join("firmware/demo/motor.ioc");
    let place = |code: &str| format!("/* USER CODE BEGIN 1 */\n{code}\n/* USER CODE END 1 */\n");
    fs::write(&ioc, "a=1\n").unwrap();
    fs::write(project.file("tim.c"), place("int speed;")).unwrap();
    run(&project, &["add", "."]);
    run(&project, &["commit", "--quiet", "--message", "CubeMX"]);
    fs::write(&ioc, "a=2\n").unwrap();
    replace(&project, "main.c", "#include", "// x\n#include");
    fs::write(project.file("tim.c"), "/* USER CODE BEGIN 0 */\n").unwrap();
    let (workbench, cx) = open(&project, cx);
    workbench.read_with(&cx, |w, cx| {
        let generated = w.git.read(cx).generated().clone();
        assert_eq!(generated.files, [PathBuf::from("motor.ioc")].into());
        assert_eq!(generated.lost.len(), 1);
        assert_eq!(
            w.git_panel.read(cx).titles(),
            [("Changes", 2), ("Generated by CubeMX", 1)]
        );
    });
}

#[test]
fn the_button_tells_about_new_files() {
    let mut selection = super::state::Selection {
        known: vec!["src/main.c".into()],
        new: 1,
        ..Default::default()
    };
    assert_eq!(selection.label(false), "Commit all 1 change");
    assert!(selection.hint(false).unwrap().starts_with("1 new file not"));
    assert_eq!(selection.hint(true), None);
    selection.new = 0;
    assert_eq!(selection.hint(false), None);
}
