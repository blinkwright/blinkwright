//! The menu of the current branch.

use git::Branch;
use gpui_kit::{
    assets::IconName,
    component::menu::{PopupMenu, PopupMenuItem},
    *,
};

use super::{Action, Target, icon};
use crate::workbench::Workbench;

/// More branches are in the history.
const SHOWN: usize = 10;

/// An entry that does something with the workbench after the menu is closed.
pub fn entry(
    label: impl Into<SharedString>,
    symbol: IconName,
    view: &Entity<Workbench>,
    run: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
) -> PopupMenuItem {
    let (view, run) = (view.clone(), std::rc::Rc::new(run));
    PopupMenuItem::new(label)
        .icon(icon(symbol))
        .on_click(move |_, window, cx| {
            let (view, run) = (view.clone(), run.clone());
            // After the menu has given the focus back.
            window.defer(cx, move |window, cx| {
                view.update(cx, |this, cx| run(this, window, cx))
            });
        })
}

pub fn branch_menu(
    menu: PopupMenu,
    view: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let git = view.read(cx).git.read(cx);
    let (snapshot, branches) = (git.snapshot().clone(), git.branches().clone());
    let stashes = git.stashes().clone();
    let current = git.branch_name();
    let (ours, theirs) = snapshot.head.distance.unwrap_or_default();
    let number = |n: usize| {
        if n == 0 {
            String::new()
        } else {
            format!("  ({n})")
        }
    };
    let mut menu = menu
        .min_w(px(260.))
        .max_h(px(620.))
        .scrollable(true)
        .item(entry(
            "Commit…",
            IconName::GitCommitHorizontal,
            view,
            |this, _, cx| this.show_git(cx),
        ))
        .item(entry(
            format!("Pull{}", number(theirs)),
            IconName::ArrowDownToLine,
            view,
            Workbench::pull,
        ))
        .item(entry(
            format!("Push{}", number(ours)),
            IconName::ArrowUpFromLine,
            view,
            Workbench::push,
        ));
    if ours > 0 && theirs > 0 && !is_main(&current) {
        menu = menu.item(entry(
            "Replace on the server…",
            IconName::CloudUpload,
            view,
            Workbench::force_push,
        ));
    }
    menu = menu
        .item(PopupMenuItem::separator())
        .item(entry(
            "New branch…",
            IconName::GitBranchPlus,
            view,
            |this, window, cx| {
                this.new_branch(None, window, cx);
            },
        ))
        .item(entry(
            "History",
            IconName::GitGraph,
            view,
            |this, window, cx| {
                this.show_history(None, window, cx);
            },
        ));
    if !snapshot.changes.is_empty() {
        menu = menu.item(entry(
            "Put changes aside",
            IconName::Archive,
            view,
            Workbench::stash,
        ));
    }
    if !stashes.is_empty() {
        menu = menu
            .item(PopupMenuItem::separator())
            .item(PopupMenuItem::label("Put aside"));
        for stash in stashes.iter().take(5) {
            let (back, gone) = (stash.commit.clone(), stash.commit.clone());
            let title = stash
                .subject
                .split_once(": ")
                .map_or(stash.subject.as_str(), |(_, name)| name);
            let view = view.clone();
            let symbol = Some(icon(IconName::Archive));
            menu =
                menu.submenu_with_icon(symbol, title.to_owned(), window, cx, move |menu, _, _| {
                    let (back, gone) = (back.clone(), gone.clone());
                    menu.item(entry(
                        "Bring back",
                        IconName::ArchiveRestore,
                        &view,
                        move |this, _, cx| {
                            this.git_do(Action::Unstash(back.clone()), cx);
                        },
                    ))
                    .item(entry(
                        "Delete…",
                        IconName::Trash,
                        &view,
                        move |this, window, cx| {
                            this.drop_stash(gone.clone(), window, cx);
                        },
                    ))
                });
        }
    }
    let here: Vec<_> = branches
        .iter()
        .filter(|b| !b.is_remote() && !b.is_tag())
        .collect();
    // Those that are here already need no second entry.
    let known = |remote: &&Branch| {
        !here
            .iter()
            .any(|b| b.upstream.as_ref() == Some(&remote.name))
    };
    let there: Vec<_> = branches
        .iter()
        .filter(|b| b.is_remote())
        .filter(known)
        .collect();
    for (title, list) in [("On this computer", &here), ("Only on the server", &there)] {
        if list.is_empty() {
            continue;
        }
        menu = menu
            .item(PopupMenuItem::separator())
            .item(PopupMenuItem::label(title));
        for branch in list.iter().take(SHOWN) {
            let symbol = if branch.is_remote() {
                IconName::Cloud
            } else if branch.current {
                IconName::Check
            } else {
                IconName::GitBranch
            };
            let (view, branch, current) = (view.clone(), (*branch).clone(), current.clone());
            let remotes = snapshot.remotes.clone();
            let name = branch.name.clone();
            menu =
                menu.submenu_with_icon(Some(icon(symbol)), name, window, cx, move |menu, _, _| {
                    branch_actions(menu, &branch, &current, &remotes, &view)
                });
        }
        if list.len() > SHOWN {
            let label = format!("All {}…", list.len());
            menu = menu.item(entry(
                label,
                IconName::Ellipsis,
                view,
                |this, window, cx| {
                    this.show_history(None, window, cx);
                },
            ));
        }
    }
    menu
}

