//! The programs that Blinkwright works with: which are there, and how to get
//! the others.

mod licence;
mod packages;
mod starter;
pub(crate) use packages::{PackagesView, packages_view};
pub(crate) use starter::{StarterTools, Subject, starter_tools};

use crate::busy::busy;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use client::setup::Setup;
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        progress::Progress,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::Settings;
use tools::{Group, Tool};

use licence::{Answer, Licence};

use super::{
    Preferences, change,
    controls::{heading, muted},
    get, store,
};

#[derive(Default)]
struct Progressing {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

pub struct ToolsView {
    found: Vec<Found>,
    /// What STM32CubeMX has installed for itself, such as `F4 1.28.3`.
    packages: Vec<String>,
    downloads: HashMap<Tool, Arc<Progressing>>,
    /// Parts for one project, which are installed one after the other.
    setups: Vec<(Setup, Arc<Progressing>)>,
    problem: Option<String>,
    /// Waits for the answer of the user, and is shown instead of the list.
    licence: Option<Entity<Licence>>,
}

#[derive(Clone)]
struct Found {
    tool: Tool,
    path: Option<PathBuf>,
    version: Option<String>,
    /// All copies on the computer with their versions, if one can be chosen.
    copies: Vec<(PathBuf, Option<String>)>,
}

impl Found {
    fn search(tool: Tool, configured: Option<PathBuf>) -> Self {
        let path = tools::find(tool, configured.as_deref());
        let copies = match tools::can_choose(tool) {
            true => tools::installed(tool),
            false => Vec::new(),
        };
        let with_version = |path: PathBuf| {
            let version = tools::version(tool, &path);
            (path, version)
        };
        Self {
            version: path.as_ref().and_then(|path| tools::version(tool, path)),
            copies: copies.into_iter().map(with_version).collect(),
            tool,
            path,
        }
    }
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
                packages: Vec::new(),
                downloads: HashMap::new(),
                setups: Vec::new(),
                problem: None,
                licence: None,
            }
        });
        cx.set_global(Shared(view));
    }
    let view = cx.global::<Shared>().0.clone();
    view.update(cx, |view, cx| {
        // A question that was left open is asked again.
        view.licence = None;
        view.search(cx);
    });
    view
}

/// Whether something is being installed, and what went wrong.
#[cfg(feature = "measure")]
pub fn installing(cx: &App) -> (bool, Option<String>) {
    let view = cx.global::<Shared>().0.read(cx);
    (view.is_busy(), view.problem.clone())
}

fn use_installed(tool: Tool, cx: &mut App) -> Option<String> {
    store(cx, |settings| {
        tools::choose(tool, None, &mut settings.tools)
    })
}

fn configured(tool: Tool, settings: &Settings) -> Option<PathBuf> {
    tools::chosen(tool, &settings.tools).map(Path::to_owned)
}

