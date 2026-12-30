//! Connects to the chip, writes and erases it, and knows which program it has.

use std::path::{Path, PathBuf};

use api::{Reason, Status};
use project::Project;
use symbols::Program;

use super::{WRITING, Worker, check_chip};
use crate::{
    Error, Result, arch, error, identify, memory, open, options, saved, server::ClientId,
    session::Session, terminal, timing::Wanted,
};

impl Worker {
    pub(super) fn answer_connect(&mut self, write: bool) -> Result<Status> {
        if self.building.is_some() {
            return error(self.wait_before("connecting"));
        }
        if write {
            self.ready_to_write()?;
        }
        let result = self.connect(write, true);
        if result.is_err() {
            self.session = None;
        }
        self.tell_breakpoints();
        self.tell_state();
        result?;
        self.status()
    }

    pub(super) fn disconnect(&mut self) {
        if self.session.is_some() {
            self.end_session();
            self.load_program();
            self.tell_breakpoints();
            self.tell_state();
        }
    }

    pub(super) fn connect(&mut self, write: bool, stop: bool) -> Result<()> {
        if self.writing {
            return error("the program is being written");
        }
        // Frees the probe and allows to load a new program.
        self.end_session();
        self.load_program();
        let project = self.project()?;
        if self.loaded.is_none() {
            project::resolve_program(&self.folder, &project).map_err(Error)?;
        }
        let file = self.loaded.as_ref().map(|(path, _)| path.clone());
        if write && file.is_none() {
            return error("there is no compiled program yet. Build the project first");
        }
        let mut other = false;
        self.failures = 0;
        self.debugs = stop;
        self.busy("Connecting");
        let files = match (&file, write) {
            (Some(file), true) => self.images_to_write(&project, file),
            _ => Vec::new(),
        };
        if files.len() > 1 {
            // Before anything is erased. The last one would win where two meet.
            project::export::Image::read(&files).map_err(Error)?;
        }
        let mut opened = match self.open(&project, &files, false) {
            Ok(opened) => opened,
            Err(problem) => {
                self.tell_untried(open::untried_after_failure(&project));
                return Err(problem);
            }
        };
        if let Some(note) = opened.note.take() {
            self.output(note);
        }
        self.tell_untried(open::untried(opened.probe.as_ref()));
        let mut session = Session::new(opened, &project, &self.program)?;
        let program = &self.program;
        let wanted = arch::of_program(program.architecture());
        if self.loaded.is_some() && wanted != session.core.architecture {
            return error("the program was built for another kind of chip. Build it again");
        }
        if write {
            check_chip(
                session.connection.device.as_deref(),
                &project.chip(&self.folder),
            )?;
            self.busy(WRITING);
            let program = &self.program;
            let slots = project::zephyr::slots::slots(&project.output_folder(&self.folder));
            let cancelled = session.program(&files, &slots)?;
            session.catch_faults(program)?;
            session.look(program, Reason::Start)?;
            if cancelled {
                self.output(crate::mcuboot::CANCELLED.into());
            }
        } else {
            session.catch_faults(program)?;
            session.halt_without_program()?;
            session.look(program, Reason::Request)?;
            if self.loaded.is_some() && !session.has_program(program).unwrap_or(true) {
                other = true;
            }
        }
        self.session = Some(session);
        if other {
            self.tell_other_program();
        }
        self.apply_breakpoints()?;
        self.apply_watchpoints()?;
        if project.debug.swo {
            let chip = &project.target.chip;
            let (session, program) = self.session()?;
            let started =
                session.start_timing(program, chip, project.debug.core_clock_hz, Wanted::Timing);
            if let Err(error) = started {
                // Everything else works without it.
                self.output(format!("The SWO pin is not used: {error}\n"));
            }
        }
        let (session, program) = self.session()?;
        if write
            && stop
            && let Some(start) = start_of(program, &project.debug.stop_at)
        {
            let place = match program.function_range(start) {
                Some(range) => program.after_prologue(&range),
                None => start,
            };
            session.run_to_address(program, place, 0, Reason::Start)?;
        }
        Ok(())
    }

    pub(super) fn open(
        &mut self,
        project: &Project,
        files: &[PathBuf],
        unlock: bool,
    ) -> Result<open::Opened> {
        let folder = self.folder.clone();
        let monitor = !unlock && crate::radio::monitor(project, &self.program)?;
        open::open(&folder, project, files, unlock, monitor, &mut || {
            self.busy("Connecting. SEGGER may be asking something in its own window");
            self.output(
                "The J-Link does not answer yet. If SEGGER asks to accept its terms of use, \
                 answer in its window. It can be behind this one.\n"
                    .into(),
            );
        })
    }

    /// Only a line in the output, because another version mostly works.
    pub(super) fn tell_untried(&mut self, note: Option<String>) {
        if let Some(note) = note {
            self.output(note);
        }
    }

