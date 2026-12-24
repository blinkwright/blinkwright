//! Pages about files that have an editor of their own: what they say now, and
//! the way to the editor and back.

use std::{fs, time::Duration};

use gpui_kit::Action;
use project::linker::{self, arrange::Memory};

use super::*;
use crate::preferences::dialog::{self, Page};

const LOOK: Duration = Duration::from_millis(100);
/// The dialog did not open, for example because the project cannot have it.
const MOST_LOOKS: usize = 50;
const MOST_LINES: usize = 12;

/// Read once, when the window opens. It opens again after each change.
pub(super) struct Parts {
    script: Option<(String, Result<Vec<Memory>, String>)>,
    pub options: Vec<String>,
    overlays: Vec<String>,
}

impl Parts {
    pub fn read(folder: Option<&std::path::Path>, system: System) -> Self {
        let script = folder.filter(|_| system == System::Other);
        let script = script.and_then(linker::script).map(|path| {
            let text = project::preview::read(&path);
            let memories = text.and_then(|text| linker::arrange::memories(&path, &text));
            let folder = folder.unwrap_or(&path);
            let name = path.strip_prefix(folder).unwrap_or(&path);
            (name.display().to_string(), memories)
        });
        let file = match system {
            System::Zephyr => "prj.conf",
            _ => "sdkconfig.defaults",
        };
        let read = |name: &str| fs::read_to_string(folder?.join(name)).ok();
        let text = read(file).filter(|_| system.has_options());
        let lines = text.as_deref().unwrap_or_default().lines().map(str::trim);
        let options = lines.filter(|line| line.starts_with("CONFIG_"));
        let overlays = ["app.overlay", "boards"].map(|name| folder.map(|f| f.join(name)));
        let mut files: Vec<_> = overlays.into_iter().flatten().collect();
        if let Some(boards) = files.pop() {
            let inner = fs::read_dir(boards).into_iter().flatten().flatten();
            files.extend(inner.map(|entry| entry.path()));
        }
        files.retain(|path| path.extension().is_some_and(|e| e == "overlay") && path.is_file());
        let name = |path: &std::path::PathBuf| {
            let short = path.strip_prefix(folder?).ok()?;
            Some(short.display().to_string())
        };
        Self {
            script,
            options: options.map(Into::into).collect(),
            overlays: files.iter().filter_map(name).collect(),
        }
    }

    pub fn has_script(&self) -> bool {
        self.script.is_some()
    }
}

/// A button that leads from a page to an editor. When its dialog closes, the
/// page is back.
pub(super) fn editor(
    label: &'static str,
    page: Page,
    action: fn() -> Box<dyn Action>,
    session: &Entity<Session>,
) -> Button {
    let session = session.clone();
    Button::new(label)
        .debug_selector(|| "open-editor".into())
        .label(label)
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            window.defer(cx, move |window, cx| window.dispatch_action(action(), cx));
            return_to(page, session.clone(), window, cx);
        })
}

fn return_to(page: Page, session: Entity<Session>, window: &mut Window, cx: &mut App) {
    let folder = |session: &Entity<Session>, cx: &App| {
        let project = session.read(cx).project().read(cx);
        project.folder().map(ToOwned::to_owned)
    };
    let before = folder(&session, cx);
    window
        .spawn(cx, async move |cx| {
            let mut was_open = false;
            for look in 0.. {
                cx.background_executor().timer(LOOK).await;
                let Ok(is_open) = cx.update(|window, cx| window.has_active_dialog(cx)) else {
                    return;
                };
                was_open |= is_open;
                if was_open && !is_open {
                    break;
                }
                if !was_open && look > MOST_LOOKS {
                    return;
                }
            }
            cx.update(|window, cx| {
                // Who starts a build wants to see it.
                if folder(&session, cx) == before && !session.read(cx).is_busy() {
                    dialog::open(page, &session, window, cx);
                }
            })
            .ok();
        })
        .detach();
}

fn lines(lines: &[String], cx: &App) -> Div {
    let more = lines.len().saturating_sub(MOST_LINES);
    v_flex()
        .p_3()
        .gap_1()
        .rounded_md()
        .bg(cx.theme().sidebar)
        .text_xs()
        .font_family(crate::debug::mono(cx))
        .children(lines.iter().take(MOST_LINES).cloned())
        .when(more > 0, |list| {
            list.child(muted(format!("{more} more"), cx))
        })
}

impl ProjectForm {
    pub fn memory(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((name, memories)) = &self.parts.script else {
            return div().into_any_element();
        };
        let open = editor(
            "Change the memory…",
            Page::Memory,
            || Box::new(crate::ShowMemory),
            &self.session,
        );
        let page = v_flex().gap_4();
        let page = match memories {
            Ok(memories) => page.children(
                memories
                    .iter()
                    .map(|memory| crate::preview::memory::overview(memory, cx)),
            ),
            Err(why) => page.child(question::note(
                Tone::Warning,
                format!("{name} can only be edited as text"),
                why.clone(),
                cx,
            )),
        };
        page.child(
            h_flex()
                .gap_3()
                .when(memories.is_ok(), |line| line.child(open.primary()))
                .child(muted(format!("Kept in {name}"), cx)),
        )
        .into_any_element()
    }

    pub fn options(&self, cx: &mut Context<Self>) -> AnyElement {
        let options = &self.parts.options;
        let open = editor(
            "Change the options…",
            Page::Options,
            || Box::new(crate::ShowBuildOptions),
            &self.session,
        );
        v_flex()
            .gap_4()
            .child(match options.is_empty() {
                true => muted(
                    "Nothing is changed. All options have their usual values.",
                    cx,
                ),
                false => lines(options, cx),
            })
            .child(h_flex().child(open.primary()))
            .into_any_element()
    }

    pub fn devices(&self, cx: &mut Context<Self>) -> AnyElement {
        let overlays = &self.parts.overlays;
        let open = editor(
            "Change devices and pins…",
            Page::Devices,
            || Box::new(crate::ShowDevices),
            &self.session,
        );
        let divide = editor(
            "Divide the flash…",
            Page::Devices,
            || Box::new(crate::ShowMemory),
            &self.session,
        );
        v_flex()
            .gap_4()
            .child(match overlays.is_empty() {
                true => muted(
                    "Nothing is changed. The board is used as Zephyr describes it.",
                    cx,
                ),
                false => v_flex()
                    .gap_2()
                    .child(div().text_sm().child("Changes to the board are kept in"))
                    .child(lines(overlays, cx)),
            })
            .child(h_flex().gap_2().child(open.primary()).child(divide))
            .into_any_element()
    }
}
