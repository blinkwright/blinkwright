//! Variables, registers, memory and peripherals.

use api::{
    Assign, CompareMemory, DescribeMemory, Evaluate, FillMemory, FindMemory, GetLocals, Named,
    ReadMemory, SaveMemory, SetWatch, WriteMemory, WritePeripheral, WriteRegister,
};
use peripherals::Device;
use symbols::Write;

use super::{Worker, compiler};
use crate::{
    Error, Result, arch, assembly, core::from_dwarf, error, memory, peripheral, server::ClientId,
    watch::Watch,
};

const LARGEST_READ: u32 = 1 << 20;

impl Worker {
    pub(super) fn locals(&mut self, wanted: &GetLocals) -> Result<Vec<Named>> {
        let (session, program) = self.session()?;
        let Some(frame) = session.frame(program, wanted.frame)? else {
            return error("the program runs; halt it to see local variables");
        };
        let mut locals = Vec::new();
        for name in program.locals(&frame) {
            let core = &mut session.core;
            let place = program.place(&name, Some(&frame), core)?;
            let value = program.value(&name, &place, wanted.format, Some(&frame), core)?;
            locals.push(Named { name, value });
        }
        Ok(locals)
    }

    pub(super) fn evaluate(&mut self, wanted: &Evaluate) -> Result<api::Variable> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, wanted.frame)?;
        let core = &mut session.core;
        let place = program.place(&wanted.expression, frame.as_ref(), core)?;
        let (name, format) = (&wanted.expression, wanted.format);
        Ok(program.value(name, &place, format, frame.as_ref(), core)?)
    }

    /// Returns the new value, as the chip has it.
    pub(super) fn assign_value(&mut self, wanted: &Assign) -> Result<api::Variable> {
        self.assign(&wanted.expression, &wanted.value, wanted.frame)?;
        let value = self.evaluate(&Evaluate {
            expression: wanted.expression.clone(),
            frame: wanted.frame,
            format: api::Format::Automatic,
        })?;
        self.tell_values();
        Ok(value)
    }

    pub(super) fn assign(&mut self, expression: &str, value: &str, frame: usize) -> Result<()> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, frame)?;
        let core = &mut session.core;
        let place = program.place(expression, frame.as_ref(), core)?;
        match program.assign(&place, value, frame.as_ref(), core)? {
            Write::Memory(address, bytes) => core.probe.write_memory(address, &bytes)?,
            Write::Register(number, value) => {
                let register = from_dwarf(core.architecture, number)
                    .ok_or_else(|| Error("unknown register".into()))?;
                core.write(register, value)?;
            }
        }
        session.changed();
        Ok(())
    }

    /// `0x20000000`, `&motor`, or the name of a variable for its address.
    pub(super) fn address(&mut self, text: &str) -> Result<u32> {
        let (session, program) = self.session()?;
        let frame = session.frame(program, 0)?;
        let core = &mut session.core;
        let place = program.place(text, frame.as_ref(), core)?;
        if let Some(address) = place.address() {
            return Ok(address);
        }
        let value = program.integer(&place, frame.as_ref(), core)?;
        value
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| Error(format!("`{text}` is not an address")))
    }

    pub(super) fn set_watch(&mut self, client: ClientId, wanted: &SetWatch) {
        if wanted.expressions.is_empty() {
            self.watches.remove(&client);
        } else {
            let expressions = wanted.expressions.clone();
            let watch = Watch::new(expressions, wanted.rate, wanted.format);
            self.watches.insert(client, watch);
            self.tell_values();
        }
    }

    pub(super) fn write_register(&mut self, wanted: &WriteRegister) -> Result<()> {
        let (session, _) = self.session()?;
        let Some(register) = session.core.architecture.register(&wanted.name) else {
            return error(format!("there is no register `{}`", wanted.name));
        };
        if session.looks_at_thread() {
            return error("the registers of a thread that waits cannot be changed");
        }
        session.core.write(register, wanted.value)?;
        session.changed();
        self.tell_values();
        Ok(())
    }

    pub(super) fn read_memory(&mut self, wanted: &ReadMemory) -> Result<api::Memory> {
        if wanted.length > LARGEST_READ {
            return error("too much memory at once");
        }
        let address = self.address(&wanted.address)?;
        let core = &mut self.session()?.0.core;
        let data = memory::read(core, address, wanted.length)?;
        Ok(api::Memory { address, data })
    }

    pub(super) fn describe_memory(&mut self, wanted: &DescribeMemory) -> Result<Vec<api::Cell>> {
        if wanted.length > LARGEST_READ {
            return error("too much memory at once");
        }
        let address = self.address(&wanted.address)?;
        let (session, program) = self.session()?;
        let data = memory::read(&mut session.core, address, wanted.length)?;
        Ok(program.cells(address, &data, wanted.format, &mut session.core))
    }

    pub(super) fn write_memory(&mut self, wanted: &WriteMemory) -> Result<()> {
        let address = self.address(&wanted.address)?;
        let (session, _) = self.session()?;
        session.core.probe.write_memory(address, &wanted.data)?;
        session.changed();
        self.tell_values();
        Ok(())
    }

    pub(super) fn find_memory(&mut self, wanted: &FindMemory) -> Result<api::Matches> {
        let address = self.address(&wanted.address)?;
        let core = &mut self.session()?.0.core;
        let (length, data) = (wanted.length, &wanted.data);
        memory::find(core, address, length, data, wanted.first_only)
    }

    pub(super) fn fill_memory(&mut self, wanted: &FillMemory) -> Result<()> {
        let address = self.address(&wanted.address)?;
        let (session, _) = self.session()?;
        let result = memory::fill(&mut session.core, address, wanted.length, &wanted.data);
        // Even a failed write may have changed an earlier block.
        session.changed();
        self.tell_values();
        result
    }

    pub(super) fn save_memory(&mut self, wanted: &SaveMemory) -> Result<()> {
        let address = self.address(&wanted.address)?;
        let core = &mut self.session()?.0.core;
        memory::save(core, address, wanted.length, &wanted.file)
    }

    pub(super) fn compare_memory(&mut self, wanted: &CompareMemory) -> Result<api::Comparison> {
        let Some(file) = &wanted.file else {
            let (session, program) = self.session()?;
            return memory::compare_program(&mut session.core, program);
        };
        let address = self.address(&wanted.address)?;
        let core = &mut self.session()?.0.core;
        memory::compare_file(core, address, file)
    }

    /// The instructions of a function, or where the program stands.
    pub(super) fn assembly(&mut self, place: &str) -> Result<api::Assembly> {
        let address = if place.is_empty() {
            let Some(session) = &mut self.session else {
                return error("name a function, because no chip is connected");
            };
            if !session.state.is_halted() {
                return error("the program runs; halt it, or name a function");
            }
            session.core.pc()?
        } else if let Some(address) = self.program.symbol(place) {
            address
        } else if self.session.is_some() {
            self.address(place)?
        } else {
            let number = place.strip_prefix("0x").map(|n| u32::from_str_radix(n, 16));
            let number = number.and_then(std::result::Result::ok);
            number.ok_or_else(|| Error(format!("the program has no function `{place}`")))?
        };
        let address = self.program.architecture().code(address);
        let kind = match &self.session {
            Some(session) => session.core.architecture,
            None => arch::of_program(self.program.architecture()),
        };
        let name = assembly::disassembler(kind, &self.project()?.target.chip);
        let Some(disassembler) = tools::disassembler(&name, compiler().as_deref()) else {
            return error(format!(
                "the disassembler {name} comes with the compiler for this chip, which is missing"
            ));
        };
        let (function, range) = assembly::place(&self.program, address);
        let file = self.loaded.as_ref().map(|(path, _)| path);
        let instructions = match (&function, file) {
            (Some(_), Some(file)) => {
                assembly::read(&disassembler, assembly::Code::Program(file), &range)?
            }
            (Some(_), None) if !self.image.is_empty() => {
                assembly::read(&disassembler, assembly::Code::Image(&self.image), &range)?
            }
            _ => {
                let core = &mut self.session()?.0.core;
                let bytes = memory::read(core, address, assembly::UNKNOWN)?;
                assembly::read(&disassembler, assembly::Code::Bytes(&bytes, kind), &range)?
            }
        };
        let program = &self.program;
        Ok(assembly::add_source(
            program,
            &self.folder,
            function,
            instructions,
        ))
    }

    /// The description of the peripherals, from the internet if it is not here.
    pub(super) fn description(&mut self) -> Result<&Device> {
        let project = self.project()?;
        self.peripherals.device(&self.folder, &project)
    }

    /// Only from this computer, because the editor asks at each word.
    pub(super) fn explain_register(&mut self, code: &str) -> Result<Option<api::RegisterMeaning>> {
        let project = self.project()?;
        let device = self.peripherals.local(&self.folder, &project);
        Ok(device.and_then(|device| peripheral::explain(device, code)))
    }

    pub(super) fn read_peripheral(&mut self, path: &str) -> Result<Vec<api::PeripheralValue>> {
        let project = self.project()?;
        let device = self.peripherals.device(&self.folder, &project)?;
        let Some(session) = &mut self.session else {
            return error("no chip is connected");
        };
        peripheral::read(device, &mut *session.core.probe, path)
    }

    pub(super) fn write_peripheral(&mut self, wanted: &WritePeripheral) -> Result<()> {
        let project = self.project()?;
        let device = self.peripherals.device(&self.folder, &project)?;
        let Some(session) = &mut self.session else {
            return error("no chip is connected");
        };
        let probe = &mut *session.core.probe;
        peripheral::write(device, probe, &wanted.path, &wanted.value)?;
        session.changed();
        self.tell_values();
        Ok(())
    }
}