pub fn is_main(branch: &str) -> bool {
    matches!(branch, "main" | "master")
}

/// What can be done with one branch.
pub fn branch_actions(
    menu: PopupMenu,
    branch: &Branch,
    current: &str,
    remotes: &[String],
    view: &Entity<Workbench>,
) -> PopupMenu {
    let name = branch.name.clone();
    if branch.current {
        return menu.item(entry(
            "Rename…",
            IconName::Pencil,
            view,
            move |this, window, cx| {
                this.rename_branch(name.clone(), window, cx);
            },
        ));
    }
    let short = branch.without_remote(remotes).to_owned();
    let target = if branch.is_remote() {
        Target::Remote {
            name: short.clone(),
            remote: name.clone(),
        }
    } else if branch.is_tag() {
        Target::Commit(branch.commit.clone())
    } else {
        Target::Branch(name.clone())
    };
    let label = if branch.is_remote() {
        "Switch to it here"
    } else {
        "Switch to it"
    };
    let (merged, onto, renamed, deleted) = (name.clone(), name.clone(), name.clone(), name.clone());
    let menu = menu
        .item(entry(
            label,
            IconName::ArrowRightLeft,
            view,
            move |this, window, cx| {
                this.switch_branch(target.clone(), window, cx);
            },
        ))
        .item(entry("Show its history", IconName::GitGraph, view, {
            let full = branch.full.clone();
            move |this, window, cx| this.show_branch_history(full.clone(), window, cx)
        }))
        .item(PopupMenuItem::separator())
        .item(entry(
            format!("Merge into {current}"),
            IconName::GitMerge,
            view,
            move |this, window, cx| {
                this.merge_branch(merged.clone(), window, cx);
            },
        ))
        .item(entry(
            format!("Rebase {current} onto it"),
            IconName::GitPullRequestArrow,
            view,
            move |this, window, cx| {
                this.rebase_branch(onto.clone(), window, cx);
            },
        ));
    if branch.is_tag() {
        return menu;
    }
    let menu = menu.item(PopupMenuItem::separator());
    if branch.is_remote() {
        let remote = name
            .strip_suffix(&short)
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned();
        if is_main(&short) || remote.is_empty() {
            return menu;
        }
        return menu.item(entry(
            "Delete on the server…",
            IconName::Trash,
            view,
            move |this, window, cx| {
                this.delete_remote_branch(remote.clone(), short.clone(), window, cx);
            },
        ));
    }
    menu.item(entry(
        "Rename…",
        IconName::Pencil,
        view,
        move |this, window, cx| {
            this.rename_branch(renamed.clone(), window, cx);
        },
    ))
    .item(entry(
        "Delete…",
        IconName::Trash,
        view,
        move |this, window, cx| {
            this.delete_branch(deleted.clone(), window, cx);
        },
    ))
}
