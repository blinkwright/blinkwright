//! The settings of a project: chip, probe, and how to build and start it.

use crate::question::{self, Tone};
use api::{
    BoardEntry, BuildProfile, ChipEntry, Failure, Interface, ListBoards, ListBuildProfiles,
    ListChips, ListFlashLoaders, ListPorts, ListProbes, LoaderEntry, PortEntry, ProbeEntry,
    Request, SelectBuildProfile,
};
use gpui_kit::{
    component::{
        Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{Project, SPEEDS_KHZ, System, import::Candidate};

use super::controls::{choice, heading, muted, option, row, switch, text_field, text_input};
use crate::{debug::Session, import_view, project_file::ProjectFile};

const MOST_CHIPS: usize = 60;
/// Letters that similar chips share, as in `STM32F4`.
const FAMILY: usize = 7;

/// Answers of the engine that can take a moment.
enum Loading<T> {
    Waiting,
    Done(T),
    Failed(String),
}

impl<T> From<Result<T, Failure>> for Loading<T> {
    fn from(result: Result<T, Failure>) -> Self {
        match result {
            Ok(value) => Self::Done(value),
            Err(failure) => Self::Failed(failure.message),
        }
    }
}

pub struct ProjectForm {
    session: Entity<Session>,
    project: Entity<ProjectFile>,
    system: System,
    search: Entity<InputState>,
    /// For Zephyr, which builds for a board.
    boards: Loading<Vec<BoardEntry>>,
    ports: Loading<Vec<PortEntry>>,
    loaders: Loading<Vec<LoaderEntry>>,
    chips: Loading<Vec<ChipEntry>>,
    profiles: Loading<Vec<BuildProfile>>,
    /// Found in the files of the project.
    suggestion: Option<String>,
    cube: Result<Option<project::cubemx::CubeMx>, String>,
    /// Projects of STM32CubeIDE, Keil and IAR.
    imports: Vec<Candidate>,
    probes: Loading<Vec<ProbeEntry>>,
    command: Entity<InputState>,
    hook_root: Option<std::path::PathBuf>,
    /// A framework has its own way to set these options.
    has_cmake: bool,
    before: Entity<InputState>,
    after: Entity<InputState>,
    hook_status: String,
    program: Entity<InputState>,
    extra: Entity<InputState>,
    stop_at: Entity<InputState>,
    registers: Entity<InputState>,
}

/// What the entry `probe` of a project file means.
pub fn probe_name(probe: &str) -> String {
    match probe {
        "" | "auto" => "The connected probe".into(),
        "emulator" => "Emulated chip, no board".into(),
        "jlink" => "The connected J-Link".into(),
        "stlink" => "The connected ST-LINK".into(),
        id => match id.split_once(':') {
            Some(("jlink", serial)) => format!("J-Link {serial}"),
            Some(("stlink", serial)) => format!("ST-LINK {serial}"),
            _ => id.into(),
        },
    }
}

fn speed_name(khz: u32) -> String {
    if khz < 1000 {
        format!("{khz} kHz")
    } else {
        format!("{} MHz", f64::from(khz) / 1000.0)
    }
}

/// Chips that fit the typed text, those that start with it first.
fn matches<'a>(chips: &'a [ChipEntry], typed: &str, system: System) -> Vec<&'a ChipEntry> {
    let typed = typed.trim().to_uppercase();
    let mut found: Vec<_> = chips
        .iter()
        .filter(|chip| system != System::EspIdf || project::esp_family_name(&chip.name))
        .filter(|chip| chip.matches_catalog(&typed))
        .map(|chip| (!chip.name.to_uppercase().starts_with(&typed), chip))
        .collect();
    found.sort_by_key(|(inside, _)| *inside);
    let chips = found.into_iter().map(|(_, chip)| chip);
    chips.take(MOST_CHIPS).collect()
}