    /// Leaves out the programs of cores that this connection does not reach,
    /// and says so: the user must not wonder why the radio does not answer.
    pub(super) fn images_to_write(&mut self, project: &Project, program: &Path) -> Vec<PathBuf> {
        let mut files = project::images(&self.folder, project, program);
        for (file, core) in project::out_of_reach(&self.folder, project) {
            files.retain(|one| *one != file);
            self.output(format!(
                "The program for the core {core} is built, but not written: Blinkwright cannot \
                 write to this core yet. It keeps its old program. Write {} with a tool of the \
                 manufacturer.\n",
                file.strip_prefix(&self.folder).unwrap_or(&file).display()
            ));
        }
        files
    }

    pub(super) fn end_session(&mut self) {
        let ended = self.session.take();
        if ended.is_some_and(|session| session.connection.saved) {
            // It came with a program of its own.
            (self.program, self.image, self.loaded) = (Program::empty(), Vec::new(), None);
            self.needs = None;
        }
    }

    pub(super) fn save_state(&mut self, file: &Path) -> Result<()> {
        let project = self.project()?;
        let device = self.peripherals.device(&self.folder, &project).ok();
        let Some(session) = &mut self.session else {
            return error("no chip is connected");
        };
        if session.connection.saved {
            return error("this state is in a file already");
        }
        let chip = &project.target.chip;
        saved::save(session, &self.program, device, chip, &self.image, file)
    }

    pub(super) fn show_saved_state(&mut self, file: &Path) -> Result<Status> {
        self.open_state(file)?;
        self.tell_breakpoints();
        self.tell_state();
        self.status()
    }

