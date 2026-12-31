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
    /// How many output channels it had at the last look. They are read together
    /// with the counts, because some programs must stop for each access.
    outputs: u32,
    /// Text that would come again if the chip did not learn that it was read.
    unsure: Option<Unsure>,
}

/// The program went into Stop while the chip was told how far the text was read.
struct Unsure {
    /// Where that is written, and what.
    at: u32,
    read: u32,
    channel: u32,
    text: String,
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

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes"))
}

impl Rtt {
    /// `None` if the program does not use RTT.
    pub fn new(program: &Program) -> Option<Self> {
        Some(Self {
            block: program.symbol(SYMBOL)?,
            outputs: 0,
            unsure: None,
        })
    }

    /// The counts, and the descriptions of the first `channels`.
    fn block(&self, core: &mut Core, channels: u32) -> Result<Option<(u32, u32, Vec<u8>)>> {
        let mut data = vec![0; (HEADER + channels * CHANNEL) as usize];
        // What comes from it is asked for with care.
        core.glance(|core| core.fetch(self.block, &mut data))?;
        // The program writes it at its start, so it can be missing at first.
        if !data.starts_with(ID) {
            return Ok(None);
        }
        let (outputs, inputs) = (word(&data, 16).min(16), word(&data, 20).min(16));
        Ok(Some((outputs, inputs, data.split_off(HEADER as usize))))
    }

    /// `None` if it has no buffer yet.
    fn ring(&self, index: u32, channels: &[u8]) -> Option<Ring> {
        let begin = index * CHANNEL;
        let data = &channels[begin as usize..];
        let ring = Ring {
            at: self.block + HEADER + begin,
            buffer: word(data, 4),
            size: word(data, 8),
            write: word(data, 12),
            read: word(data, 16),
        };
        let usable = ring.buffer != 0
            && (1..=LARGEST_BUFFER).contains(&ring.size)
            && ring.write < ring.size
            && ring.read < ring.size;
        usable.then_some(ring)
    }

    /// Adds the new text of all channels. What was added before an error was read.
    pub fn receive(&mut self, core: &mut Core, texts: &mut Vec<(u32, String)>) -> Result<()> {
        if let Some(unsure) = &self.unsure {
            let mut read = [0; 4];
            core.fetch(unsure.at, &mut read)?;
            if let Some(unsure) = self.unsure.take()
                && u32::from_le_bytes(read) == unsure.read
            {
                texts.push((unsure.channel, unsure.text));
            }
        }
        let mut found = self.block(core, self.outputs)?;
        let outputs = found.as_ref().map_or(0, |found| found.0);
        if outputs > self.outputs {
            found = self.block(core, outputs)?;
        }
        self.outputs = outputs;
        let Some((_, _, channels)) = found else {
            return Ok(());
        };
        for channel in 0..outputs {
            let Some(ring) = self.ring(channel, &channels) else {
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
                core.fetch(ring.buffer + part.start, &mut bytes[start..])?;
            }
            if bytes.is_empty() {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes).into_owned();
            // Only the debugger writes this field.
            let (at, read) = (ring.at + 16, ring.write);
            if let Err(why) = core.store(at, &read.to_le_bytes()) {
                self.unsure = Some(Unsure {
                    at,
                    read,
                    channel,
                    text,
                });
                return Err(why);
            }
            texts.push((channel, text));
        }
        Ok(())
    }

    pub fn send(&self, core: &mut Core, text: &str) -> Result<()> {
        let not_started = || Error("the program has not started RTT yet".into());
        let (outputs, inputs, _) = self.block(core, 0)?.ok_or_else(not_started)?;
        if inputs == 0 {
            return error("the program has no RTT input");
        }
        // The first input comes after all outputs.
        let (_, _, channels) = self.block(core, outputs + 1)?.ok_or_else(not_started)?;
        let ring = self
            .ring(outputs, &channels)
            .ok_or_else(|| Error("the RTT input of the program is not ready".into()))?;
        let free = (ring.read + ring.size - ring.write - 1) % ring.size;
        if text.len() > free as usize {
            return error("the program has not read the earlier text yet");
        }
        let bytes = text.as_bytes();
        let to_end = ((ring.size - ring.write) as usize).min(bytes.len());
        let (first, second) = bytes.split_at(to_end);
        core.store(ring.buffer + ring.write, first)?;
        if !second.is_empty() {
            core.store(ring.buffer, second)?;
        }
        let write = (ring.write + bytes.len() as u32) % ring.size;
        core.store(ring.at + 12, &write.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_in::{RAM, Shared};

    const BUFFER: u32 = RAM + 0x100;
    const READ: u32 = RAM + HEADER + 16;

    /// One channel with `got a\n` in it.
    fn with_text() -> Shared {
        let shared = Shared::default();
        let mut bytes = ID.to_vec();
        bytes.resize(16, 0);
        for word in [1, 0, 0, BUFFER, 64, 6, 0] {
            bytes.extend(u32::to_le_bytes(word));
        }
        let put = |start: u32, bytes: &[u8]| {
            for (at, part) in (start..).step_by(4).zip(bytes.chunks(4)) {
                let mut word = [0; 4];
                word[..part.len()].copy_from_slice(part);
                shared.chip().words.insert(at, u32::from_le_bytes(word));
            }
        };
        put(RAM, &bytes);
        put(BUFFER, b"got a\n");
        shared
    }

    /// Whether the chip has learnt that its text was read or not, the text comes
    /// once.
    #[test]
    fn text_comes_once_from_a_program_that_goes_into_stop() {
        for loses_write in [false, true] {
            let shared = with_text();
            let mut core = shared.connect("STM32F401RE");
            let mut rtt = Rtt {
                block: RAM,
                outputs: 0,
                unsure: None,
            };
            shared.chip().stops_after = Some((READ, 1));
            shared.chip().loses_write = loses_write;
            let mut texts = Vec::new();
            assert!(rtt.receive(&mut core, &mut texts).is_err());
            assert!(rtt.receive(&mut core, &mut texts).is_err());
            assert!(texts.is_empty());

            shared.chip().in_stop = false;
            shared.chip().stops_after = None;
            for _ in 0..3 {
                rtt.receive(&mut core, &mut texts).unwrap();
            }
            assert_eq!(texts, [(0, "got a\n".into())], "{loses_write}");
        }
    }
}
