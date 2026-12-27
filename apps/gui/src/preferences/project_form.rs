//! The settings of a project: chip, probe, and how to build and start it.

mod commands;
mod locked;
mod parts;
mod target;

use crate::busy::busy;
use crate::question::{self, Tone};
use api::{
    BoardEntry, BuildProfile, ChipEntry, Failure, Interface, KeepRadio, ListBoards,
    ListBuildProfiles, ListChips, ListFlashLoaders, ListPorts, ListProbes, LoaderEntry, PortEntry,
    ProbeEntry, Request, SelectBuildProfile,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{Project, SPEEDS_KHZ, System, import::Candidate};

use super::controls::{choice, heading, muted, option, row, switch, text_field, text_input};
use crate::{
    debug::Session,
    finder::{Finder, Picked},
    import_view,
    project_file::ProjectFile,
    targets::List,
};
use parts::{Parts, editor};

use super::{Page, StarterTools, Subject, starter_tools};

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
    /// Looked for when its page opens.
    needs: Option<Entity<StarterTools>>,
    locked: locked::State,
    /// Only a project of Zephyr can choose one.
    sdks: Option<Entity<super::sdks::Sdks>>,
    /// Only a project of Blinkwright with ST's HAL.
    drivers: Option<client::drivers::Drivers>,
    versions: Option<Entity<super::DriversView>>,
    zephyr: String,
    session: Entity<Session>,
    project: Entity<ProjectFile>,
    system: System,
    search: Entity<InputState>,
    /// For Zephyr, which builds for a board.
    boards: Loading<Vec<BoardEntry>>,
    /// The chips or the boards, by manufacturer.
    list: List<()>,
    sorting: Option<Task<()>>,
    finder: Entity<Finder>,
    parts: Parts,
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
    /// A framework has its own way to set these options.
    has_cmake: bool,
    /// Before and after a build.
    commands: Entity<commands::Commands>,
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

impl ProjectForm {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let project = session.read(cx).project().clone();
        cx.observe(&project, |this: &mut Self, project, cx| {
            let zephyr = project.read(cx).get().build.zephyr.clone();
            if this.system == System::Zephyr && this.zephyr != zephyr {
                // Each version has other boards.
                this.zephyr = zephyr;
                this.load(ListBoards {}, |this| &mut this.boards, cx);
            }
            cx.notify();
        })
        .detach();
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
        cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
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
            // These build for a board, which a chip does not name.
            Ok(None) if system.has_boards() => None,
            Ok(None) => folder.as_deref().and_then(project::suggest_chip),
            Err(_) => None,
        };
        let commands = cx.new(|cx| commands::Commands::new(project.clone(), window, cx));
        let parts = Parts::read(folder.as_deref(), system);
        let sdks = (system == System::Zephyr).then(|| super::sdks::view(&project, cx));
        let drivers = folder.as_deref().and_then(client::drivers::inspect);
        let finder = cx.new(|cx| Finder::new(false, cx));
        cx.observe(&finder, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&finder, window, |this, _, picked: &Picked, window, cx| {
            this.show_connected(&picked.0, window, cx);
        })
        .detach();
        let mut this = Self {
            finder,
            needs: None,
            locked: locked::State::default(),
            drivers,
            versions: None,
            sdks,
            zephyr: values.build.zephyr.clone(),
            parts,
            list: List::default(),
            sorting: None,
            has_cmake: system == System::Other
                && folder.is_some_and(|f| f.join("CMakeLists.txt").is_file()),
            commands,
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
                    this.arrange(cx);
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
            Loading::Waiting => (&[][..], Some(busy("Looking for ports", cx))),
            Loading::Failed(why) => (&[][..], Some(muted(why.clone(), cx))),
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

    fn again_button(&self, note: Option<Div>, cx: &mut Context<Self>) -> Div {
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
            .children(note)
    }

    pub fn probe(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_esp = self.session.read(cx).is_esp(cx);
        let project = self.project.read(cx).get();
        let debug = project.debug.clone();
        let folder = self
            .project
            .read(cx)
            .folder()
            .map(std::path::Path::to_owned);
        let chip = folder.map_or_else(String::new, |folder| project.chip(&folder));
        let connected = match &self.probes {
            Loading::Done(probes) => Some(probes.as_slice()),
            Loading::Waiting | Loading::Failed(_) => None,
        };
        let entries = probe_choices(connected, &debug.probe, &chip);
        let wrong = !project::probe_fits(&debug.probe, &chip);
        let boards = entries.iter().filter(|(id, ..)| id.contains(':')).count();
        let note = match &self.probes {
            Loading::Waiting => Some(busy("Looking for probes", cx)),
            Loading::Failed(why) => Some(muted(why.clone(), cx)),
            Loading::Done(_) if boards == 0 && is_esp => Some(muted(
                "No probe is connected. Use the port marked USB, not UART.",
                cx,
            )),
            Loading::Done(_) if boards == 0 => Some(muted(
                "No J-Link or ST-LINK is connected to this computer.",
                cx,
            )),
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
            .when(wrong, |page| {
                page.child(question::note(
                    Tone::Danger,
                    format!("The chosen probe cannot debug {chip}"),
                    "Choose another one in this list.",
                    cx,
                ))
            })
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
        let can_share = !is_esp && offers_sharing(debug);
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
                Some("Lower for long cables."),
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
            .children(can_share.then(|| {
                row(
                    "Share the ST-LINK",
                    Some("Lets STM32CubeProgrammer, STM32CubeMonitor and others use it at the same time."),
                    switch(
                        "share-probe",
                        debug.share_probe,
                        self.set(|project, on| project.debug.share_probe = on),
                    ),
                    cx,
                )
            }))
    }

    /// Only for projects of Zephyr, which bring the code for it. Others can at
    /// least switch it off again.
    fn radio(&self, cx: &App) -> Option<Div> {
        let file = self.project.read(cx);
        let keep = file.get().debug.keep_radio;
        let chip = file.folder().map(|folder| file.get().chip(folder));
        if chip.is_some_and(|chip| chip.to_ascii_uppercase().starts_with("ESP"))
            || !offers_radio(&file.get().debug, self.system == System::Zephyr)
        {
            return None;
        }
        let (session, project) = (self.session.clone(), self.project.clone());
        let change = move |on: bool, window: &mut Window, cx: &mut App| {
            let window = window.window_handle();
            let project = project.clone();
            let answer = move |_: &mut Session, result: Result<_, Failure>, cx: &mut Context<_>| {
                let shown = window.update(cx, |_, window, cx| match result {
                    Ok(_) => project.update(cx, |file, cx| file.reload(cx)),
                    Err(failure) => {
                        window.push_notification(Notification::error(failure.message), cx);
                    }
                });
                shown.ok();
            };
            session.update(cx, |session, cx| {
                session.ask(KeepRadio { on }, answer, cx);
            });
        };
        let switch = row(
            "Keep the radio alive at a breakpoint",
            Some("The program waits, but Bluetooth stays connected. Needs a J-Link."),
            div()
                .debug_selector(|| "keep-radio".into())
                .child(switch("keep-radio", keep, change)),
            cx,
        );
        let hint = question::note(
            Tone::Warning,
            "Do not set breakpoints inside interrupts",
            "They crash the program while this is on. Build again before you debug.",
            cx,
        );
        let hint = keep.then_some(hint);
        Some(v_flex().gap_2().child(switch).children(hint))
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
    fn has_loaders(&self, cx: &App) -> bool {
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
            Loading::Waiting => (&[][..], Some(busy("Looking for loaders", cx))),
            Loading::Failed(why) => (&[][..], Some(muted(why.clone(), cx))),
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
            .children(note.map(|note| note.py_2()))
            .child(
                h_flex()
                    .pt_3()
                    .gap_3()
                    .child(
                        Button::new("own-loader")
                            .small()
                            .icon(crate::pages::Act::Choose.icon())
                            .label("Choose a file")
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
        let name = match loader.board.is_empty() {
            true => loader.name.clone(),
            false => format!("{memory} · {}", loader.board),
        };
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
                    h_flex().gap_3().child(div().text_sm().child(count)).child(
                        editor(
                            "Choose rules",
                            Page::Analysis,
                            || Box::new(crate::ChooseMisraRules),
                            &self.session,
                        )
                        .small(),
                    ),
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

    /// Whether a page makes sense for this project.
    pub fn has(&self, page: Page, cx: &App) -> bool {
        match page {
            Page::Memory => self.parts.has_script(),
            Page::Drivers => self.drivers.is_some(),
            Page::ExternalFlash => self.has_loaders(cx),
            Page::Options => self.system.has_options(),
            Page::Devices => self.system == System::Zephyr,
            _ => true,
        }
    }

    /// Asks for the versions when its page opens.
    pub fn drivers(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let folder = self.project.read(cx).folder().map(ToOwned::to_owned);
        let (Some(folder), Some(drivers)) = (folder, self.drivers.clone()) else {
            return div().into_any_element();
        };
        let view = self
            .versions
            .get_or_insert_with(|| cx.new(|cx| super::DriversView::new(folder, drivers, cx)));
        view.clone().into_any_element()
    }

    /// What must be installed, with one button for all of it.
    pub fn needs(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(folder) = self.project.read(cx).folder().map(ToOwned::to_owned) else {
            return div().into_any_element();
        };
        let locked = self.build_lock(&folder, cx);
        let needs = self.needs.get_or_insert_with(|| {
            let needs = starter_tools(folder, Subject::Project, true, cx);
            cx.observe(&needs, |_, _, cx| cx.notify()).detach();
            needs
        });
        let needs = needs.clone();
        let (made_with, first) = {
            let needs = needs.read(cx);
            (
                needs.made_with().to_owned(),
                needs.first().map(str::to_owned),
            )
        };
        // A makefile can be imported, but is also built as it is.
        let can_import = import_view::offers(&self.imports, self.project.read(cx));
        let import = (can_import && first.is_some()).then(|| {
            let (project, imports) = (self.project.clone(), self.imports.clone());
            let label = format!("Import from {}", import_view::tools(&imports));
            Button::new("import-first")
                .primary()
                .label(label)
                .on_click(move |_, window, cx| {
                    import_view::open(project.clone(), imports.clone(), window, cx);
                })
        });
        v_flex()
            .gap_4()
            .when(!made_with.is_empty(), |page| {
                page.child(
                    h_flex()
                        .gap_1()
                        .text_sm()
                        .child(muted("Made with", cx))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(made_with)),
                )
            })
            .children(first.map(|first| question::notice(Tone::Info, first, cx)))
            .children(import.map(|button| h_flex().child(button)))
            .child(needs)
            .child(locked)
            .into_any_element()
    }

    pub fn build(&self, cx: &mut Context<Self>) -> AnyElement {
        let profiles = self.build_profiles(cx);
        v_flex()
            .when(!profiles.is_empty(), |view| {
                view.child(heading("CMake profiles", cx)).children(profiles)
            })
            .when(self.system == System::Zephyr, |page| {
                page.child(row(
                    "Build profiles",
                    Some("Several builds side by side: for other boards, release and debug."),
                    editor(
                        "Build profiles",
                        Page::Build,
                        || Box::new(crate::ShowProfiles),
                        &self.session,
                    )
                    .small(),
                    cx,
                ))
                .child(row(
                    "Programs of the build",
                    Some("A bootloader, programs for other cores, and the key that signs updates."),
                    editor(
                        "Programs",
                        Page::Build,
                        || Box::new(crate::ShowImages),
                        &self.session,
                    )
                    .small(),
                    cx,
                ))
            })
            .children(self.radio(cx))
            .when(self.has_cmake, |page| {
                page.child(row(
                    "Compiler, linker, HEX and BIN",
                    Some("Optimization, warnings, libraries and the files for production."),
                    editor(
                        "Build options",
                        Page::Build,
                        || Box::new(crate::ShowBuildOptions),
                        &self.session,
                    )
                    .small(),
                    cx,
                ))
            })
            .child(text_field(
                "Build command",
                "Runs in the project folder. Empty for CMake and Make projects.",
                &self.command,
                cx,
            ))
            .child(self.commands.clone())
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

fn section(text: impl Into<SharedString>) -> Div {
    div()
        .pt_4()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

type ProbeChoice = (String, SharedString, Option<SharedString>);

/// The probes that can debug a chip: automatic, any of a kind, then each one that
/// is connected. `connected` is `None` while nobody knows.
/// What only one kind of probe can do is offered when that kind is chosen. With
/// `Automatic`, what is on can still be switched off.
fn offers_sharing(debug: &project::Debug) -> bool {
    match kind(&debug.probe) {
        "stlink" => true,
        "auto" => debug.share_probe,
        _ => false,
    }
}

/// It changes the program itself, so the way back stays with every probe.
fn offers_radio(debug: &project::Debug, is_zephyr: bool) -> bool {
    debug.keep_radio || is_zephyr && kind(&debug.probe) == "jlink"
}

/// Without the number of a single probe.
fn kind(probe: &str) -> &str {
    match probe.split(':').next() {
        None | Some("") => "auto",
        Some(kind) => kind,
    }
}

fn probe_choices(connected: Option<&[ProbeEntry]>, chosen: &str, chip: &str) -> Vec<ProbeChoice> {
    let fits = |id: &str| project::probe_fits(id, chip);
    let kinds: Vec<_> = [("jlink", "J-Link"), ("stlink", "ST-LINK")]
        .into_iter()
        .filter(|(id, _)| fits(id))
        .collect();
    let about = match (fits("esp"), kinds.as_slice()) {
        // Without a chip nothing is known about it.
        (true, _) if !chip.is_empty() => {
            "The USB port of the chip itself, an ESP-Prog or a J-Link".to_owned()
        }
        (_, kinds) => {
            let names: Vec<_> = kinds.iter().map(|(_, name)| *name).collect();
            format!("The {} that is connected", names.join(" or "))
        }
    };
    let mut choices: Vec<ProbeChoice> =
        vec![("auto".into(), "Automatic".into(), Some(about.into()))];
    let mut probes: Vec<_> = connected.unwrap_or_default().iter().collect();
    // Real chips first.
    probes.sort_by_key(|probe| probe.id == "emulator");
    probes.retain(|probe| fits(&probe.id));
    for (id, name) in kinds {
        let own = |probe: &&&ProbeEntry| probe.id.split(':').next() == Some(id);
        let about = match probes.iter().filter(own).count() {
            _ if connected.is_none() => None,
            0 => Some("None is connected now".into()),
            1 => Some("Also another one that is connected later".into()),
            _ => Some("Several are connected. Choose one of them below".into()),
        };
        choices.push((id.into(), format!("Any {name}").into(), about));
    }
    choices.extend(probes.into_iter().map(|probe| match &*probe.id {
        "emulator" => (
            probe.id.clone(),
            "Emulated chip".into(),
            Some("Runs the program on this computer, to try things out".into()),
        ),
        _ => (
            probe.id.clone(),
            probe.name.clone().into(),
            Some("Only this one".into()),
        ),
    }));
    if !chosen.is_empty() && choices.iter().all(|(id, ..)| id != chosen) {
        let about = match () {
            () if !fits(chosen) => Some(format!("Cannot debug {chip}").into()),
            () if connected.is_none() => None,
            () => Some("Not connected now".into()),
        };
        choices.push((chosen.into(), probe_name(chosen).into(), about));
    }
    choices
}

#[cfg(test)]
mod tests {
    use api::ProbeEntry;
    use project::Debug;

    use super::{offers_radio, offers_sharing, probe_choices, probe_name, speed_name};

    #[test]
    fn offers_only_probes_that_fit() {
        let probe = |id: &str| ProbeEntry {
            id: id.into(),
            name: id.into(),
        };
        let all = ["emulator", "jlink:1", "stlink:2", "esp:3"].map(probe);
        let ids = |chosen: &str, chip: &str| -> Vec<String> {
            let choices = probe_choices(Some(&all), chosen, chip);
            choices.into_iter().map(|(id, ..)| id).collect()
        };
        let both = ["auto", "jlink", "stlink", "jlink:1", "stlink:2", "emulator"];
        assert_eq!(ids("", "STM32F407VG"), both);
        assert_eq!(ids("auto", "nRF52832_xxAA"), both);
        let only = ["auto", "jlink", "jlink:1", "emulator"];
        assert_eq!(ids("auto", "nRF5340_xxAA_APP"), only);
        assert_eq!(ids("jlink", "RP2040_M0_0"), only);
        let esp = ["auto", "jlink", "jlink:1", "esp:3", "emulator"];
        assert_eq!(ids("auto", "ESP32-C6"), esp);

        let last = |chosen: &str, chip: &str| {
            let (id, _, about) = probe_choices(Some(&all), chosen, chip).pop().unwrap();
            (id, about.unwrap().to_string())
        };
        let wrong = ("stlink:2".to_owned(), "Cannot debug RP2040".to_owned());
        assert_eq!(last("stlink:2", "RP2040"), wrong);
        assert_eq!(last("jlink:9", "RP2040").1, "Not connected now");
        assert_eq!(probe_choices(None, "", "RP2040").len(), 2);
    }

    #[test]
    fn names_are_clear() {
        assert_eq!(probe_name("jlink:260112345"), "J-Link 260112345");
        assert_eq!(speed_name(1800), "1.8 MHz");
        assert_eq!(speed_name(480), "480 kHz");
    }

    #[test]
    fn options_of_one_kind_of_probe_need_that_probe() {
        let with = |probe: &str, on: bool| Debug {
            probe: probe.into(),
            share_probe: on,
            keep_radio: on,
            ..Debug::default()
        };
        for (probe, shares, radio) in [
            ("stlink", true, false),
            ("stlink:0670FF", true, false),
            ("jlink", false, true),
            ("jlink:260112345", false, true),
            ("auto", false, false),
            ("", false, false),
            ("emulator", false, false),
        ] {
            assert_eq!(offers_sharing(&with(probe, false)), shares, "{probe}");
            assert_eq!(offers_radio(&with(probe, false), true), radio, "{probe}");
        }
        assert!(!offers_radio(&with("jlink", false), false));
        // What is on can be switched off.
        assert!(offers_sharing(&with("auto", true)) && offers_radio(&with("stlink", true), true));
        assert!(!offers_sharing(&with("jlink", true)));
    }
}
