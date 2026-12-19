//! The programs that Blinkwright works with: which are there, and how to get
//! the others.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        progress::Progress,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::Settings;
use tools::Tool;

use super::{Preferences, change, controls::muted, get};

#[derive(Default)]
struct Progressing {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

pub struct ToolsView {
    found: Vec<(Tool, Option<PathBuf>)>,
    download: Option<Arc<Progressing>>,
    problem: Option<String>,
}

struct Shared(Entity<ToolsView>);

impl Global for Shared {}

/// There is only one, so that a download goes on when its dialog closes.
pub fn view(cx: &mut App) -> Entity<ToolsView> {
    if !cx.has_global::<Shared>() {
        let view = cx.new(|cx| {
            cx.observe_global::<Preferences>(ToolsView::search).detach();
            ToolsView {
                found: Vec::new(),
                download: None,
                problem: None,
            }
        });
        cx.set_global(Shared(view));
    }
    let view = cx.global::<Shared>().0.clone();
    view.update(cx, ToolsView::search);
    view
}

fn configured(tool: Tool, settings: &Settings) -> Option<PathBuf> {
    match tool {
        Tool::Clangd => settings.tools.clangd.clone(),
        Tool::Compiler => settings.tools.compiler.clone(),
        _ => None,
    }
}

impl ToolsView {
    /// Looks for all programs again.
    fn search(&mut self, cx: &mut Context<Self>) {
        let settings = get(cx).clone();
        let searching = cx.background_executor().spawn(async move {
            Tool::ALL
                .map(|tool| {
                    (
                        tool,
                        tools::find(tool, configured(tool, &settings).as_deref()),
                    )
                })
                .to_vec()
        });
        cx.spawn(async move |this, cx| {
            let found = searching.await;
            this.update(cx, |this, cx| {
                this.found = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn install_clangd(&mut self, cx: &mut Context<Self>) {
        let progress = Arc::new(Progressing::default());
        self.download = Some(progress.clone());
        self.problem = None;
        let installing = cx.background_executor().spawn({
            let progress = progress.clone();
            async move {
                tools::install_clangd(|bytes| {
                    progress.bytes.store(bytes, Ordering::Relaxed);
                    !progress.cancelled.load(Ordering::Relaxed)
                })
            }
        });
        // Draws the progress until the installation ends.
        let watching = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = installing.await;
            drop(watching);
            this.update(cx, |this, cx| {
                this.download = None;
                match result {
                    // Starts the code assistance too.
                    Ok(_) => cx.update_global::<Preferences, _>(|_, _| {}),
                    Err(_) if progress.cancelled.load(Ordering::Relaxed) => {}
                    Err(error) => this.problem = Some(format!("The download failed: {error}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn row(&self, tool: Tool, path: Option<&PathBuf>, cx: &mut Context<Self>) -> impl IntoElement {
        let configured = configured(tool, get(cx)).is_some();
        let (success, warning) = (cx.theme().success, cx.theme().warning);
        let (icon, color) = match path {
            Some(_) => (IconName::CircleCheck, success),
            None => (IconName::CircleAlert, warning),
        };
        let place = match path {
            Some(path) => path.display().to_string(),
            None if configured => "The chosen file does not exist".into(),
            None => "Not found".into(),
        };
        let downloading = self.download.as_ref().filter(|_| tool == Tool::Clangd);
        let buttons = h_flex()
            .flex_none()
            .gap_1()
            .when(path.is_none() && downloading.is_none(), |buttons| {
                buttons.child(self.get_button(tool, cx))
            })
            .when(configured, |buttons| {
                buttons.child(
                    Button::new(("automatic", tool as usize))
                        .ghost()
                        .small()
                        .label("Automatic")
                        .on_click(move |_, window, cx| set_path(tool, None, window, cx)),
                )
            })
            .when(matches!(tool, Tool::Clangd | Tool::Compiler), |buttons| {
                buttons.child(
                    Button::new(("choose", tool as usize))
                        .ghost()
                        .small()
                        .icon(IconName::FolderOpen)
                        .tooltip("Choose another program")
                        .on_click(move |_, window, cx| choose(tool, window, cx)),
                )
            });
        v_flex()
            .py(px(6.))
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_3()
                    .child(Icon::new(icon).small().text_color(color))
                    .child(
                        v_flex()
                            .flex_1()
                            .overflow_hidden()
                            .text_sm()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().flex_none().child(tool.name()))
                                    .child(muted(tool.purpose(), cx).truncate()),
                            )
                            .child(muted(place, cx).truncate()),
                    )
                    .child(buttons),
            )
            .children(downloading.map(|progress| progress_line(progress, cx)))
    }

    fn get_button(&self, tool: Tool, cx: &mut Context<Self>) -> Button {
        let button = Button::new(("get", tool as usize)).small();
        match tools::clangd_download().filter(|_| tool == Tool::Clangd) {
            Some(download) => button
                .primary()
                .label(format!("Install ({} MB)", download.size / 1_000_000))
                .on_click(cx.listener(|this, _, _, cx| this.install_clangd(cx))),
            None => button
                .icon(IconName::ExternalLink)
                .label("Website")
                .on_click(move |_, _, cx| cx.open_url(tool.website())),
        }
    }
}

fn progress_line(progress: &Arc<Progressing>, cx: &App) -> impl IntoElement + use<> {
    let size = tools::clangd_download().map_or(1, |download| download.size);
    let bytes = progress.bytes.load(Ordering::Relaxed);
    let text = if bytes >= size {
        "Unpacking…".to_owned()
    } else {
        format!("{} of {} MB", bytes / 1_000_000, size / 1_000_000)
    };
    let cancel = progress.clone();
    h_flex()
        .pl(px(28.))
        .gap_3()
        .child(
            div()
                .flex_1()
                .child(Progress::new("clangd").value(bytes as f32 * 100. / size as f32)),
        )
        .child(muted(text, cx))
        .child(
            Button::new("cancel-download")
                .ghost()
                .xsmall()
                .label("Cancel")
                .on_click(move |_, _, _| cancel.cancelled.store(true, Ordering::Relaxed)),
        )
}

fn set_path(tool: Tool, path: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    change(window, cx, |settings| match tool {
        Tool::Clangd => settings.tools.clangd = path,
        Tool::Compiler => settings.tools.compiler = path,
        _ => {}
    });
}

fn choose(tool: Tool, window: &mut Window, cx: &mut App) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose".into()),
    });
    window
        .spawn(cx, async move |cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await {
                cx.update(|window, cx| set_path(tool, paths.pop(), window, cx))
                    .ok();
            }
        })
        .detach();
}

impl Render for ToolsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let found = self.found.clone();
        let mut rows = v_flex();
        for (tool, path) in &found {
            rows = rows.child(self.row(*tool, path.as_ref(), cx));
        }
        let danger = cx.theme().danger;
        rows.children(
            self.problem
                .clone()
                .map(|problem| div().pt_2().text_xs().text_color(danger).child(problem)),
        )
        .child(
            h_flex().pt_3().child(
                Button::new("search-tools")
                    .small()
                    .icon(IconName::RefreshCw)
                    .label("Look again")
                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
            ),
        )
    }
}
