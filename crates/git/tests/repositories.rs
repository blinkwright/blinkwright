//! Real repositories in temporary folders. Each test runs in a process of its
//! own, so that the settings of the developer have no influence.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use git::{
    Content, Done, Error, Kind, Operation, Problem, Pull, Push, Repository, Scope, Side, Snapshot,
    Versions, lines,
};

const INSIDE: &str = "BLINKWRIGHT_GIT_TEST";

struct Place {
    folder: PathBuf,
}

impl Place {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Git as in a terminal.
    fn git(&self, folder: &str, arguments: &[&str]) -> String {
        let mut command = Command::new(git::program().unwrap());
        let output = command
            .current_dir(self.path(folder))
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

    /// A repository with one commit.
    fn repository(&self, name: &str) -> Repository {
        fs::create_dir_all(self.path(name)).unwrap();
        git::init(&self.path(name)).unwrap();
        self.write(
            &format!("{name}/main.c"),
            "one\ntwo\nthree\nfour\nfive\nsix\nseven\n",
        );
        self.git(name, &["add", "."]);
        self.git(name, &["commit", "-qm", "First"]);
        Repository::find(&self.path(name)).unwrap().unwrap()
    }
}

/// Runs `test` in a new process with an empty home folder.
fn isolated(test: impl FnOnce(&Place)) {
    let name = std::thread::current().name().unwrap().to_owned();
    if let Some(folder) = std::env::var_os(INSIDE) {
        test(&Place {
            folder: folder.into(),
        });
        return;
    }
    let folder =
        std::env::temp_dir().join(format!("blinkwright-git-{name}-{}", std::process::id()));
    fs::remove_dir_all(&folder).ok();
    fs::create_dir_all(&folder).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let settings = "[user]\nname=Test\nemail=test@example.com\n[init]\ndefaultBranch=main\n\
                    [protocol \"file\"]\nallow=always\n";
    fs::write(folder.join("settings"), settings).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([&name, "--exact", "--nocapture"])
        .env(INSIDE, &folder)
        .env("HOME", &folder)
        .env("GIT_CONFIG_GLOBAL", folder.join("settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    fs::remove_dir_all(&folder).ok();
    let ran = String::from_utf8_lossy(&output.stdout).contains("1 passed");
    assert!(
        output.status.success() && ran,
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn states(snapshot: &Snapshot) -> Vec<(String, Option<Kind>, Option<Kind>)> {
    let changes = snapshot.changes.iter();
    changes
        .map(|c| (c.path.to_string_lossy().into_owned(), c.staged, c.unstaged))
        .collect()
}

fn text(content: Content) -> String {
    match content {
        Content::Text(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn finds_repositories_also_from_below_and_before_the_first_commit() {
    isolated(|place| {
        fs::create_dir_all(place.path("none")).unwrap();
        assert!(Repository::find(&place.path("none")).unwrap().is_none());
        fs::create_dir_all(place.path("new/app/src")).unwrap();
        git::init(&place.path("new")).unwrap();
        let new = Repository::find(&place.path("new/app/src"))
            .unwrap()
            .unwrap();
        assert_eq!(new.root(), place.path("new"));
        let snapshot = new.snapshot().unwrap();
        assert_eq!(snapshot.head.branch.as_deref(), Some("main"));
        assert_eq!(snapshot.head.commit, None);
        assert_eq!(
            snapshot.author,
            Some(("Test".into(), "test@example.com".into()))
        );
        assert_eq!(new.log(&Scope::All, "", 0, 10).unwrap(), []);
        // Windows allows no line break in a name.
        let odd = if cfg!(windows) {
            "a b\u{e8}.c"
        } else {
            "a b\n\u{e8}.c"
        };
        place.write(&format!("new/{odd}"), "x\n");
        new.stage(&paths(&[odd])).unwrap();
        new.unstage(&paths(&[odd])).unwrap();
        assert!(new.snapshot().unwrap().changes[0].is_new());
        new.stage(&paths(&[odd])).unwrap();
        new.commit("# keeps this line\n", false).unwrap();
        assert_eq!(
            new.log(&Scope::All, "", 0, 10).unwrap()[0].subject,
            "# keeps this line"
        );
        // A linked worktree has a file instead of the folder `.git`.
        place.git("new", &["worktree", "add", "-q", "../linked"]);
        let linked = Repository::find(&place.path("linked")).unwrap().unwrap();
        assert_eq!(
            linked.snapshot().unwrap().head.branch.as_deref(),
            Some("linked")
        );
    });
}

#[test]
fn shows_each_kind_of_change() {
    isolated(|place| {
        let repository = place.repository("r");
        place.write("r/.gitignore", "build/\n*.o\n");
        for name in ["gone.c", "old name.c", "both.c"] {
            place.write(&format!("r/{name}"), format!("{name}\nsecond\nthird\n"));
        }
        repository
            .stage(&paths(&[".gitignore", "gone.c", "old name.c", "both.c"]))
            .unwrap();
        repository.commit("More", false).unwrap();
        place.write("r/build/x.bin", "x");
        place.write("r/x.o", "x");
        fs::remove_file(place.path("r/gone.c")).unwrap();
        place.git("r", &["mv", "old name.c", "new name.c"]);
        place.write("r/both.c", "staged\n");
        repository.stage(&paths(&["both.c"])).unwrap();
        place.write("r/both.c", "later\n");
        place.write("r/new.c", "x");
        let snapshot = repository.snapshot().unwrap();
        assert_eq!(
            states(&snapshot),
            [
                ("both.c".into(), Some(Kind::Modified), Some(Kind::Modified)),
                ("gone.c".into(), None, Some(Kind::Deleted)),
                ("new name.c".into(), Some(Kind::Renamed), None),
                ("new.c".into(), None, Some(Kind::New)),
            ]
        );
        assert_eq!(snapshot.changes[2].from, Some("old name.c".into()));
        assert_eq!(snapshot.ignored, paths(&["build", "x.o"]));
        repository.restore(&paths(&["gone.c", "both.c"])).unwrap();
        assert_eq!(place.read("r/both.c"), "staged\n");
        assert!(place.path("r/gone.c").exists());
    });
}

/// Every setting that is known to start a program leaves a mark here.
#[cfg(unix)]
#[test]
fn reading_a_hostile_repository_starts_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    isolated(|place| {
        place.repository("r");
        let mark = |name: &str| {
            let script = format!(
                "#!/bin/sh\ntouch '{}/MARK-{name}'\ncat\n",
                place.folder.display()
            );
            place.write(&format!("bin/{name}"), script);
            let path = place.path(&format!("bin/{name}"));
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path.display().to_string()
        };
        let marks = || {
            let entries = fs::read_dir(&place.folder).unwrap().flatten();
            let names = entries.map(|e| e.file_name().to_string_lossy().into_owned());
            names
                .filter(|name| name.starts_with("MARK"))
                .collect::<Vec<_>>()
        };
        place.write("r/.gitattributes", "*.c filter=evil diff=evil\n");
        place.git("r", &["add", "."]);
        place.git("r", &["commit", "-qm", "Second"]);
        for (key, name) in [
            ("core.fsmonitor", "monitor"),
            ("filter.evil.clean", "clean"),
            ("filter.evil.smudge", "smudge"),
            ("filter.evil.process", "process"),
            ("diff.evil.textconv", "textconv"),
            ("diff.evil.command", "diff"),
            ("diff.external", "external"),
            ("core.pager", "pager"),
            ("core.sshCommand", "ssh"),
            ("gpg.program", "gpg"),
            ("credential.helper", "helper"),
            ("hook.evil.command", "configured"),
            ("remote.origin.uploadpack", "uploadpack"),
        ] {
            place.git("r", &["config", key, &mark(name)]);
        }
        for (key, value) in [
            ("hook.evil.event", "post-index-change"),
            ("log.showSignature", "true"),
            // A partial clone asks its server for a missing file.
            ("remote.origin.url", "../r"),
            ("remote.origin.promisor", "true"),
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
        ] {
            place.git("r", &["config", key, value]);
        }
        fs::copy(mark("hook"), place.path("r/.git/hooks/post-index-change")).unwrap();
        // The same size with another time makes Git read the content again.
        place.write("r/main.c", "ONE\ntwo\nthree\nfour\nfive\nsix\nseven\n");
        let past = Command::new("touch")
            .args(["-t", "202001010000"])
            .arg(place.path("r/main.c"))
            .status();
        assert!(past.unwrap().success());
        for mark in marks() {
            fs::remove_file(place.path(&mark)).unwrap();
        }

        let mut repository = Repository::find(&place.path("r")).unwrap().unwrap();
        let file = Path::new("main.c");
        let snapshot = repository.snapshot().unwrap();
        assert_eq!(
            states(&snapshot),
            [("main.c".into(), None, Some(Kind::Modified))]
        );
        let stored = repository.content(&Side::Index, file).unwrap();
        assert_eq!(
            repository.working(file, None, &stored).unwrap(),
            Content::Filtered
        );
        let missing = Side::Commit("0123456789012345678901234567890123456789".into());
        assert_eq!(
            repository.content(&missing, file).unwrap(),
            Content::Missing
        );
        let log = repository.log(&Scope::All, "", 0, 10).unwrap();
        repository
            .log(&Scope::File(file.into()), "", 0, 10)
            .unwrap();
        repository.files(&log[0]).unwrap();
        repository.message(&log[0].id).unwrap();
        repository.branches().unwrap();
        repository.stashes().unwrap();
        repository.origin(file, "ONE\n", 0).unwrap();
        assert_eq!(marks(), Vec::<String>::new());

        // Writing asks first, and names what would start.
        let Err(Error::Untrusted(programs)) = repository.stage(&paths(&["main.c"])) else {
            panic!("this must ask");
        };
        for name in [
            "hook post-index-change",
            "filter evil",
            "hook evil",
            "setting core.sshcommand",
        ] {
            assert!(
                programs.names.iter().any(|n| n == name),
                "{name} in {:?}",
                programs.names
            );
        }
        assert_eq!(marks(), Vec::<String>::new());
        repository.approve(Some(programs.fingerprint.clone()));
        repository.stage(&paths(&["main.c"])).ok();
        assert!(
            !marks().is_empty(),
            "after the approval it is as in a terminal"
        );
        // Another content of a hook needs another approval.
        place.write("r/.git/hooks/post-index-change", "#!/bin/sh\n");
        assert!(matches!(
            repository.stage(&paths(&["main.c"])),
            Err(Error::Untrusted(_))
        ));
    });
}

#[test]
fn single_changes_can_be_staged() {
    isolated(|place| {
        let repository = place.repository("r");
        place.write("r/main.c", "ONE\ntwo\nthree\nfour\nfive\nsix\nSEVEN\n");
        let file = Path::new("main.c");
        let index = text(repository.content(&Side::Index, file).unwrap());
        let now = place.read("r/main.c");
        let hunks = lines::changes(&index, &now);
        assert_eq!(hunks.len(), 2);
        let next = lines::apply(&index, &now, &hunks[1]);
        repository.stage_text(file, &index, &next).unwrap();
        assert_eq!(
            states(&repository.snapshot().unwrap()),
            [("main.c".into(), Some(Kind::Modified), Some(Kind::Modified))]
        );
        // The screen still shows the old text.
        assert_eq!(
            repository.stage_text(file, &index, &next),
            Err(Error::Outdated)
        );
        repository.commit("Last line only", false).unwrap();
        let log = repository.log(&Scope::All, "last LINE", 0, 10).unwrap();
        assert_eq!(log.len(), 1);
        let parent = text(
            repository
                .content(&Side::Commit(log[0].parents[0].clone()), file)
                .unwrap(),
        );
        let stored = text(
            repository
                .content(&Side::Commit(log[0].id.clone()), file)
                .unwrap(),
        );
        assert_eq!(lines::changes(&parent, &stored).len(), 1);
        assert_eq!(place.read("r/main.c"), now, "the file itself stays");
    });
}

#[test]
fn line_endings_that_git_converts_are_no_change() {
    isolated(|place| {
        let repository = place.repository("r");
        let file = Path::new("main.c");
        let stored = repository.content(&Side::Index, file).unwrap();
        let windows = place.read("r/main.c").replace('\n', "\r\n");
        let compare = || {
            text(
                repository
                    .working(file, Some(windows.clone()), &stored)
                    .unwrap(),
            )
        };
        assert_eq!(compare(), windows);
        place.write("r/.gitattributes", "* text=auto\n");
        assert_eq!(compare(), text(stored.clone()));
        place.write("r/.gitattributes", "*.c -text\n");
        place.git("r", &["config", "core.autocrlf", "true"]);
        assert_eq!(compare(), windows);
        fs::remove_file(place.path("r/.gitattributes")).unwrap();
        assert_eq!(compare(), text(stored.clone()));
        let versions = repository.versions(file, file, Some(windows.clone()));
        assert_eq!(text(versions.unwrap().now), text(stored.clone()));
    });
}

#[test]
fn all_versions_of_a_file_are_read_together() {
    isolated(|place| {
        let repository = place.repository("r");
        let first = place.read("r/main.c");
        place.write("r/main.c", "next\n");
        repository.stage(&paths(&["main.c"])).unwrap();
        place.write("r/main.c", "now\n");
        let read = |name: &str, text: Option<&str>| {
            let text = text.map(str::to_owned);
            repository
                .versions(Path::new(name), Path::new("main.c"), text)
                .unwrap()
        };
        let known = |committed: &str, index: &str, now: &str| Versions {
            committed: Content::Text(committed.into()),
            index: Content::Text(index.into()),
            now: Content::Text(now.into()),
        };
        assert_eq!(read("main.c", None), known(&first, "next\n", "now\n"));
        let unsaved = known(&first, "next\n", "unsaved\n");
        assert_eq!(read("main.c", Some("unsaved\n")), unsaved);
        // A new name is known only on the disk, and the old one in the commit.
        place.write("r/moved.c", "moved\n");
        let moved = read("moved.c", None);
        assert_eq!(moved.committed, Content::Text(first.clone()));
        assert_eq!(moved.index, Content::Missing);

        let commit = &repository.log(&Scope::All, "", 0, 1).unwrap()[0];
        let file = repository.files(commit).unwrap();
        let file = file.iter().find(|file| file.path == Path::new("main.c"));
        let (before, after) = repository.versions_in(commit, file.unwrap()).unwrap();
        assert_eq!((before, text(after)), (Content::Missing, first));
    });
}

#[test]
fn branches_merges_and_conflicts() {
    isolated(|place| {
        let repository = place.repository("r");
        for bad in ["-x", "a b", "a..b", ""] {
            assert!(
                repository.create_branch(bad, None, true).is_err(),
                "{bad:?}"
            );
        }
        repository.create_branch("fast", None, true).unwrap();
        place.write("r/main.c", "one\ntwo\nTHREE\nfour\nfive\nsix\nseven\n");
        repository.stage(&paths(&["main.c"])).unwrap();
        repository.commit("Fast", false).unwrap();
        assert_eq!(repository.only_in("fast").unwrap(), 1);
        repository.switch("main").unwrap();
        place.write("r/main.c", "one\ntwo\n3\nfour\nfive\nsix\nseven\n");
        // Git refuses to replace this file.
        assert!(matches!(repository.switch("fast"), Err(Error::Failed(_))));
        repository.stage(&paths(&["main.c"])).unwrap();
        repository.commit("Slow", false).unwrap();

        assert_eq!(repository.merge("fast").unwrap(), Done::Conflicts);
        let snapshot = repository.snapshot().unwrap();
        assert_eq!(
            (snapshot.operation, snapshot.conflicts()),
            (Some(Operation::Merge), 1)
        );
        assert_eq!(snapshot.message.as_deref(), Some("Merge branch 'fast'"));
        let ours = text(
            repository
                .content(&Side::Ours, Path::new("main.c"))
                .unwrap(),
        );
        assert!(ours.contains("\n3\n"));
        repository.abort(Operation::Merge).unwrap();
        assert_eq!(repository.snapshot().unwrap().operation, None);

        assert_eq!(repository.merge("fast").unwrap(), Done::Conflicts);
        assert!(
            repository.proceed(Operation::Merge, None).is_err(),
            "a conflict is left"
        );
        place.write(
            "r/main.c",
            "one\ntwo\n3 and THREE\nfour\nfive\nsix\nseven\n",
        );
        repository.stage(&paths(&["main.c"])).unwrap();
        assert_eq!(
            repository.proceed(Operation::Merge, None).unwrap(),
            Done::Complete
        );
        let log = repository.log(&Scope::All, "", 0, 10).unwrap();
        assert_eq!((log.len(), log[0].parents.len(), log[0].head), (4, 2, true));
        assert_eq!(log[0].refs, ["refs/heads/main"]);
        assert_eq!(repository.files(&log[0]).unwrap().len(), 1);
        assert_eq!(repository.only_in("fast").unwrap(), 0);
        repository.delete_branch("fast").unwrap();
        repository.create_tag("v1", &log[0].id).unwrap();
        let names: Vec<_> = repository
            .branches()
            .unwrap()
            .into_iter()
            .map(|b| b.full)
            .collect();
        assert_eq!(names, ["refs/heads/main", "refs/tags/v1"]);
    });
}

#[test]
fn a_conflict_can_end_with_one_whole_version() {
    isolated(|place| {
        let repository = place.repository("r");
        place.write("r/gone.c", "x\n");
        place.write("r/logo.bin", [0, 1]);
        repository.stage(&paths(&["gone.c", "logo.bin"])).unwrap();
        repository.commit("Base", false).unwrap();
        repository.create_branch("side", None, true).unwrap();
        place.write("r/gone.c", "changed\n");
        place.write("r/logo.bin", [0, 2]);
        repository.stage(&paths(&["gone.c", "logo.bin"])).unwrap();
        repository.commit("Side", false).unwrap();
        repository.switch("main").unwrap();
        fs::remove_file(place.path("r/gone.c")).unwrap();
        place.write("r/logo.bin", [0, 3]);
        repository.stage(&paths(&["gone.c", "logo.bin"])).unwrap();
        repository.commit("Main", false).unwrap();
        assert_eq!(repository.merge("side").unwrap(), Done::Conflicts);
        assert_eq!(repository.snapshot().unwrap().conflicts(), 2);
        repository.take(Path::new("gone.c"), true).unwrap();
        repository.take(Path::new("logo.bin"), false).unwrap();
        assert_eq!(repository.snapshot().unwrap().conflicts(), 0);
        assert!(!place.path("r/gone.c").exists());
        assert_eq!(fs::read(place.path("r/logo.bin")).unwrap(), [0, 2]);
        assert_eq!(
            repository.proceed(Operation::Merge, None).unwrap(),
            Done::Complete
        );
    });
}

#[test]
fn a_rebase_stops_at_a_conflict_and_goes_on() {
    isolated(|place| {
        let repository = place.repository("r");
        repository.create_branch("work", None, true).unwrap();
        for (branch, line) in [("work", "WORK"), ("main", "MAIN")] {
            repository.switch(branch).unwrap();
            place.write("r/main.c", format!("{line}\ntwo\n"));
            repository.stage(&paths(&["main.c"])).unwrap();
            repository.commit(line, false).unwrap();
        }
        repository.switch("work").unwrap();
        assert_eq!(repository.rebase("main").unwrap(), Done::Conflicts);
        assert_eq!(
            repository.snapshot().unwrap().operation,
            Some(Operation::Rebase)
        );
        place.write("r/main.c", "BOTH\ntwo\n");
        repository.stage(&paths(&["main.c"])).unwrap();
        assert_eq!(
            repository.proceed(Operation::Rebase, None).unwrap(),
            Done::Complete
        );
        let subjects = repository
            .log(&Scope::Branch("refs/heads/work".into()), "", 0, 9)
            .unwrap();
        let subjects: Vec<_> = subjects.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["WORK", "MAIN", "First"]);
        let last = repository.log(&Scope::All, "", 0, 1).unwrap().remove(0);
        assert_eq!(repository.revert(&last.id).unwrap(), Done::Complete);
        assert_eq!(place.read("r/main.c"), "MAIN\ntwo\n");
    });
}

#[test]
fn stashes_keep_new_files_and_come_back() {
    isolated(|place| {
        let repository = place.repository("r");
        place.write("r/main.c", "changed\n");
        place.write("r/new.c", "new\n");
        repository.stash("Before the switch").unwrap();
        assert!(!place.path("r/new.c").exists());
        place.write("r/other.c", "other\n");
        repository.stash("Second").unwrap();
        let stashes = repository.stashes().unwrap();
        assert_eq!(stashes.len(), 2);
        assert!(stashes[1].subject.ends_with("Before the switch"));
        assert_eq!(
            repository.unstash(&stashes[1].commit).unwrap(),
            Done::Complete
        );
        assert_eq!(place.read("r/new.c"), "new\n");
        assert_eq!(repository.unstash(&stashes[1].commit), Err(Error::Outdated));
        repository.drop_stash(&stashes[0].commit).unwrap();
        assert_eq!(repository.stashes().unwrap(), []);
    });
}

#[test]
fn exchanges_commits_with_a_server() {
    isolated(|place| {
        let ours = place.repository("ours");
        place.git("", &["init", "-q", "--bare", "server.git"]);
        let address = place.path("server.git").display().to_string();
        assert!(ours.push(&Push::Upstream).is_err());
        ours.add_remote("origin", &address).unwrap();
        ours.push(&Push::New {
            remote: "origin".into(),
            branch: "main".into(),
        })
        .unwrap();
        let head = ours.snapshot().unwrap().head;
        assert_eq!(
            (head.upstream.as_deref(), head.distance),
            (Some("origin/main"), Some((0, 0)))
        );

        let folder = place.path("theirs");
        git::clone(&address, &folder, &git::Cancel::default(), None).unwrap();
        let theirs = Repository::find(&folder).unwrap().unwrap();
        place.write("theirs/theirs.c", "x\n");
        theirs.stage(&paths(&["theirs.c"])).unwrap();
        theirs.commit("Theirs", false).unwrap();
        theirs.push(&Push::Upstream).unwrap();

        ours.fetch().unwrap();
        assert_eq!(ours.snapshot().unwrap().head.distance, Some((0, 1)));
        assert_eq!(ours.pull(Pull::FastForward).unwrap(), Done::Complete);
        assert!(place.path("ours/theirs.c").exists());

        for (repository, name) in [(&ours, "ours"), (&theirs, "theirs")] {
            place.write(&format!("{name}/{name}2.c"), "x\n");
            repository.stage(&[format!("{name}2.c").into()]).unwrap();
            repository.commit(name, false).unwrap();
        }
        theirs.push(&Push::Upstream).unwrap();
        assert!(matches!(ours.push(&Push::Upstream), Err(Error::Failed(_))));
        assert!(
            matches!(ours.push(&Push::Replace), Err(Error::Failed(_))),
            "theirs is unknown here"
        );
        assert!(ours.pull(Pull::FastForward).is_err());
        assert_eq!(ours.pull(Pull::Rebase).unwrap(), Done::Complete);
        ours.push(&Push::Upstream).unwrap();
        let log = ours
            .log(&Scope::Branch("refs/remotes/origin/main".into()), "", 0, 9)
            .unwrap();
        assert_eq!(log[0].subject, "ours");
        assert!(log.iter().all(|commit| commit.parents.len() < 2));

        ours.create_branch("side", None, true).unwrap();
        ours.push(&Push::New {
            remote: "origin".into(),
            branch: "side".into(),
        })
        .unwrap();
        theirs.fetch().unwrap();
        theirs.follow("side", "origin/side").unwrap();
        assert_eq!(
            theirs.snapshot().unwrap().head.upstream.as_deref(),
            Some("origin/side")
        );
        theirs.delete_remote_branch("origin", "side").unwrap();
        assert!(!place.git("server.git", &["branch"]).contains("side"));
    });
}

#[test]
fn a_lock_is_named_and_never_deleted() {
    isolated(|place| {
        let repository = place.repository("r");
        place.write("r/main.c", "x\n");
        place.write("r/.git/index.lock", "");
        let error = repository.stage(&paths(&["main.c"])).unwrap_err();
        assert_eq!(error, Error::Locked(place.path("r/.git/index.lock")));
        assert!(place.path("r/.git/index.lock").exists());
        assert_eq!(
            repository.snapshot().unwrap().changes.len(),
            1,
            "reading still works"
        );
    });
}

#[cfg(unix)]
#[test]
fn a_hook_that_never_ends_can_be_cancelled() {
    use std::{
        os::unix::fs::PermissionsExt as _,
        thread,
        time::{Duration, Instant},
    };
    isolated(|place| {
        let mut repository = place.repository("r");
        place.write(
            "r/.git/hooks/pre-commit",
            "#!/bin/sh\necho no spaces please >&2\nexit 1\n",
        );
        let hook = place.path("r/.git/hooks/pre-commit");
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        place.write("r/main.c", "x\n");
        repository.approve(Some(repository.programs().unwrap().fingerprint));
        repository.stage(&paths(&["main.c"])).unwrap();
        let refused = Error::Failed("no spaces please".into());
        assert_eq!(repository.commit("x", false), Err(refused));
        fs::write(&hook, "#!/bin/sh\nsleep 100\n").unwrap();
        repository.approve(Some(repository.programs().unwrap().fingerprint));
        let other = repository.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            other.cancel();
        });
        let start = Instant::now();
        assert_eq!(repository.commit("x", false), Err(Error::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(!place.path("r/.git/index.lock").exists());
    });
}

#[test]
fn tells_who_wrote_a_line() {
    isolated(|place| {
        let repository = place.repository("r");
        let file = Path::new("main.c");
        let origin = repository.origin(file, "one\nnew\ntwo\n", 2).unwrap();
        assert_eq!(
            (origin.author.as_str(), origin.subject.as_str()),
            ("Test", "First")
        );
        assert!(origin.commit.is_some());
        assert_eq!(
            repository
                .origin(file, "one\nnew\ntwo\n", 1)
                .unwrap()
                .commit,
            None
        );
    });
}

#[test]
fn ten_thousand_new_files_are_no_problem() {
    isolated(|place| {
        let repository = place.repository("r");
        for i in 0..10_000 {
            place.write(&format!("r/f{}/{i}.c", i % 100), "x");
        }
        let start = std::time::Instant::now();
        assert_eq!(repository.snapshot().unwrap().changes.len(), 10_000);
        println!("{:?}", start.elapsed());
        assert!(start.elapsed().as_secs() < 5);
    });
}

#[test]
fn brings_submodules_to_the_expected_commit() {
    isolated(|place| {
        place.repository("hal");
        let work = place.repository("work");
        let address = place.path("hal").display().to_string();
        place.git(
            "work",
            &["submodule", "--quiet", "add", &address, "drivers/hal"],
        );
        place.git("work", &["commit", "-qm", "Add the drivers"]);
        assert_eq!(work.snapshot().unwrap().submodules, []);

        // A copy without the submodules.
        place.git("", &["clone", "-q", "work", "copy"]);
        let copy = Repository::find(&place.path("copy")).unwrap().unwrap();
        let problems = || -> Vec<_> {
            let found = copy.snapshot().unwrap().submodules;
            found.into_iter().map(|s| (s.path, s.problem)).collect()
        };
        let hal = || PathBuf::from("drivers/hal");
        assert_eq!(problems(), [(hal(), Problem::Missing)]);
        copy.update_submodules(&[hal()]).unwrap();
        assert_eq!(problems(), []);
        assert!(place.path("copy/drivers/hal/main.c").exists());

        // The project moves on, but the submodule stays behind.
        place.write("hal/main.c", "new\n");
        place.git("hal", &["commit", "-qam", "Second"]);
        place.git("work/drivers/hal", &["pull", "-q"]);
        place.git("work", &["commit", "-qam", "Newer drivers"]);
        assert_eq!(copy.pull(Pull::FastForward).unwrap(), Done::Complete);
        assert_eq!(problems(), [(hal(), Problem::Moved)]);
        copy.update_submodules(&[hal()]).unwrap();
        assert_eq!(place.read("copy/drivers/hal/main.c"), "new\n");

        // A commit that only exists here must not get lost.
        place.write("copy/drivers/hal/main.c", "ours\n");
        place.git("copy/drivers/hal", &["commit", "-qam", "Ours"]);
        assert_eq!(problems(), [(hal(), Problem::Moved)]);
        let Err(Error::Failed(text)) = copy.update_submodules(&[hal()]) else {
            panic!("a commit was left behind");
        };
        assert!(text.contains("on no branch"), "{text}");
        place.git("copy/drivers/hal", &["branch", "ours"]);
        copy.update_submodules(&[hal()]).unwrap();
        assert_eq!(place.read("copy/drivers/hal/main.c"), "new\n");

        // The approval of the project does not count for the submodule.
        let mark = place.path("mark").display().to_string();
        let filter = format!("touch '{mark}'; cat");
        place.git("copy/drivers/hal", &["config", "filter.x.smudge", &filter]);
        let Err(Error::Failed(text)) = copy.update_submodules(&[hal()]) else {
            panic!("a strange program was accepted");
        };
        assert!(text.contains("filter x") && !place.path("mark").exists());
    });
}

#[test]
fn notices_what_a_terminal_does() {
    isolated(|place| {
        let work = place.repository("work");
        let mut last = work.stamp();
        assert_eq!(last, work.stamp());
        let mut changed = |what: &str| {
            let now = work.stamp();
            assert_ne!(last, now, "{what}");
            last = now;
        };
        for arguments in [
            &["switch", "-qc", "side"][..],
            &["branch", "other"],
            &["commit", "-qm", "Empty", "--allow-empty"],
            &["tag", "v1"],
            &["pack-refs", "--all"],
            &["config", "user.name", "Other"],
        ] {
            place.git("work", arguments);
            changed(&arguments.join(" "));
        }
        place.write("work/new.c", "x\n");
        place.git("work", &["add", "new.c"]);
        changed("add");
        // Reading must not look like a change, or it would never end.
        work.snapshot().unwrap();
        assert_eq!(last, work.stamp());
    });
}
