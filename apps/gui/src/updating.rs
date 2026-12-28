//! Tells about newer versions of Blinkwright, and installs them if the user
//! wants it.

use crate::busy::hourglass;
use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::{Notification, NotificationType},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::Updates as Choice;
use updates::{ASKS_FOR_PASSWORD, ByHand, News, Release, VERSION};

use crate::{
    RestartToUpdate,
    preferences::{
        self,
        controls::{choice, muted, row},
    },
    question::{Tone, error_note, note},
    windows,
};

/// The window opens first.
const AFTER_START: Duration = Duration::from_secs(3);
const PROGRESS: Duration = Duration::from_millis(200);

#[derive(Clone, Debug)]
pub(crate) enum Step {
    Unknown,
    Looking,
    Newest,
    /// With the reason if the user has to install it.
    Found(Release, Option<ByHand>),
    /// Bytes so far.
    Loading(Release, u64),
    Ready(String),
    Failed(String),
}

pub(crate) struct Updating {
    pub(crate) step: Step,
    /// The windows close for an update.
    restart: Option<Restart>,
}

/// What opens again after an update.
struct Restart {
    folder: Option<PathBuf>,
    /// The projects of the other windows.
    others: Vec<PathBuf>,
}

impl Global for Updating {}

/// Keeps one message about updates, and replaces the one before.
struct About;

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Updating {
        step: Step::Unknown,
        restart: None,
    });
}

pub(crate) fn set(step: Step, cx: &mut App) {
    cx.update_global::<Updating, _>(|this, _| this.step = step);
}

/// Tells the news, looks for a new version after the start, and then once a day.
pub(crate) fn start(news: Option<News>, cx: &mut App) {
    // Who quits at once has seen that this version works, too.
    cx.on_app_quit(|_| {
        updates::opened();
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        // Not before the window is complete, or there is no place for it.
        if let Some(news) = news {
            in_front(cx, |window, cx| tell_news(news, window, cx));
        }
        cx.background_executor().timer(AFTER_START).await;
        // Now this version has shown that it works.
        updates::opened();
        loop {
            in_front(cx, look_by_itself);
            cx.background_executor().timer(updates::PAUSE).await;
        }
    })
    .detach();
}

/// Updates belong to the program. The window that began one can be closed.
fn in_front(cx: &mut AsyncApp, what: impl FnOnce(&mut Window, &mut App)) {
    cx.update(|cx| {
        if let Some(window) = windows::front(cx) {
            window.update(cx, |_, window, cx| what(window, cx)).ok();
        }
    });
}

fn tell_news(news: News, window: &mut Window, cx: &mut App) {
    let message = match news {
        News::Updated(notes) => {
            let message = message(
                NotificationType::Success,
                format!("Blinkwright is now version {VERSION}"),
                "The update is installed.",
                move |_| vec![notes.clone().map(what_is_new)],
            );
            message.autohide(true)
        }
        News::Returned(version) => Notification::warning(format!(
            "Version {version} did not start on this computer, so version {VERSION} is back. \
             Your settings and projects did not change."
        ))
        .autohide(false),
        News::Postponed(version, why) => {
            let next = match ASKS_FOR_PASSWORD {
                true => "Install it in Settings → Updates.",
                false => "It is tried again at the next start.",
            };
            Notification::info(format!(
                "Version {version} is not installed yet. {why}. {next}"
            ))
        }
    };
    window.push_notification(message, cx);
}

fn look_by_itself(window: &mut Window, cx: &mut App) {
    let wanted = preferences::get(cx).updates;
    let is_free = matches!(
        cx.global::<Updating>().step,
        Step::Unknown | Step::Newest | Step::Failed(_)
    );
    if wanted == Choice::Off || !is_free {
        return;
    }
    if let Some(version) = updates::ready() {
        set(Step::Ready(version.clone()), cx);
        return tell_ready(version, window, cx);
    }
    // Without a network, nobody has to know that it failed.
    look_with(updates::check_by_itself, cx, move |found, window, cx| {
        let Ok(Some((release, by_hand))) = found else {
            return;
        };
        if wanted == Choice::Automatic && by_hand.is_none() {
            load(release, cx);
        } else {
            tell_found(release, by_hand, window, cx);
        }
    });
}

/// The user asks. The page of the settings shows the answer.
pub(crate) fn look(cx: &mut App) {
    let step = &cx.global::<Updating>().step;
    if matches!(step, Step::Looking | Step::Loading(..) | Step::Ready(_)) {
        return;
    }
    set(Step::Looking, cx);
    look_with(updates::check, cx, |found, _, cx| {
        let step = match found {
            Ok(Some((release, by_hand))) => Step::Found(release, by_hand),
            Ok(None) => Step::Newest,
            Err(why) => Step::Failed(why),
        };
        set(step, cx);
    });
}