    /// Shows a file in place of the chip.
    pub(super) fn open_state(&mut self, file: &Path) -> Result<()> {
        let saved = saved::open(file)?;
        let project = self.project()?;
        let chip = &project.target.chip;
        if !saved.chip.eq_ignore_ascii_case(chip) {
            return error(format!(
                "this is the state of the chip {}, but the project is for {chip}",
                saved.chip
            ));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let opened = open::Opened {
            id: format!("saved:{}", file.display()),
            name: format!("Saved state {name}"),
            probe: saved.probe,
            lease: None,
            saved: Some((saved.core, saved.device)),
            note: None,
        };
        let mut session = Session::new(opened, &project, &saved.program)?;
        session.look(&saved.program, saved.reason)?;
        self.end_session();
        // Without a file, because the one of the project can be another build.
        (self.program, self.image, self.loaded) = (saved.program, saved.image, None);
        self.needs = None;
        for watch in self.watches.values_mut() {
            watch.forget_places();
        }
        self.failures = 0;
        self.moved_by = None;
        self.session = Some(session);
        Ok(())
    }

    pub(super) fn ready_to_write(&self) -> Result<()> {
        if self.profile_changed {
            return error("build the selected profile successfully before writing the program");
        }
        if self.last_build_failed {
            return error("the last build failed. Build successfully before writing the program");
        }
        Ok(())
    }

    /// Returns true if the framework writes in the background.
    pub(super) fn write_program(&mut self, client: ClientId, id: u64) -> Result<bool> {
        self.ready_to_write()?;
        if self.building.is_some() || self.writing {
            return error(self.wait_before("building"));
        }
        self.end_session();
        let project = self.project()?;
        if let Some(command) = project::usb_command(&self.folder, &project) {
            let command = command.map_err(Error)?;
            // The program itself can own the port, and then it goes away.
            self.reopen = self
                .terminal
                .as_ref()
                .map(|terminal| terminal.state.clone());
            self.close_serial();
            self.output("Writes over USB. If no board is found, hold its button BOOTSEL while you connect it.\n".into());
            self.writing = true;
            self.tell_state();
            self.job(command, client, id)
                .flash(self.sender.clone(), self.port_to_reopen());
            return Ok(true);
        }
        if project::esp_target(&project.target.chip).is_none() {
            let result = self.connect(true, false).and_then(|()| {
                let (session, program) = self.session()?;
                session.run(program)
            });
            self.session = None;
            self.tell_breakpoints();
            self.tell_state();
            return result.map(|()| false);
        }
        let open = self.terminal.as_ref().map(|t| t.state.clone());
        let port = match open.as_ref().and_then(|state| state.port.clone()) {
            Some(port) => port,
            None => terminal::choose(&project, self.probe_id())?,
        };
        let Some(command) = project::flash_command(&self.folder, &project, &port) else {
            return error(format!("`{port}` is not the name of a serial port"));
        };
        // Only one program can use the port.
        self.reopen = open;
        self.close_serial();
        self.writing = true;
        self.tell_state();
        self.job(command, client, id)
            .flash(self.sender.clone(), self.port_to_reopen());
        Ok(true)
    }

    pub(super) fn erase_chip(&mut self, confirm: &str) -> Result<()> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("erasing the chip"));
        }
        let project = self.project()?;
        let chip = &project.target.chip;
        if !project::can_erase(chip) {
            return error(
                "erasing a whole chip works only with an STM32, a Nordic chip or an ESP32 so far",
            );
        }
        if !confirm.eq_ignore_ascii_case(chip) {
            return error(format!(
                "nothing was erased. To erase the whole flash, confirm it with the name of the \
                 chip, {chip}"
            ));
        }
        self.end_session();
        self.debugs = false;
        self.busy("Erasing the flash");
        let result = self
            .open_to_erase(&project)
            .and_then(|mut opened| erase(&mut *opened.probe, chip));
        self.tell_breakpoints();
        self.tell_state();
        result
    }

    /// Allowed to unlock a chip, SEGGER's library also takes its write
    /// protection away as soon as it connects. So only a locked one gets that.
    pub(super) fn open_to_erase(&mut self, project: &Project) -> Result<open::Opened> {
        match self.open(project, &[], false) {
            Ok(mut opened) => {
                if !probe::target::is_read_protected(&mut *opened.probe) {
                    return Ok(opened);
                }
            }
            Err(problem) if problem.0 != probe::LOCKED => return Err(problem),
            Err(_) => {}
        }
        // The first connection has ended here.
        self.open(project, &[], true)
    }

    /// Reads the compiled program again if it has changed. Not during a
    /// session: the chip still has the old one.
    pub(super) fn load_program(&mut self) {
        if self.session.is_some() {
            return;
        }
        let file = self.project().ok();
        let file = file.and_then(|project| project::program_file(&self.folder, &project));
        let changed = |file: PathBuf| {
            let time = file.metadata().and_then(|data| data.modified()).ok()?;
            Some((file, time))
        };
        let file = file.and_then(changed);
        if file == self.loaded {
            return;
        }
        self.needs = None;
        (self.program, self.image, self.loaded) = match file {
            None => (Program::empty(), Vec::new(), None),
            Some((path, time)) => match Program::load(&path) {
                Ok((mut program, image)) => {
                    self.take_signature(&mut program, &path);
                    (program, image, Some((path, time)))
                }
                Err(error) => {
                    self.output(format!("{error}\n"));
                    (Program::empty(), Vec::new(), None)
                }
            },
        };
        for watch in self.watches.values_mut() {
            watch.forget_places();
        }
    }

    /// With a bootloader, the file for the chip is not quite the ELF file.
    pub(super) fn take_signature(&self, program: &mut Program, file: &Path) {
        let Ok(project) = self.project() else {
            return;
        };
        let files = project::images(&self.folder, &project, file);
        if files.len() < 2 {
            return;
        }
        // Starting to debug tells what is wrong with them.
        let image = project::export::Image::read(&files);
        for part in image.iter().flat_map(project::export::Image::parts) {
            program.write_over(part.address, &part.data);
        }
    }

    pub(super) fn tell_other_program(&mut self) {
        let mut text = String::from(
            "The chip has another program than the one in this project. Lines and variables can \
             be wrong. Start debugging to write the new one.\n",
        );
        if let Ok(origin) = self.identify()
            && origin.known
        {
            text.push_str(&format!("{}\n", versions::describe(&origin)));
        }
        self.output(text);
    }

    /// Finds the build that is on the chip, by its bytes.
    pub(super) fn identify(&mut self) -> Result<api::ProgramOrigin> {
        let folder = self.folder.clone();
        let journal = versions::Journal::load(&folder);
        // A newer program can be there since the session began.
        let file = self.loaded.as_ref().filter(|(path, time)| {
            let now = path.metadata().and_then(|data| data.modified());
            now.is_ok_and(|now| now == *time)
        });
        let file = file.map(|(path, _)| path.clone());
        let (session, program) = self.session()?;
        let core = &mut session.core;
        let is_current = file.is_some()
            && memory::compare_program(core, program)?
                .differences
                .is_empty();
        let current = file.as_deref().and_then(|file| journal.of_program(file));
        if let (true, Some(build)) = (is_current, current) {
            return Ok(versions::origin(&folder, build, true));
        }
        Ok(match identify::find(core, &journal.builds)? {
            Some(build) => versions::origin(&folder, build, is_current),
            None => api::ProgramOrigin {
                is_current,
                is_empty: !is_current && crate::fault::is_empty(core)?,
                ..api::ProgramOrigin::default()
            },
        })
    }
}

/// Where the program of the user starts. ESP-IDF has another name for `main`.
fn start_of(program: &Program, name: &str) -> Option<u32> {
    let own = (name == "main").then(|| program.symbol("app_main"));
    own.flatten().or_else(|| program.symbol(name))
}

/// Erases the flash of a chip, and looks at its start afterwards.
fn erase(probe: &mut dyn probe::Probe, chip: &str) -> Result<()> {
    let flash = if project::erases_settings(chip) {
        0
    } else {
        0x0800_0000
    };
    if project::is_esp32(chip) {
        // Its flash has no fixed address, so the driver looks whether it is empty.
        return Ok(probe.erase()?);
    }
    options::check_protection(probe, None)?;
    probe.erase()?;
    let mut start = [0; 1024];
    probe.read_memory(flash, &mut start)?;
    // Some families have zeros in an empty flash.
    if !start.iter().all(|byte| *byte == 0xFF) && !start.iter().all(|byte| *byte == 0) {
        return error(
            "the flash is not empty after erasing it. Parts of it can be write-protected, see \
             the option bytes",
        );
    }
    if probe::nordic::supports(chip) {
        probe::nordic::leave_open(probe)?;
    }
    Ok(())
}
