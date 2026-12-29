//! One draft shared across target selection, examples, location and tool review.
mod offer;
mod samples;
mod target;

use crate::busy::busy;
use crate::finder::{self, Finder, Picked};
use crate::preferences::{
    StarterTools, Subject,
    controls::{choice, muted, option},
    starter_tools,
};
use crate::question::{Tone, note, notice};
use crate::targets::{Entry, Framework, List};
use crate::vendor_tools;
use api::ChipEntry;
use client::samples::{self as sdk_samples, Sample};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{CubeChip, CubeTool, Starter, starters};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};
use target::{Found, KINDS, Target};
use tools::ZephyrBoard;

#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    New,
    Examples,
    Demo,
}
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Step {
    Target,
    Application,
    Details,
    Review,
}
const STEPS: [(Step, &str); 4] = [
    (Step::Target, "Board or chip"),
    (Step::Application, "First program"),
    (Step::Details, "Name and place"),
    (Step::Review, "Tools"),
];
/// A project was created in this folder.
pub struct Created(pub PathBuf);

impl EventEmitter<Created> for Wizard {}

type Open = Rc<dyn Fn(PathBuf, bool, &mut Window, &mut App)>;

pub struct Wizard {
    step: Step,
    filter: usize,
    /// `None` shows all.
    framework: Option<Framework>,
    query: Entity<InputState>,
    name: Entity<InputState>,
    zephyr: Entity<InputState>,
    /// All that can be chosen, and the key of what is.
    list: List<Target>,
    chosen: String,
    /// Chips that only a search shows.
    hidden: usize,
    scan: Option<Task<()>>,
    /// What stands above all others, without the boards of the last projects.
    first: offer::First,
    recent: Vec<String>,
    finder: Entity<Finder>,
    /// Found before the lists were complete.
    connected: Option<client::FoundTarget>,
    /// What was typed into the search for the connected board.
    searched: SharedString,
    defines: Entity<InputState>,
    light: Entity<InputState>,
    profile: usize,
    optimization: usize,
    probe: usize,
    /// Shows what most people never change.
    advanced: bool,
    parent: Option<PathBuf>,
    /// The user wants a repository, which is only possible in some places.
    git: bool,
    can_have_git: bool,
    git_look: Option<Task<()>>,
    /// Being created, which takes a moment with a repository.
    creating: bool,
    selected: Option<&'static Starter>,
    /// The board of Zephyr, and whether its light shall blink.
    board: Option<ZephyrBoard>,
    blink: bool,
    /// Copied in place of the empty program and the light.
    sample: Option<Sample>,
    /// Those for the board, or `None` while they are searched.
    samples: Option<Vec<Sample>>,
    sample_search: Option<Task<()>>,
    sample_query: Entity<InputState>,
    /// A chip without a project of its own.
    chip: Option<ChipEntry>,
    /// All chips that an installed CubeMX knows.
    catalog: Rc<Vec<CubeChip>>,
    /// CubeMX creates the project for this chip, in place of a starter.
    cube: Option<CubeChip>,
    pub tools: Option<Entity<StarterTools>>,
    watching: Option<Subscription>,
    problem: Option<String>,
    open: Open,
}

pub fn open(
    start: Start,
    parent: Option<PathBuf>,
    open: impl Fn(PathBuf, bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Wizard> {
    let query = cx.new(|cx| {
        InputState::new(window, cx).placeholder("Search by part, board, framework or example")
    });
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Project name")
            .default_value(if start == Start::Demo {
                "motor-demo"
            } else {
                ""
            })
    });
    let zephyr = cx.new(|cx| InputState::new(window, cx).placeholder("nrf52840dk/nrf52840"));
    let defines = cx.new(|cx| InputState::new(window, cx).placeholder("USE_UART DEBUG_LEVEL=2"));
    let light = cx.new(|cx| InputState::new(window, cx).placeholder("Such as PA5"));
    let sample_query =
        cx.new(|cx| InputState::new(window, cx).placeholder("Search, like bluetooth uart"));
    let view = cx.new(|cx| {
        for input in [&query, &name, &zephyr, &defines, &light, &sample_query] {
            cx.subscribe_in(
                input,
                window,
                |this: &mut Wizard, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.problem = None;
                        this.refresh(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.next(window, cx),
                    _ => {}
                },
            )
            .detach();
        }
        let finder = cx.new(|cx| Finder::new(true, cx));
        cx.observe(&finder, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &finder,
            window,
            |this: &mut Wizard, _, picked: &Picked, window, cx| {
                this.show_connected(&picked.0, window, cx);
            },
        )
        .detach();
        Wizard {
            finder,
            connected: None,
            searched: SharedString::default(),
            step: if start == Start::Demo {
                Step::Details
            } else {
                Step::Target
            },
            filter: if start == Start::Examples { 2 } else { 0 },
            selected: (start == Start::Demo).then(|| project::starter("emulator").unwrap()),
            catalog: Rc::default(),
            cube: None,
            framework: None,
            query,
            zephyr,
            list: List::default(),
            chosen: String::new(),
            hidden: 0,
            scan: None,
            first: offer::First::new(),
            recent: Vec::new(),
            board: None,
            blink: false,
            sample: None,
            samples: None,
            sample_search: None,
            sample_query,
            chip: None,
            defines,
            light,
            profile: 0,
            optimization: 0,
            probe: 0,
            advanced: crate::pages::shows_details(cx),
            name,
            parent,
            git: true,
            can_have_git: false,
            git_look: None,
            creating: false,
            tools: None,
            watching: None,
            problem: None,
            open: Rc::new(open),
        }
    });
    view.update(cx, |this, cx| {
        this.look_for_git(cx);
        if start != Start::Demo {
            // Nobody waits for the files of the SDKs to see most boards.
            this.show(&target::built_in());
            this.refresh(cx);
            this.look(window, cx);
        }
    });
    let dialog_view = view.clone();
    // One dialog at a time, for example not above the first steps.
    window.close_all_dialogs(cx);
    crate::pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(crate::pages::WIDE)
            .p_0()
            .centered()
            .on_ok(|_, _, _| false)
            .overlay_closable(false)
            .close_button(false)
            .child(dialog_view.clone())
    });
    let initial = view.clone();
    window.defer(cx, move |window, cx| {
        initial.update(cx, |this, cx| this.focus(window, cx))
    });
    view
}

