//! The programs that a build of Zephyr made: the bootloader, those for other
//! cores, and who can sign an update.

use api::{CreateSigningKey, ImageRole, ImageSignature, ListImages, ProgramImage};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::size::bytes;

use crate::{
    debug::Session,
    pages::{self, Page, facts, shows_details},
    question::{Question, Tone, note},
    workbench::Workbench,
};

pub(crate) struct ImagesView {
    session: Entity<Session>,
    workbench: WeakEntity<Workbench>,
    images: Option<Vec<ProgramImage>>,
    /// The file of the key that was just made.
    new_key: Option<String>,
    problem: Option<String>,
    waits: bool,
}

pub(crate) fn open(
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImagesView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    let view = cx.new(|cx| {
        let mut view = ImagesView {
            session,
            workbench,
            images: None,
            new_key: None,
            problem: None,
            waits: false,
        };
        view.load(cx);
        view
    });
    let content = view.clone();
    pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(pages::WIDTH)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(content.clone())
    });
    view
}

/// What it is, and what it does, in words that need no manual.
fn role(image: &ProgramImage) -> (&'static str, String) {
    match image.role {
        ImageRole::Program => ("Your program", "What you write in this project".into()),
        ImageRole::Bootloader => (
            "Bootloader",
            "Starts your program and installs its updates".into(),
        ),
        ImageRole::Other if image.core == "cpunet" => (
            "Program for the radio",
            format!("{} runs on the second core of the chip", image.name),
        ),
        ImageRole::Other if image.core.is_empty() => (
            "Another program",
            format!("{} is a part of this project", image.name),
        ),
        ImageRole::Other => (
            "Program for another core",
            format!("{} runs on the core {}", image.name, image.core),
        ),
    }
}

impl ImagesView {
    fn load(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<ProgramImage>, api::Failure>,
                      cx: &mut Context<Self>| {
            match result {
                Ok(images) => this.images = Some(images),
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), ListImages {}, answer, cx);
    }

    pub(crate) fn ask_key(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let create = move |window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.create_key(window, cx));
        };
        Question::new("Protect updates?")
            .lead(
                "Blinkwright makes a key that only you have. Your devices then accept only \
                 updates that you signed.",
            )
            .note(
                Tone::Warning,
                "Devices in use need a cable once",
                "Write the program to each of them with a debug probe after the next build.",
            )
            .ask(vec![("Make the key", Box::new(create))], window, cx);
    }

    pub(crate) fn create_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let workbench = self.workbench.clone();
        let answer =
            move |this: &mut Self, result: Result<String, api::Failure>, cx: &mut Context<Self>| {
                this.waits = false;
                match result {
                    Ok(key) => this.new_key = Some(key),
                    Err(failure) => this.problem = Some(failure.message),
                }
                cx.notify();
                // The file tree has two new files.
                cx.defer(move |cx| {
                    let done = handle.update(cx, |_, window, cx| {
                        workbench.update(cx, |this, cx| this.refresh(window, cx))
                    });
                    done.ok();
                });
            };
        self.problem = None;
        self.waits = true;
        crate::debug::ask(&self.session.clone(), CreateSigningKey {}, answer, cx);
        cx.notify();
    }

    fn show_key(&self, key: &str, cx: &App) {
        let workbench = self.workbench.upgrade();
        if let Some(folder) = workbench.and_then(|one| one.read(cx).folder.clone()) {
            cx.reveal_path(&folder.join(key));
        }
    }

    /// How things stand, and the one next step.
    fn status(&self, page: Page, cx: &mut Context<Self>) -> Page {
        let build = pages::build_button();
        if let Some(key) = self.new_key.clone() {
            let show = Button::new("show-key").label("Show the key");
            let show = show.on_click(cx.listener(move |this, _, _, cx| this.show_key(&key, cx)));
            return page
                .status(
                    Tone::Good,
                    "Your key is made. Build again to use it",
                    "Keep a copy in a safe place. Without it, nobody can update your devices.",
                    cx,
                )
                .button(show)
                .button(build);
        }
        let Some(images) = &self.images else {
            return page;
        };
        if images.is_empty() {
            let detail = "Then this page shows what goes to the chip.";
            return page
                .status(Tone::Info, "Nothing is built yet", detail, cx)
                .button(build);
        }
        match images.iter().find_map(|image| image.signature.as_ref()) {
            None => page.status(Tone::Good, "Your program is built", "", cx),
            Some(ImageSignature::OwnKey(_)) => page.status(
                Tone::Good,
                "Your program is built, and only you can update it",
                "",
                cx,
            ),
            Some(ImageSignature::Nothing) => page.status(
                Tone::Warning,
                "Anybody could put their own program on your device",
                "Updates are not signed. Write SB_CONFIG_BOOT_SIGNATURE_TYPE_ECDSA_P256=y into \
                 sysbuild.conf and build again.",
                cx,
            ),
            Some(ImageSignature::PublicKey(_)) => page
                .status(
                    Tone::Warning,
                    "Anybody could put their own program on your device",
                    "That is fine while you try things out. Protect updates before you give \
                     devices away.",
                    cx,
                )
                .button(
                    Button::new("new-key")
                        .primary()
                        .label("Protect updates")
                        .disabled(self.waits)
                        .on_click(cx.listener(|this, _, window, cx| this.ask_key(window, cx))),
                ),
        }
    }

    fn image(&self, image: &ProgramImage, cx: &App) -> Div {
        let (title, meaning) = role(image);
        let has_details = shows_details(cx);
        v_flex()
            .flex_none()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(div().text_sm().child(meaning)),
                    )
                    .children(image.size.map(|size| div().text_sm().child(bytes(size)))),
            )
            .when(image.needs_own_port, |card| {
                card.child(note(
                    Tone::Warning,
                    "Not on the chip yet",
                    "Blinkwright does not reach this core. Write the file under Details with a \
                     tool of the manufacturer.",
                    cx,
                ))
            })
            .when(has_details, |card| card.child(details(image, cx)))
    }
}

/// For those who know what the names mean.
fn details(image: &ProgramImage, cx: &App) -> Div {
    let key = match &image.signature {
        Some(ImageSignature::OwnKey(key) | ImageSignature::PublicKey(key)) => key.as_str(),
        _ => "",
    };
    let lines = [
        ("Name", image.name.as_str()),
        ("Board", &image.board),
        ("Version", &image.version),
        ("File", image.file.as_deref().unwrap_or_default()),
        ("Update", image.update.as_deref().unwrap_or_default()),
        ("Key", key),
    ];
    facts(lines, cx)
        .pt_2()
        .border_t_1()
        .border_color(cx.theme().border)
}

impl Render for ImagesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let images = self.images.as_deref().unwrap_or_default();
        let cards: Vec<_> = images.iter().map(|image| self.image(image, cx)).collect();
        let page = Page::new("Programs of the last build").problem(self.problem.clone());
        let page = self.status(page, cx);
        let page = match cards.is_empty() {
            true => page,
            false => page.details(cx),
        };
        page.body(cards).show(cx)
    }
}

#[cfg(test)]
impl ImagesView {
    pub(crate) fn has_images(&self) -> bool {
        self.images.as_ref().is_some_and(|all| !all.is_empty())
    }
}