impl ProjectForm {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let project = session.read(cx).project().clone();
        cx.observe(&project, |_, _, cx| cx.notify()).detach();
        let (folder, values) = {
            let file = project.read(cx);
            (file.folder().map(ToOwned::to_owned), file.get().clone())
        };
        let system = folder.as_deref().map_or(System::Other, project::system);
        let example = match system {
            System::Zephyr => "Search, like nrf52840dk",
            System::EspIdf => "Search, like C3",
            System::Pico => "Search, like pico2_w",
            System::Other => "Search, like F407VG",
        };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(example));
        cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let set = |change: fn(&mut Project, String)| {
            let project = project.clone();
            move |text: String, cx: &mut App| {
                project.update(cx, |file, cx| {
                    file.change(|project| change(project, text), cx);
                });
            }
        };
        // What happens when the fields stay empty.
        let automatic = |found: Option<String>| match found {
            Some(found) => format!("Automatic: {found}"),
            None => "Not found by itself".into(),
        };
        let unset = Project::default();
        let found = folder.as_deref();
        let command = automatic(found.and_then(|f| project::build_command(f, &unset)));
        let program = automatic(found.and_then(|f| {
            let path = project::program_file(f, &unset)?;
            Some(path.strip_prefix(f).unwrap_or(&path).display().to_string())
        }));
        let command = text_input(
            &values.build.command,
            command,
            set(|project, text| project.build.command = text),
            window,
            cx,
        );
        let program = text_input(
            &values.build.program,
            program,
            set(|project, text| project.build.program = text),
            window,
            cx,
        );
        let extra = text_input(
            &values.build.extra.join(", "),
            "None",
            set(|project, text| {
                let files = text.split(',').map(str::trim);
                project.build.extra = files.filter(|f| !f.is_empty()).map(Into::into).collect();
            }),
            window,
            cx,
        );
        let stop_at = text_input(
            &values.debug.stop_at,
            "Before the first instruction",
            set(|project, text| project.debug.stop_at = text),
            window,
            cx,
        );
        let registers = text_input(
            &values.target.registers,
            "Found automatically for STM32 and Nordic chips",
            set(|project, text| project.target.registers = text),
            window,
            cx,
        );
        let cube = match (&folder, system) {
            (Some(folder), System::Other) => project::cubemx::inspect(folder),
            _ => Ok(None),
        };
        let imports = match (&folder, system) {
            // A damaged project of another tool is no reason to stop here.
            (Some(folder), System::Other) => project::import::inspect(folder).unwrap_or_default(),
            _ => Vec::new(),
        };
        let suggestion = match &cube {
            Ok(Some(info)) => Some(info.chip.clone()),
            Ok(None) => folder.as_deref().and_then(project::suggest_chip),
            Err(_) => None,
        };
        let hook_root = folder.as_deref().and_then(|p| dunce::canonicalize(p).ok());
        let mut hook_status = String::new();
        let hooks = hook_root
            .as_deref()
            .and_then(|p| {
                settings::hooks::Hooks::load(p)
                    .map_err(|e| hook_status = e.to_string())
                    .ok()
            })
            .unwrap_or_default();
        let mut input = |stage: &settings::hooks::Stage| {
            let value = if stage.is_empty() {
                String::new()
            } else {
                serde_json::to_string(stage).unwrap_or_default()
            };
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Disabled")
                    .default_value(value)
            })
        };
        let before = input(&hooks.before);
        let after = input(&hooks.after);
        for field in [&before, &after] {
            cx.subscribe(field, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.hook_status = "Pending local approval".into();
                    cx.notify();
                }
            })
            .detach();
        }
        let mut this = Self {
            hook_root,
            has_cmake: system == System::Other
                && folder.is_some_and(|f| f.join("CMakeLists.txt").is_file()),
            before,
            after,
            hook_status,
            session,
            project,
            system,
            search,
            boards: Loading::Waiting,
            ports: Loading::Waiting,
            loaders: Loading::Waiting,
            chips: Loading::Waiting,
            profiles: Loading::Waiting,
            suggestion,
            imports,
            cube,
            probes: Loading::Waiting,
            command,
            program,
            extra,
            stop_at,
            registers,
        };
        match system {
            System::Zephyr | System::Pico => {
                this.load(ListBoards {}, |this| &mut this.boards, cx);
            }
            System::EspIdf | System::Other => this.load(ListChips {}, |this| &mut this.chips, cx),
        }
        if system == System::Other {
            this.load(ListBuildProfiles {}, |this| &mut this.profiles, cx);
        }
        this.look_again(cx);
        this
    }

    /// Asks the engine for a list.
    fn load<R: Request + 'static>(
        &mut self,
        request: R,
        list: fn(&mut Self) -> &mut Loading<R::Reply>,
        cx: &mut Context<Self>,
    ) where
        R::Reply: Send + 'static,
    {
        *list(self) = Loading::Waiting;
        let view = cx.weak_entity();
        self.session.update(cx, |session, cx| {
            let done = move |_: &mut Session,
                             result: Result<R::Reply, Failure>,
                             cx: &mut Context<Session>| {
                view.update(cx, |this, cx| {
                    *list(this) = result.into();
                    cx.notify();
                })
                .ok();
            };
            session.ask(request, done, cx);
        });
        cx.notify();
    }

    /// Which probes and ports are connected now.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.load(ListProbes {}, |this| &mut this.probes, cx);
        self.load(ListPorts {}, |this| &mut this.ports, cx);
    }

    /// Changes the project from a click.
    fn set<T: 'static>(
        &self,
        change: impl Fn(&mut Project, T) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let project = self.project.clone();
        move |value, _, cx| {
            project.update(cx, |file, cx| {
                file.change(|project| change(project, value), cx);
            });
        }
    }

    fn chip_option(
        &self,
        id: ElementId,
        chip: &str,
        description: Option<SharedString>,
        cx: &App,
    ) -> Stateful<Div> {
        let chosen = self
            .project
            .read(cx)
            .get()
            .target
            .chip
            .eq_ignore_ascii_case(chip);
        let set = self.set(|project, chip: String| project.target.chip = chip);
        let name = chip.to_owned();
        option(
            id,
            name.clone(),
            description.clone(),
            chosen,
            move |window, cx| set(name.clone(), window, cx),
            cx,
        )
        .when_some(description, |row, description| {
            row.tooltip(move |window, cx| Tooltip::new(description.clone()).build(window, cx))
        })
    }

    /// The boards of the framework. They also tell the chip.
    fn board(&self, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.project.read(cx).get().target.board.clone();
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let entry = |index: usize, id: &str, name: SharedString, cx: &App| {
            let set = self.set(|project, board: String| {
                project.target.board = board;
                // A chip that was chosen before can be another one.
                project.target.chip.clear();
            });
            let board = id.to_owned();
            option(
                ("board", index),
                id.to_owned(),
                Some(name),
                id == chosen,
                move |window, cx| set(board.clone(), window, cx),
                cx,
            )
        };
        let (boards, note) = match &self.boards {
            Loading::Done(boards) => (boards.as_slice(), None),
            Loading::Waiting => (&[][..], Some("Looking for the boards…".to_owned())),
            Loading::Failed(why) => (&[][..], Some(why.clone())),
        };
        let fits = |board: &&BoardEntry| {
            let name = format!("{} {}", board.id, board.name).to_lowercase();
            name.contains(&typed) && board.id != chosen
        };
        let found = boards.iter().filter(fits).take(MOST_CHIPS);
        let mut list = Vec::new();
        if !chosen.is_empty() {
            let known = boards.iter().find(|board| board.id == chosen);
            let name = known.map_or("Chosen".into(), |board| board.name.clone().into());
            list.push(entry(0, &chosen, name, cx));
        }
        for (index, board) in found.enumerate() {
            list.push(entry(index + 1, &board.id, board.name.clone().into(), cx));
        }
        if list.is_empty() && !typed.is_empty() {
            // Projects can have boards of their own.
            list.push(entry(0, &typed, "A board of this project".into(), cx));
        }
        v_flex()
            .size_full()
            .child(div().pb_3().child(Input::new(&self.search).cleanable(true)))
            .children(note.map(|note| muted(note, cx).pb_2()))
            .child(
                v_flex()
                    .id("boards")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(list),
            )
            .into_any_element()
    }

    pub fn chip(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.system.has_boards() {
            return self.board(cx);
        }
        let chosen = self.project.read(cx).get().target.chip.clone();
        let typed = self.search.read(cx).value().trim().to_owned();
        // The chosen name is often the same with more detail.
        let suggestion = self.suggestion.clone().filter(|suggestion| {
            chosen.len() <= suggestion.len() || !chosen.starts_with(suggestion.as_str())
        });
        let suggested = suggestion
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(&chosen));
        let mut found = match &self.chips {
            Loading::Done(chips) if typed.is_empty() => {
                let near = self.suggestion.as_deref().unwrap_or(&chosen);
                let family: String = near.chars().take(FAMILY).collect();
                matches(chips, &family, self.system)
            }
            Loading::Done(chips) => matches(chips, &typed, self.system),
            _ => Vec::new(),
        };
        if typed.is_empty() {
            found.retain(|chip| !chip.name.eq_ignore_ascii_case(&chosen));
        }
        let exact = found
            .iter()
            .any(|chip| chip.name.eq_ignore_ascii_case(&typed));
        let manual;
        if !typed.is_empty()
            && !exact
            && (found.is_empty()
                || found
                    .iter()
                    .any(|c| c.name.to_uppercase().contains(&typed.to_uppercase())))
        {
            // Names that nobody knows can still be right.
            // Other manufacturers also use small letters: nRF52840_xxAA.
            let name = typed.to_uppercase();
            let one_case = name.starts_with("STM32") || name.starts_with("ESP32");
            manual = ChipEntry {
                name: if one_case { name } else { typed.clone() },
                sources: vec!["Manual entry".into()],
                ..Default::default()
            };
            found.push(&manual);
        }
        let note = match &self.chips {
            Loading::Waiting => Some("Reading the list of chips…".to_owned()),
            Loading::Failed(_) => {
                Some("Chip search failed. Enter the exact part number manually.".into())
            }
            Loading::Done(_) => Some(
                "Hover for catalog and build details. Check flash and debug support separately."
                    .into(),
            ),
        };
        let chosen_description = match &self.chips {
            Loading::Done(chips) => chips
                .iter()
                .find(|chip| chip.name.eq_ignore_ascii_case(&chosen))
                .map(|chip| format!("Chosen · {}", chip.description(&chosen))),
            _ => None,
        };
        v_flex()
            .size_full()
            .when(!chosen.is_empty() && !suggested, |list| {
                list.child(self.chip_option(
                    "chosen-chip".into(),
                    &chosen,
                    Some(chosen_description.unwrap_or_else(|| "Chosen".into()).into()),
                    cx,
                ))
            })
            .children(
                self.cube
                    .as_ref()
                    .err()
                    .map(|message| muted(message.clone(), cx)),
            )
            .when(
                import_view::offers(&self.imports, self.project.read(cx)),
                |list| {
                    let (project, imports) = (self.project.clone(), self.imports.clone());
                    list.child(option(
                        "import-project",
                        format!("Import from {}…", import_view::tools(&imports)),
                        Some("See first what is added to this folder".into()),
                        false,
                        move |window, cx| {
                            import_view::open(project.clone(), imports.clone(), window, cx);
                        },
                        cx,
                    ))
                },
            )
            .children(suggestion.map(|chip| {
                if let Ok(Some(info)) = &self.cube
                    && !self.project.read(cx).exists()
                {
                    if info.build_command.is_none() {
                        return self.chip_option(
                            "suggested-chip".into(),
                            &chip,
                            Some("Generate CMake files in CubeMX to enable import.".into()),
                            cx,
                        );
                    }
                    let project = self.project.clone();
                    return option(
                        "import-cube",
                        format!("Import {chip}"),
                        Some(info.file.clone().into()),
                        false,
                        move |_, cx| project.update(cx, |file, cx| file.import_cube(&chip, cx)),
                        cx,
                    );
                }
                let from = Some("Found in the files of this project".into());
                self.chip_option("suggested-chip".into(), &chip, from, cx)
            }))
            .child(div().py_3().child(Input::new(&self.search).cleanable(true)))
            .children(note.map(|note| muted(note, cx).pb_2()))
            .child(
                v_flex()
                    .id("chips")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(found.iter().enumerate().map(|(index, chip)| {
                        self.chip_option(
                            ("chip", index).into(),
                            &chip.name,
                            Some(chip.description(&typed).into()),
                            cx,
                        )
                    })),
            )
            .into_any_element()
    }

    /// An ESP32 can get its program through a serial port too.
    fn port(&self, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.project.read(cx).get().debug.port.clone();
        let mut entries = vec![(
            "auto".to_owned(),
            "Automatic".to_owned(),
            Some("The port of the board that is connected".into()),
        )];
        let (ports, note) = match &self.ports {
            Loading::Done(ports) => (ports.as_slice(), None),
            Loading::Waiting => (&[][..], Some("Looking for ports…".to_owned())),
            Loading::Failed(why) => (&[][..], Some(why.clone())),
        };
        let port = |port: &PortEntry| {
            let place = Some(SharedString::from(port.id.clone()));
            (port.id.clone(), port.name.clone(), place)
        };
        entries.extend(ports.iter().map(port));
        if !chosen.is_empty() && !entries.iter().any(|(id, ..)| *id == chosen) {
            entries.push((chosen.clone(), chosen.clone(), Some("Chosen".into())));
        }
        let list = entries.into_iter().enumerate();
        let list = list.map(|(index, (id, name, about))| {
            let set = self.set(|project, port: String| project.debug.port = port);
            let is_chosen = chosen == id || (chosen.is_empty() && id == "auto");
            option(
                ("port", index),
                name,
                about,
                is_chosen,
                move |window, cx| set(id.clone(), window, cx),
                cx,
            )
        });
        let list: Vec<_> = list.collect();
        v_flex()
            .child(muted(
                "For the text of the program, and to write it without a debug probe.",
                cx,
            ))
            .child(div().h_2())
            .children(list)
            .child(self.again_button(note, cx))
            .into_any_element()
    }

    fn again_button(&self, note: Option<String>, cx: &mut Context<Self>) -> Div {
        let waits = matches!(self.probes, Loading::Waiting);
        h_flex()
            .pt_2()
            .gap_3()
            .child(
                Button::new("again")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .label("Look again")
                    .disabled(waits)
                    .on_click(cx.listener(|this, _, _, cx| this.look_again(cx))),
            )
            .children(note.map(|note| muted(note, cx)))
    }

    pub fn probe(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_esp = self.session.read(cx).is_esp(cx);
        let debug = self.project.read(cx).get().debug.clone();
        let mut entries = vec![(
            "auto".to_owned(),
            SharedString::from("Automatic"),
            Some(SharedString::from(if is_esp {
                "The USB port of the chip itself, an ESP-Prog or a J-Link"
            } else {
                "The J-Link or ST-LINK that is connected"
            })),
        )];
        match &self.probes {
            Loading::Done(probes) => entries.extend(
                probes
                    .iter()
                    .filter(|probe| fits(&probe.id, is_esp))
                    .map(|probe| {
                        let about = (probe.id == "emulator")
                            .then(|| "Runs the program on this computer, to try things out".into());
                        let name = if probe.id == "emulator" {
                            "Emulated chip".into()
                        } else {
                            probe.name.clone().into()
                        };
                        (probe.id.clone(), name, about)
                    }),
            ),
            Loading::Waiting | Loading::Failed(_) => {}
        }
        let known = |id: &str| entries.iter().any(|(known, ..)| known == id);
        if !debug.probe.is_empty() && !known(&debug.probe) {
            let about = match debug.probe.as_str() {
                "jlink" | "stlink" => None,
                _ if matches!(self.probes, Loading::Waiting) => None,
                _ => Some("Not connected now".into()),
            };
            entries.push((debug.probe.clone(), probe_name(&debug.probe).into(), about));
        }
        let boards = entries.iter().filter(|(id, ..)| id.contains(':')).count();
        let note = match &self.probes {
            Loading::Waiting => Some("Looking for probes…".to_owned()),
            Loading::Failed(why) => Some(why.clone()),
            Loading::Done(_) if boards == 0 && is_esp => {
                Some("No probe is connected. Use the port marked USB, not UART.".into())
            }
            Loading::Done(_) if boards == 0 => {
                Some("No J-Link or ST-LINK is connected to this computer.".into())
            }
            Loading::Done(_) => None,
        };
        let list = entries
            .into_iter()
            .enumerate()
            .map(|(index, (id, name, about))| {
                let chosen = debug.probe == id || (debug.probe.is_empty() && id == "auto");
                let set = self.set(|project, probe: String| project.debug.probe = probe);
                option(
                    ("probe", index),
                    name,
                    about,
                    chosen,
                    move |window, cx| set(id.clone(), window, cx),
                    cx,
                )
            });
        let list: Vec<_> = list.collect();
        v_flex()
            .children(list)
            .child(self.again_button(note, cx))
            .when(debug.probe != "emulator", |page| {
                page.child(heading("Connection", cx))
                    .child(self.connection(&debug, is_esp, cx))
            })
            .when(is_esp, |page| {
                page.child(heading("Serial port", cx)).child(self.port(cx))
            })
            .into_any_element()
    }

    /// An ESP32 needs JTAG, and has nothing to choose except the speed.
    fn connection(&self, debug: &project::Debug, is_esp: bool, cx: &App) -> Div {
        let speed = SPEEDS_KHZ
            .iter()
            .position(|speed| *speed >= debug.speed_khz)
            .unwrap_or(SPEEDS_KHZ.len() - 1);
        v_flex()
            .children((!is_esp).then(|| {
                row(
                    "Interface",
                    Some("SWD needs two wires, JTAG four."),
                    choice(
                        "interface",
                        ["SWD", "JTAG"],
                        debug.interface as usize,
                        self.set(|project, index| {
                            project.debug.interface = [Interface::Swd, Interface::Jtag][index];
                        }),
                    ),
                    cx,
                )
            }))
            .child(row(
                "Speed",
                Some("Choose a lower one for long cables."),
                choice(
                    "speed",
                    SPEEDS_KHZ.map(speed_name),
                    speed,
                    self.set(|project, index: usize| {
                        project.debug.speed_khz = SPEEDS_KHZ[index];
                    }),
                ),
                cx,
            ))
            .children((!is_esp).then(|| {
                row(
                    "Use the SWO pin",
                    Some("Shows text that the program writes to it, in every session."),
                    switch(
                        "swo",
                        debug.swo,
                        self.set(|project, on| project.debug.swo = on),
                    ),
                    cx,
                )
            }))
            .children((!is_esp).then(|| {
                row(
                    "Connect under reset",
                    Some("For programs that sleep or switch the debug pins off."),
                    switch(
                        "under-reset",
                        debug.under_reset,
                        self.set(|project, on| project.debug.under_reset = on),
                    ),
                    cx,
                )
            }))
    }

    fn authorize_hooks(&self, cx: &App) -> Result<(), String> {
        use settings::hooks::Hooks;
        let root = self
            .hook_root
            .as_ref()
            .ok_or("Open a project folder first.")?;
        if self
            .project
            .read(cx)
            .folder()
            .and_then(|p| dunce::canonicalize(p).ok())
            .as_ref()
            != Some(root)
        {
            return Err("Project changed. Reopen Build settings.".into());
        }
        Hooks {
            before: Hooks::parse(&self.before.read(cx).value())?,
            after: Hooks::parse(&self.after.read(cx).value())?,
        }
        .save(root)
        .map_err(|e| e.to_string())
    }

    fn choose_profile(&self, profile: &BuildProfile, window: &mut Window, cx: &mut App) {
        let session = self.session.clone();
        let project = self.project.clone();
        let root = project.read(cx).folder().map(ToOwned::to_owned);
        let command = self.command.clone();
        let program = self.program.clone();
        let name = profile.name.clone();
        crate::dialogs::ask_value(
            format!("ELF or AXF path for {}", profile.name),
            "Select profile",
            profile.suggested_program.as_deref().unwrap_or(""),
            move |value, window, cx| {
                if project.read(cx).folder() != root.as_deref() {
                    return Err("Project changed. Reopen Build settings.".into());
                }
                let window = window.window_handle();
                let project = project.clone();
                let command = command.clone();
                let program = program.clone();
                let root = root.clone();
                session.update(cx, |session, cx| {
                    session.ask(
                        SelectBuildProfile {
                            name: name.clone(),
                            program: value.into(),
                        },
                        move |_, result, cx| {
                            if project.read(cx).folder() != root.as_deref() {
                                return;
                            }
                            window
                                .update(cx, |_, window, cx| match result {
                                    Ok(()) => {
                                        project.update(cx, |file, cx| file.reload(cx));
                                        let build = project.read(cx).get().build.clone();
                                        command.update(cx, |input, cx| {
                                            input.set_value(build.command, window, cx)
                                        });
                                        program.update(cx, |input, cx| {
                                            input.set_value(build.program, window, cx)
                                        });
                                    }
                                    Err(failure) => window.push_notification(
                                        Notification::error(failure.message),
                                        cx,
                                    ),
                                })
                                .ok();
                        },
                        cx,
                    )
                });
                Ok(())
            },
            window,
            cx,
        );
    }

    fn build_profiles(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Loading::Done(profiles) = &self.profiles else {
            return Vec::new();
        };
        let active = &self.project.read(cx).get().build.command;
        profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let profile = profile.clone();
                let chosen = profile.command == *active;
                let name = profile.name.clone();
                let view = cx.entity();
                option(
                    ("build-profile", index),
                    name,
                    Some(profile.command.clone().into()),
                    chosen,
                    move |window, cx| {
                        view.update(cx, |this, cx| this.choose_profile(&profile, window, cx))
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect()
    }

    /// ST's tool knows only its own chips.
    pub fn has_loaders(&self, cx: &App) -> bool {
        let chip = self.project.read(cx).get().target.chip.to_uppercase();
        chip.starts_with("STM32")
    }

    pub fn find_loaders(&mut self, cx: &mut Context<Self>) {
        self.load(ListFlashLoaders {}, |this| &mut this.loaders, cx);
    }

    pub fn flash(&self, cx: &mut Context<Self>) -> AnyElement {
        let project = self.project.read(cx).get();
        let (chip, chosen) = (
            project.target.chip.clone(),
            project.target.flash_loader.clone(),
        );
        let (loaders, note) = match &self.loaders {
            Loading::Done(loaders) => (loaders.as_slice(), None),
            Loading::Waiting => (&[][..], Some("Looking for loaders…".to_owned())),
            Loading::Failed(why) => (&[][..], Some(why.clone())),
        };
        let (own, others): (Vec<_>, Vec<_>) = loaders.iter().partition(|one| one.for_chip);
        let is_own_file = !chosen.is_empty() && loaders.iter().all(|one| one.name != chosen);
        let found = matches!(self.loaders, Loading::Done(_));
        v_flex()
            .child(self.loader(
                "",
                "None",
                Some("The whole program lies in the chip".into()),
                cx,
            ))
            .when(is_own_file, |page| {
                page.child(self.loader(&chosen, chosen.clone(), Some("Chosen".into()), cx))
            })
            .when(!chosen.is_empty(), |page| {
                page.child(div().py_2().child(question::note(
                    Tone::Warning,
                    "It must be the memory of your board",
                    "The loader drives the pins of the board in its name. Check the \
                         schematic if your board is another one.",
                    cx,
                )))
            })
            .when(!own.is_empty(), |page| {
                page.child(section(format!("Boards with the {chip}")))
                    .children(own.into_iter().map(|one| self.known_loader(one, cx)))
            })
            .when(!others.is_empty(), |page| {
                page.child(section("Other boards of this family"))
                    .children(others.into_iter().map(|one| self.known_loader(one, cx)))
            })
            .when(found && loaders.is_empty(), |page| {
                page.child(div().py_2().child(question::note(
                    Tone::Info,
                    "ST has no loader for this family",
                    "Choose the .stldr file of your board. ST-LINK needs \
                     STM32CubeProgrammer to use it.",
                    cx,
                )))
            })
            .children(note.map(|note| muted(note, cx).py_2()))
            .child(
                h_flex()
                    .pt_3()
                    .gap_3()
                    .child(
                        Button::new("own-loader")
                            .small()
                            .label("Choose a file…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.own_loader(window, cx)),
                            ),
                    )
                    .child(muted(
                        "A J-Link does not need this. It has its own loaders.",
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn known_loader(&self, loader: &LoaderEntry, cx: &App) -> Stateful<Div> {
        let suffix = format!("_{}", loader.board);
        let memory = loader.name.strip_suffix(&suffix).unwrap_or(&loader.name);
        let name = format!("{memory} · {}", loader.board);
        self.loader(&loader.name, name, Some(loader.place().into()), cx)
    }

    fn loader(
        &self,
        id: &str,
        name: impl Into<SharedString>,
        about: Option<SharedString>,
        cx: &App,
    ) -> Stateful<Div> {
        let is_chosen = self.project.read(cx).get().target.flash_loader == id;
        let set = self.set(|project, name: String| project.target.flash_loader = name);
        let id = id.to_owned();
        option(
            SharedString::from(format!("loader-{id}")),
            name,
            about,
            is_chosen,
            move |window, cx| set(id.clone(), window, cx),
            cx,
        )
    }

    fn own_loader(&self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        let project = self.project.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let Some(path) = paths.first() else { return };
            project.update(cx, |file, cx| {
                // Seen from the project, so that it works on other computers too.
                let inside = file
                    .folder()
                    .and_then(|folder| path.strip_prefix(folder).ok());
                let name = inside.unwrap_or(path).to_string_lossy().into_owned();
                file.change(|project| project.target.flash_loader = name, cx);
            });
        })
        .detach();
    }

    pub fn analysis(&self, cx: &mut Context<Self>) -> AnyElement {
        let wanted = self.project.read(cx).get().analysis.clone();
        let is_on = wanted.wants_misra();
        let set = self.set(|project, on: bool| project.analysis.switch_misra(on));
        let rules = client::analysis::misra_rules(&wanted);
        let on = rules.iter().filter(|rule| rule.on).count();
        let count = format!("{on} of {} on", rules.len());
        let is_missing = is_on && tools::cppcheck().is_none();
        v_flex()
            .child(row(
                "MISRA C",
                Some("Rules for safety-critical code. Most projects do not need them."),
                switch("misra-check", is_on, set),
                cx,
            ))
            .when(is_on, |page| {
                page.child(row(
                    "Rules",
                    Some("Which ones count, and which edition."),
                    h_flex()
                        .gap_3()
                        .child(div().text_sm().child(count))
                        .child(misra_rules_button()),
                    cx,
                ))
            })
            .when(is_missing, |page| {
                page.child(div().pt_3().child(question::note(
                    Tone::Warning,
                    "Cppcheck is not installed",
                    "It checks the rules. Settings → Tools leads to it.",
                    cx,
                )))
            })
            .into_any_element()
    }

    pub fn build(&self, cx: &mut Context<Self>) -> AnyElement {
        let profiles = self.build_profiles(cx);
        v_flex()
            .when(!profiles.is_empty(), |view| view.child(heading("CMake profiles", cx)).children(profiles))
            .when(self.system.has_options(), |page| {
                page.child(row(
                    "Options of Zephyr or ESP-IDF",
                    Some("Stack sizes, drivers, logging and everything else that Kconfig describes."),
                    build_options("Project options…"),
                    cx,
                ))
            })
            .when(self.system == System::Zephyr, |page| {
                page.child(row(
                    "Devices of the board",
                    Some("What is on, which pins it uses, and settings such as the baud rate."),
                    devices(),
                    cx,
                ))
            })
            .when(self.has_cmake, |page| {
                page.child(row(
                    "Compiler, linker, HEX and BIN",
                    Some("Edits CMakeLists.txt of projects made from an STM32 starter."),
                    build_options("Build options…"),
                    cx,
                ))
            })
            .child(text_field(
                "Build command",
                "Runs in the project folder. Empty for CMake and Make projects.",
                &self.command,
                cx,
            ))
            .child(text_field("Before build",r#"Enter a JSON array, for example ["python3", "generate.py"], or a list of hook objects."#,&self.before,cx))
            .child(text_field("After successful build","Use the same JSON format. Clear both fields and apply to disable local hooks.",&self.after,cx))
            .child(h_flex().gap_3().child(Button::new("save-hooks").label("Apply local hooks").disabled(self.hook_root.is_none()).on_click(cx.listener(|this,_,_,cx|{
                this.hook_status=this.authorize_hooks(cx).map(|()|"Saved on this computer".to_string()).unwrap_or_else(|e|e);
                cx.notify();
            }))).child(muted(self.hook_status.clone(),cx)))
            .child(text_field(
                "Program",
                "The ELF file that the build makes. Usually found by itself.",
                &self.program,
                cx,
            ))
            .child(text_field(
                "More files for the chip",
                "ELF or HEX files that are written first, like a bootloader or a SoftDevice. \
                 Separate them with commas.",
                &self.extra,
                cx,
            ))
            .child(text_field(
                "Stop at",
                "Debugging starts at this function.",
                &self.stop_at,
                cx,
            ))
            .child(text_field(
                "Register description",
                "An SVD file of the chip. It gives peripheral registers their names.",
                &self.registers,
                cx,
            ))
            .into_any_element()
    }
}

fn devices() -> Button {
    Button::new("devices")
        .label("Devices and pins…")
        .on_click(|_, window, cx| {
            window.close_dialog(cx);
            window.defer(cx, |window, cx| {
                window.dispatch_action(Box::new(crate::ShowDevices), cx);
            });
        })
}

fn misra_rules_button() -> Button {
    Button::new("choose-misra")
        .small()
        .label("Choose rules…")
        .on_click(|_, window, cx| {
            window.close_dialog(cx);
            window.defer(cx, |window, cx| {
                window.dispatch_action(Box::new(crate::ChooseMisraRules), cx);
            });
        })
}

fn build_options(label: &'static str) -> Button {
    Button::new("build-options")
        .label(label)
        .on_click(|_, window, cx| {
            window.close_dialog(cx);
            window.defer(cx, |window, cx| {
                window.dispatch_action(Box::new(crate::ShowBuildOptions), cx);
            });
        })
}

fn section(text: impl Into<SharedString>) -> Div {
    div()
        .pt_4()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// Whether a probe can debug the chip of the project, by the start of its name.
fn fits(probe: &str, is_esp: bool) -> bool {
    match probe.split_once(':') {
        Some(("esp", _)) => is_esp,
        Some(("stlink", _)) => !is_esp,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, matches, probe_name, speed_name};

    #[test]
    fn finds_chips_by_any_part() {
        let chips =
            ["STM32F407VG", "STM32F407VE", "LPC407X", "XSTM32F4"].map(|name| api::ChipEntry {
                name: name.into(),
                ..Default::default()
            });
        let names = |query: &str| {
            matches(&chips, query, project::System::Other)
                .into_iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("407v"), ["STM32F407VG", "STM32F407VE"]);
        assert_eq!(names("stm32f4"), ["STM32F407VG", "STM32F407VE", "XSTM32F4"]);
        assert_eq!(names("").len(), 4);
        assert!(matches(&chips, "", project::System::EspIdf).is_empty());
    }

    #[test]
    fn offers_only_probes_that_fit() {
        assert!(fits("esp:7C:DF", true) && !fits("esp:7C:DF", false));
        assert!(fits("stlink:1", false) && !fits("stlink:1", true));
        assert!(fits("jlink:1", true) && fits("emulator", true));
    }

    #[test]
    fn names_are_clear() {
        assert_eq!(probe_name("jlink:260112345"), "J-Link 260112345");
        assert_eq!(speed_name(1800), "1.8 MHz");
        assert_eq!(speed_name(480), "480 kHz");
    }
}