/// Its parent exists, so it can be created together with the project.
fn is_new_folder(path: &Path) -> bool {
    !path.exists() && path.parent().is_some_and(Path::is_dir)
}

fn fits(framework: Option<Framework>) -> impl Fn(&Entry<Target>) -> bool {
    move |entry| framework.is_none_or(|one| entry.frameworks.contains(&one))
}

impl Wizard {
    #[cfg(any(test, feature = "measure"))]
    pub fn step(&self) -> Step {
        self.step
    }

    #[cfg(feature = "measure")]
    pub fn choose_cube(&mut self, chip: CubeChip, window: &mut Window, cx: &mut Context<Self>) {
        self.query
            .update(cx, |input, cx| input.set_value(&chip.part[..9], window, cx));
        let key = chip.name().to_lowercase();
        self.refresh(cx);
        self.choose(&Target::Cube(chip), window, cx);
        self.chosen = key;
    }

    #[cfg(feature = "measure")]
    pub fn search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query
            .update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        self.refresh(cx);
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn set_light(&mut self, pin: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.light
            .update(cx, |input, cx| input.set_value(pin.to_owned(), window, cx));
    }

    #[cfg(feature = "measure")]
    pub fn sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name
            .update(cx, |input, cx| input.set_value("sensor", window, cx));
    }

    #[cfg(feature = "measure")]
    pub fn tools_example(&mut self, ask: Option<bool>, cx: &mut Context<Self>) {
        if let Some(tools) = self.tools.clone() {
            tools.update(cx, |tools, cx| match ask {
                Some(ask) => tools.example(ask, cx),
                None => tools.back(cx),
            });
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        let input = match self.step {
            Step::Target => &self.query,
            Step::Details => &self.name,
            _ => return,
        };
        input.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn select(&mut self, entry: &'static Starter, cx: &mut Context<Self>) {
        self.selected = Some(entry);
        self.chosen = entry.target_name().to_lowercase();
        self.cube = None;
        self.board = None;
        self.chip = None;
        self.problem = None;
        cx.notify();
    }

    /// Shows what fits the search and the tab.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value();
        let kind = self.filter;
        let fits = fits(self.framework);
        let shown = |entry: &Entry<Target>| entry.item.is_kind(kind) && fits(entry);
        // A chip without any start would only be in the way of those who look
        // around. Who knows its name finds it.
        let starts = |entry: &Entry<Target>| shown(entry) && !entry.frameworks.is_empty();
        self.hidden = 0;
        if query.trim().is_empty() {
            let all = self.list.all();
            self.hidden = all.filter(|e| shown(e) && e.frameworks.is_empty()).count();
            self.list.filter(&query, starts);
        } else {
            self.list.filter(&query, shown);
        }
        cx.notify();
    }

    /// Changes the list while somebody may be reading it.
    fn change_list(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        let place = self.list.place();
        change(self);
        self.offer();
        self.refresh(cx);
        if let Some(place) = place {
            self.list.go_to(&place);
        }
    }

    /// Shows only targets with projects for it. What was chosen stays if it is
    /// one of them.
    pub fn choose_framework(
        &mut self,
        framework: Option<Framework>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.framework = framework;
        self.refresh(cx);
        let Some(entry) = self.list.get(&self.chosen).cloned() else {
            return;
        };
        match fits(framework)(&entry) {
            true => self.choose(&entry.item, window, cx),
            false => self.clear(),
        }
    }

    /// One name can have several starters. The one that was asked for wins.
    fn wanted_starter(&self, entry: &'static Starter) -> &'static Starter {
        let name = entry.target_name();
        let mut all = starters();
        let wanted = self.framework.and_then(|framework| {
            all.find(|one| target::framework(one) == framework && one.target_name() == name)
        });
        wanted.unwrap_or(entry)
    }

    fn clear(&mut self) {
        self.selected = None;
        self.cube = None;
        self.board = None;
        self.chip = None;
        self.chosen.clear();
    }

    fn choose(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        self.clear();
        match target {
            Target::Starter(entry) => {
                if entry.id == "zephyr" {
                    self.zephyr
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.select(self.wanted_starter(entry), cx);
            }
            Target::Board(board) => self.select_board(board, window, cx),
            Target::Cube(chip) => self.select_cube(chip.clone(), cx),
            Target::Chip(chip) => self.chip = Some(chip.clone()),
        }
        self.problem = None;
        cx.notify();
    }

    fn select_board(&mut self, board: &ZephyrBoard, window: &mut Window, cx: &mut Context<Self>) {
        self.zephyr
            .update(cx, |input, cx| input.set_value(&board.id, window, cx));
        self.selected = project::starter("zephyr").ok();
        self.blink = board.has_led;
        self.board = Some(board.clone());
        self.sample = None;
        self.find_samples(board.id.clone(), cx);
        cx.notify();
    }

    /// Lets CubeMX create the project, also for the chip of a starter.
    pub fn select_cube(&mut self, chip: CubeChip, cx: &mut Context<Self>) {
        self.cube = Some(chip);
        self.problem = None;
        cx.notify();
    }

    /// `None` if CubeMX creates the project.
    fn starter(&self) -> Option<&'static Starter> {
        self.selected.filter(|_| self.cube.is_none())
    }

    fn has_target(&self) -> bool {
        self.has_start() || self.chip.is_some()
    }

    /// Something creates a project for the target.
    fn has_start(&self) -> bool {
        self.selected.is_some() || self.cube.is_some()
    }

    fn label(&self, cx: &App) -> String {
        match (self.selected, &self.cube, &self.chip) {
            (Some(entry), ..) => self.target_label(entry, cx),
            (None, Some(chip), _) => chip.name().to_owned(),
            (None, None, Some(chip)) => chip.name.clone(),
            (None, None, None) => String::new(),
        }
    }

    /// The packages of the chosen chip, or only the one on the chosen board.
    pub(crate) fn packages(&self) -> Vec<CubeChip> {
        let (part, board) = match (self.selected, &self.cube) {
            (Some(entry), _) if entry.stm32() => (entry.chip, entry.board().unwrap_or_default()),
            (None, Some(chip)) => (chip.part.as_str(), chip.board.as_str()),
            _ => return Vec::new(),
        };
        let is_it = |chip: &&CubeChip| match board {
            "" => chip.part == part && chip.board.is_empty(),
            board => chip.board.eq_ignore_ascii_case(board),
        };
        let chips = self.catalog.iter().filter(is_it);
        chips.cloned().collect()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn finder(&self) -> &Entity<Finder> {
        &self.finder
    }

    #[cfg(test)]
    pub fn chosen(&self) -> &str {
        &self.chosen
    }

    #[cfg(test)]
    pub fn board(&self) -> Option<&ZephyrBoard> {
        self.board.as_ref()
    }

    #[cfg(test)]
    pub fn choose_board(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let entry = self.list.get(id).cloned().unwrap();
        self.choose(&entry.item, window, cx);
        self.chosen = entry.key;
    }

    #[cfg(test)]
    pub fn starter_id(&self) -> Option<&'static str> {
        self.selected.map(|starter| starter.id)
    }

    #[cfg(test)]
    pub fn target_names(&self) -> Vec<String> {
        self.list.shown().map(|one| one.name.to_string()).collect()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Step::Target, window, cx);
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn set_catalog(&mut self, chips: Vec<CubeChip>, cx: &mut Context<Self>) {
        self.scan = None;
        let found = Found {
            cubes: chips,
            ..Found::default()
        };
        self.list.set(target::entries(&found));
        self.catalog = Rc::new(found.cubes);
        self.refresh(cx);
    }

    fn target_label(&self, entry: &Starter, cx: &App) -> String {
        if let Some(board) = &self.board {
            return board.name.clone();
        }
        if entry.id == "zephyr" {
            let value = self.zephyr.read(cx).value();
            if !value.trim().is_empty() {
                return value.trim().to_owned();
            }
        }
        entry.target_name()
    }

    fn options(&self, cx: &App) -> project::Creation {
        let mut options = project::Creation::default();
        let Some(entry) = self.starter() else {
            return options;
        };
        if entry.id == "zephyr" {
            options.zephyr_board = self.zephyr.read(cx).value().trim().to_owned();
            options.blink = self.blink && self.board.is_some();
            if let Some(tools) = self.tools.as_ref().filter(|_| self.step == Step::Review) {
                options.zephyr = tools.read(cx).remembered();
            }
        } else if entry.stm32() {
            if entry.has_free_light() {
                options.light = self.light.read(cx).value().trim().to_owned();
            }
            if let Some(tools) = self.tools.as_ref().filter(|_| self.step == Step::Review) {
                options.drivers = tools.read(cx).drivers();
            }
            options.probe = ["auto", "stlink", "jlink"][self.probe].into();
            options.release = self.profile % 2 == 1;
            options.analyze = self.profile >= 2;
            if self.optimization != 0 {
                options.optimization = project::OPTIMIZATIONS[self.optimization - 1].into();
            }
            options.defines = self
                .defines
                .read(cx)
                .value()
                .split_whitespace()
                .map(str::to_string)
                .collect();
        }
        options
    }

    fn destination(&self, cx: &App) -> Result<PathBuf, String> {
        let name = self.name.read(cx).value();
        project::validate_name(name.trim())?;
        if let Some(entry) = self.starter() {
            self.options(cx).validate(entry)?;
        }
        let root = self
            .parent
            .as_ref()
            .filter(|p| p.is_dir() || is_new_folder(p))
            .ok_or("Choose an existing project location.")?;
        let path = root.join(name.trim());
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("This folder already exists. Choose a different name or location.".into());
        }
        Ok(path)
    }

    #[cfg(test)]
    pub(crate) fn without_git(&mut self) {
        self.git = false;
    }

    fn show(&mut self, found: &Found) {
        let entries = target::entries(found);
        self.first = offer::first(&entries, found);
        self.list.set(entries);
        self.offer();
    }

    fn offer(&mut self) {
        let is_known = |key: &str| self.list.get(key).is_some();
        let first = offer::after_recent(&self.first, &self.recent, is_known);
        self.list.offer(first);
    }

    /// The boards of these projects come first in the list.
    pub fn used_lately(&mut self, projects: Vec<PathBuf>, cx: &mut Context<Self>) {
        let look = cx.background_spawn(async move { offer::recent(&projects) });
        cx.spawn(async move |this, cx| {
            let recent = look.await;
            this.update(cx, |this, cx| {
                this.change_list(cx, |this| this.recent = recent);
            })
            .ok();
        })
        .detach();
    }

    /// Reads the lists of all programs that know chips or boards.
    fn look(&mut self, window: &Window, cx: &mut Context<Self>) {
        let folder = self.parent.clone().unwrap_or_default();
        let look = cx.background_executor().spawn(async move {
            // The list of all boards does not wait for the boards of one folder.
            let is_open = client::lately::answers(&folder);
            let folder = if is_open { folder } else { PathBuf::new() };
            let found = target::look(&folder);
            let entries = target::entries(&found);
            let first = offer::first(&entries, &found);
            (entries, first, found.cubes)
        });
        self.scan = Some(cx.spawn_in(window, async move |this, cx| {
            let (entries, first, cubes) = look.await;
            this.update_in(cx, |this, window, cx| {
                this.scan = None;
                this.change_list(cx, |this| {
                    this.list.set(entries);
                    this.first = first;
                    this.catalog = Rc::new(cubes);
                    this.renew_board();
                });
                if let Some(target) = this.connected.take() {
                    this.show_connected(&target, window, cx);
                }
            })
            .ok();
        }));
    }

    /// The board may have been chosen before the installed SDK told about it.
    fn renew_board(&mut self) {
        let Some(own) = &mut self.board else {
            return;
        };
        if let Some(Target::Board(board)) = self.list.get(&own.id.to_lowercase()).map(|e| &e.item) {
            self.blink &= board.has_led;
            own.clone_from(board);
        }
    }

    /// Chooses the connected board, or shows all that it can be.
    pub fn show_connected(
        &mut self,
        target: &client::FoundTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scan.is_some() {
            self.connected = Some(target.clone());
        }
        self.filter = 0;
        self.list.choose_maker(None);
        let mut query = finder::query(&mut self.list, target, fits(self.framework));
        if query.is_none() {
            // A connected board is worth more than a filter without it.
            self.framework = None;
            query = finder::query(&mut self.list, target, |_| true);
        }
        let query = query.unwrap_or_else(|| target.search.clone());
        self.searched = query.clone().into();
        self.query
            .update(cx, |input, cx| input.set_value(query, window, cx));
        self.refresh(cx);
        let key = finder::entry(&self.list, target, fits(self.framework));
        let found = key.and_then(|key| self.list.get(&key).cloned());
        if let Some(entry) = found {
            self.choose(&entry.item, window, cx);
            self.chosen.clone_from(&entry.key);
            self.list.reveal(&entry.key);
        } else {
            // Of the family that is shown now, nothing is chosen yet.
            self.clear();
        }
        cx.notify();
    }

    /// A project inside a repository belongs to that one.
    fn look_for_git(&mut self, cx: &mut Context<Self>) {
        self.can_have_git = false;
        let Some(parent) = self.parent.clone() else {
            return;
        };
        let look = cx
            .background_executor()
            .spawn(async move { versions::can_start(&parent) });
        self.git_look = Some(cx.spawn(async move |this, cx| {
            let can = look.await;
            this.update(cx, |this, cx| {
                this.can_have_git = can;
                cx.notify();
            })
            .ok();
        }));
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;

        self.problem = None;
        self.focus(window, cx);
        cx.notify();
    }

    pub fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = match self.step {
            Step::Target => {
                if !self.is_shown() {
                    let query = self.query.read(cx).value();
                    let Some(only) = self.list.only(&query).cloned() else {
                        return;
                    };
                    self.chosen = only.key;
                    self.choose(&only.item, window, cx);
                }
                Step::Application
            }
            Step::Application if self.asks_itself() || !self.has_start() => return,
            Step::Application => Step::Details,
            Step::Details => {
                if let Err(message) = self.destination(cx) {
                    self.problem = Some(message);
                    cx.notify();
                    return;
                }
                let (subject, target_set) = match (&self.cube, self.selected) {
                    (Some(chip), _) => (Subject::Cube(chip.clone()), true),
                    (None, Some(entry)) if entry.id == "zephyr" => {
                        let id = self.options(cx).zephyr_board;
                        let known = || tools::known_board(&id).map(|one| one.board.clone());
                        let board = self.board.clone().or_else(known);
                        let subject = Subject::Zephyr {
                            board: board.map(Box::new),
                            version: self.sample.as_ref().map(|sample| sample.version.clone()),
                        };
                        (subject, !id.is_empty())
                    }
                    (None, Some(entry)) => (Subject::Starter(entry), true),
                    (None, None) => return,
                };
                let tools = starter_tools(self.parent.clone().unwrap(), subject, target_set, cx);
                self.watching = Some(cx.observe(&tools, |_, _, cx| cx.notify()));
                self.tools = Some(tools);
                Step::Review
            }
            Step::Review => return,
        };
        self.go(step, window, cx);
    }

    /// The chosen target is one of those that the list shows.
    fn is_shown(&self) -> bool {
        self.has_target() && self.list.shown().any(|entry| entry.key == self.chosen)
    }

    pub fn create(&mut self, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.step != Step::Review || self.creating || !self.can_create(cx) {
            return;
        }
        if build && !self.can_build(cx) {
            return;
        }
        if let Err(message) = self.make_parent(cx) {
            self.problem = Some(message);
            return cx.notify();
        }
        if let Some(chip) = self.cube.clone() {
            return self.create_with_cube(chip, build, window, cx);
        }
        if let (Some(sample), Some(board)) = (self.sample.clone(), self.board.clone()) {
            return self.create_from_sample(sample, board.id, build, window, cx);
        }
        let Some(entry) = self.selected else { return };
        let result = self.destination(cx).and_then(|_| {
            self.options(cx).create(
                self.parent.as_ref().unwrap(),
                self.name.read(cx).value().trim(),
                entry.id,
            )
        });
        self.created(result, build, window, cx);
    }

    fn created(
        &mut self,
        result: Result<PathBuf, String>,
        build: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(path) = &result {
            name_probe(path, self.probe_to_name(cx));
        }
        match result {
            Ok(path) if self.git && self.can_have_git => self.add_git(path, build, window, cx),
            Ok(path) => self.finish(path, build, window, cx),
            Err(message) => {
                self.problem = Some(message);
                cx.notify();
            }
        }
    }

    /// The suggested folder for projects does not exist before the first one.
    fn make_parent(&self, cx: &App) -> Result<(), String> {
        self.destination(cx)?;
        let parent = self.parent.as_deref().unwrap_or(Path::new(""));
        if parent.is_dir() {
            return Ok(());
        }
        std::fs::create_dir(parent).map_err(|error| {
            format!(
                "Cannot create {}. {}",
                parent.display(),
                storage::explain(&error)
            )
        })
    }

    fn create_from_sample(
        &mut self,
        sample: Sample,
        board: String,
        build: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let created = self.destination(cx).and_then(|_| {
            let name = self.name.read(cx).value();
            let parent = self.parent.as_ref().unwrap();
            sdk_samples::create(parent, name.trim(), &sample, &board)
        });
        self.created(created, build, window, cx);
    }

    /// The probe of the connected board, unless the user went on to another one.
    fn probe_to_name(&self, cx: &App) -> Option<String> {
        let same = self.query.read(cx).value() == self.searched;
        let probe = self.finder.read(cx).probe_to_name();
        probe.filter(|_| same).map(str::to_owned)
    }

    /// Whether CubeMX needs its window for the chosen chip.
    fn asks_itself(&self) -> bool {
        self.cube.as_ref().is_some_and(|chip| chip.asks)
    }

    pub fn can_create(&self, cx: &App) -> bool {
        let tools = self.tools.as_ref();
        self.cube.is_none() || tools.is_some_and(|tools| tools.read(cx).can_create())
    }

    fn create_with_cube(
        &mut self,
        chip: CubeChip,
        build: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(message) = self.destination(cx) {
            self.problem = Some(message);
            return cx.notify();
        }
        self.creating = true;
        self.problem = None;
        cx.notify();
        let parent = self.parent.clone().unwrap_or_default();
        let name = self.name.read(cx).value().trim().to_owned();
        let with_git = self.git && self.can_have_git;
        let probe = self.probe_to_name(cx);
        let work = cx.background_executor().spawn(async move {
            let created = client::cubemx::create(&parent, &name, &chip, &|| false)?;
            name_probe(&created.project, probe);
            let start = || versions::start_project(&created.folder);
            let git = with_git.then(start).flatten();
            Ok::<_, String>((created, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.creating = false;
                match result {
                    Ok((created, git)) => {
                        let build = build && created.note.is_none();
                        this.finish(created.project, build, window, cx);
                        for note in created.note.into_iter().chain(git) {
                            let note = Notification::warning(note).autohide(false);
                            window.push_notification(note, cx);
                        }
                    }
                    Err(why) => this.problem = Some(why),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Without a repository the project is still complete, so problems are only
    /// told.
    fn add_git(&mut self, path: PathBuf, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = true;
        cx.notify();
        let folder = path.clone();
        let start = cx
            .background_executor()
            .spawn(async move { versions::start_project(&folder) });
        cx.spawn_in(window, async move |this, cx| {
            let note = start.await;
            this.update_in(cx, |this, window, cx| {
                this.creating = false;
                this.finish(path, build, window, cx);
                if let Some(note) = note {
                    window.push_notification(Notification::warning(note), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn finish(&mut self, path: PathBuf, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        // An existing project was only opened.
        if self.step == Step::Review
            && let Some(parent) = self.parent.clone()
        {
            cx.emit(Created(parent));
        }
        let open = self.open.clone();
        window.defer(cx, move |window, cx| open(path, build, window, cx));
    }

    pub fn can_build(&self, cx: &App) -> bool {
        self.tools
            .as_ref()
            .is_some_and(|tools| tools.read(cx).can_build())
    }

    fn browse(&mut self, window: &Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose project location".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(path) = paths.pop()
            {
                this.update_in(cx, |this, window, cx| {
                    if this.step == Step::Details {
                        this.parent = Some(path);
                        this.look_for_git(cx);
                        this.look(window, cx);
                        this.problem = None;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn framework_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (view, chosen) = (cx.entity(), self.framework);
        let name = chosen.map_or("Any", Framework::name);
        Button::new("framework")
            .small()
            .outline()
            .debug_selector(|| "framework".into())
            .label(format!("Framework: {name}"))
            .selected(chosen.is_some())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let all = Framework::ALL.into_iter().map(Some);
                for framework in std::iter::once(None).chain(all) {
                    let view = view.clone();
                    let text = match framework {
                        Some(one) => format!("{} · {}", one.name(), one.about()),
                        None => "Any".to_owned(),
                    };
                    let item = PopupMenuItem::new(text).checked(framework == chosen);
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| this.choose_framework(framework, window, cx));
                    }));
                }
                menu
            })
    }

    fn target(&self, cx: &Context<Self>) -> Div {
        let view = cx.entity();
        let tabs = choice("target-types", KINDS, self.filter, move |filter, _, cx| {
            view.update(cx, |this, cx| {
                this.filter = filter;
                this.refresh(cx);
            });
        });
        let count = match self.scan.is_some() {
            true => format!("{} found, looking for more", self.list.len()),
            false if self.list.len() == 1 => "1 found".to_owned(),
            false if self.hidden > 0 => format!(
                "{} to start from · search for {} other chips",
                self.list.len(),
                self.hidden
            ),
            false => format!("{} found", self.list.len()),
        };
        let (view, other) = (cx.entity(), cx.entity());
        let list = self.list.view(
            &self.chosen,
            move |maker, _, cx| {
                view.update(cx, |this, cx| {
                    this.list.choose_maker(maker);
                    this.refresh(cx);
                });
            },
            move |entry, window, cx| {
                other.update(cx, |this, cx| {
                    this.choose(&entry.item, window, cx);
                    this.chosen.clone_from(&entry.key);
                });
            },
            cx,
        );
        let without_cube = self.scan.is_none()
            && self.catalog.is_empty()
            && self.filter < 2
            && tools::Tool::CubeMx.is_for_this_system();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            // Without a probe, the button could only disappoint.
            .when(self.finder.read(cx).has_probe(), |page| {
                page.child(
                    h_flex()
                        .gap_3()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .text_sm()
                        .child("A board is connected. You need not search for its name.")
                        .child(Finder::button(&self.finder, cx)),
                )
            })
            .children(Finder::results(&self.finder, cx))
            .child(Input::new(&self.query).cleanable(true))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(tabs)
                            .child(self.framework_menu(cx)),
                    )
                    .child(match self.scan.is_some() {
                        true => busy(count, cx),
                        false => muted(count, cx),
                    }),
            )
            .child(list)
            .when(without_cube, |page| {
                let more =
                    "With STM32CubeMX, a project for an STM32 can also begin with a file for pins and clocks.";
                page.child(muted(more, cx))
            })
    }

    fn hardware(&self) -> String {
        match (&self.board, self.selected, &self.cube, &self.chip) {
            (Some(board), ..) => format!("{} · {}", board.id, board.manufacturer),
            (_, Some(entry), ..) => entry.hardware(),
            (_, _, Some(chip), _) => chip.hardware(),
            (.., Some(chip)) => chip.manufacturer.clone(),
            _ => String::new(),
        }
    }

    /// The empty program or the light, for a board of Zephyr.
    fn zephyr_examples(&self, board: &ZephyrBoard, cx: &Context<Self>) -> Div {
        let example = |blink: bool, title: &'static str, about: &'static str| {
            let view = cx.entity();
            option(
                title,
                title,
                Some(about.into()),
                self.blink == blink && self.sample.is_none(),
                move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.blink = blink;
                        this.sample = None;
                        cx.notify();
                    });
                },
                cx,
            )
        };
        v_flex()
            .gap_1()
            .when(board.has_led, |list| {
                let about = "Toggle the LED that the board describes.";
                list.child(example(true, "Blink · Zephyr", about))
            })
            .child(example(
                false,
                "Empty · Zephyr",
                "A main function, and nothing that needs the board.",
            ))
            .child(self.sample_list(cx))
    }

    /// Nothing creates a project for only the chip, but there are other ways.
    fn ways(&self, chip: &ChipEntry, cx: &Context<Self>) -> Div {
        let boards = self.list.all().filter_map(|entry| match &entry.item {
            Target::Board(board) if board.has_chip(&chip.name) => Some((entry, board)),
            _ => None,
        });
        let boards = boards.enumerate().map(|(index, (entry, board))| {
            let view = cx.entity();
            let is_chosen = self.board.as_ref() == Some(board);
            let board = board.clone();
            option(
                ("start-board", index),
                entry.name.clone(),
                Some(entry.about.clone()),
                is_chosen,
                move |window, cx| {
                    view.update(cx, |this, cx| this.select_board(&board, window, cx));
                },
                cx,
            )
        });
        let boards: Vec<_> = boards.collect();
        let name = chip.name.clone();
        let existing = Button::new("existing-project")
            .icon(crate::pages::Act::Choose.icon())
            .label("Open an existing project")
            .on_click(cx.listener(move |this, _, _, cx| this.open_existing(name.clone(), cx)));
        v_flex()
            .gap_2()
            .when(chip.probes.is_empty(), |page| {
                page.child(note(
                    Tone::Warning,
                    "Blinkwright cannot debug this core yet",
                    "It can edit and build the project. Debugging needs a Cortex-M, or a chip of \
                     Espressif.",
                    cx,
                ))
            })
            .child(match boards.is_empty() {
                true => note(
                    Tone::Info,
                    "No new project for this chip yet",
                    "Open one that exists, for example from the tools of the manufacturer. \
                     Blinkwright builds and debugs it.",
                    cx,
                ),
                false => v_flex()
                    .child("Start from a board with this chip")
                    .child(muted(
                        "For your own board, choose the closest one. Its pins can be changed later.",
                        cx,
                    )),
            })
            .child(h_flex().child(existing))
            .children(boards)
    }

    fn open_existing(&mut self, chip: String, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        let window = cx.active_window();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = answer.await else {
                return;
            };
            let (Some(path), Some(window)) = (paths.pop(), window) else {
                return;
            };
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| match target::use_chip(&path, &chip) {
                        Ok(()) => this.finish(path, false, window, cx),
                        Err(message) => {
                            this.problem = Some(message);
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .ok();
        })
        .detach();
    }

    fn application(&self, cx: &Context<Self>) -> Div {
        let entry = self.selected.filter(|_| self.board.is_none());
        let name = entry.map(|entry| entry.target_name());
        let mut starters: Vec<_> = starters()
            .filter(|s| Some(s.target_name()) == name)
            .collect();
        // The one with drivers and a light is the easier beginning.
        starters.sort_by_key(|one| target::framework(one));
        let starters = starters.into_iter();
        let starters = starters.map(|s| {
            let view = cx.entity();
            let (title, description) = s.example();
            option(
                s.id,
                title,
                Some(description.into()),
                self.starter().is_some_and(|own| own.id == s.id),
                move |_, cx| view.update(cx, |this, cx| this.select(s, cx)),
                cx,
            )
        });
        v_flex()
            .gap_3()
            .child(self.label(cx))
            .child(muted(self.hardware(), cx))
            .children(starters)
            .children(self.board.as_ref().map(|b| self.zephyr_examples(b, cx)))
            .children(self.chip.as_ref().map(|chip| self.ways(chip, cx)))
            .children(self.cube_packages(cx))
            .when(self.asks_itself(), |page| page.child(self.needs_window(cx)))
            .children(
                entry
                    .filter(|_| self.cube.is_none())
                    .map(|entry| muted(entry.tools, cx)),
            )
    }

    /// Lets CubeMX create the project, which has to know the package.
    fn cube_packages(&self, cx: &Context<Self>) -> Option<Div> {
        let packages = self.packages();
        let first = packages.first()?;
        let program = first.tool.name();
        let about = match first.board.as_str() {
            _ if first.tool == CubeTool::CubeMx2 && !first.board.is_empty() => {
                "Creates the project with a file for pins and clocks. The clocks of the board are \
                 set up, and STM32CubeMX2 knows where its lights and buttons are."
            }
            "" => {
                "Creates the project with a file for pins and clocks. Choose the package of \
                 your chip."
            }
            _ => {
                "Creates the project with a file for pins and clocks. The lights, buttons and \
                 connections of the board are set up in it."
            }
        };
        let packages = packages.into_iter().enumerate().map(|(index, chip)| {
            let view = cx.entity();
            let is_chosen = self.cube.as_ref() == Some(&chip);
            let title = match chip.package.as_str() {
                _ if !chip.board.is_empty() => format!("{} · CubeMX", chip.board),
                "" => chip.reference.clone(),
                package => format!("{package} · {}", chip.reference),
            };
            option(
                ("cube-package", index),
                title,
                None,
                is_chosen,
                move |_, cx| view.update(cx, |this, cx| this.select_cube(chip.clone(), cx)),
                cx,
            )
            .flex_none()
        });
        Some(
            v_flex()
                .gap_1()
                .pt_2()
                .child(format!("Set up with {program}"))
                .child(muted(about, cx))
                .children(packages),
        )
    }

    /// CubeMX would wait for an answer that nobody can see.
    fn needs_window(&self, cx: &Context<Self>) -> Div {
        let open = Button::new("open-cubemx")
            .primary()
            .label("Open STM32CubeMX")
            .on_click(|_, window, cx| vendor_tools::open_cubemx(window, cx));
        v_flex()
            .gap_3()
            .child(note(
                Tone::Info,
                "Create this project in STM32CubeMX",
                "It asks something about this chip first. Choose the toolchain CMake there, \
                 then open the folder here.",
                cx,
            ))
            .child(h_flex().child(open))
    }

    fn setting(
        &self,
        id: &'static str,
        labels: &[&'static str],
        field: fn(&mut Self) -> &mut usize,
        selected: usize,
        cx: &Context<Self>,
    ) -> Div {
        let view = cx.entity();
        let buttons = choice(id, labels.to_vec(), selected, move |i, _, cx| {
            view.update(cx, |this, cx| {
                *field(this) = i;
                cx.notify();
            });
        });
        h_flex()
            .gap_3()
            .child(div().w(px(144.)).flex_none().child(id))
            .child(buttons)
    }

    /// The user writes the name of a board that no list has.
    fn names_board(&self) -> bool {
        self.board.is_none() && self.starter().is_some_and(|s| s.id == "zephyr")
    }

    fn details(&self, cx: &Context<Self>) -> Div {
        let folder = self
            .parent
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Select a folder".into());
        v_flex()
            .gap_3()
            .text_sm()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().w(px(144.)).child("Project name"))
                    .child(div().flex_1().child(Input::new(&self.name))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(div().w(px(144.)).flex_none().child("Parent folder"))
                    .child(div().flex_1().truncate().child(folder))
                    .child(
                        Button::new("browse")
                            .icon(crate::pages::Act::Choose.icon())
                            .label("Choose")
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .when(!self.name.read(cx).value().is_empty(), |v| {
                match self.destination(cx) {
                    Ok(path) => {
                        let text = format!("Creates the new folder {}", path.display());
                        v.child(muted(text, cx).truncate())
                    }
                    Err(message) => v.child(div().text_color(cx.theme().danger).child(message)),
                }
            })
            .when(self.can_have_git, |v| {
                let checkbox = Checkbox::new("project-git")
                    .label("Create a repository with a first commit")
                    .checked(self.git)
                    .on_click(cx.listener(|this, chosen: &bool, _, cx| {
                        this.git = *chosen;
                        cx.notify();
                    }));
                v.child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(144.)).flex_none().child("Git"))
                        .child(checkbox),
                )
            })
            .when(self.names_board(), |v| {
                v.child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(144.)).child("Zephyr board ID"))
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.zephyr).cleanable(true)),
                        ),
                )
                .child(muted(
                    "Leave it empty to choose a board in the project settings later.",
                    cx,
                ))
            })
            .when(self.starter().is_some_and(|s| s.has_free_light()), |v| {
                v.child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(144.)).flex_none().child("Light on pin"))
                        .child(div().w(px(144.)).child(Input::new(&self.light)))
                        .child(muted(
                            "Optional. It blinks, so you see that the program runs.",
                            cx,
                        )),
                )
            })
            .when(self.starter().is_some_and(|s| s.stm32()), |v| {
                let is_open = self.advanced;
                let advanced = Button::new("advanced")
                    .ghost()
                    .debug_selector(|| "advanced".into())
                    .icon(match is_open {
                        true => gpui_kit::component::IconName::ChevronDown,
                        false => gpui_kit::component::IconName::ChevronRight,
                    })
                    .label("Advanced")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.advanced = !this.advanced;
                        cx.notify();
                    }));
                let hint =
                    "The defaults fit. All of this can be changed in the project settings later.";
                v.child(h_flex().gap_2().child(advanced).child(muted(hint, cx)))
            })
            .when(
                self.advanced && self.starter().is_some_and(|s| s.stm32()),
                |v| {
                    v.child(self.setting(
                        "Build profile",
                        &["Debug", "Release", "Debug + analysis", "Release + analysis"],
                        |w| &mut w.profile,
                        self.profile,
                        cx,
                    ))
                    .child(self.setting(
                        "Optimization",
                        &["Default", "Og", "O0", "O1", "O2", "O3", "Os"],
                        |w| &mut w.optimization,
                        self.optimization,
                        cx,
                    ))
                    .child(self.setting(
                        "Debug probe",
                        &["Auto", "ST-LINK", "J-Link"],
                        |w| &mut w.probe,
                        self.probe,
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(div().w(px(144.)).child("Defines"))
                            .child(div().flex_1().child(Input::new(&self.defines))),
                    )
                },
            )
    }
}

