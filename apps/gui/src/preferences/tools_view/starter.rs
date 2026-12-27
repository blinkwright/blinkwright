//! A starter uses the same downloads and cancellation controls as Settings.
use crate::busy::{hourglass, working};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use client::needs::Needs;
use client::sdk::{self, Choice};
use client::setup::{Check, Package, Setup, inspect, inspect_chip, inspect_choice};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::DropdownMenu as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{CubeChip, Starter};

use super::{Preferences, ToolsView, get, megabytes, progress_line, setup_line};
use crate::{
    preferences::{
        controls::{muted, option},
        versions::{Pick, drivers_menu, versions_menu},
    },
    question::{Tone, note, notice},
    vendor_tools,
};

/// How often to look for programs that the user installs outside.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// What the project is made from.
#[derive(Clone)]
pub(crate) enum Subject {
    Starter(&'static Starter),
    /// An application of Zephyr for it, or for a board that only the user knows. A
    /// sample belongs to the version that it comes from.
    Zephyr {
        board: Option<Box<tools::ZephyrBoard>>,
        version: Option<String>,
    },
    /// CubeMX creates it.
    Cube(CubeChip),
    /// The one that is open, in the parent folder.
    Project,
}

pub(crate) struct StarterTools {
    tools: Entity<ToolsView>,
    parent: PathBuf,
    subject: Subject,
    target_set: bool,
    checks: Vec<Check>,
    /// The versions of Zephyr that can build it, and the one that shall.
    versions: Versions,
    wanted: Option<String>,
    scan: Option<Task<()>>,
    /// What the page shows is older than the last installation or setting.
    is_old: bool,
    /// Only for a project that is open: what made it, and what to do first.
    made_with: String,
    first: Option<String>,
}

/// Searching the boards of all installations takes a moment, so it is done again
/// only after another one was added.
#[derive(Clone, Default)]
struct Versions {
    installed: Vec<PathBuf>,
    choices: Vec<Choice>,
    /// All others that can be installed for it.
    others: Vec<Choice>,
}

impl Versions {
    fn look(self, folder: &Path, board: Option<&tools::ZephyrBoard>) -> Self {
        let installed = tools::zephyr_installations(folder).into_iter();
        let installed: Vec<_> = installed.map(|one| one.folder).collect();
        if !self.choices.is_empty() && self.installed == installed {
            return self;
        }
        let choices = sdk::choices(folder, board);
        Self {
            others: sdk::others(&choices, board),
            choices,
            installed,
        }
    }

    fn chosen(&self, wanted: Option<&str>) -> Option<&Choice> {
        let mut all = self.choices.iter().chain(&self.others);
        let own = wanted.and_then(|id| all.find(|one| one.id == id));
        own.or(self.choices.first())
    }

    /// What the page lists: the good ones, and what the user took of the others.
    fn listed(&self, wanted: Option<&str>) -> Vec<Choice> {
        let mut all = self.choices.clone();
        let chosen = self.chosen(wanted);
        all.extend(chosen.filter(|one| !self.choices.contains(one)).cloned());
        all
    }
}

pub(crate) fn starter_tools(
    parent: PathBuf,
    subject: Subject,
    target_set: bool,
    cx: &mut App,
) -> Entity<StarterTools> {
    let tools = super::view(cx);
    cx.new(|cx| {
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<Preferences>(StarterTools::search)
            .detach();
        let mut panel = StarterTools {
            tools,
            parent,
            subject,
            target_set,
            checks: Vec::new(),
            versions: Versions::default(),
            wanted: None,
            scan: None,
            is_old: false,
            made_with: String::new(),
            first: None,
        };
        panel.search(cx);
        panel.keep_looking(cx);
        panel
    })
}

impl StarterTools {
    /// As on a new computer, for the pictures.
    #[cfg(feature = "measure")]
    pub fn example(&mut self, ask: bool, cx: &mut Context<Self>) {
        for check in &mut self.checks {
            let tool = tools::Tool::ALL.into_iter();
            let tool = tool.into_iter().find(|tool| tool.name() == check.name);
            let download = tool.and_then(tools::download);
            check.found = false;
            check.download_bytes = download.map(|download| download.size);
            check.package = tool
                .zip(download)
                .map(|(tool, download)| Package::new(tool, download));
        }
        // Those that nothing installs would be a lie.
        if matches!(self.subject, Subject::Project) {
            for check in &mut self.checks {
                check.found = check.package.is_none() && check.setup.is_none();
            }
        }
        // Keeps this state.
        self.is_old = false;
        self.scan = Some(Task::ready(()));
        if ask {
            let chosen = self.missing(cx).iter().map(|p| p.tool).collect();
            self.tools.update(cx, |tools, cx| tools.install(chosen, cx));
        }
        cx.notify();
    }

