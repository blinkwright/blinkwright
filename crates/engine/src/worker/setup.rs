//! What belongs to the project and its framework: build profiles, options,
//! devices, boards and chips.

use api::{AddBuildProfile, BuildProfile, Failure, Message, SelectBuildProfile};
use project::{Project, System, profiles};

use super::{Reply, Worker, compiler};
use crate::{
    Error, Result, build, config, devicetree, error,
    server::{ClientId, Incoming},
};

/// Each needs a Python and some hundred megabytes for a second.
const MOST_CONFIGURING: usize = 4;
const MOST_CHIP_QUERIES: usize = 16;

impl Worker {
    pub(super) fn project(&self) -> Result<Project> {
        crate::test_writer::project(&self.folder)
    }

    pub(super) fn list_chips(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        if self.chip_queries.len() >= MOST_CHIP_QUERIES {
            return error("Too many chip queries. Retry after discovery finishes.");
        }
        if self.chip_queries.is_empty() {
            let folder = self.folder.clone();
            let sender = self.sender.clone();
            std::thread::Builder::new().spawn(move || {
                let chips = api::PreparedResult::new(&crate::catalog::chips(&folder));
                sender.send(Incoming::Chips(chips)).ok();
            })?;
        }
        self.chip_queries.push((client, id));
        Ok(None)
    }

    pub(super) fn build_profiles(&self) -> Result<Vec<BuildProfile>> {
        // As it stands in the file, or all would have the chosen board.
        let project = Project::load(&self.folder).map_err(|error| Error(error.to_string()))?;
        let found = project::build_profiles(&self.folder, &project).map_err(Error)?;
        let profiles = found.into_iter().map(|one| BuildProfile {
            name: one.name,
            configure: one.configure,
            command: one.command,
            binary_dir: one.binary_dir,
            suggested_program: one.suggested_program,
            is_chosen: one.is_chosen,
            board: one.board,
            files: one.files,
        });
        Ok(profiles.collect())
    }

    pub(super) fn select_build_profile(&mut self, wanted: &SelectBuildProfile) -> Result<()> {
        if self.building.is_some() || self.writing || self.session.is_some() {
            return error(
                "finish the build or flash and disconnect the target before selecting a build \
                 profile",
            );
        }
        let has_changed =
            project::select_build_profile(&self.folder, &wanted.name, &wanted.program)
                .map_err(Error)?;
        if has_changed {
            self.use_other_profile();
        }
        Ok(())
    }

    pub(super) fn add_build_profile(&self, wanted: &AddBuildProfile) -> Result<()> {
        let kind = match wanted.kind {
            api::ProfileKind::Same => profiles::Kind::Same,
            api::ProfileKind::Release => profiles::Kind::Release,
            api::ProfileKind::Debug => profiles::Kind::Debug,
        };
        profiles::add(&self.folder, &wanted.name, &wanted.board, kind).map_err(Error)?;
        Ok(())
    }

    /// Returns the files that stay.
    pub(super) fn remove_build_profile(&mut self, name: &str) -> Result<Vec<String>> {
        let is_chosen = self.project()?.build.profile == name;
        if self.building.is_some() || self.writing || (is_chosen && self.session.is_some()) {
            return error(
                "finish the build or flash and disconnect the target before removing this build \
                 profile",
            );
        }
        let left = profiles::remove(&self.folder, name).map_err(Error)?;
        if is_chosen {
            self.use_other_profile();
        }
        Ok(left)
    }

    fn use_other_profile(&mut self) {
        self.profile_changed = !self.has_own_build();
        self.load_program();
        self.tell_breakpoints();
        self.tell_state();
    }

    /// Each profile of Zephyr has a folder of its own, so its program is not
    /// that of another one.
    pub(super) fn has_own_build(&self) -> bool {
        let is_built = |project: Project| {
            project::program_file(&self.folder, &project).is_some_and(|file| file.is_file())
        };
        project::system(&self.folder) == System::Zephyr && self.project().is_ok_and(is_built)
    }

    pub(super) fn create_signing_key(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        let (folder, project) = (self.folder.clone(), self.project()?);
        let create = move || crate::images::create_key(&folder, &project);
        self.ask_framework(client, id, true, create)
    }

    pub(super) fn update_ways(&self) -> api::UpdateWays {
        let (uses_bluetooth, over_bluetooth) = project::zephyr::images::ways(&self.folder);
        api::UpdateWays {
            uses_bluetooth,
            over_bluetooth,
        }
    }