/// Otherwise the first debugging would ask which of the probes to take, although the
/// user has chosen the board already.
fn name_probe(folder: &Path, probe: Option<String>) {
    let Some(probe) = probe else { return };
    if let Ok(mut project) = project::Project::load(folder)
        && matches!(project.debug.probe.as_str(), "" | "auto")
    {
        project.debug.probe = probe;
        // Without it the project is complete too.
        project.save(folder).ok();
    }
}

impl Render for Wizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let primary = theme.primary;
        let border = theme.border;
        let pos = self.step as usize;
        let nav = v_flex()
            .w(px(200.))
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(border)
            .p_4()
            .gap_2()
            .child(div().text_lg().pb_4().child("New project"))
            .children(STEPS.into_iter().enumerate().map(|(i, (step, name))| {
                let current = self.step == step;
                h_flex()
                    .id(("step", i))
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .text_sm()
                    .text_color(if current { primary } else { muted_color })
                    .when(current, |v| v.bg(primary.opacity(0.1)))
                    .when(i < pos, |v| {
                        v.cursor_pointer()
                            .hover(|v| v.bg(primary.opacity(0.06)))
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.go(step, window, cx)),
                            )
                    })
                    .child(format!("{:02}", i + 1))
                    .child(name)
            }))
            .child(div().flex_1())
            .when(self.has_target(), |nav| {
                let about = match (&self.cube, self.selected) {
                    (Some(chip), _) => chip.tool.name(),
                    (None, Some(_)) if self.board.is_some() => match (&self.sample, self.blink) {
                        (Some(sample), _) => sample.name.as_str(),
                        (None, true) => "Blink · Zephyr",
                        (None, false) => "Empty · Zephyr",
                    },
                    (None, entry) => entry.map_or("", |entry| entry.example().0),
                };
                let about = about.to_owned();
                let label = v_flex()
                    .gap_1()
                    .text_xs()
                    .child(div().truncate().child(self.label(cx)))
                    .child(muted(about, cx));
                nav.child(label)
            });
        let asks = self.step == Step::Review
            && self
                .tools
                .as_ref()
                .is_some_and(|tools| tools.read(cx).asks(cx));
        let title = [
            "Which board or chip do you have?",
            "How do you want to begin?",
            "Name your project",
            "What it needs on this computer",
        ][pos];
        let title = if asks { "Accept a licence" } else { title };
        let body = match self.step {
            Step::Target => self.target(cx),
            Step::Application => self.application(cx),
            Step::Details => self.details(cx),
            Step::Review if asks => v_flex().child(self.tools.clone().unwrap()),
            Step::Review => v_flex()
                .gap_2()
                .child(div().text_sm().truncate().child(format!(
                    "{}  ·  {}",
                    self.name.read(cx).value(),
                    self.label(cx)
                )))
                .when(self.starter().is_some_and(|s| s.stm32()), |v| {
                    let o = self.options(cx);
                    let profile = if o.release { "Release" } else { "Debug" };
                    let opt = if o.optimization.is_empty() {
                        if o.release { "O2" } else { "Og" }
                    } else {
                        &o.optimization
                    };
                    let mut chosen = vec![format!("{profile} build, optimized with -{opt}")];
                    if o.analyze {
                        chosen.push("checked by GCC".into());
                    }
                    if o.probe != "auto" {
                        chosen.push(format!("probe {}", o.probe));
                    }
                    if !o.defines.is_empty() {
                        chosen.push(format!("definitions: {}", o.defines.join(", ")));
                    }
                    v.child(muted(chosen.join(" · "), cx))
                })
                .when_some(self.cube.as_ref().filter(|_| self.creating), |v, chip| {
                    let title = format!("{} creates the project", chip.tool.name());
                    v.child(note(Tone::Info, title, "This can take half a minute.", cx))
                })
                .child(self.tools.clone().unwrap()),
        };
        let enabled = match self.step {
            Step::Target => {
                self.is_shown() || self.list.only(&self.query.read(cx).value()).is_some()
            }
            Step::Details => self.destination(cx).is_ok(),
            Step::Application => self.has_start() && !self.asks_itself(),
            _ => true,
        };
        let buttons = h_flex()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(border)
            .child(div().flex_1())
            .child(
                Button::new("cancel")
                    .ghost()
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .when(pos > 0, |v| {
                let go = move |this: &mut Self,
                               _: &ClickEvent,
                               window: &mut Window,
                               cx: &mut Context<Self>| {
                    this.go(STEPS[pos - 1].0, window, cx);
                };
                v.child(crate::pages::back_button(cx.listener(go)))
            })
            .map(|v| {
                if self.step == Step::Review {
                    // What brings the user further is the main button.
                    let ready = self.can_build(cx);
                    let tools = self.tools.as_ref();
                    let installs = tools.is_some_and(|tools| tools.read(cx).can_install(cx));
                    v.child(
                        Button::new("create")
                            .label("Create project")
                            .when(!ready && !installs, |button| button.primary())
                            .loading_icon(gpui_kit::assets::IconName::Hourglass)
                            .loading(self.creating)
                            .disabled(!self.can_create(cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("build")
                            .label("Create and build")
                            .when(ready, |button| button.primary())
                            .disabled(self.creating || !self.can_build(cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create(true, window, cx)),
                            ),
                    )
                } else {
                    v.child(
                        Button::new("next")
                            .label("Next")
                            .primary()
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
                    )
                }
            });
        let height = (window.viewport_size().height - px(112.)).min(px(550.));
        h_flex().h(height).items_start().child(nav).child(
            v_flex()
                .h_full()
                .flex_1()
                .min_w_0()
                .p_5()
                .gap_3()
                .child(div().text_xl().child(title))
                .child(
                    div()
                        .id(("content", pos))
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .m(-crate::pages::RING)
                        .p(crate::pages::RING)
                        .when(pos != 0, |v| v.overflow_y_scroll())
                        .child(body),
                )
                .children(
                    self.problem
                        .clone()
                        .map(|text| notice(Tone::Danger, text, cx).flex_none()),
                )
                .when(!asks, |page| page.child(buttons)),
        )
    }
}
