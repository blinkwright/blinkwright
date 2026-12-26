//! Writes the built program as HEX and BIN files.
use crate::pages::{Page, facts, shows_details};
use crate::preferences::controls::{choice, row, switch, text_field};
use crate::question::{Tone, note};
use gpui_kit::{
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    *,
};
use project::{
    export::{Image, suggested},
    size::bytes,
};
use std::path::{Path, PathBuf};

pub(crate) struct ExportView {
    root: PathBuf,
    image: Image,
    folder: PathBuf,
    name: Entity<InputState>,
    hex: bool,
    bin: bool,
    fill_ff: bool,
    error: Option<String>,
}

pub(crate) fn open(
    root: PathBuf,
    image: Image,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExportView> {
    let file = suggested(&root);
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = name.into_owned();
    let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
    let view = cx.new(|cx| {
        cx.subscribe(&name, |this: &mut ExportView, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.error = None;
                cx.notify();
            }
        })
        .detach();
        ExportView {
            folder: file.parent().unwrap_or(&root).to_owned(),
            root,
            image,
            name,
            hex: true,
            bin: false,
            fill_ff: false,
            error: None,
        }
    });
    let content = view.clone();
    crate::pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(crate::pages::WIDTH)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(content.clone())
    });
    view
}

fn short(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(inside) if inside.as_os_str().is_empty() => "The project folder".into(),
        Ok(inside) => inside.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

impl ExportView {
    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn choose_bin(&mut self, cx: &mut Context<Self>) {
        self.bin = true;
        cx.notify();
    }

    fn fill(&self) -> u8 {
        if self.fill_ff { 0xff } else { 0 }
    }

    fn files(&self, cx: &App) -> Vec<PathBuf> {
        let name = self.name.read(cx).value().trim().to_owned();
        [(self.hex, "hex"), (self.bin, "bin")]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, end)| self.folder.join(format!("{name}.{end}")))
            .collect()
    }

    pub(crate) fn export(&mut self, cx: &App) -> Result<Vec<PathBuf>, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        crate::dialogs::valid_name(&name)?;
        let written = self.image.write(&self.files(cx), self.fill())?;
        Ok(written.into_iter().map(|file| file.file).collect())
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.export(cx) {
            Ok(files) => {
                window.close_dialog(cx);
                let names: Vec<_> = files.iter().map(|f| short(&self.root, f)).collect();
                let note = Notification::success(format!("Exported {}", names.join(" and ")));
                window.push_notification(note, cx);
                if let Some(file) = files.first() {
                    cx.reveal_path(file);
                }
            }
            Err(why) => {
                self.error = Some(why);
                cx.notify();
            }
        }
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export here".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(path) = paths.pop()
            {
                this.update(cx, |this, cx| {
                    this.folder = path;
                    this.error = None;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn toggle(
        &self,
        id: &'static str,
        on: bool,
        set: fn(&mut Self, bool),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        switch(id, on, move |on, _, cx| {
            view.update(cx, |this, cx| {
                set(this, on);
                this.error = None;
                cx.notify();
            })
        })
    }

    fn fill_choice(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let set = move |index, _: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.fill_ff = index == 1;
                cx.notify();
            })
        };
        choice(
            "export-fill",
            ["0x00", "0xFF"],
            usize::from(self.fill_ff),
            set,
        )
    }

    /// Whether something is lost, and what comes out.
    fn status(&self, page: Page, cx: &App) -> Page {
        let old = self.files(cx).into_iter().filter(|file| file.exists());
        let old: Vec<_> = old.map(|file| short(&self.root, &file)).collect();
        let size = bytes(self.image.len());
        if self.files(cx).is_empty() {
            return page.status(Tone::Info, "Choose at least one kind of file", "", cx);
        }
        if !old.is_empty() {
            let headline = format!("This replaces {}", old.join(" and "));
            return page.status(Tone::Warning, headline, "", cx);
        }
        let detail = format!("{size}, as it was built last.");
        page.status(Tone::Good, "Your program is ready to export", detail, cx)
    }

    /// Addresses and where the bytes come from.
    fn details(&self, cx: &App) -> Div {
        let sources = self.image.sources.iter().map(|one| short(&self.root, one));
        let sources = sources.collect::<Vec<_>>().join(" + ");
        let (first, last) = (self.image.address(), self.image.end() - 1);
        let place = format!("{first:#010X} – {last:#010X}");
        facts([("From", sources.as_str()), ("Addresses", &place)], cx)
    }
}

impl Render for ExportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hex = self.toggle("export-hex", self.hex, |this, on| this.hex = on, cx);
        let bin = self.toggle("export-bin", self.bin, |this, on| this.bin = on, cx);
        let has_details = shows_details(cx);
        let has_gaps = has_details && self.bin && self.image.gaps() > 0;
        let folder = h_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .max_w(px(300.))
                    .truncate()
                    .child(short(&self.root, &self.folder)),
            )
            .child(
                Button::new("export-folder")
                    .small()
                    .icon(crate::pages::Act::Choose.icon())
                    .label("Choose")
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            );
        let form = v_flex()
            .flex_none()
            .child(row(
                "HEX file",
                Some("The usual choice. It also says where each byte belongs."),
                hex,
                cx,
            ))
            .child(row(
                "BIN file",
                Some("Only the bytes, for bootloaders and updates."),
                bin,
                cx,
            ))
            .children(self.bin.then(|| {
                let place = format!("Write the BIN file to {:#010X}", self.image.address());
                note(Tone::Info, place, "The file itself does not say it.", cx).my_2()
            }))
            .children(has_gaps.then(|| {
                row(
                    "Fill gaps in BIN with",
                    Some("Erased flash reads as 0xFF."),
                    self.fill_choice(cx),
                    cx,
                )
            }))
            .child(text_field(
                "File name",
                "Without an ending.",
                &self.name,
                cx,
            ))
            .child(row("Folder", None, folder, cx));
        let write = Button::new("export-write")
            .primary()
            .label("Export")
            .disabled(!self.hex && !self.bin)
            .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx)));
        self.status(Page::new("Export firmware"), cx)
            .problem(self.error.clone())
            .body([form])
            .body(has_details.then(|| self.details(cx)))
            .details(cx)
            .cancels()
            .button(write)
            .show(cx)
    }
}
