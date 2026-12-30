//! The programs that Blinkwright works with: which are there, and how to get
//! the others.

mod archives;
mod licence;
mod packages;
mod starter;
pub(crate) use packages::{PackagesView, packages_view};
pub(crate) use starter::{StarterTools, Subject, starter_tools};

use crate::{
    busy::{busy, working},
    question::{Question, Tone, error_note},
};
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

use client::{
    packages::{Installed, list, measure, size_name},
    setup::Setup,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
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
    get, projects, store,
    versions::copy_label,
};

#[derive(Default)]
struct Progressing {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

pub struct ToolsView {
    archives: archives::State,
    found: Vec<Found>,
    /// What is on the disk, also what Blinkwright has not installed. `None` until
    /// the first look.
    installed: Option<Vec<Installed>>,
    /// Whether the page that shows the sizes of SDKs is open.
    measures_sdks: bool,
    /// Only the last look counts.
    looking: Task<()>,
    removing: Option<String>,
    /// GitHub is asked for the versions of ST's drivers.
    asks_st: bool,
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
                archives: archives::State::default(),
                found: Vec::new(),
                installed: None,
                measures_sdks: false,
                looking: Task::ready(()),
                removing: None,
                asks_st: false,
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
        view.measures_sdks = false;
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
        self.look(cx);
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
                found.collect::<Vec<_>>()
            })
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

    fn is_busy(&self) -> bool {
        self.archives.working.is_some()
            || !self.downloads.is_empty()
            || !self.setups.is_empty()
            || self.removing.is_some()
    }

    /// The names are there at once, and the sizes later. Those of SDKs take some
    /// seconds, so only if they are shown.
    fn look(&mut self, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        let measures_sdks = self.measures_sdks;
        let projects = projects(cx);
        self.looking = cx.spawn(async move |this, cx| {
            for with_sizes in [false, true] {
                let projects = projects.clone();
                let looking = executor.spawn(async move {
                    let mut found = list(false, &projects);
                    if with_sizes {
                        measure(&mut found, |one| measures_sdks || one.is_program());
                    }
                    found
                });
                let mut found = looking.await;
                let shown = this.update(cx, |this, cx| {
                    let known = this.installed.take().unwrap_or_default();
                    for one in &mut found {
                        let same = known.iter().find(|old| old.package.id == one.package.id);
                        let size = same.and_then(|old| old.package.size);
                        one.package.size = one.package.size.or(size);
                    }
                    this.installed = Some(found);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        });
    }

    /// What is on the disk, `None` before the first look.
    fn installed(&self) -> Option<Vec<Installed>> {
        let mut list = self.installed.clone()?;
        if self.archives.working.is_some() || !self.downloads.is_empty() || !self.setups.is_empty()
        {
            // It is not cut off, but being installed.
            list.retain(|one| !one.package.left_over);
        }
        Some(list)
    }

    /// The versions of a program that Blinkwright has installed.
    fn own_copies(&self, tool: Tool) -> Vec<Installed> {
        let mut list = self.installed().unwrap_or_default();
        list.retain(|one| one.package.managed && one.package.tool() == Some(tool));
        list
    }

    /// Newer ones than this release of Blinkwright knows.
    fn ask_st(&mut self, cx: &mut Context<Self>) {
        self.asks_st = true;
        self.problem = None;
        let asking = cx.background_spawn(async { tools::renew_cube_versions() });
        cx.spawn(async move |this, cx| {
            let result = asking.await;
            this.update(cx, |this, cx| {
                this.asks_st = false;
                this.problem = result.err().map(|why| why.to_string());
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn ask_to_remove(&self, one: &Installed, window: &mut Window, cx: &mut Context<Self>) {
        let package = &one.package;
        let title = package.title();
        let mut question = Question::new(format!("Remove {title}?"));
        if let Some(size) = package.size {
            question = question.lead(format!("This frees {} on the disk.", size_name(size)));
        }
        let mut projects = one.projects.clone();
        if package.is_cube() {
            // The others have a copy of their own already.
            projects.retain(|folder| !folder.join("Drivers/package.xml").is_file());
            if projects.is_empty() && !package.left_over {
                let what = "Your projects keep their drivers";
                let detail = "Each has a copy in its folder Drivers.";
                question = question.note(Tone::Safe, what, detail);
            }
        }
        if !projects.is_empty() {
            let (count, detail) = match projects.len() {
                1 => (
                    "A project needs this version".to_owned(),
                    "It cannot be built until the version is installed again.",
                ),
                count => (
                    format!("{count} projects need this version"),
                    "They cannot be built until the version is installed again.",
                ),
            };
            question = question
                .note(Tone::Warning, count, detail)
                .names(projects.iter().map(|path| path.display().to_string()));
        } else if package.used {
            let detail = "Projects then use another copy on this computer, if there is one.";
            question = question.note(Tone::Warning, "Blinkwright works with it now", detail);
        }
        if !package.left_over {
            question = match package.available {
                true => question.note(Tone::Safe, "You can install it again here", ""),
                false => question.note(
                    Tone::Danger,
                    "This version cannot be installed again from here",
                    "Blinkwright now installs another one.",
                ),
            };
        }
        let (view, id) = (cx.entity(), package.id.clone());
        let remove = move |_: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.remove(id.clone(), cx));
        };
        question.ask(vec![("Remove", Box::new(remove))], window, cx);
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        self.removing = Some(id.clone());
        self.problem = None;
        let mut list = self.installed.iter().flatten();
        let folder = list.find(|one| one.package.id == id);
        let folder = folder.map(|one| one.package.folder.clone());
        let work = cx
            .background_executor()
            .spawn(async move { tools::remove_package(&id) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.removing = None;
                this.problem = match (result, folder) {
                    (Err(why), _) => Some(why.to_string()),
                    (Ok(()), Some(folder)) => store(cx, |settings| {
                        tools::forget_folder(&folder, &mut settings.tools);
                    }),
                    (Ok(()), None) => None,
                };
                // Everybody who shows programs looks again, also this page.
                cx.update_global::<Preferences, _>(|_, _| {});
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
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
            // Drivers of ST are only files.
            let needs_cmake = |this: &mut Self, _: &mut Context<Self>| {
                let mut setups = this.setups.iter();
                setups.any(|(setup, _)| !matches!(setup, Setup::Drivers { .. }))
            };
            if this.update(cx, needs_cmake).unwrap_or(false) {
                Self::wait_for_cmake(&this, cx).await;
            }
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
        let mut found = self.found.iter();
        let lacks_tools = found.any(|one| one.tool == Tool::PicoTools && one.path.is_none());
        if tool == Tool::PicoSdk && lacks_tools {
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
            // Only for Linux on Arm. The website has several.
            None if tool == Tool::StProgrammer && tools::download(tool).is_none() => {
                "Not found. Choose “Linux Arm” there, and install the package in it".into()
            }
            None => "Not found".into(),
        };
        let untried = tools::untried_tool(tool, found.version.as_deref());
        let downloading = self.downloads.get(&tool);
        let own = self.own_copies(tool);
        let buttons = h_flex()
            .flex_none()
            .gap_1()
            .children(self.size_of_used(&own, cx))
            .when(path.is_none() && downloading.is_none(), |buttons| {
                buttons.child(self.get_button(tool, cx))
            })
            .map(|buttons| {
                let own = if self.is_busy() { Vec::new() } else { own };
                if tools::can_choose(tool) {
                    let can_install = path.is_some() && downloading.is_none();
                    let view = cx.entity();
                    return buttons.child(version_button(found, can_install, own, &view, cx));
                }
                buttons.children(remove_button(tool, own, &cx.entity()))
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
                            .child(muted(place, cx).truncate())
                            .children(untried.map(|note| muted(note, cx).whitespace_normal())),
                    )
                    .child(buttons),
            )
            .children(downloading.map(|progress| progress_line(tool, progress, cx)))
    }

    /// How much room the copy takes that is used, if it is Blinkwright's.
    fn size_of_used(&self, own: &[Installed], cx: &App) -> Option<Div> {
        let is_removing = |one: &&Installed| self.removing.as_ref() == Some(&one.package.id);
        if own.iter().any(|one| is_removing(&one)) {
            return Some(working("Removing"));
        }
        let used = own.iter().find(|one| one.package.used)?;
        Some(muted(size_name(used.package.size?), cx).pr_2())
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
    let is_known = !matches!(setup, Setup::Module(_));
    let text = match setup {
        Setup::Sdk(_) => format!("{percent}%, about {} on the disk", tools::SDK_ON_DISK),
        Setup::Drivers { .. } => format!("{percent}%"),
        Setup::Module(_) => "Getting it with west".to_owned(),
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
    can_install: bool,
    own_copies: Vec<Installed>,
    view: &Entity<ToolsView>,
    cx: &App,
) -> impl IntoElement + use<> {
    let (tool, path, copies) = (found.tool, found.path.clone(), found.copies.clone());
    let configured = configured(tool, get(cx)).is_some();
    let own = tools::own_version(tool).filter(|(_, is_there)| can_install && !is_there);
    let own = own
        .zip(tools::download(tool))
        .map(|((version, _), download)| {
            format!("Install {version} ({} MB)", megabytes(download.size))
        });
    let view = view.clone();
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
                let version = version.as_deref().unwrap_or("Unknown version");
                let folder = copy.parent().unwrap_or(copy);
                let label = copy_label(version, copy, folder);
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
            let name = match tool.is_sdk() {
                true => "Choose a folder…",
                false => "Choose a file…",
            };
            menu = menu.item(
                PopupMenuItem::new(name).on_click(move |_, window, cx| choose(tool, window, cx)),
            );
            if !own_copies.is_empty() {
                menu = menu.item(PopupMenuItem::separator());
            }
            let items = own_copies.iter().map(|one| remove_item(one, &view));
            items.fold(menu, PopupMenu::item)
        })
}

/// Asks before it removes one of Blinkwright's copies.
fn remove_item(one: &Installed, view: &Entity<ToolsView>) -> PopupMenuItem {
    let package = &one.package;
    let mut label = match package.left_over {
        true => format!("Remove the rest of {}", package.version),
        false => format!("Remove {}", package.version),
    };
    if let Some(size) = package.size {
        label += &format!(" ({})", size_name(size));
    }
    let (one, view) = (one.clone(), view.clone());
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        view.update(cx, |this, cx| this.ask_to_remove(&one, window, cx));
    })
}

/// For programs whose copy cannot be chosen.
fn remove_button(tool: Tool, own: Vec<Installed>, view: &Entity<ToolsView>) -> Option<AnyElement> {
    let button = Button::new(("remove-tool", tool as usize))
        .ghost()
        .small()
        .icon(crate::pages::Act::Remove.icon())
        .label("Remove");
    let view = view.clone();
    if let [one] = &own[..] {
        let one = one.clone();
        let remove = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.ask_to_remove(&one, window, cx));
        };
        return Some(button.on_click(remove).into_any_element());
    }
    (!own.is_empty()).then(|| {
        let menu = button
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let items = own.iter().map(|one| remove_item(one, &view));
                items.fold(menu, PopupMenu::item)
            });
        menu.into_any_element()
    })
}

fn set_path(tool: Tool, path: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    if let Some(path) = path.as_ref().filter(|path| !tools::is_copy_of(tool, path)) {
        let name = path.file_name().unwrap_or_default().display();
        let message = match tool.is_sdk() {
            true => format!(
                "{name} has no {} in it. Choose its own folder.",
                tool.name()
            ),
            false => format!(
                "{name} is another program. Choose the file {} of {}.",
                tools::program_name(tool),
                tool.name()
            ),
        };
        return window.push_notification(error_note(message), cx);
    }
    change(window, cx, |settings| {
        tools::choose(tool, path, &mut settings.tools)
    });
}

fn choose(tool: Tool, window: &mut Window, cx: &mut App) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: !tool.is_sdk(),
        directories: tool.is_sdk(),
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
            let has_place = one.tool != Tool::EspEmulator || has_idf;
            one.tool.is_for_this_system() && !one.tool.is_sdk() && has_place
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
            .child(self.archives(false, cx))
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
