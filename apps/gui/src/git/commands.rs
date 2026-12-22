//! What the user can do with Git, with the questions before and the answers
//! after it.

use std::path::{Path, PathBuf};

use git::{Change, Done, Error, Kind, Operation, Programs, Pull, Push};
use gpui_kit::{
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        input::Position,
        notification::Notification,
    },
    *,
};

use super::{
    Action, Compare, Conflict, Failure, Finished, History, NeedsApproval, Retry, Subject, Target,
    count, state::Selection,
};
use crate::{
    dialogs::{self, Field},
    files,
    palette::file_name,
    workbench::{Mode, Sheet, Side, Workbench},
};

/// Names the stash after its branch, to offer it when the user comes back.
fn stash_name(branch: &str) -> String {
    format!("Changes of {branch}")
}

impl Workbench {
    pub(crate) fn show_git(&mut self, cx: &mut Context<Self>) {
        self.side = Side::Git;
        self.git.update(cx, |git, cx| git.refresh(cx));
        self.set_mode(Mode::Edit, cx);
    }

    pub(crate) fn git_do(&mut self, action: Action, cx: &mut Context<Self>) {
        self.git.update(cx, |git, cx| git.start(action, cx));
    }

    /// Git sees only what is on the disk.
    fn git_after_saving(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_about_changes(
            self.modified(),
            move |this, _, cx| this.git_do(action.clone(), cx),
            window,
            cx,
        );
    }

    pub(crate) fn git_finished(
        &mut self,
        Finished(action, done): &Finished,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_git_question(window, cx);
        if action.changes_files() {
            self.forget_deleted(window, cx);
            self.refresh(window, cx);
        }
        self.git_panel
            .update(cx, |panel, cx| panel.finished(action, window, cx));
        if *done == Done::Conflicts {
            self.side = Side::Git;
            let message = "Both sides changed the same lines. Open each file under Conflicts and \
                           choose what to keep.";
            window.push_notification(Notification::warning(message).title("Conflicts"), cx);
            return;
        }
        if let Some(message) = action.success() {
            window.push_notification(Notification::success(message), cx);
        }
        match action {
            Action::Switch(target) | Action::StashAndSwitch { target, .. } => {
                self.offer_stash(target.name(), window, cx);
            }
            Action::Create => self.show_git(cx),
            _ => {}
        }
    }

    /// Changes that were put aside on this branch.
    fn offer_stash(&mut self, branch: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ending = format!(": {}", stash_name(branch));
        let stashes = self.git.read(cx).stashes().clone();
        let Some(stash) = stashes
            .iter()
            .find(|stash| stash.subject.ends_with(&ending))
        else {
            return;
        };
        let (view, commit) = (cx.entity(), stash.commit.clone());
        let note = Notification::info(format!("You have put changes aside on {branch}."));
        let note = note.action(move |_, _, cx| {
            let (view, commit) = (view.clone(), commit.clone());
            Button::new("unstash")
                .primary()
                .small()
                .label("Bring them back")
                .on_click(cx.listener(move |note, _, window, cx| {
                    note.dismiss(window, cx);
                    let action = Action::Unstash(commit.clone());
                    view.update(cx, |this, cx| this.git_do(action, cx));
                }))
        });
        window.push_notification(note, cx);
    }

    pub(crate) fn git_failed(
        &mut self,
        Failure(action, error): &Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_git_question(window, cx);
        // Something can have changed before it failed.
        if action.changes_files() {
            self.refresh(window, cx);
        }
        self.git_panel
            .update(cx, |panel, cx| panel.failed(action, cx));
        if *error == Error::Cancelled {
            window.push_notification(Notification::info("Cancelled."), cx);
            return;
        }
        let git = self.git.read(cx);
        let snapshot = git.snapshot().clone();
        match action {
            Action::Switch(target) if snapshot.changes.iter().any(|c| !c.is_new()) => {
                self.ask_stash_and_switch(target.clone(), window, cx);
                return;
            }
            Action::Pull(Pull::FastForward)
                if snapshot
                    .head
                    .distance
                    .is_some_and(|(ours, theirs)| ours > 0 && theirs > 0) =>
            {
                self.ask_how_to_pull(snapshot.head.distance.unwrap_or_default(), window, cx);
                return;
            }
            _ => {}
        }
        let mut text = error.to_string();
        if let Some(hint) = hint(action, &text) {
            text = format!("{hint}\n\n{text}");
        }
        let note = Notification::error(text)
            .title(action.failed())
            .autohide(false);
        window.push_notification(note, cx);
    }

