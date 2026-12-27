//! The version of Zephyr that builds a project: choose one that is installed,
//! or install another one.

use crate::busy::{busy, working};
use std::{
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use client::sdk::{self, Versions};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        progress::Progress,
        v_flex,
    },
    *,
};

use super::{
    controls::{muted, row},
    versions::{Pick, copy_label, versions_menu},
};
use crate::{
    project_file::ProjectFile,
    question::{self, Tone},
};

struct Installing {
    /// Such as `ncs-3.4.3`.
    id: String,
    bytes: AtomicU64,
    is_cancelled: AtomicBool,
}

/// Only one is installed at a time, and it goes on when the settings close.
struct Shared(Entity<Sdks>);

impl Global for Shared {}

pub struct Sdks {
    project: Entity<ProjectFile>,
    folder: Option<PathBuf>,
    versions: Option<Versions>,
    installing: Option<Arc<Installing>>,
    problem: Option<String>,
}

/// The versions for this project.
pub fn view(project: &Entity<ProjectFile>, cx: &mut App) -> Entity<Sdks> {
    if !cx.has_global::<Shared>() {
        let project = project.clone();
        let view = cx.new(|_| Sdks {
            project,
            folder: None,
            versions: None,
            installing: None,
            problem: None,
        });
        cx.set_global(Shared(view));
    }
    let view = cx.global::<Shared>().0.clone();
    view.update(cx, |this, cx| {
        this.project = project.clone();
        this.problem = None;
        this.look(cx);
    });
    view
}

