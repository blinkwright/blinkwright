//! Which function answers which request.

use api::Call;

use super::{Reply, Worker, reply};
use crate::{
    Result, error, images, loaders, open, peripheral, server::ClientId, session::Session, terminal,
    timing::Wanted, twister,
};

impl Worker {
    /// A table with one entry for each request, so that the compiler finds a
    /// missing one. What is more than a call belongs into a function of its topic.
    pub(super) fn answer(&mut self, client: ClientId, id: u64, call: Call) -> Result<Reply> {
        Ok(match call {
            // The engine
            Call::GetProtocol(request) => reply(&request, &api::VERSION.to_owned()),
            Call::GetStatus(request) => reply(&request, &self.fresh().status()?),
            Call::Introduce(request) => {
                self.introduce(client, &request);
                reply(&request, &client)
            }
            Call::ListActions(request) => reply(&request, &self.actions.list()),
            Call::EndIfIdle(request) => {
                reply(&request, &self.end_if_idle(client, request.only_ask))
            }
            Call::Shutdown(request) => reply(&request, &self.shut_down()?),

            // The project
            Call::ReadConfig(request) => {
                self.configure(client, id, request.changes, request.search, false)?
            }
            Call::SaveConfig(request) => {
                self.configure(client, id, request.changes, String::new(), true)?
            }
            Call::ListOptions(_) => self.list_options(client, id)?,
            Call::CheckZephyr(_) => self.check_zephyr(client, id)?,
            Call::ReadDevices(request) => {
                self.devices(client, id, request.additions, request.changes, false)?
            }
            Call::SaveDevices(request) => {
                self.devices(client, id, request.additions, request.changes, true)?
            }
            Call::ListKnownDevices(request) => {
                self.known_devices(client, id, request.compatible)?
            }
            Call::ReadPartitions(request) => self.partitions(client, id, request.changes, false)?,
            Call::SavePartitions(request) => self.partitions(client, id, request.changes, true)?,
            Call::FindParts(request) => self.find_parts(client, id, request.search)?,
            Call::ListChips(_) => self.list_chips(client, id)?,
            Call::ListBoards(_) => self.answer_boards(client, id)?,
            Call::ListFlashLoaders(request) => reply(&request, &loaders::list(&self.project()?)),
            Call::ListBuildProfiles(request) => reply(&request, &self.build_profiles()?),
            Call::SelectBuildProfile(request) => {
                reply(&request, &self.select_build_profile(&request)?)
            }
            Call::AddBuildProfile(request) => reply(&request, &self.add_build_profile(&request)?),
            Call::RemoveBuildProfile(request) => {
                reply(&request, &self.remove_build_profile(&request.name)?)
            }
            Call::ListImages(request) => {
                reply(&request, &images::list(&self.folder, &self.project()?))
            }
            Call::CreateSigningKey(_) => self.create_signing_key(client, id)?,
            Call::GetUpdateWays(request) => reply(&request, &self.update_ways()),
            Call::TakeUpdates(request) => reply(&request, &self.take_updates(request.bluetooth)?),
            Call::KeepRadio(request) => reply(&request, &self.keep_radio(request.on)?),

            // What runs beside the worker
            Call::RunBuild(_) => later(self.build(client, id)?),
            Call::CancelBuild(request) => {
                reply(&request, &self.cancel_build(client, request.own_only)?)
            }
            Call::ListTests(_) => self.list_tests(client, id)?,
            Call::CreateTest(request) => reply(&request, &twister::create(&self.folder)?),
            Call::RunTests(request) => later(self.run_tests(client, id, request)?),
            Call::ListDeviceImages(request) => later(self.list_device_images(client, id, request)?),
            Call::ListBluetooth(_) => later(self.list_bluetooth(client, id)?),
            Call::UpdateDevice(request) => later(self.update_device(client, id, request)?),

            // The serial port
            Call::ListPorts(request) => reply(&request, &terminal::list()?),
            Call::GetSerial(request) => reply(&request, &self.serial_state()),
            Call::OpenSerial(request) => reply(&request, &self.open_wanted_serial(&request)?),
            Call::CloseSerial(request) => reply(&request, &self.close_serial()),
            Call::SendSerial(request) => reply(&request, &self.terminal()?.send(&request.text)?),
            Call::ResetSerial(request) => reply(&request, &self.terminal()?.reset()?),

            // The connection, and the program on the chip
            Call::ListProbes(request) => reply(&request, &open::list()?),
            Call::Connect(request) => reply(&request, &self.answer_connect(request.program)?),
            Call::Disconnect(request) => reply(&request, &self.disconnect()),
            Call::SaveState(request) => reply(&request, &self.save_state(&request.file)?),
            Call::OpenState(request) => reply(&request, &self.show_saved_state(&request.file)?),
            Call::WriteProgram(request) => match self.write_program(client, id)? {
                true => None,
                false => reply(&request, &()),
            },
            Call::EraseChip(request) => reply(&request, &self.erase_chip(&request.confirm)?),
            Call::IdentifyProgram(request) => reply(&request, &self.identify()?),
            Call::GetOptionBytes(request) => reply(&request, &self.option_bytes()?),
            Call::PlanOptionBytes(request) => {
                reply(&request, &self.plan_option_bytes(&request.changes)?)
            }
            Call::SetOptionBytes(request) => reply(&request, &self.set_option_bytes(&request)?),

            // Breakpoints
            Call::SetBreakpoints(request) => {
                reply(&request, &self.set_breakpoints(client, &request)?)
            }
            Call::ListBreakpoints(request) => reply(&request, &self.fresh().plan().breakpoints),
            Call::SetWatchpoints(request) => {
                reply(&request, &self.set_watchpoints(client, &request)?)
            }
            Call::ListWatchpoints(request) => {
                reply(&request, &self.fresh().plan_data().watchpoints)
            }
            Call::GetSlots(request) => reply(&request, &self.fresh().slots()),

            // The program runs, and stands
            Call::Run(request) => reply(&request, &self.control(Session::run)?),
            Call::Pause(request) => reply(&request, &self.control(Session::halt)?),
            Call::Step(request) => reply(&request, &self.step(request.kind)?),
            Call::RunTo(request) => reply(&request, &self.run_to(&request)?),
            Call::Reset(request) => reply(&request, &self.reset(request.halt, request.exact)?),
            Call::GetStack(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.stack(program)?)
            }
            Call::GetStackUse(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.stack_use(program, request.quick)?)
            }
            Call::MeasureStack(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.measure_stack(program)?)
            }
            Call::GetHeap(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.heap(program)?)
            }
            Call::GetThreads(request) => reply(&request, &self.threads()?),
            Call::SelectThread(request) => reply(
                &request,
                &self.show(|session, program| session.select_thread(program, request.id))?,
            ),
            Call::GetObjects(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.objects(program)?)
            }
            Call::GetCores(request) => {
                let (session, program) = self.session()?;
                reply(&request, &session.cores(program)?)
            }
            Call::SelectCore(request) => reply(
                &request,
                &self.show(|session, program| session.select_core(program, request.index))?,
            ),

            // Timing over the SWO pin, and text over RTT
            Call::StartTiming(request) => reply(&request, &self.start_timing(Wanted::Timing)?),
            Call::StartAccesses(request) => reply(&request, &self.start_accesses(&request)?),
            Call::StartTimeline(request) => {
                reply(&request, &self.start_timeline(&request.expressions)?)
            }
            Call::StopTiming(request) => reply(&request, &self.stop_timing()?),
            Call::GetTiming(request) => {
                let (session, program) = self.up_to_date()?;
                reply(&request, &session.timing(program))
            }
            Call::GetAccesses(request) => {
                let (session, program) = self.up_to_date()?;
                let log = session.accesses(program, request.most as usize);
                reply(&request, &log.unwrap_or_default())
            }
            Call::GetTimeline(request) => {
                let (session, program) = self.up_to_date()?;
                reply(&request, &session.timeline(program, &request))
            }
            Call::SendLog(request) => reply(&request, &self.session()?.0.send_log(&request.text)?),

            // Variables, registers and memory
            Call::GetLocals(request) => reply(&request, &self.locals(&request)?),
            Call::Evaluate(request) => reply(&request, &self.evaluate(&request)?),
            Call::Assign(request) => reply(&request, &self.assign_value(&request)?),
            Call::ListStatics(request) => reply(&request, &self.fresh().program.statics()),
            Call::SetWatch(request) => reply(&request, &self.set_watch(client, &request)),
            Call::BeCareful(request) => reply(&request, &self.be_careful(client)),
            Call::GetRegisters(request) => reply(&request, &self.session()?.0.registers()?),
            Call::WriteRegister(request) => reply(&request, &self.write_register(&request)?),
            Call::ReadMemory(request) => reply(&request, &self.read_memory(&request)?),
            Call::DescribeMemory(request) => reply(&request, &self.describe_memory(&request)?),
            Call::WriteMemory(request) => reply(&request, &self.write_memory(&request)?),
            Call::FindMemory(request) => reply(&request, &self.find_memory(&request)?),
            Call::FillMemory(request) => reply(&request, &self.fill_memory(&request)?),
            Call::SaveMemory(request) => reply(&request, &self.save_memory(&request)?),
            Call::CompareMemory(request) => reply(&request, &self.compare_memory(&request)?),
            Call::GetAssembly(request) => {
                reply(&request, &self.fresh().assembly(request.place.trim())?)
            }

            // Peripherals
            Call::ListPeripherals(request) => {
                reply(&request, &peripheral::list(self.description()?))
            }
            Call::DescribePeripheral(request) => {
                let device = self.description()?;
                reply(&request, &peripheral::describe(device, &request.name)?)
            }
            Call::FindRegisters(request) => reply(
                &request,
                &peripheral::find(self.description()?, &request.text),
            ),
            Call::ExplainRegister(request) => {
                reply(&request, &self.explain_register(&request.code)?)
            }
            Call::ReadPeripheral(request) => reply(&request, &self.read_peripheral(&request.path)?),
            Call::WritePeripheral(request) => reply(&request, &self.write_peripheral(&request)?),
        })
    }

    /// After looking whether there is a newer program.
    fn fresh(&mut self) -> &mut Self {
        self.load_program();
        self
    }

    fn introduce(&mut self, client: ClientId, who: &api::Introduce) {
        self.actions.introduce(client, &who.name);
        if who.takes_breakpoints {
            self.temporary.insert(client);
        }
    }

    /// Returns what the engine still does for somebody.
    fn end_if_idle(&mut self, client: ClientId, only_ask: bool) -> Option<String> {
        let work = self.work(client).map(str::to_owned);
        self.ends = work.is_none() && !only_ask;
        work
    }

    fn shut_down(&mut self) -> Result<()> {
        if self.listing_boards {
            return error("Wait for Zephyr board discovery to finish before closing the engine.");
        }
        if self.writing || self.building.is_some() {
            return error(
                "wait for the build or flash operation to finish before closing the engine",
            );
        }
        self.ends = true;
        Ok(())
    }

    fn be_careful(&mut self, client: ClientId) {
        let places = self.effects();
        self.careful.insert(client, places);
    }
}

/// The reply comes when the work is done.
fn later(_started: ()) -> Reply {
    None
}