    fn ask_stash_and_switch(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = stash_name(&self.git.read(cx).branch_name());
        let action = Action::StashAndSwitch {
            name,
            target: target.clone(),
        };
        let view = cx.entity();
        choose(
            format!("Switch to {}?", target.name()),
            "Your changes are in files that differ there. Blinkwright can put them aside, and \
             offers them again when you come back to this branch.",
            vec![(
                "Put aside and switch",
                Box::new(move |_: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.git_do(action.clone(), cx));
                }),
            )],
            window,
            cx,
        );
    }

    fn ask_how_to_pull(
        &mut self,
        distance: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ours, theirs) = distance;
        let run = |how: Pull| -> Answer {
            let view = cx.entity();
            Box::new(move |window, cx| {
                view.update(cx, |this, cx| {
                    this.git_after_saving(Action::Pull(how), window, cx)
                });
            })
        };
        choose(
            "Combine your commits with the new ones?".into(),
            format!(
                "You have {} that the server does not have, and it has {} for you.\n\n\
                 Merge keeps both histories and joins them with one commit. Rebase puts your \
                 commits after the new ones, in one line.",
                count(ours, "commit"),
                count(theirs, "new commit")
            ),
            vec![("Rebase", run(Pull::Rebase)), ("Merge", run(Pull::Merge))],
            window,
            cx,
        );
    }

    pub(crate) fn git_approval(
        &mut self,
        NeedsApproval(programs, retry): &NeedsApproval,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_git_question(window, cx);
        let (git, programs, retry): (_, Programs, Retry) =
            (self.git.clone(), programs.clone(), retry.clone());
        let names = programs
            .names
            .iter()
            .take(12)
            .map(|name| format!("•  {name}"));
        let names = names.collect::<Vec<_>>().join("\n");
        self.git_panel
            .update(cx, |panel, cx| panel.failed(&retry.0, cx));
        choose(
            "Trust the programs of this repository?".into(),
            format!(
                "Git starts them when you commit, switch or push:\n\n{names}\n\nThey can do \
                 everything that you can do on this computer. Trust them only if you know where \
                 this project comes from. Blinkwright asks again when they change."
            ),
            vec![(
                "Trust and continue",
                Box::new(move |_: &mut Window, cx: &mut App| {
                    git.update(cx, |git, cx| git.approve(&programs, retry.clone(), cx));
                }),
            )],
            window,
            cx,
        );
    }

    // Commits

    /// Commits what is chosen, or all changes of known files.
    pub(crate) fn commit(
        &mut self,
        message: String,
        amend: bool,
        push: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.read(cx);
        let snapshot = git.snapshot().clone();
        if snapshot.author.is_none() {
            self.ask_author(window, cx);
            return;
        }
        let selection = Selection::of(&snapshot);
        let staged = snapshot.changes.iter().filter(|c| c.staged.is_some());
        let mut files: Vec<PathBuf> = staged.map(|change| change.path.clone()).collect();
        let first = if selection.staged == 0 && !amend {
            selection.known
        } else {
            Vec::new()
        };
        files.extend(first.iter().cloned());
        let push = push.then(|| self.push_target(cx)).flatten();
        let action = Action::Commit {
            message,
            amend,
            first,
            push,
        };
        let shared = snapshot.head.distance.is_some_and(|(ours, _)| ours == 0);
        if amend && shared {
            let view = cx.entity();
            choose(
                "Change a commit that others can have?".into(),
                "The last commit is on the server already. After changing it, you have to \
                 combine it with the old one again.",
                vec![(
                    "Change it",
                    Box::new(move |window: &mut Window, cx: &mut App| {
                        view.update(cx, |this, cx| {
                            this.git_after_saving(action.clone(), window, cx)
                        });
                    }),
                )],
                window,
                cx,
            );
            return;
        }
        self.commit_checked(files, action, window, cx);
    }

    /// Asks before something is committed that would stay in the history
    /// forever.
    fn commit_checked(
        &mut self,
        files: Vec<PathBuf>,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        let staged = matches!(&action, Action::Commit { first, .. } if first.is_empty());
        let risks = cx
            .background_executor()
            .spawn(async move { versions::risks(&repository, &files, staged) });
        cx.spawn_in(window, async move |this, cx| {
            let risks = risks.await;
            this.update_in(cx, |this, window, cx| {
                if risks.is_empty() {
                    this.git_after_saving(action, window, cx);
                } else {
                    this.ask_about_risks(&risks, action, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn ask_about_risks(
        &mut self,
        risks: &[versions::Risk],
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_key = |risk: &versions::Risk| matches!(risk, versions::Risk::PrivateKey(_));
        let title = if risks.iter().any(is_key) {
            "Commit a private key?"
        } else {
            "Commit very large files?"
        };
        let list: Vec<_> = risks.iter().take(5).map(ToString::to_string).collect();
        let more = if risks.len() > list.len() {
            format!(", and {} more", risks.len() - list.len())
        } else {
            String::new()
        };
        let text = format!(
            "{}{more}. It stays in the history, also if you delete the file later.",
            list.join(", ")
        );
        let view = cx.entity();
        let answer: Answer = Box::new(move |window, cx| {
            view.update(cx, |this, cx| {
                this.git_after_saving(action.clone(), window, cx)
            });
        });
        choose(
            title.into(),
            text,
            vec![("Commit anyway", answer)],
            window,
            cx,
        );
    }

    /// Finds the commit of the program on the chip.
    pub(crate) fn identify_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer = move |_: &mut Self,
                           result: Result<api::ProgramOrigin, api::Failure>,
                           cx: &mut Context<Self>| {
            let view = cx.entity();
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| match result {
                        Ok(origin) => show_origin(&view, &origin, window, cx),
                        Err(failure) => {
                            let text = crate::debug::sentence(&failure.message);
                            window.push_notification(Notification::error(text), cx);
                        }
                    })
                    .ok();
            });
        };
        crate::debug::ask(&self.session, api::IdentifyProgram {}, answer, cx);
    }

    fn ask_author(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.clone();
        dialogs::ask_values(
            "Who writes the commits?",
            "Save",
            vec![
                Field::new("Name", "Shown with each commit", ""),
                Field::new("E-mail", "Everybody who gets the commits can see it", ""),
            ],
            move |values, _, cx| {
                let [name, email] = values else { return Ok(()) };
                if name.is_empty() || !email.contains('@') {
                    return Err("Write a name and an e-mail address.".into());
                }
                let action = Action::SetAuthor {
                    name: name.clone(),
                    email: email.clone(),
                };
                git.update(cx, |git, cx| git.start(action, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Asks, keeps the files in the trash, and brings back the last commit.
    pub(crate) fn discard(
        &mut self,
        changes: Vec<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changes: Vec<_> = changes
            .into_iter()
            .filter(|c| !c.conflict && !c.submodule)
            .collect();
        let Some(root) = self
            .git
            .read(cx)
            .repository()
            .map(|git| git.root().to_owned())
        else {
            return;
        };
        let title = match changes.as_slice() {
            [] => return,
            [change] if change.is_new() => format!("Delete {}?", file_name(&change.path)),
            [change] => format!("Discard the changes in {}?", file_name(&change.path)),
            all => format!("Discard the changes in {}?", count(all.len(), "file")),
        };
        let view = cx.entity();
        choose(
            title,
            "The files go back to the last commit. The present versions go to the trash, where \
             you can find them again.",
            vec![(
                "Discard",
                Box::new(move |window: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.discard_now(&root, &changes, window, cx));
                }),
            )],
            window,
            cx,
        );
    }

    fn discard_now(
        &mut self,
        root: &Path,
        changes: &[Change],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in changes.iter().map(|change| root.join(&change.path)) {
            if path.symlink_metadata().is_ok()
                && let Err(error) = files::move_to_trash(&path)
            {
                let message = format!(
                    "Nothing more was discarded. The trash refused {}: {error}",
                    file_name(&path)
                );
                window.push_notification(Notification::error(message), cx);
                self.git.update(cx, |git, cx| git.refresh(cx));
                return;
            }
            self.forget_changes(&path);
        }
        // Git does not know the names of new files.
        let staged = changes.iter().filter(|change| !change.is_new());
        let known = |change: &&Change| !change.is_new() && change.staged != Some(Kind::Added);
        let committed = changes.iter().filter(known).map(|change| {
            // Of a renamed file, only the old name is in the last commit.
            change.from.clone().unwrap_or_else(|| change.path.clone())
        });
        let action = Action::Discard {
            all: staged.flat_map(Change::paths).collect(),
            committed: committed.collect(),
        };
        self.git_do(action, cx);
    }

    /// Adds a file to `.gitignore` at the root of the repository.
    pub(crate) fn ignore(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self
            .git
            .read(cx)
            .repository()
            .map(|git| git.root().to_owned())
        else {
            return;
        };
        let file = root.join(".gitignore");
        let mut text = std::fs::read_to_string(&file).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        // These characters have a meaning of their own there.
        let name = path.to_string_lossy().replace('\\', "/");
        let escape = |c: char| {
            if "*?[\\".contains(c) {
                format!("\\{c}")
            } else {
                c.into()
            }
        };
        text.push_str(&format!(
            "/{}\n",
            name.chars().map(escape).collect::<String>()
        ));
        if let Err(error) = files::write(&file, &text) {
            let message = format!("Cannot write .gitignore: {error}");
            window.push_notification(Notification::error(message), cx);
        }
        self.refresh(window, cx);
    }

    // Branches

    pub(crate) fn switch_branch(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_after_saving(Action::Switch(target), window, cx);
    }

    pub(crate) fn new_branch(
        &mut self,
        start: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        dialogs::ask_value(
            "New branch",
            "Create and switch",
            "",
            move |name, window, cx| {
                let name = name.replace(' ', "-");
                if name.is_empty() {
                    return Err("Write a name, such as `feature/usb`.".into());
                }
                let target = Target::New {
                    name,
                    start: start.clone(),
                };
                view.update(cx, |this, cx| this.switch_branch(target, window, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn rename_branch(
        &mut self,
        old: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.clone();
        let value = old.clone();
        dialogs::ask_value(
            "Rename the branch",
            "Rename",
            &value,
            move |name, _, cx| {
                let new = name.replace(' ', "-");
                if new != old {
                    let action = Action::Rename {
                        old: old.clone(),
                        new,
                    };
                    git.update(cx, |git, cx| git.start(action, cx));
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn new_tag(&mut self, commit: String, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.clone();
        dialogs::ask_value(
            "New tag",
            "Create",
            "",
            move |name, _, cx| {
                if name.is_empty() {
                    return Err("Write a name, such as `v1.0`.".into());
                }
                let action = Action::Tag {
                    name: name.to_owned(),
                    commit: commit.clone(),
                };
                git.update(cx, |git, cx| git.start(action, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn merge_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_after_saving(Action::Merge(name), window, cx);
    }

    pub(crate) fn rebase_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.git_after_saving(Action::Rebase(name), window, cx);
    }

    /// Says how many commits exist only there.
    pub(crate) fn delete_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        let task = cx.background_executor().spawn({
            let name = name.clone();
            async move { repository.only_in(&name) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let lost = task.await;
            this.update_in(cx, |this, window, cx| {
                let text = match lost {
                    Ok(0) => "All its commits are also in another branch.".to_owned(),
                    Ok(n) => format!(
                        "{} exist only in this branch and will be lost.",
                        count(n, "commit")
                    ),
                    Err(error) => format!("Cannot tell whether commits will be lost. {error}"),
                };
                let git = this.git.clone();
                let action = Action::DeleteBranch(name.clone());
                let delete: Answer = Box::new(move |_, cx| {
                    git.update(cx, |git, cx| git.start(action.clone(), cx));
                });
                choose(
                    format!("Delete the branch {name}?"),
                    text,
                    vec![("Delete", delete)],
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn delete_remote_branch(
        &mut self,
        remote: String,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.clone();
        let title = format!("Delete {branch} on {remote}?");
        let action = Action::DeleteRemoteBranch { remote, branch };
        let delete: Answer = Box::new(move |_, cx| {
            git.update(cx, |git, cx| git.start(action.clone(), cx));
        });
        let text =
            "It disappears for everybody who uses this server. Branches on this computer stay.";
        choose(
            title,
            text,
            vec![("Delete on the server", delete)],
            window,
            cx,
        );
    }

    pub(crate) fn stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = stash_name(&self.git.read(cx).branch_name());
        self.git_after_saving(Action::Stash(name), window, cx);
    }

    pub(crate) fn drop_stash(
        &mut self,
        commit: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.clone();
        let delete: Answer = Box::new(move |_, cx| {
            let action = Action::DropStash(commit.clone());
            git.update(cx, |git, cx| git.start(action, cx));
        });
        let text = "The changes in it are lost.";
        choose(
            "Delete these changes?".into(),
            text,
            vec![("Delete", delete)],
            window,
            cx,
        );
    }

    /// Goes on with a merge or rebase after the conflicts.
    pub(crate) fn proceed(
        &mut self,
        operation: Operation,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = Some(message).filter(|message| !message.trim().is_empty());
        self.git_after_saving(Action::Proceed(operation, message), window, cx);
    }

    pub(crate) fn abort(
        &mut self,
        operation: Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.clone();
        let stop: Answer = Box::new(move |_, cx| {
            git.update(cx, |git, cx| git.start(Action::Abort(operation), cx));
        });
        let title = format!("Cancel the {}?", operation.name().to_lowercase());
        let text = "Everything goes back to how it was before. Conflicts that you have resolved \
                    are forgotten.";
        choose(title, text, vec![("Go back", stop)], window, cx);
    }

    // Servers

    pub(crate) fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.git.read(cx).snapshot().head.clone();
        if head.upstream.is_none() {
            let message = "This branch is not on a server yet. Push it first.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        self.git_after_saving(Action::Pull(Pull::FastForward), window, cx);
    }

    /// Where a push goes without a question.
    fn push_target(&self, cx: &App) -> Option<Push> {
        let snapshot = self.git.read(cx).snapshot();
        if snapshot.head.distance.is_some() {
            return Some(Push::Upstream);
        }
        let branch = snapshot.head.branch.clone()?;
        let remotes = &snapshot.remotes;
        let remote = remotes
            .iter()
            .find(|name| *name == "origin")
            .or(remotes.first())?;
        Some(Push::New {
            remote: remote.clone(),
            branch,
        })
    }

    pub(crate) fn push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.git.read(cx).snapshot().clone();
        let tell = |message: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            window.push_notification(Notification::info(message), cx);
        };
        if snapshot.head.commit.is_none() {
            return tell(
                "There is nothing to push. Commit something first.",
                window,
                cx,
            );
        }
        if snapshot.head.distance.is_some_and(|(_, theirs)| theirs > 0) {
            return tell("The server has newer commits. Pull them first.", window, cx);
        }
        match self.push_target(cx) {
            Some(target) => self.git_do(Action::Push(target), cx),
            None => match snapshot.head.branch.clone() {
                Some(branch) => self.ask_remote(branch, window, cx),
                None => tell("Create a branch for this commit first.", window, cx),
            },
        }
    }

    fn ask_remote(&mut self, branch: String, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.clone();
        dialogs::ask_values(
            "Where should the commits go?",
            "Connect and push",
            vec![Field::new(
                "Address of an empty repository",
                "For example git@github.com:name/project.git",
                "",
            )],
            move |values, _, cx| {
                let address = values.first().cloned().unwrap_or_default();
                if address.is_empty() || address.starts_with('-') {
                    return Err(
                        "Create an empty repository on your server and copy its address.".into(),
                    );
                }
                let action = Action::AddRemote {
                    address,
                    branch: branch.clone(),
                };
                git.update(cx, |git, cx| git.start(action, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Replaces the commits on the server, after a changed commit or a rebase.
    pub(crate) fn force_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.git.read(cx).snapshot().head.clone();
        let (Some(upstream), Some((_, theirs))) = (head.upstream, head.distance) else {
            return;
        };
        let git = self.git.clone();
        let replace: Answer = Box::new(move |_, cx| {
            git.update(cx, |git, cx| git.start(Action::Push(Push::Replace), cx));
        });
        let text = format!(
            "{} there will vanish for everybody. Git refuses if somebody has pushed something \
             that you have not seen yet.",
            count(theirs, "commit")
        );
        choose(
            format!("Replace {upstream} with your branch?"),
            text,
            vec![("Replace", replace)],
            window,
            cx,
        );
    }

    pub(crate) fn clone_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self
            .folder
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned);
        let parent = parent.or_else(std::env::home_dir).unwrap_or_default();
        let view = cx.entity();
        dialogs::ask_values(
            "Clone a repository",
            "Clone",
            vec![
                Field::new("Address", "https://… or git@…", ""),
                Field::new(
                    "Into this folder",
                    "An existing folder",
                    &parent.display().to_string(),
                ),
            ],
            move |values, window, cx| {
                let [address, parent] = values else {
                    return Ok(());
                };
                let name = repository_name(address).ok_or("Write the address of a repository.")?;
                let folder = PathBuf::from(parent).join(name);
                if !Path::new(parent).is_absolute() || !Path::new(parent).is_dir() {
                    return Err("Choose an existing folder.".into());
                }
                if folder.exists() {
                    return Err(format!("{} exists already.", folder.display()));
                }
                view.update(cx, |this, cx| {
                    this.clone_now(address.clone(), folder, window, cx)
                });
                Ok(())
            },
            window,
            cx,
        );
    }

    fn clone_now(
        &mut self,
        address: String,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        struct Cloning;
        let cancel = git::Cancel::default();
        let stop = cancel.clone();
        let note = Notification::info(format!("Cloning into {}", folder.display()));
        let note = note.id::<Cloning>().action(move |_, _, _| {
            let stop = stop.clone();
            Button::new("stop-clone")
                .small()
                .label("Cancel")
                .on_click(move |_, _, _| stop.now())
        });
        window.push_notification(note, cx);
        let (asker, questions) = super::sign_in::asker().unzip();
        let task = cx.background_executor().spawn({
            let folder = folder.clone();
            async move { git::clone(&address, &folder, &cancel, asker.as_ref()) }
        });
        let asking = questions.map(|mut questions| {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(asked) = questions.recv().await {
                    this.update_in(cx, |this, window, cx| this.git_asked(&asked, window, cx))
                        .ok();
                }
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(asking);
            this.update_in(cx, |this, window, cx| {
                window.remove_notification::<Cloning>(cx);
                this.close_git_question(window, cx);
                match result {
                    Ok(()) => this.switch_folder(folder, window, cx),
                    Err(Error::Cancelled) => {}
                    Err(error) => {
                        let text = error.to_string();
                        let hint = hint(&Action::Fetch, &text).map(|h| format!("{h}\n\n"));
                        let note =
                            Notification::error(format!("{}{text}", hint.unwrap_or_default()));
                        let note = note.title("The repository was not cloned").autohide(false);
                        window.push_notification(note, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    // Tabs

    /// The changes of a file since the last commit, or its conflict.
    pub(crate) fn show_change(
        &mut self,
        change: &Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.conflict {
            let view = cx.entity().downgrade();
            let (git, path) = (self.git.clone(), change.path.clone());
            let conflict = cx.new(|cx| Conflict::new(path, git, view, cx));
            self.show_sheet(Sheet::Conflict(conflict), window, cx);
        } else {
            self.compare(Subject::Working(change.path.clone()), window, cx);
        }
    }

    pub(crate) fn compare(
        &mut self,
        subject: Subject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let text = match &subject {
            Subject::Working(path) => self.unsaved_text(path, cx),
            Subject::Commit { .. } => None,
        };
        let git = self.git.clone();
        let compare = cx.new(|cx| Compare::new(subject, text, git, view, window, cx));
        self.show_sheet(Sheet::Compare(compare), window, cx);
    }

    /// The text of the editor, if the file is open. The path starts at the
    /// root of the repository.
    pub(crate) fn unsaved_text(&self, path: &Path, cx: &App) -> Option<String> {
        let path = self.git.read(cx).repository()?.root().join(path);
        let document = self.documents.iter().find(|document| document.is(&path))?;
        Some(document.editor.read(cx).value().to_string())
    }

    pub(crate) fn show_history(
        &mut self,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = file.and_then(|path| self.git.read(cx).inside(&path));
        let view = cx.entity().downgrade();
        let git = self.git.clone();
        let history = cx.new(|cx| History::new(file, git, view, window, cx));
        self.show_sheet(Sheet::History(history), window, cx);
    }

    pub(crate) fn show_branch_history(
        &mut self,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_history(None, window, cx);
        if let Some(Sheet::History(history)) = self.sheet.and_then(|index| self.sheets.get(index)) {
            history.update(cx, |history, cx| {
                history.show(git::Scope::Branch(branch), cx)
            });
        }
    }

    /// Opens the file at a line that is counted from 0.
    pub(crate) fn open_changed_file(
        &mut self,
        path: &Path,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = self
            .git
            .read(cx)
            .repository()
            .map(|git| git.root().join(path))
        {
            self.open_at(root, Position::new(line as u32, 0), 0, window, cx);
        }
    }

    /// Who wrote the line with the cursor.
    pub(crate) fn who_wrote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.front() else { return };
        let git = self.git.read(cx);
        let (Some(repository), Some(path)) =
            (git.repository().cloned(), git.inside(&document.path()))
        else {
            let message = "This file is in no repository.";
            window.push_notification(Notification::info(message), cx);
            return;
        };
        let editor = document.editor.read(cx);
        let (text, line) = (
            editor.value().to_string(),
            editor.cursor_position().line as usize,
        );
        let task = cx
            .background_executor()
            .spawn(async move { repository.origin(&path, &text, line) });
        cx.spawn_in(window, async move |this, cx| {
            let origin = task.await;
            this.update_in(cx, |_, window, cx| {
                let note = match origin {
                    Ok(origin) if origin.commit.is_some() => {
                        let when = super::ago(origin.time, super::now());
                        Notification::info(format!("{}, {when}", origin.author))
                            .title(origin.subject)
                    }
                    Ok(_) => Notification::info("This line is not in a commit yet."),
                    Err(error) => Notification::error(error.to_string()),
                };
                window.push_notification(note, cx);
            })
            .ok();
        })
        .detach();
    }
}

/// What was found out about the program on the chip.
fn show_origin(
    view: &Entity<Workbench>,
    origin: &api::ProgramOrigin,
    window: &mut Window,
    cx: &mut App,
) {
    let mut text = versions::describe_chip(origin);
    if !origin.changed.is_empty() {
        let names: Vec<_> = origin.changed.iter().take(5).cloned().collect();
        let more = origin.number_changed - names.len();
        text.push_str(&format!("\nChanged: {}", names.join(", ")));
        if more > 0 {
            text.push_str(&format!(" and {more} more"));
        }
    }
    if let Some(time) = origin.built {
        let time = versions::ago(time, versions::now()).to_lowercase();
        text.push_str(&format!("\nCompiled {time}."));
    }
    let view = view.clone();
    let has_history = origin
        .commit
        .as_ref()
        .is_some_and(|c| !c.subject.is_empty());
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let view = view.clone();
        let history = Button::new("origin-history")
            .label("Show history")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                view.update(cx, |this, cx| this.show_history(None, window, cx));
            });
        let close = Button::new("origin-close").primary().label("Close");
        let close = close.on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .title("Program on the chip")
            .description(text.clone())
            .footer(
                DialogFooter::new()
                    .children(has_history.then_some(history))
                    .child(close),
            )
    });
}

type Answer = Box<dyn Fn(&mut Window, &mut App)>;

/// A question whose answers say what they do. The last one is the main one.
fn choose(
    title: String,
    text: impl Into<SharedString>,
    answers: Vec<(&'static str, Answer)>,
    window: &mut Window,
    cx: &mut App,
) {
    let (text, answers) = (text.into(), std::rc::Rc::new(answers));
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let last = answers.len() - 1;
        let buttons = (0..answers.len()).map(|index| {
            let all = answers.clone();
            let button = Button::new(("answer", index)).label(answers[index].0);
            let button = if index == last {
                button.primary()
            } else {
                button
            };
            button.on_click(move |_, window, cx| {
                window.close_dialog(cx);
                (all[index].1)(window, cx);
            })
        });
        let cancel = Button::new("cancel").ghost().label("Cancel");
        let cancel = cancel.on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .title(title.clone())
            .description(text.clone())
            .footer(DialogFooter::new().child(cancel).children(buttons))
    });
}

/// The next step for frequent problems. Only for advice: nothing depends on it.
fn hint(action: &Action, text: &str) -> Option<&'static str> {
    let has = |parts: &[&str]| parts.iter().any(|part| text.contains(part));
    if has(&["Authentication failed"]) {
        return Some(
            "The server does not accept this name or password. Most servers want an access token \
             instead of your password. Create one on its website.",
        );
    }
    if has(&["could not read Username", "terminal prompts disabled"]) {
        return Some("The server wants to know who you are. Try again and sign in.");
    }
    if has(&["REMOTE HOST IDENTIFICATION HAS CHANGED"]) {
        return Some(
            "This server has another key than the last time. It was set up again, or somebody \
             pretends to be it. Ask its owner before you go on.",
        );
    }
    if has(&["Permission denied (publickey"]) {
        return Some(
            "The server does not know your SSH key. Add the public key of this computer to your \
             account there.",
        );
    }
    if has(&[
        "Could not resolve host",
        "unable to access",
        "Connection timed out",
    ]) {
        return Some("Look at your network connection and the address of the server.");
    }
    if matches!(
        action,
        Action::Push(_) | Action::Commit { push: Some(_), .. }
    ) && has(&["fetch first", "non-fast-forward"])
    {
        return Some("The server has newer commits. Pull them, and then push again.");
    }
    None
}

/// `project` of `git@server:name/project.git`.
fn repository_name(address: &str) -> Option<String> {
    let address = address.trim().trim_end_matches('/');
    let name = address.rsplit(['/', ':', '\\']).next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    let good = !name.starts_with(['-', '.']) && dialogs::valid_name(name).is_ok();
    (good && !address.starts_with('-') && address != name).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::repository_name;

    #[test]
    fn folders_get_the_name_of_the_repository() {
        for (address, name) in [
            ("git@github.com:me/motor.git", Some("motor")),
            ("https://example.com/a/motor/", Some("motor")),
            ("/srv/git/motor.git", Some("motor")),
            ("server:motor", Some("motor")),
            ("https://example.com/..", None),
            ("--upload-pack=x/y", None),
            ("motor", None),
            ("", None),
        ] {
            assert_eq!(repository_name(address).as_deref(), name, "{address}");
        }
    }
}