impl Sdks {
    /// The project asks for a version that is not installed.
    pub fn misses_version(&self) -> bool {
        let advice = self.versions.as_ref().and_then(advice);
        matches!(advice, Some(Advice::Missing(_)))
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.folder = self.project.read(cx).folder().map(Into::into);
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let wanted = folder.clone();
        let looking = cx.background_spawn(async move { sdk::versions(&folder) });
        cx.spawn(async move |this, cx| {
            let versions = looking.await;
            this.update(cx, |this, cx| {
                // Another project can be open by now.
                if this.folder.as_ref() == Some(&wanted) {
                    this.versions = Some(versions);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        self.project.update(cx, |file, cx| {
            file.change(|project| project.build.zephyr = id.into(), cx);
        });
        self.look(cx);
        cx.notify();
    }

    fn install(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.installing.is_some() {
            return;
        }
        let installing = Arc::new(Installing {
            id: id.into(),
            bytes: AtomicU64::new(0),
            is_cancelled: AtomicBool::new(false),
        });
        self.installing = Some(installing.clone());
        self.problem = None;
        let (state, target) = (installing.clone(), self.folder.clone());
        let project = target.clone();
        let work = cx.background_spawn(async move {
            let progress = |bytes| {
                state.bytes.store(bytes, Ordering::Relaxed);
                !state.is_cancelled.load(Ordering::Relaxed)
            };
            match project {
                Some(folder) => tools::install_project_sdk(&folder, &state.id, progress),
                None => tools::install_sdk(&state.id, progress),
            }
        });
        let drawing = cx.spawn(async move |this, cx| {
            loop {
                let timer = cx.background_executor().timer(Duration::from_millis(200));
                timer.await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            drop(drawing);
            this.update(cx, |this, cx| {
                this.installing = None;
                match result {
                    // It was installed for this project, not for the next one.
                    Ok(_) if this.folder == target => {
                        this.choose(&installing.id, cx);
                    }
                    Ok(_) => this.look(cx),
                    Err(_) if installing.is_cancelled.load(Ordering::Relaxed) => {}
                    Err(why) => this.problem = Some(why.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn menu(&self, versions: &Versions, cx: &Context<Self>) -> impl IntoElement + use<> {
        let label = match (&versions.wanted, &versions.used) {
            (Some(id), _) => tools::zephyr_name(id),
            (None, Some(used)) => format!("Automatic: {}", used.name),
            (None, None) => "Choose".into(),
        };
        let (view, versions) = (cx.entity(), versions.clone());
        let can_install = self.installing.is_none();
        Button::new("zephyr-version")
            .small()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| {
                let choose = |id: String| {
                    let view = view.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        view.update(cx, |this, cx| this.choose(&id, cx));
                    }
                };
                let automatic = PopupMenuItem::new("Automatic")
                    .checked(versions.wanted.is_none())
                    .on_click(choose(String::new()));
                let mut menu = menu.item(automatic).item(PopupMenuItem::separator());
                for one in &versions.installed {
                    let label = copy_label(&one.name, &one.folder, &one.folder);
                    let item = PopupMenuItem::new(label)
                        .checked(versions.wanted.as_ref() == Some(&one.id))
                        .on_click(choose(one.id.clone()));
                    menu = menu.item(item);
                }
                if !can_install || versions.available.is_empty() {
                    return menu;
                }
                let view = view.clone();
                let pick: Pick = Rc::new(move |id, cx| {
                    view.update(cx, |this, cx| this.install(id, cx));
                });
                menu = menu
                    .item(PopupMenuItem::separator())
                    .label(format!("Install, {} each", tools::SDK_ON_DISK));
                versions_menu(menu, &versions.available, &pick, window, cx)
            })
    }

    /// What the user should do about the version, if anything.
    fn advice(&self, versions: &Versions, cx: &Context<Self>) -> Option<AnyElement> {
        let (id, headline, detail) = match advice(versions)? {
            Advice::Missing(id) => (
                id,
                format!("{} is not installed", tools::zephyr_name(id)),
                "The project asks for this version. Install it, or choose another one above.",
            ),
            Advice::Named(id) => (
                id,
                format!("This project was made with {}", tools::zephyr_name(id)),
                "Its files name this version. A newer one may need changes in the program.",
            ),
        };
        let is_there = versions.installed.iter().any(|one| one.id == *id);
        let label = match (is_there, sdk::installable(id)) {
            (true, _) => Some("Use this version".to_owned()),
            (false, true) => Some(format!("Install ({} on the disk)", tools::SDK_ON_DISK)),
            (false, false) => None,
        };
        let id = id.to_owned();
        let button = label.map(|label| {
            let button = Button::new("wanted-zephyr").small().primary().label(label);
            h_flex().child(
                button.on_click(cx.listener(move |this, _, _, cx| match is_there {
                    true => this.choose(&id, cx),
                    false => this.install(&id, cx),
                })),
            )
        });
        let note = question::note(Tone::Warning, headline, detail, cx);
        Some(
            v_flex()
                .gap_2()
                .child(note)
                .children(button)
                .into_any_element(),
        )
    }
}

#[derive(Debug, PartialEq)]
enum Advice<'a> {
    Missing(&'a str),
    Named(&'a str),
}

/// A version that the user chose is never questioned.
fn advice(versions: &Versions) -> Option<Advice<'_>> {
    match (&versions.wanted, &versions.used, &versions.named) {
        (Some(wanted), None, _) => Some(Advice::Missing(wanted)),
        (None, used, Some(named)) => {
            let is_used = used.as_ref().is_some_and(|used| used.id == *named);
            (!is_used).then_some(Advice::Named(named))
        }
        _ => None,
    }
}

fn progress(installing: &Arc<Installing>, cx: &App) -> Div {
    let bytes = installing.bytes.load(Ordering::Relaxed);
    let percent = (bytes as f32 * 100. / tools::SDK_SIZE as f32).min(100.);
    let cancel = installing.clone();
    let about = format!("Installing {}", tools::zephyr_name(&installing.id));
    v_flex()
        .gap_1()
        .child(working(about).text_sm())
        .child(
            h_flex()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .child(Progress::new("sdk-progress").value(percent)),
                )
                .child(muted(format!("{percent:.0}%"), cx))
                .child(
                    Button::new("cancel-sdk")
                        .ghost()
                        .xsmall()
                        .label("Cancel")
                        .on_click(move |_, _, _| {
                            cancel.is_cancelled.store(true, Ordering::Relaxed)
                        }),
                ),
        )
        .child(muted(
            "It takes some minutes. You can close the settings and go on working.",
            cx,
        ))
}

impl Render for Sdks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(versions) = &self.versions else {
            return v_flex().child(busy("Looking for versions of Zephyr", cx));
        };
        let danger = cx.theme().danger;
        let problem = self.problem.clone();
        let problem = problem.map(|why| div().text_xs().text_color(danger).child(why));
        let about = "It builds this project. Another version builds it again from the beginning.";
        let below = match &self.installing {
            Some(installing) => Some(progress(installing, cx).into_any_element()),
            None => self.advice(versions, cx),
        };
        v_flex()
            .gap_2()
            .child(row(
                "Version of Zephyr",
                Some(about),
                self.menu(versions, cx),
                cx,
            ))
            .children(below)
            .children(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::{Advice, Versions, advice};

    #[test]
    fn asks_only_about_a_version_that_nobody_chose() {
        let mut versions = Versions {
            named: Some("ncs-2.9.1".into()),
            ..Versions::default()
        };
        assert_eq!(advice(&versions), Some(Advice::Named("ncs-2.9.1")));
        versions.used = Some(tools::ZephyrInstallation {
            id: "zephyr-4.5.1".into(),
            name: String::new(),
            zephyr: None,
            folder: "/zephyr".into(),
        });
        assert_eq!(advice(&versions), Some(Advice::Named("ncs-2.9.1")));
        versions.wanted = Some("zephyr-4.5.1".into());
        assert_eq!(advice(&versions), None);
        versions.used = None;
        assert_eq!(advice(&versions), Some(Advice::Missing("zephyr-4.5.1")));
    }
}
