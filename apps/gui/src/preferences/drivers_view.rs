//! The version of ST's drivers in a project: which one it has, which ones ST has
//! published, and the way to another one.

use crate::busy::busy;
use std::path::PathBuf;

use client::drivers::{self, Drivers, Own, Versions};
use gpui_kit::{
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::controls::{heading, muted, option};
use crate::question::{self, Answer, Question, Tone};

/// Asked already. The workbench does it, because the settings are closed then.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = blinkwright, no_json)]
pub struct ChangeDrivers(pub String);

pub struct DriversView {
    folder: PathBuf,
    drivers: Drivers,
    own: Own,
    /// `None` while GitHub is asked.
    versions: Option<Result<Versions, String>>,
}

impl DriversView {
    pub fn new(folder: PathBuf, drivers: Drivers, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            folder,
            drivers,
            own: Own::Unknown,
            versions: None,
        };
        // Tests ask nobody outside.
        if !cfg!(test) {
            this.look(cx);
        }
        this
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.versions = None;
        let (folder, own) = (self.folder.clone(), self.drivers.clone());
        let looking = cx.background_spawn(async move {
            let changes = drivers::own_changes(&folder, &own);
            (changes, drivers::versions(&folder))
        });
        cx.spawn(async move |this, cx| {
            let (own, versions) = looking.await;
            this.update(cx, |this, cx| this.show(own, versions, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn show(&mut self, own: Own, versions: Result<Versions, String>, cx: &mut Context<Self>) {
        self.own = own;
        self.versions = Some(versions);
        cx.notify();
    }

    /// What the user has to know before the change.
    pub fn question(&self, version: &str, is_newer: bool) -> Question {
        let old = &self.drivers.version;
        let meaning = match is_newer {
            true => "A newer version",
            false => "An older version",
        };
        let question = Question::new("Change the version of ST's drivers?")
            .change(self.drivers.name(), old, version, meaning)
            .note(
                Tone::Warning,
                "Your program can behave differently",
                "Test it on the board after the change.",
            );
        let kept =
            format!("The old folder stays as Drivers-{old}. Bring your changes over from it.");
        match &self.own {
            Own::None => question.note(
                Tone::Safe,
                "You can go back at any time",
                format!("Choose {old} here again."),
            ),
            Own::Files(files) => question
                .note(Tone::Warning, "You have changed files of the drivers", kept)
                .names(files.iter().cloned()),
            Own::Unknown => question.note(
                Tone::Safe,
                "Your changes of the drivers are kept, if there are some",
                format!("The old folder stays as Drivers-{old}."),
            ),
        }
    }

    pub fn ask(&self, version: &str, window: &mut Window, cx: &mut App) {
        let all = self.versions.as_ref().and_then(|all| all.as_ref().ok());
        let place = |version: &str| all?.versions.iter().position(|one| one == version);
        // The newest one comes first.
        let is_newer = place(version) < place(&self.drivers.version);
        let action = ChangeDrivers(version.to_owned());
        let answer: Answer = Box::new(move |window, cx| {
            window.close_all_dialogs(cx);
            let action = action.clone();
            window.defer(cx, move |window, cx| {
                window.dispatch_action(Box::new(action), cx);
            });
        });
        let question = self.question(version, is_newer);
        question.ask(vec![("Change and build", answer)], window, cx);
    }

    fn list(&self, all: &Versions, cx: &Context<Self>) -> Div {
        let news = match all.newer() {
            _ if all.problem.is_some() => question::note(
                Tone::Warning,
                "Newer versions can be missing here",
                all.problem.clone().unwrap_or_default(),
                cx,
            ),
            None => question::note(Tone::Good, "This is the newest version", "", cx),
            Some(newer) => question::note(
                Tone::Info,
                format!("ST has published {newer}"),
                "You need it only for something that is new or corrected in it.",
                cx,
            ),
        };
        let buttons = all.newer().map(|newer| {
            let (version, notes) = (newer.to_owned(), self.drivers.notes(newer));
            h_flex()
                .gap_2()
                .child(
                    Button::new("newest-drivers")
                        .debug_selector(|| "newest-drivers".into())
                        .label(format!("Change to {newer}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ask(&version, window, cx);
                        })),
                )
                .child(
                    Button::new("notes-of-drivers")
                        .ghost()
                        .label("What is new")
                        .on_click(move |_, _, cx| cx.open_url(&notes)),
                )
        });
        let versions = all.versions.iter().enumerate().map(|(index, version)| {
            let (view, wanted) = (cx.entity(), version.clone());
            let is_own = *version == self.drivers.version;
            option(
                ("drivers", index),
                version.clone(),
                is_own.then(|| "In this project".into()),
                is_own,
                move |window, cx| {
                    if !is_own {
                        view.update(cx, |this, cx| this.ask(&wanted, window, cx));
                    }
                },
                cx,
            )
        });
        v_flex()
            .gap_3()
            .child(news)
            .children(buttons)
            .child(heading("All versions", cx))
            .child(v_flex().children(versions))
    }
}

impl Render for DriversView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = &self.drivers;
        let below = match &self.versions {
            None => busy("Asking GitHub for the versions of ST", cx),
            Some(Ok(all)) => self.list(all, cx),
            Some(Err(why)) => v_flex()
                .gap_3()
                .child(question::note(
                    Tone::Warning,
                    "The list of versions did not arrive",
                    why.clone(),
                    cx,
                ))
                .child(
                    h_flex().child(
                        Button::new("ask-again")
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
                    ),
                ),
        };
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} {}", own.name(), own.version)),
                    )
                    .child(muted(
                        format!("In the folder Drivers, for the {}", own.device),
                        cx,
                    )),
            )
            .when(!own.has_all, |page| {
                let (what, help) = client::drivers::ONLY_PINS;
                page.child(question::note(Tone::Info, what, help, cx))
            })
            .child(below)
    }
}