type Found = Result<Option<(Release, Option<ByHand>)>, String>;

fn look_with(
    check: fn() -> Result<Option<Release>, String>,
    cx: &mut App,
    done: impl FnOnce(Found, &mut Window, &mut App) + 'static,
) {
    let work = cx.background_executor().spawn(async move {
        let release = check()?;
        Ok(release.map(|release| (release, updates::place().err())))
    });
    cx.spawn(async move |cx| {
        let found = work.await;
        in_front(cx, |window, cx| done(found, window, cx));
    })
    .detach();
}

pub(crate) fn tell_found(
    release: Release,
    by_hand: Option<ByHand>,
    window: &mut Window,
    cx: &mut App,
) {
    set(Step::Found(release.clone(), by_hand), cx);
    let text = match by_hand {
        None => format!("You have {VERSION}. You can go on while it downloads."),
        Some(_) => format!("You have {VERSION}."),
    };
    let title = format!("Blinkwright {} is available", release.version);
    let message = message(NotificationType::Info, title, text, move |_| {
        let skipped = release.clone();
        let skip = Button::new("skip-version")
            .ghost()
            .label("Skip this version")
            .on_click(move |_, window, cx| {
                updates::skip(&skipped);
                window.remove_notification::<About>(cx);
            });
        vec![
            Some(what_is_new(release.notes.clone())),
            Some(skip),
            Some(get(&release, by_hand)),
        ]
    });
    window.push_notification(message, cx);
}

pub(crate) fn tell_ready(version: String, window: &mut Window, cx: &mut App) {
    let title = format!("Blinkwright {version} is ready");
    let text = match ASKS_FOR_PASSWORD {
        true => "Restart now, or go on. Linux asks for your password to install it.",
        false => "Restart now, or go on. It is installed at the next start.",
    };
    let message = message(NotificationType::Success, title, text, |_| {
        let later = Button::new("update-later")
            .ghost()
            .label("Later")
            .on_click(|_, window, cx| window.remove_notification::<About>(cx));
        vec![Some(later), Some(restart_button())]
    });
    window.push_notification(message, cx);
}

/// A message that stays until the user answers, with buttons below its text.
fn message(
    kind: NotificationType,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    buttons: impl Fn(&App) -> Vec<Option<Button>> + 'static,
) -> Notification {
    let text = text.into();
    Notification::new()
        .id::<About>()
        .with_type(kind)
        .title(title)
        .autohide(false)
        .content(move |_, _, cx| {
            let buttons = buttons(cx).into_iter().flatten();
            v_flex()
                .gap_3()
                .child(div().text_sm().child(text.clone()))
                .child(
                    h_flex()
                        .gap_1()
                        .justify_end()
                        .children(buttons.map(|button| button.small())),
                )
                .into_any_element()
        })
}

fn what_is_new(page: String) -> Button {
    Button::new("what-is-new")
        .ghost()
        .label("What is new")
        .on_click(move |_, _, cx| cx.open_url(&page))
}

/// Installs the version, or shows where it is.
fn get(release: &Release, by_hand: Option<ByHand>) -> Button {
    let button = Button::new("get-update").primary();
    if by_hand.is_some() {
        return button
            .icon(crate::pages::Act::Install.icon())
            .label("Download")
            .on_click(|_, _, cx| cx.open_url(updates::PAGE));
    }
    let release = release.clone();
    button.label("Update").on_click(move |_, window, cx| {
        window.remove_notification::<About>(cx);
        load(release.clone(), cx);
    })
}

fn restart_button() -> Button {
    Button::new("restart-to-update")
        .debug_selector(|| "restart-to-update".into())
        .primary()
        .label("Restart now")
        .on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx))
}

fn load(release: Release, cx: &mut App) {
    set(Step::Loading(release.clone(), 0), cx);
    let bytes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (written, wanted) = (bytes.clone(), release.clone());
    let work = cx.background_executor().spawn(async move {
        updates::prepare(&wanted, |count| {
            written.store(count, std::sync::atomic::Ordering::Relaxed);
            true
        })
    });
    let version = release.version.clone();
    // Ends with the download, because the next step replaces it.
    let progress = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(PROGRESS).await;
            let count = bytes.load(std::sync::atomic::Ordering::Relaxed);
            let step = Step::Loading(release.clone(), count);
            cx.update(|cx| set(step, cx));
        }
    });
    cx.spawn(async move |cx| {
        let result = work.await;
        drop(progress);
        in_front(cx, |window, cx| match result {
            Ok(()) => {
                set(Step::Ready(version.clone()), cx);
                tell_ready(version, window, cx);
            }
            Err(why) => {
                set(Step::Failed(why.clone()), cx);
                let text = format!("Blinkwright {version} was not installed. {why}");
                window.push_notification(error_note(text).id::<About>(), cx);
            }
        });
    })
    .detach();
}

