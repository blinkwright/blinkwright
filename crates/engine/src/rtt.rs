//! Text from the program over SEGGER RTT: the program writes into a buffer in
//! RAM, and the engine reads it while the program runs.

use symbols::Program;

use crate::{Error, Result, core::Core, error};

const SYMBOL: &str = "_SEGGER_RTT";
const ID: &[u8] = b"SEGGER RTT\0";
/// Identifier and the two counts come before the channels.
const HEADER: u32 = 24;
const CHANNEL: u32 = 24;
const LARGEST_BUFFER: u32 = 1 << 20;

pub(crate) struct Rtt {
    block: u32,
}

/// Position of a ring buffer in memory.
struct Ring {
    /// Address of the description.
    at: u32,
    buffer: u32,
    size: u32,
    write: u32,
    read: u32,
}

impl Rtt {
    /// `None` if the program does not use RTT.
    pub fn new(program: &Program) -> Option<Self> {
        Some(Self {
            block: program.symbol(SYMBOL)?,
        })
    }

    fn counts(&self, core: &mut Core) -> Result<Option<(u32, u32)>> {
        let mut header = [0; HEADER as usize];
        core.probe.read_memory(self.block, &mut header)?;
        // The program writes it at its start, so it can be missing at first.
        if !header.starts_with(ID) {
            return Ok(None);
        }
        let count = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("4 bytes"));
        Ok(Some((count(16).min(16), count(20).min(16))))
    }

    fn ring(&self, core: &mut Core, index: u32) -> Result<Option<Ring>> {
        let at = self.block + HEADER + index * CHANNEL;
        let mut data = [0; CHANNEL as usize];
        core.probe.read_memory(at, &mut data)?;
        let word = |index: usize| {
            let bytes = &data[index * 4..index * 4 + 4];
            u32::from_le_bytes(bytes.try_into().expect("4 bytes"))
        };
        let ring = Ring {
            at,
            buffer: word(1),
            size: word(2),
            write: word(3),
            read: word(4),
        };
        let usable = ring.buffer != 0
            && (1..=LARGEST_BUFFER).contains(&ring.size)
            && ring.write < ring.size
            && ring.read < ring.size;
        Ok(usable.then_some(ring))
    }

    /// New text of all channels.
    pub fn receive(&self, core: &mut Core) -> Result<Vec<(u32, String)>> {
        let Some((outputs, _)) = self.counts(core)? else {
            return Ok(Vec::new());
        };
        let mut texts = Vec::new();
        for index in 0..outputs {
            let Some(ring) = self.ring(core, index)? else {
                continue;
            };
            let parts = if ring.write >= ring.read {
                [ring.read..ring.write, 0..0]
            } else {
                [ring.read..ring.size, 0..ring.write]
            };
            let mut bytes = Vec::new();
            for part in parts.into_iter().filter(|part| !part.is_empty()) {
                let start = bytes.len();
                bytes.resize(start + part.len(), 0);
                let address = ring.buffer + part.start;
                core.probe.read_memory(address, &mut bytes[start..])?;
            }
            if !bytes.is_empty() {
                // Only the debugger writes this field.
                let read = ring.write.to_le_bytes();
                core.probe.write_memory(ring.at + 16, &read)?;
                texts.push((index, String::from_utf8_lossy(&bytes).into_owned()));
            }
        }
        Ok(texts)
    }

    pub fn send(&self, core: &mut Core, text: &str) -> Result<()> {
        let Some((outputs, inputs)) = self.counts(core)? else {
            return error("the program has not started RTT yet");
        };
        if inputs == 0 {
            return error("the program has no RTT input");
        }
        let ring = self
            .ring(core, outputs)?
            .ok_or_else(|| Error("the RTT input of the program is not ready".into()))?;
        let free = (ring.read + ring.size - ring.write - 1) % ring.size;
        if text.len() > free as usize {
            return error("the program has not read the earlier text yet");
        }
        let bytes = text.as_bytes();
        let to_end = ((ring.size - ring.write) as usize).min(bytes.len());
        let (first, second) = bytes.split_at(to_end);
        core.probe.write_memory(ring.buffer + ring.write, first)?;
        if !second.is_empty() {
            core.probe.write_memory(ring.buffer, second)?;
        }
        let write = (ring.write + bytes.len() as u32) % ring.size;
        core.probe
            .write_memory(ring.at + 12, &write.to_le_bytes())?;
        Ok(())
    }
}