impl ToolsView {
    /// Looks for all programs again.
    fn search(&mut self, cx: &mut Context<Self>) {
        let settings = get(cx).clone();
        let searching = cx.background_executor().spawn(async move {
            // Each program is started to ask for its version.
            thread::scope(|scope| {
                let search = |tool| {
                    let configured = configured(tool, &settings);
                    scope.spawn(move || Found::search(tool, configured))
                };
                let searches = Tool::ALL.map(search);
                let found = searches.into_iter().filter_map(|search| search.join().ok());
                (found.collect::<Vec<_>>(), tools::cube_packages())
            })
        });
        cx.spawn(async move |this, cx| {
            let (found, packages) = searching.await;
            this.update(cx, |this, cx| {
                this.found = found;
                this.packages = packages;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn is_busy(&self) -> bool {
        !self.downloads.is_empty() || !self.setups.is_empty()
    }

    /// Installs these programs. If one has a licence, the user sees it first.
    fn install(&mut self, tools: Vec<Tool>, cx: &mut Context<Self>) {
        self.install_with(tools, Vec::new(), PathBuf::new(), cx);
    }

    /// Also installs parts for the project in this folder.
    fn install_with(
        &mut self,
        tools: Vec<Tool>,
        setups: Vec<Setup>,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let (asking, free): (Vec<_>, Vec<_>) = tools
            .into_iter()
            .partition(|tool| tools::licence(*tool).is_some());
        // One licence after the other.
        let Some((&tool, rest)) = asking.split_first() else {
            free.iter().for_each(|tool| self.start(*tool, false, cx));
            return self.set_up(setups, folder, cx);
        };
        let rest = rest.to_vec();
        let others = !(free.is_empty() && setups.is_empty() && rest.is_empty());
        let view = cx.new(|cx| Licence::new(tool, tools::licence_text, others, cx));
        cx.subscribe(&view, move |this, _, answer, cx| {
            this.licence = None;
            if *answer != Answer::Back {
                free.iter().for_each(|tool| this.start(*tool, false, cx));
                this.set_up(setups.clone(), folder.clone(), cx);
            }
            if *answer == Answer::Accept {
                this.start(tool, true, cx);
            }
            if *answer != Answer::Back && !rest.is_empty() {
                this.install(rest.clone(), cx);
            }
            cx.notify();
        })
        .detach();
        self.licence = Some(view);
        cx.notify();
    }

    /// West changes one file for all modules, so only one part at a time.
    fn set_up(&mut self, setups: Vec<Setup>, folder: PathBuf, cx: &mut Context<Self>) {
        if setups.is_empty() || !self.setups.is_empty() {
            return;
        }
        let new = |setup| (setup, Arc::new(Progressing::default()));
        self.setups = setups.into_iter().map(new).collect();
        self.problem = None;
        let watching = Self::redraw(cx);
        cx.spawn(async move |this, cx| {
            let _watching = watching;
            Self::wait_for_cmake(&this, cx).await;
            loop {
                let next = this.update(cx, |this, _| this.setups.first().cloned());
                let Ok(Some((setup, progress))) = next else {
                    return;
                };
                let (folder, state) = (folder.clone(), progress.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        setup.install(&folder, |percent| {
                            let percent = percent.unwrap_or_default();
                            state.bytes.store(percent, Ordering::Relaxed);
                            !state.cancelled.load(Ordering::Relaxed)
                        })
                    })
                    .await;
                this.update(cx, |this, cx| {
                    this.setups.remove(0);
                    match result {
                        Ok(()) => cx.update_global::<Preferences, _>(|_, _| {}),
                        Err(_) if progress.cancelled.load(Ordering::Relaxed) => {}
                        Err(why) => this.problem = Some(why),
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// Zephyr is put together with CMake.
    async fn wait_for_cmake(this: &WeakEntity<Self>, cx: &mut AsyncApp) {
        let is_coming =
            |this: &mut Self, _: &mut Context<Self>| this.downloads.contains_key(&Tool::Cmake);
        while this.update(cx, is_coming).unwrap_or(false) {
            let timer = cx.background_executor().timer(Duration::from_millis(200));
            timer.await;
        }
    }

    /// Draws the progress until the installation ends.
    fn redraw(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
    }

    fn start(&mut self, tool: Tool, accepted: bool, cx: &mut Context<Self>) {
        if self.downloads.contains_key(&tool) {
            return;
        }
        // Nobody could build with the SDK alone.
        if tool == Tool::PicoSdk {
            self.start(Tool::PicoTools, accepted, cx);
        }
        let progress = Arc::new(Progressing::default());
        self.downloads.insert(tool, progress.clone());
        self.problem = None;
        let configured = configured(tool, get(cx));
        let installing = {
            let progress = progress.clone();
            async move {
                // Of the others, a copy of another program is as good.
                let is_there = match tools::own_version(tool) {
                    Some((_, is_there)) if tools::can_choose(tool) => is_there,
                    _ => true,
                };
                if let Some(path) = tools::find(tool, configured.as_deref()).filter(|_| is_there) {
                    return Ok(path);
                }
                tools::install(tool, accepted, |bytes| {
                    progress.bytes.store(bytes, Ordering::Relaxed);
                    !progress.cancelled.load(Ordering::Relaxed)
                })
            }
        };
        let watching = Self::redraw(cx);
        cx.spawn(async move |this, cx| {
            if tool == Tool::Zephyr {
                Self::wait_for_cmake(&this, cx).await;
            }
            let result = cx.background_executor().spawn(installing).await;
            drop(watching);
            this.update(cx, |this, cx| {
                this.downloads.remove(&tool);
                match result {
                    // Who installs a version wants it, also if another one was
                    // chosen before. This starts the code assistance too.
                    Ok(_) => this.problem = use_installed(tool, cx),
                    Err(_) if progress.cancelled.load(Ordering::Relaxed) => {}
                    Err(error) => {
                        this.problem = Some(format!(
                            "{} was not installed. {}",
                            tool.name(),
                            storage::explain(&error)
                        ))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn row(&self, found: &Found, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (tool, path) = (found.tool, found.path.as_ref());
        let configured = configured(tool, get(cx)).is_some();
        let theme = cx.theme();
        let (success, warning, muted_color) =
            (theme.success, theme.warning, theme.muted_foreground);
        let (icon, color) = match path {
            Some(_) => (IconName::CircleCheck, success),
            None if tool.is_optional() => (IconName::Minus, muted_color),
            None => (IconName::CircleAlert, warning),
        };
        let place = match path {
            Some(path) => path.display().to_string(),
            None if configured => "The chosen file does not exist".into(),
            None if tool.may_ask_for_password() => {
                "Not installed. Linux may ask for your password in its own window".into()
            }
            None if tool.is_optional() => "Not installed".into(),
            None => "Not found".into(),
        };
        let downloading = self.downloads.get(&tool);
        let buttons = h_flex()
            .flex_none()
            .gap_1()
            .when(path.is_none() && downloading.is_none(), |buttons| {
                buttons.child(self.get_button(tool, cx))
            })
            .when(tools::can_choose(tool), |buttons| {
                let can_install = path.is_some() && downloading.is_none();
                buttons.child(version_button(found, configured, can_install, cx))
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
                                    .children(found.version.clone().map(|version| {
                                        div()
                                            .flex_none()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(version)
                                    }))
                                    .child(muted(purpose(tool), cx).truncate()),
                            )
                            .child(muted(place, cx).truncate()),
                    )
                    .child(buttons),
            )
            .children(downloading.map(|progress| progress_line(tool, progress, cx)))
    }

    /// Only STM32CubeMX can add or remove them.
    fn cube_packages(&self, cx: &App) -> Div {
        let packages = match self.packages.is_empty() {
            true => "None yet. Each family needs one before CubeMX generates code.".to_owned(),
            false => self.packages.join(" · "),
        };
        let open = |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let program = client::cubemx::find_program(false);
            let started = program
                .and_then(|program| tools::start(&program).map_err(|e| storage::explain(&e)));
            let note = match started {
                Ok(()) => Notification::info(
                    "In STM32CubeMX, choose Help → Manage embedded software packages.",
                ),
                Err(why) => Notification::error(why),
            };
            window.push_notification(note, cx);
        };
        h_flex()
            .py(px(6.))
            .pl(px(28.))
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .text_sm()
                    .child("Packages of STM32CubeMX")
                    .child(muted(packages, cx)),
            )
            .child(
                Button::new("cube-packages")
                    .small()
                    .icon(crate::pages::Act::Website.icon())
                    .label("Open STM32CubeMX")
                    .on_click(open),
            )
    }

    fn get_button(&self, tool: Tool, cx: &mut Context<Self>) -> Button {
        let button = Button::new(("get", tool as usize)).small();
        match tools::download(tool) {
            Some(download) => button
                .when(!tool.is_optional(), |button| button.primary())
                .icon(crate::pages::Act::Install.icon())
                .label(match download.size {
                    0 => "Install".to_owned(),
                    size => format!("Install ({} MB)", megabytes(size)),
                })
                .on_click(cx.listener(move |this, _, _, cx| this.install(vec![tool], cx))),
            None => button
                .icon(crate::pages::Act::Website.icon())
                .label("Website")
                .on_click(move |_, _, cx| cx.open_url(tool.website())),
        }
    }
}

/// The page shows by itself what is optional.
fn purpose(tool: Tool) -> String {
    let text = tool.purpose();
    let text = text.strip_prefix("Optional, ").unwrap_or(text);
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// Rounded up, so that no package seems to be empty.
fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

fn progress_line(tool: Tool, progress: &Arc<Progressing>, cx: &App) -> impl IntoElement + use<> {
    let size = tools::download(tool).map_or(1, |download| download.size);
    let bytes = progress.bytes.load(Ordering::Relaxed);
    let text = if tool.may_ask_for_password() {
        "Linux may ask for your password".to_owned()
    } else if bytes >= size {
        "Unpacking".to_owned()
    } else {
        format!("{} of {} MB", megabytes(bytes), megabytes(size))
    };
    let cancel = progress.clone();
    h_flex()
        .pl(px(28.))
        .gap_3()
        .child(div().flex_1().child(
            Progress::new(("download", tool as usize)).value(bytes as f32 * 100. / size as f32),
        ))
        .child(busy(text, cx))
        .child(
            Button::new(("cancel-download", tool as usize))
                .ghost()
                .xsmall()
                .label("Cancel")
                .on_click(move |_, _, _| cancel.cancelled.store(true, Ordering::Relaxed)),
        )
}

/// The same for a part of a project. Nobody knows the size of a module.
fn setup_line(index: usize, setup: &Setup, progress: &Arc<Progressing>, cx: &App) -> Div {
    let percent = progress.bytes.load(Ordering::Relaxed);
    let is_known = matches!(setup, Setup::Sdk(_));
    let text = match is_known {
        true => format!("{percent}%, about {} on the disk", tools::SDK_ON_DISK),
        false => "Getting it with west".to_owned(),
    };
    let cancel = progress.clone();
    h_flex()
        .pl(px(28.))
        .gap_3()
        .when(is_known, |line| {
            let bar = Progress::new(("setup", index)).value(percent as f32);
            line.child(div().flex_1().child(bar))
        })
        .child(busy(text, cx))
        .child(
            Button::new(("cancel-setup", index))
                .ghost()
                .xsmall()
                .label("Cancel")
                .on_click(move |_, _, _| cancel.cancelled.store(true, Ordering::Relaxed)),
        )
}

/// Lists the copies on this computer, the chosen one with a mark, and offers to
/// install the one of Blinkwright beside them.
fn version_button(
    found: &Found,
    configured: bool,
    can_install: bool,
    cx: &mut Context<ToolsView>,
) -> impl IntoElement + use<> {
    let (tool, path, copies) = (found.tool, found.path.clone(), found.copies.clone());
    let own = tools::own_version(tool).filter(|(_, is_there)| can_install && !is_there);
    let own = own
        .zip(tools::download(tool))
        .map(|((version, _), download)| {
            format!("Install {version} ({} MB)", megabytes(download.size))
        });
    let view = cx.entity();
    Button::new(("choose", tool as usize))
        .ghost()
        .small()
        .label("Version")
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            let automatic = PopupMenuItem::new("Automatic").checked(!configured);
            let automatic =
                automatic.on_click(move |_, window, cx| set_path(tool, None, window, cx));
            let mut menu = menu.item(automatic).item(PopupMenuItem::separator());
            for (copy, version) in &copies {
                let label = copy_label(copy, version.as_deref());
                let is_chosen = configured && path.as_ref() == Some(copy);
                let copy = copy.clone();
                menu =
                    menu.item(PopupMenuItem::new(label).checked(is_chosen).on_click(
                        move |_, window, cx| set_path(tool, Some(copy.clone()), window, cx),
                    ));
            }
            if !copies.is_empty() {
                menu = menu.item(PopupMenuItem::separator());
            }
            if let Some(own) = &own {
                let view = view.clone();
                let install = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.install(vec![tool], cx));
                };
                menu = menu.item(PopupMenuItem::new(own.clone()).on_click(install));
            }
            menu.item(
                PopupMenuItem::new("Choose a file…")
                    .on_click(move |_, window, cx| choose(tool, window, cx)),
            )
        })
}

/// Who brought a copy says more than its path, which the page shows for the one
/// that is used.
fn copy_label(copy: &Path, version: Option<&str>) -> String {
    let version = version.unwrap_or("Unknown version");
    match tools::origin(copy) {
        Some(origin) => format!("{version}   {origin}"),
        None => {
            let folder = copy.parent().unwrap_or(Path::new("")).display();
            format!("{version}   {folder}")
        }
    }
}

fn set_path(tool: Tool, path: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    if let Some(path) = path
        .as_ref()
        .filter(|path| !tools::has_right_name(tool, path))
    {
        let name = path.file_name().unwrap_or_default().display();
        let message = format!(
            "{name} is another program. Choose the file {} of {}.",
            tools::program_name(tool),
            tool.name()
        );
        return window.push_notification(Notification::error(message), cx);
    }
    change(window, cx, |settings| {
        tools::choose(tool, path, &mut settings.tools)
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
        if let Some(licence) = &self.licence {
            return v_flex().child(licence.clone());
        }
        let found = self.found.clone();
        let has_idf = found
            .iter()
            .any(|one| one.tool == Tool::EspIdf && one.path.is_some());
        // The emulator is a part of ESP-IDF.
        let is_shown = |one: &Found| {
            // There are drivers for many families, and a project tells which it needs.
            let is_wanted = one.path.is_some() || !one.tool.is_cube_package();
            let has_place = one.tool != Tool::EspEmulator || has_idf;
            one.tool.is_for_this_system() && is_wanted && has_place
        };
        let mut rows = v_flex();
        for group in Group::ALL {
            let mut own = found
                .iter()
                .filter(|one| one.tool.group() == group && is_shown(one))
                .peekable();
            if own.peek().is_none() {
                continue;
            }
            rows = rows.child(heading(group.name(), cx));
            for one in own {
                rows = rows.child(self.row(one, cx));
            }
            let has_cube = found
                .iter()
                .any(|one| one.tool == Tool::CubeMx && one.path.is_some());
            if group == Group::St && has_cube {
                rows = rows.child(self.cube_packages(cx));
            }
        }
        let missing: Vec<_> = found
            .iter()
            .filter(|one| !one.tool.is_optional())
            .filter(|one| one.path.is_none() && !self.downloads.contains_key(&one.tool))
            .filter_map(|one| Some((one.tool, tools::download(one.tool)?.size)))
            .collect();
        let size: u64 = missing.iter().map(|(_, size)| size).sum();
        let install_all = (missing.len() > 1).then(|| {
            Button::new("install-all")
                .small()
                .primary()
                .icon(crate::pages::Act::Install.icon())
                .label(format!("Install all ({} MB)", megabytes(size)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let tools = missing.iter().map(|(tool, _)| *tool).collect();
                    this.install(tools, cx);
                }))
        });
        let danger = cx.theme().danger;
        let problem = self
            .problem
            .clone()
            .map(|problem| div().text_xs().text_color(danger).child(problem));
        // What is missing comes first, because the list is long.
        v_flex()
            .children(install_all.map(|button| h_flex().child(button)))
            .children(problem)
            .child(rows)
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