// The restart

/// The next end of the program installs the new version, and opens the project
/// of this window and those of the `others`.
pub(crate) fn restart_with(folder: Option<PathBuf>, others: Vec<PathBuf>, cx: &mut App) {
    cx.update_global::<Updating, _>(|this, _| this.restart = Some(Restart { folder, others }));
}

/// The user closes the window for another reason, after all.
pub(crate) fn forget_restart(cx: &mut App) {
    if cx.has_global::<Updating>() {
        cx.update_global::<Updating, _>(|this, _| this.restart = None);
    }
}

/// The last window is closed.
pub(crate) fn closed(cx: &mut App) {
    let restart = cx.update_global::<Updating, _>(|this, _| this.restart.take());
    if let Some(Restart { folder, others }) = restart {
        // The helper takes only one project along.
        windows::open_again_later(others, cx);
        updates::start_helper(folder.as_deref()).ok();
    }
}

// The page of the settings

pub(crate) fn page(chosen: Choice, cx: &App) -> Div {
    const CHOICES: [Choice; 3] = [Choice::Ask, Choice::Automatic, Choice::Off];
    let about = match chosen {
        Choice::Ask => "Looks once a day and tells you. You decide.",
        Choice::Automatic if ASKS_FOR_PASSWORD => {
            "Downloads it and tells you. Linux asks for your password to install it."
        }
        Choice::Automatic => "Downloads it and installs it at the next start.",
        Choice::Off => "Looks only when you ask here.",
    };
    v_flex()
        .gap_3()
        .child(state(cx))
        .child(row(
            "When there is a new version",
            Some(about),
            choice(
                "updates",
                ["Ask", "Automatic", "Off"],
                CHOICES.iter().position(|one| *one == chosen).unwrap_or(0),
                |index, window, cx| {
                    preferences::change(window, cx, |s| s.updates = CHOICES[index]);
                },
            ),
            cx,
        ))
        .child(muted(
            "To look, Blinkwright reads a small file from GitHub. It sends nothing about you or your projects.",
            cx,
        ))
}

/// The version, what is known about newer ones, and the next step.
fn state(cx: &App) -> Div {
    let step = cx.global::<Updating>().step.clone();
    let theme = cx.theme();
    let check = |label: &'static str| {
        Button::new("check-updates")
            .label(label)
            .on_click(|_, _, cx| look(cx))
    };
    let (text, buttons) = match &step {
        Step::Unknown => ("".into(), vec![check("Check now")]),
        Step::Looking => ("Looking".into(), vec![check("Check now").disabled(true)]),
        Step::Newest => (
            "This is the newest version".into(),
            vec![check("Check again")],
        ),
        Step::Found(release, by_hand) => (
            format!("Version {} is available", release.version),
            vec![what_is_new(release.notes.clone()), get(release, *by_hand)],
        ),
        Step::Loading(release, bytes) => {
            let size = release.package().map_or(0, |package| package.size);
            let percent = (bytes * 100).checked_div(size).unwrap_or(0).min(100);
            let text = match percent {
                100 => format!("Checking version {}", release.version),
                _ => format!("Downloading version {}, {percent} %", release.version),
            };
            (text, Vec::new())
        }
        Step::Ready(version) => (
            match ASKS_FOR_PASSWORD {
                true => format!("Version {version} is ready to install"),
                false => format!("Version {version} is ready, and is installed at the next start"),
            },
            vec![restart_button()],
        ),
        Step::Failed(_) => ("".into(), vec![check("Try again")]),
    };
    let is_newest = matches!(step, Step::Newest);
    let is_busy = matches!(step, Step::Looking | Step::Loading(..));
    let problem = match &step {
        Step::Failed(why) => Some(note(Tone::Warning, "", why.clone(), cx)),
        Step::Found(_, Some(why)) => Some(note(Tone::Info, "", why.advice(), cx)),
        _ => None,
    };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .p_4()
                .gap_3()
                .rounded(theme.radius)
                .bg(theme.muted)
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("Blinkwright {VERSION}")),
                        )
                        .when(!text.is_empty(), |view| {
                            let color = if is_newest {
                                theme.success
                            } else {
                                theme.foreground
                            };
                            view.child(
                                h_flex()
                                    .gap_1()
                                    .text_sm()
                                    .text_color(color)
                                    .when(is_newest, |line| {
                                        line.child(
                                            component::Icon::new(IconName::CircleCheck).small(),
                                        )
                                    })
                                    .when(is_busy, |line| line.child(hourglass()))
                                    .child(text),
                            )
                        }),
                )
                .children(buttons.into_iter().map(|button| button.small())),
        )
        .children(problem)
}