    /// Returns the files that it changed, as the next one does.
    pub(super) fn take_updates(&self, bluetooth: bool) -> Result<Vec<String>> {
        let project = self.project()?;
        project::zephyr::images::take_updates(&self.folder, &project, bluetooth).map_err(Error)
    }

    pub(super) fn keep_radio(&self, on: bool) -> Result<Vec<String>> {
        project::zephyr::radio::keep(&self.folder, on).map_err(Error)
    }

    pub(super) fn answer_boards(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        if self.listing_boards {
            self.waiting_for_boards.push((client, id));
        } else {
            self.list_boards(client, id)?;
        }
        Ok(None)
    }

    pub(super) fn list_boards(&mut self, client: ClientId, id: u64) -> std::io::Result<()> {
        let Some(outbox) = self.clients.get(&client) else {
            return Ok(());
        };
        let stop = outbox.disconnected();
        let folder = self.folder.clone();
        let sender = self.sender.clone();
        std::thread::Builder::new().spawn(move || {
            let result = build::boards(&folder, compiler().as_deref(), &stop);
            sender.send(Incoming::Boards(client, id, result)).ok();
        })?;
        self.listing_boards = true;
        Ok(())
    }

    pub(super) fn list_next_boards(&mut self) {
        while !self.listing_boards && !self.waiting_for_boards.is_empty() {
            let (client, id) = self.waiting_for_boards.remove(0);
            if let Err(why) = self.list_boards(client, id) {
                let failure = Failure::new(why.to_string());
                self.send(client, &Message::response(id, Err(failure)));
            }
        }
    }

    pub(super) fn configure(
        &mut self,
        client: ClientId,
        id: u64,
        changes: Vec<api::ConfigChange>,
        search: String,
        saves: bool,
    ) -> Result<Reply> {
        let job = config::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            changes,
            search,
            saves,
        };
        self.ask_framework(client, id, saves, move || job.run())
    }

    pub(super) fn config_job(&self) -> Result<config::Job> {
        Ok(config::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            changes: Vec::new(),
            search: String::new(),
            saves: false,
        })
    }

    pub(super) fn list_options(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        let job = self.config_job()?;
        self.ask_framework(client, id, false, move || job.known())
    }

    pub(super) fn check_zephyr(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        let (options, devices) = (self.config_job()?, self.devices_job()?);
        let check = move || {
            let mut problems = options.check()?;
            problems.extend(devices.check()?);
            Ok(problems)
        };
        self.ask_framework(client, id, false, check)
    }

    pub(super) fn devices(
        &mut self,
        client: ClientId,
        id: u64,
        additions: Vec<api::NewDevice>,
        changes: Vec<api::DeviceChange>,
        saves: bool,
    ) -> Result<Reply> {
        let job = devicetree::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            additions,
            changes,
            saves,
        };
        self.ask_framework(client, id, saves, move || job.run())
    }

    pub(super) fn devices_job(&self) -> Result<devicetree::Job> {
        Ok(devicetree::Job {
            folder: self.folder.clone(),
            project: self.project()?,
            additions: Vec::new(),
            changes: Vec::new(),
            saves: false,
        })
    }

    pub(super) fn known_devices(
        &mut self,
        client: ClientId,
        id: u64,
        compatible: Vec<String>,
    ) -> Result<Reply> {
        let job = self.devices_job()?;
        self.ask_framework(client, id, false, move || job.known(&compatible))
    }

    pub(super) fn partitions(
        &mut self,
        client: ClientId,
        id: u64,
        changes: Vec<api::PartitionChange>,
        saves: bool,
    ) -> Result<Reply> {
        let job = self.devices_job()?;
        let run = move || job.partitions(&changes, saves);
        self.ask_framework(client, id, saves, run)
    }

    pub(super) fn find_parts(&mut self, client: ClientId, id: u64, text: String) -> Result<Reply> {
        let job = self.devices_job()?;
        self.ask_framework(client, id, false, move || job.find_parts(&text))
    }

    /// The tools of the framework need a second, so they get a thread.
    pub(super) fn ask_framework<T: serde::Serialize>(
        &mut self,
        client: ClientId,
        id: u64,
        saves: bool,
        run: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<Reply> {
        if self.configuring >= MOST_CONFIGURING {
            return error("the options are being read. Try again in a moment");
        }
        if saves && self.building.is_some() {
            return error(self.wait_before("changing its options"));
        }
        let sender = self.sender.clone();
        std::thread::Builder::new().spawn(move || {
            let answer = run().map(|value| serde_json::to_value(value).expect("valid JSON"));
            sender.send(Incoming::Configured(client, id, answer)).ok();
        })?;
        self.configuring += 1;
        Ok(None)
    }
}
