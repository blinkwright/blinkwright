//! Builds, tests and updates of devices. They run beside the worker, one at a
//! time, and tell it when they end.

use api::{Event, RunTests, UpdateDevice};
use project::System;

use super::{Reply, Worker, compiler};
use crate::{
    Result,
    build::{Job, Kind},
    device, devicetree, error,
    server::ClientId,
    twister,
};

impl Worker {
    /// Names what is going on, because an update goes on after its command ended.
    pub(super) fn wait_before(&self, wish: &str) -> String {
        let what = match self.building.as_ref().map(|job| job.kind) {
            Some(Kind::Device) => "update of the device",
            Some(Kind::Tests) => "tests",
            Some(Kind::Build) => "build",
            None => "chip to be written",
        };
        format!("wait for the {what} before {wish}")
    }

    pub(super) fn job(&self, command: String, client: ClientId, id: u64) -> Job {
        Job {
            folder: self.folder.clone(),
            command,
            compiler: compiler(),
            client,
            id,
        }
    }

    pub(super) fn build(&mut self, client: ClientId, id: u64) -> Result<()> {
        if matches!(&self.building, Some(job) if job.kind == Kind::Build) {
            return error("this project is already being built. Wait for it, or cancel the build");
        }
        if self.building.is_some() || self.writing {
            return error(self.wait_before("building"));
        }
        let project = self.project()?;
        if project::system(&self.folder) == System::Zephyr
            && project.target.board.is_empty()
            && project.build.command.is_empty()
            && !project
                .output_folder(&self.folder)
                .join("CMakeCache.txt")
                .is_file()
            && !(project.profile().is_some() && self.folder.join("build/CMakeCache.txt").is_file())
            && project::zephyr::board::only(&self.folder).is_none()
        {
            return error("Zephyr builds for a board. Choose it in the project settings");
        }
        if let Some(problem) = project.profile_problem(&self.folder) {
            return error(problem);
        }
        let Some(command) = project::build_command(&self.folder, &project) else {
            return error(project::import::advice(&self.folder).unwrap_or_else(|| {
                "it is not clear how to build this project. Set the build command in the project \
                 settings"
                    .into()
            }));
        };
        let mut command = command;
        let mut ignores_overlay = false;
        if project::system(&self.folder) == System::Zephyr {
            devicetree::match_bootloader(&self.folder, &project)?;
            let has_other_overlay = devicetree::has_other_overlay(&self.folder, &project);
            ignores_overlay = has_other_overlay && !command.starts_with("west build");
            if has_other_overlay || project.build.command.is_empty() {
                command = crate::build::for_this_zephyr(&self.folder, command, has_other_overlay);
            }
        }
        self.building = Some(self.job(command, client, id).build(self.sender.clone()));
        self.tell_others(client, &Event::Building);
        if ignores_overlay {
            self.output(
                "An overlay was added or removed. Zephyr looks for overlays only in a new build \
                 folder. Delete the build folder, then build again.\n"
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) fn cancel_build(&self, client: ClientId, own_only: bool) -> Result<()> {
        let Some(job) = &self.building else {
            return error("there is no build to cancel");
        };
        if own_only && job.owner != client {
            return error("another client started this build");
        }
        job.cancel();
        Ok(())
    }

    pub(super) fn list_tests(&mut self, client: ClientId, id: u64) -> Result<Reply> {
        let (folder, project) = (self.folder.clone(), self.project()?);
        let list = move || twister::list(&folder, &project);
        self.ask_framework(client, id, false, list)
    }

    pub(super) fn run_tests(&mut self, client: ClientId, id: u64, wanted: RunTests) -> Result<()> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("building"));
        }
        let project = self.project()?;
        let device = if wanted.device {
            twister::check_device(&self.folder, &project, &wanted.board)?;
            let device = self.device(wanted.port, None)?;
            // Another process writes the tests, and needs the probe.
            self.end_session();
            self.tell_breakpoints();
            self.tell_state();
            Some(device)
        } else {
            None
        };
        let tests = twister::Wanted {
            device,
            folder: self.folder.clone(),
            project,
            compiler: compiler(),
            names: wanted.tests,
            board: wanted.board,
        };
        self.building = Some(tests.start(client, id, self.sender.clone()));
        Ok(())
    }

    pub(super) fn list_device_images(
        &mut self,
        client: ClientId,
        id: u64,
        wanted: api::ListDeviceImages,
    ) -> Result<()> {
        let device = self.device(wanted.port, wanted.baud)?;
        let ask = move |_: &_, _: &_| device.images(wanted.keep);
        self.building = Some(device::start(ask, client, id, self.sender.clone()));
        Ok(())
    }

    pub(super) fn list_bluetooth(&mut self, client: ClientId, id: u64) -> Result<()> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("looking for devices"));
        }
        let ask = |_: &_, _: &_| device::nearby();
        self.building = Some(device::start(ask, client, id, self.sender.clone()));
        Ok(())
    }

    pub(super) fn update_device(
        &mut self,
        client: ClientId,
        id: u64,
        wanted: UpdateDevice,
    ) -> Result<()> {
        let file = device::file(&self.folder, &self.project()?, &wanted.file)?;
        let update = device::Update {
            device: self.device(wanted.port, wanted.baud)?,
            file,
            keep: !wanted.on_trial,
        };
        // The device restarts, which a debugger takes for a loss.
        self.end_session();
        let run = move |worker: &_, stop: &_| update.run(worker, stop);
        self.building = Some(device::start(run, client, id, self.sender.clone()));
        Ok(())
    }
}