    pub fn can_build(&self) -> bool {
        self.scan.is_none()
            && self.target_set
            && self
                .checks
                .iter()
                .all(|c| c.found || !["build", "create"].contains(&c.purpose))
    }

    /// Whether the program that creates the project is there.
    pub fn can_create(&self) -> bool {
        self.scan.is_none() && self.checks.iter().all(|c| c.found || c.purpose != "create")
    }

    fn inspect(&self, cx: &App) -> Task<(Needs, Versions)> {
        let parent = self.parent.clone();
        let subject = self.subject.clone();
        let (versions, wanted) = (self.versions.clone(), self.wanted.clone());
        let compiler = get(cx).tools.compiler.clone();
        cx.background_executor().spawn(async move {
            let compiler = compiler.as_deref();
            let mut found = Versions::default();
            let checks = match subject {
                Subject::Starter(entry) => {
                    let mut checks = inspect(&parent, entry, compiler);
                    if let (Some(cube), Some(version)) = (entry.cube, wanted.as_deref()) {
                        use_drivers(&mut checks, cube, version);
                    }
                    checks
                }
                Subject::Zephyr { board, version } => {
                    found = versions.look(&parent, board.as_deref());
                    if let Some(version) = version {
                        found.choices.retain(|one| one.id == version);
                        found.others.clear();
                    }
                    let chosen = found.chosen(wanted.as_deref());
                    let checks = chosen.map(|one| inspect_choice(one, board.as_deref(), compiler));
                    checks.unwrap_or_default()
                }
                Subject::Cube(chip) => inspect_chip(&chip, compiler),
                Subject::Project => {
                    return (client::needs::inspect(&parent, compiler), found);
                }
            };
            let needs = Needs {
                checks,
                ..Needs::default()
            };
            (needs, found)
        })
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let result = self.inspect(cx);
        self.is_old = !self.checks.is_empty();
        self.scan = Some(cx.spawn(async move |this, cx| {
            let found = result.await;
            this.update(cx, |this, cx| {
                this.show(found);
                this.scan = None;
                this.is_old = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show(&mut self, (needs, versions): (Needs, Versions)) {
        self.checks = needs.checks;
        self.versions = versions;
        if matches!(self.subject, Subject::Project) {
            // What is missing comes first.
            self.checks.sort_by_key(|check| !check.is_missing());
        }
        self.made_with = needs.made_with;
        self.first = needs.first;
    }

    fn version(&self) -> Option<&Choice> {
        self.versions.chosen(self.wanted.as_deref())
    }

    /// The version that the project file has to name. Empty if there is only one.
    pub fn remembered(&self) -> String {
        let all = self.versions.listed(self.wanted.as_deref());
        sdk::remembered(&self.parent, &all, self.version())
    }

    pub fn use_version(&mut self, id: &str, cx: &mut Context<Self>) {
        self.wanted = Some(id.to_owned());
        self.search(cx);
    }

    /// The version of ST's drivers that the project gets, if it has them.
    fn cube(&self) -> Option<(project::Cube, &str)> {
        let Subject::Starter(entry) = &self.subject else {
            return None;
        };
        let cube = entry.cube?;
        Some((cube, self.wanted.as_deref().unwrap_or(cube.version)))
    }

    /// Another version of ST's drivers than the recommended one, or nothing.
    pub fn drivers(&self) -> String {
        let other = self
            .cube()
            .filter(|(cube, version)| cube.version != *version);
        other.map_or_else(String::new, |(_, version)| version.to_owned())
    }

    fn drivers_list(&self, cx: &Context<Self>) -> Option<Div> {
        let (cube, chosen) = self.cube()?;
        let mut listed = vec![cube.version.to_owned()];
        if chosen != cube.version {
            listed.push(chosen.to_owned());
        }
        let lines = listed.iter().map(|version| {
            let is_there = tools::cube_available(cube.family, version, cube.device);
            let (what, state) = (
                match version == cube.version {
                    true => "Recommended",
                    false => "Another version, which Blinkwright was not tried with",
                },
                match is_there {
                    true => "installed",
                    false => "to install",
                },
            );
            let (view, own) = (cx.entity(), version.clone());
            option(
                SharedString::from(version.clone()),
                format!("STM32Cube{} {version}", cube.family),
                Some(format!("{what} · {state}").into()),
                version == chosen,
                move |_, cx| view.update(cx, |this, cx| this.use_version(&own, cx)),
                cx,
            )
        });
        let lines: Vec<_> = lines.collect();
        let view = cx.entity();
        let pick: Pick = Rc::new(move |version, cx| {
            view.update(cx, |this, cx| this.use_version(version, cx));
        });
        let more = Button::new("other-drivers")
            .small()
            .ghost()
            .label("Another version")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let versions = tools::known_cube_versions(cube.family);
                let is_there =
                    |version: &str| tools::cube_available(cube.family, version, cube.device);
                drivers_menu(menu, &versions, cube.version, is_there, &pick)
            });
        let title = div()
            .flex_1()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child("ST’s drivers");
        let head = h_flex().child(title).child(more);
        Some(v_flex().gap_1().child(head).children(lines))
    }

    /// Without another version there is nothing to ask.
    fn version_list(&self, cx: &Context<Self>) -> Option<Div> {
        let all = self.versions.listed(self.wanted.as_deref());
        if all.len() < 2 && self.versions.others.is_empty() {
            return None;
        }
        let is_nordic = match &self.subject {
            Subject::Zephyr { board, .. } => board
                .as_ref()
                .is_some_and(|board| board.manufacturer == tools::FIRST_MAKERS[0]),
            _ => false,
        };
        let chosen = self.version().map(|one| one.id.clone());
        let lines = all.iter().enumerate().map(|(index, one)| {
            let is_best = index == 0 && is_nordic;
            let (view, id) = (cx.entity(), one.id.clone());
            let is_chosen = chosen.as_ref() == Some(&id);
            option(
                SharedString::from(id.clone()),
                one.name.clone(),
                Some(about(one, is_best).into()),
                is_chosen,
                move |_, cx| view.update(cx, |this, cx| this.use_version(&id, cx)),
                cx,
            )
        });
        let title = div()
            .flex_1()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child("Build it with");
        let ids: Vec<_> = self
            .versions
            .others
            .iter()
            .map(|one| one.id.clone())
            .collect();
        let view = cx.entity();
        let pick: Pick = Rc::new(move |id, cx| {
            view.update(cx, |this, cx| this.use_version(id, cx));
        });
        let more = (!ids.is_empty()).then(|| {
            Button::new("other-versions")
                .small()
                .ghost()
                .label("Another version")
                .dropdown_caret(true)
                .dropdown_menu(move |menu, window, cx| versions_menu(menu, &ids, &pick, window, cx))
        });
        let head = h_flex().child(title).children(more);
        Some(v_flex().gap_1().child(head).children(lines))
    }

    pub fn made_with(&self) -> &str {
        &self.made_with
    }

    pub fn first(&self) -> Option<&str> {
        self.first.as_deref()
    }

    /// Sees programs that came from the website of a vendor, until this page is
    /// closed.
    fn keep_looking(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let looking = this.update(cx, |this, cx| {
                    let complete = this.checks.iter().all(|check| check.found);
                    let busy = this.scan.is_some() || this.tools.read(cx).is_busy();
                    (!complete && !busy).then(|| this.inspect(cx))
                });
                let Ok(looking) = looking else {
                    return;
                };
                let Some(looking) = looking else {
                    continue;
                };
                let (needs, versions) = looking.await;
                this.update(cx, |this, cx| {
                    let found = |checks: &[Check]| -> Vec<bool> {
                        checks.iter().map(|check| check.found).collect()
                    };
                    if this.scan.is_none() && found(&needs.checks) != found(&this.checks) {
                        this.show((needs, versions));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }
}

/// The check of ST's drivers, for another version than the recommended one.
fn use_drivers(checks: &mut [Check], cube: project::Cube, version: &str) {
    let name = format!("STM32Cube{}", cube.family);
    if let Some(check) = checks.iter_mut().find(|check| check.name == name) {
        *check = Check::cube(cube, version);
    }
}

/// Enough to choose without knowing either of them.
fn about(version: &Choice, is_best: bool) -> String {
    let what = match (version.is_nordic(), is_best) {
        (true, true) => "Recommended for Nordic’s chips: Zephyr with Nordic’s own libraries",
        (true, false) => "Zephyr with Nordic’s own libraries, only for Nordic’s chips",
        (false, _) => "Zephyr as its makers publish it, the same for all manufacturers",
    };
    let state = match &version.folder {
        Some(_) => "installed".to_owned(),
        None => format!("to install, {} on the disk", tools::SDK_ON_DISK),
    };
    format!("{what} · {state}")
}

/// What a program is for, in words for somebody who has never seen it.
fn reason(check: &Check) -> &str {
    match check.purpose {
        "build" if matches!(check.setup, Some(Setup::Module(_))) => {
            "A part of Zephyr that this project uses"
        }
        "build" if check.name.starts_with("nRF Connect SDK") => {
            "Nordic’s Zephyr with its tools and compiler"
        }
        "build" if matches!(check.setup, Some(Setup::Drivers { .. })) => {
            "ST’s drivers for your program"
        }
        "build" if matches!(check.setup, Some(Setup::Sdk(_))) => {
            "The system that your program uses, with its tools and compiler"
        }
        "install" => "Needed to install the SDK",
        _ if is_cubemx_package(check) => "ST’s drivers, from which the project is made",
        "create" => "Creates the project",
        "build" if check.name.starts_with("STM32Cube") => "ST’s drivers for your program",
        "build" if check.name == "Pico SDK" => "The library that your program uses",
        "build" if check.name == "Pico tools" => "Raspberry Pi’s programs that finish the build",
        "build" => "Builds your program",
        "rights" => "Lets you use the board without being an administrator",
        "editor" => "Completes your code and shows mistakes while you type",
        "ST-LINK flash" => "Writes the program with an ST-LINK",
        "J-Link alternative" | "J-Link debug" => "Only if you use a J-Link",
        "sharing" => "Lets several programs use your ST-LINK at the same time",
        "debug" => "Runs and debugs the program",
        other => other,
    }
}

/// CubeMX itself installs its packages, so its website does not help.
fn is_cubemx_package(check: &Check) -> bool {
    let program = tools::Tool::CubeMx;
    check.website == program.website() && check.name != program.name()
}

impl StarterTools {
    /// A package is missing that only the installed CubeMX can bring.
    fn needs_cubemx(&self) -> Option<&Check> {
        let missing = || self.checks.iter().filter(|check| !check.found);
        let has_program = !missing().any(|check| check.name == tools::Tool::CubeMx.name());
        missing().find(|check| has_program && is_cubemx_package(check))
    }

    fn row(&self, index: usize, check: &Check, cx: &App) -> Div {
        let theme = cx.theme();
        let optional = check.purpose.starts_with("J-Link");
        let tool = check.package.map(|package| package.tool);
        let active = tool.and_then(|tool| Some((tool, self.tools.read(cx).downloads.get(&tool)?)));
        let setups = &self.tools.read(cx).setups;
        let setup = setups
            .iter()
            .position(|(setup, _)| check.setup.as_ref() == Some(setup));
        let is_running = !check.found && (active.is_some() || setup.is_some());
        let (icon, color) = match check.found {
            true => (IconName::CircleCheck, theme.success),
            false if optional => (IconName::Minus, theme.muted_foreground),
            false => (IconName::CircleAlert, theme.warning),
        };
        let version = check
            .detected_version
            .as_ref()
            .or(check.required_version.as_ref());
        let size = check.download_bytes.map(megabytes);
        let state = match (check.found, size) {
            (true, _) => version.map_or("Installed", String::as_str).to_owned(),
            (false, Some(size)) if size > 0 => format!("{size} MB"),
            (false, _) => version.cloned().unwrap_or_default(),
        };
        let link = check.website;
        let guide = !check.found
            && check.package.is_none()
            && check.setup.is_none()
            && !is_cubemx_package(check);
        let line = h_flex()
            .gap_3()
            .child(match is_running {
                true => div().text_color(theme.primary).child(hourglass()),
                false => div().child(Icon::new(icon).small().text_color(color)),
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .when(!check.found && !optional, |name| {
                                name.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(check.name.clone()),
                    )
                    .child(muted(reason(check).to_owned(), cx).truncate()),
            )
            .child(muted(state, cx).flex_none())
            .when(guide, |line| {
                line.child(
                    Button::new(("guide", index))
                        .small()
                        .icon(crate::pages::Act::Website.icon())
                        .label(if check.purpose == "build" {
                            "Open guide"
                        } else {
                            "Website"
                        })
                        .on_click(move |_, _, cx| cx.open_url(link)),
                )
            });
        let help = check.instructions.filter(|_| !check.found && !optional);
        v_flex()
            .gap_1()
            .child(line)
            .children(active.map(|(tool, active)| progress_line(tool, active, cx)))
            .children(setup.map(|at| setup_line(at, &setups[at].0, &setups[at].1, cx)))
            .children(help.map(|help| div().pl(px(28.)).text_xs().child(help)))
    }

    /// Programs that one click installs.
    fn missing(&self, cx: &App) -> Vec<Package> {
        let tools = self.tools.read(cx);
        let packages = self.checks.iter().filter_map(|check| check.package);
        packages
            .filter(|package| !tools.downloads.contains_key(&package.tool))
            .collect()
    }

    /// Parts of a framework, which its own program installs.
    fn missing_setups(&self, cx: &App) -> Vec<Setup> {
        if !self.tools.read(cx).setups.is_empty() {
            return Vec::new();
        }
        let setups = self.checks.iter().filter_map(|check| check.setup.clone());
        setups.collect()
    }

    fn install_missing(&mut self, cx: &mut Context<Self>) {
        let tools = self.missing(cx).iter().map(|one| one.tool).collect();
        let place = self.version().and_then(|one| one.folder.clone());
        let (setups, folder) = (
            self.missing_setups(cx),
            place.unwrap_or_else(|| self.parent.clone()),
        );
        self.tools.update(cx, |view, cx| {
            view.install_with(tools, setups, folder, cx);
        });
    }

    /// The page then has its own buttons.
    pub fn asks(&self, cx: &App) -> bool {
        self.tools.read(cx).licence.is_some()
    }

    #[cfg(feature = "measure")]
    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| tools.licence = None);
        cx.notify();
    }

    /// The most important button is then the one that installs.
    pub fn can_install(&self, cx: &App) -> bool {
        !self.missing(cx).is_empty()
            || !self.missing_setups(cx).is_empty()
            || self.tools.read(cx).is_busy()
    }

    /// Zephyr lists all its boards the first time, which can take a while.
    fn looks_again(&self, cx: &App) -> bool {
        self.is_old && !self.tools.read(cx).is_busy()
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        if self.looks_again(cx) {
            let detail = "This page then shows what is installed now.";
            return note(Tone::Busy, "Looking again", detail, cx);
        }
        let missing = self.missing(cx);
        let setups = self.missing_setups(cx);
        if !missing.is_empty() || !setups.is_empty() {
            let size = missing.iter().filter_map(|p| tools::download(p.tool));
            let size = megabytes(size.map(|download| download.size).sum());
            let label = match (&missing[..], &setups[..]) {
                ([one], []) if size == 0 => format!("Install {}", one.tool.name()),
                ([one], []) => format!("Install {} ({size} MB)", one.tool.name()),
                ([], [one]) => format!("Install {}", one.name()),
                (_, []) => format!("Install all {} packages ({size} MB)", missing.len()),
                _ => format!("Install all {} parts", missing.len() + setups.len()),
            };
            let explanation = match missing.iter().any(|one| one.tool.may_ask_for_password()) {
                true => {
                    "Linux may ask for your password in its own window, because this changes \
                     the system. Blinkwright does not see it."
                }
                false => "The official packages, only for your user. No administrator is needed.",
            };
            return v_flex()
                .gap_2()
                .items_start()
                .child(
                    Button::new("install-missing")
                        .primary()
                        .icon(crate::pages::Act::Install.icon())
                        .label(label)
                        .on_click(cx.listener(|this, _, _, cx| this.install_missing(cx))),
                )
                .child(muted(explanation, cx));
        }
        let is_open = matches!(self.subject, Subject::Project);
        if self.tools.read(cx).is_busy() {
            let detail = match is_open {
                true => "You can close this and go on working. The installation goes on.",
                false => "You can create the project now. The installation goes on.",
            };
            return note(Tone::Busy, "Installing", detail, cx);
        }
        if is_open {
            return self.state_of_project(cx);
        }
        if !self.target_set {
            return note(
                Tone::Info,
                "Choose a board in the project settings after the creation",
                "",
                cx,
            );
        }
        if self.can_build() {
            let copied = "HAL and CMSIS will be copied into the project’s Drivers folder.";
            let has_drivers = match &self.subject {
                Subject::Starter(entry) => entry.cube.is_some(),
                Subject::Zephyr { .. } | Subject::Cube(_) | Subject::Project => false,
            };
            let detail = if has_drivers { copied } else { "" };
            return note(Tone::Good, "Ready for the first build", detail, cx);
        }
        if let Some(package) = self.needs_cubemx() {
            let title = format!("STM32CubeMX needs {} first", package.name);
            let detail = "Without it, STM32CubeMX cannot create the project. This page sees by \
                          itself when it is there.";
            let open = Button::new("open-cubemx")
                .primary()
                .label("Open STM32CubeMX")
                .on_click(|_, window, cx| vendor_tools::open_cubemx(window, cx));
            return v_flex()
                .gap_2()
                .child(note(Tone::Warning, title, detail, cx))
                .child(h_flex().child(open));
        }
        if !self.can_create() {
            return note(
                Tone::Warning,
                "The program that creates this project is missing",
                "Install it from its website. This page sees by itself when it is there.",
                cx,
            );
        }
        note(
            Tone::Warning,
            "Something for the build is still missing",
            "Follow the guide below. This page sees by itself when it is there. You can also \
             create the project now, and build it later.",
            cx,
        )
    }
}

impl StarterTools {
    /// Nothing is left that Blinkwright can install.
    fn state_of_project(&self, cx: &App) -> Div {
        if self.checks.is_empty() {
            let detail = "Open the folder with its CMakeLists.txt, makefile or project file. Or \
                          write its build command under Build and start.";
            let headline = "Nothing here tells how this project is built";
            return note(Tone::Warning, headline, detail, cx);
        }
        if !self.checks.iter().any(Check::is_missing) {
            return note(Tone::Good, "Everything for the build is installed", "", cx);
        }
        note(
            Tone::Warning,
            "Something for the build is still missing",
            "Get it from its website. This page sees by itself when it is there.",
            cx,
        )
    }
}

impl Render for StarterTools {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(licence) = &self.tools.read(cx).licence {
            return v_flex().child(licence.clone());
        }
        if self.scan.is_some() && self.checks.is_empty() {
            return v_flex()
                .text_sm()
                .child(working("Looking for what this project needs"));
        }
        let checks = self.checks.iter().enumerate();
        let rows: Vec<_> = checks.map(|(i, check)| self.row(i, check, cx)).collect();
        let problem = self.tools.read(cx).problem.clone();
        v_flex()
            .gap_3()
            .children(self.version_list(cx))
            .children(self.drivers_list(cx))
            .child(self.head(cx))
            .children(problem.map(|text| notice(Tone::Danger, text, cx)))
            .child(
                v_flex()
                    .id("starter-requirements")
                    .max_h(px(270.))
                    .gap_2()
                    .text_sm()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Preferences, starter_tools};
    use gpui_kit::{BorrowAppContext as _, TestAppContext};

    /// CubeMX would only write its own file, without any code.
    #[gpui_kit::test]
    fn a_project_of_cubemx_waits_for_its_package(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let chip = project::CubeChip {
            board: String::new(),
            board_file: Default::default(),
            part: "STM32X031K6".into(),
            reference: "STM32X031K6Tx".into(),
            package: "T".into(),
            core: "Cortex-M0".into(),
            flash_kib: 32,
            ram_kib: 4,
            tool: project::CubeTool::CubeMx,
            asks: false,
        };
        let panel = cx.update(|cx| {
            crate::preferences::init(None, cx);
            starter_tools(std::env::temp_dir(), super::Subject::Cube(chip), true, cx)
        });
        cx.run_until_parked();
        panel.update(cx, |panel, _| {
            let is_package = |check: &&mut client::setup::Check| super::is_cubemx_package(check);
            // This computer may have CubeMX or not.
            for check in &mut panel.checks {
                check.found = true;
            }
            assert!(panel.can_create());
            panel.checks.iter_mut().find(is_package).unwrap().found = false;
            assert!(!panel.can_create() && !panel.can_build());
            assert!(panel.needs_cubemx().is_some());
            // Without CubeMX there is nothing to open.
            panel.checks[0].found = false;
            assert!(panel.needs_cubemx().is_none());
        });
    }

    #[gpui_kit::test]
    fn a_board_of_nordic_lets_choose_its_sdk(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("blinkwright-sdks-{}", std::process::id()));
        let id = "nrf54l15dk/nrf54l15/cpuapp";
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".west/config", "");
        let version = "VERSION_MAJOR = 4\nVERSION_MINOR = 1\nPATCHLEVEL = 0\n";
        write("zephyr/VERSION", version);
        let board = "zephyr/boards/nordic/nrf54l15dk/a.yaml";
        write(board, &format!("identifier: {id}\narch: arm\n"));
        let panel = cx.update(|cx| {
            crate::preferences::init(None, cx);
            let board = tools::known_board(id).unwrap().board.clone();
            let subject = super::Subject::Zephyr {
                board: Some(Box::new(board)),
                version: None,
            };
            starter_tools(folder.clone(), subject, true, cx)
        });
        cx.run_until_parked();
        let nordic = panel.read_with(cx, |panel, _| {
            assert_eq!(panel.remembered(), "zephyr-4.1.0", "it is there already");
            let mut all = panel.versions.choices.iter();
            all.find(|one| one.is_nordic()).unwrap().clone()
        });
        // An older one can be taken too, and is then in the list.
        panel.update(cx, |panel, cx| panel.use_version("ncs-2.9.0", cx));
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.remembered(), "ncs-2.9.0");
            let listed = panel.versions.listed(Some("ncs-2.9.0"));
            assert!(listed.iter().any(|one| one.id == "ncs-2.9.0"));
        });
        panel.update(cx, |panel, cx| panel.use_version(&nordic.id, cx));
        cx.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.remembered(), nordic.id);
            assert_eq!(panel.checks[0].name, nordic.name);
            // One click installs it, unless this computer has it.
            assert_eq!(panel.checks[0].setup.is_some(), nordic.folder.is_none());
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn rechecks_the_selected_compiler_without_creating_files(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("blinkwright-check-{}", std::process::id()));
        let panel = cx.update(|cx| {
            crate::preferences::init(None, cx);
            cx.global_mut::<Preferences>().settings.tools.compiler =
                Some(folder.join("missing-gcc"));
            starter_tools(
                folder.clone(),
                super::Subject::Starter(project::starter("emulator").unwrap()),
                true,
                cx,
            )
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let compiler = &panel.read(cx).checks[0];
            // Another copy is not taken without a word, but one can be installed.
            assert!(!compiler.found);
            let can_install = tools::download(tools::Tool::Compiler).is_some();
            assert_eq!(compiler.package.is_some(), can_install);
            cx.update_global::<Preferences, _>(|prefs, _| {
                prefs.settings.tools.compiler = Some(std::env::current_exe().unwrap());
            });
        });
        // The old list has no button to install in the meantime.
        panel.update(cx, |panel, cx| {
            panel.search(cx);
            assert!(panel.looks_again(cx));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(panel.read(cx).checks[0].found);
            assert!(!panel.read(cx).looks_again(cx));
        });
        assert!(!folder.exists());
    }
}
