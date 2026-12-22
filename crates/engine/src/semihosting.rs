//! Answers a program that prints through the debugger. It stops at the
//! instruction `BKPT 0xAB`, with the wish in `r0` and its place in `r1`.
//! The program never gets to the files of the computer.

use std::time::{SystemTime, UNIX_EPOCH};

use probe::{Architecture, Register};

use crate::{Result, session::Session};

const ASKS: u32 = 0xBEAB;
/// Longer texts come in several parts, as after a wrong length.
const MOST: u32 = 16 * 1024;
const FAILED: u32 = u32::MAX;
/// The code of an exit without an error.
const APPLICATION_EXIT: u32 = 0x2_0026;

const OPEN: u32 = 0x01;
const CLOSE: u32 = 0x02;
const WRITE_LETTER: u32 = 0x03;
const WRITE_TEXT: u32 = 0x04;
const WRITE: u32 = 0x05;
const READ: u32 = 0x06;
const IS_TERMINAL: u32 = 0x09;
const SEEK: u32 = 0x0A;
const LENGTH: u32 = 0x0C;
const CLOCK: u32 = 0x10;
const TIME: u32 = 0x11;
const ERROR_NUMBER: u32 = 0x13;
const COMMAND_LINE: u32 = 0x15;
const HEAP: u32 = 0x16;
const EXIT: u32 = 0x18;
const EXIT_WITH_CODE: u32 = 0x20;

/// A file that every debugger has. It tells the C library that an exit can have
/// a code, and that errors have an output of their own.
const FEATURES: [u8; 5] = *b"SHFB\x03";
const FEATURES_NUMBER: u32 = 4;

/// The terminal has three numbers: input, output and errors.
const TERMINAL: std::ops::RangeInclusive<u32> = 1..=3;

/// What the program wanted.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Nothing,
    /// It has its answer and can go on.
    Answered,
    /// It is at its end, with this explanation.
    Exit(String),
}

impl Session {
    /// Fulfills a wish of the program, if the halted core stands at one.
    pub(crate) fn answer_program(&mut self) -> Result<Asked> {
        if self.core.architecture != Architecture::Arm {
            return Ok(Asked::Nothing);
        }
        let pc = self.core.pc()?;
        if self.core.word_at(pc)? & 0xFFFF != ASKS {
            return Ok(Asked::Nothing);
        }
        let wish = self.core.read(Register(0))?;
        let place = self.core.read(Register(1))?;
        let answer = match wish {
            // This one tells no code, also when the program had one.
            EXIT if place == APPLICATION_EXIT => {
                return Ok(Asked::Exit("The program has ended".into()));
            }
            EXIT => return Ok(Asked::Exit("The program has ended with an error".into())),
            EXIT_WITH_CODE => {
                let code = self.core.word(place + 4)?.cast_signed();
                let text = format!("The program has ended with the code {code}");
                return Ok(Asked::Exit(text));
            }
            _ => self.fulfill(wish, place).unwrap_or(FAILED),
        };
        self.core.write(Register(0), answer)?;
        self.pass_request()?;
        Ok(Asked::Answered)
    }

    /// Goes to the instruction after the request.
    pub(crate) fn pass_request(&mut self) -> Result<()> {
        let pc = self.core.pc()?;
        self.core.write(Register::PC, pc + 2)?;
        self.changed();
        Ok(())
    }

    fn fulfill(&mut self, wish: u32, place: u32) -> Result<u32> {
        let core = &mut self.core;
        Ok(match wish {
            WRITE_LETTER => {
                let mut letter = [0];
                core.read_memory(place, &mut letter)?;
                self.printed.extend(letter);
                0
            }
            WRITE_TEXT => {
                let text = self.text(place)?;
                self.printed.extend(text);
                0
            }
            WRITE => {
                let (number, from) = (core.word(place)?, core.word(place + 4)?);
                let length = core.word(place + 8)?;
                if !TERMINAL.contains(&number) {
                    return Ok(length);
                }
                let mut text = vec![0; length.min(MOST) as usize];
                core.read_memory(from, &mut text)?;
                self.printed.extend(text);
                // How much is left. The library then sends the rest.
                length.saturating_sub(MOST)
            }
            OPEN => {
                let (name, mode) = (core.word(place)?, core.word(place + 4)?);
                match self.text(name)?.as_slice() {
                    b":tt" => 1 + (mode / 4).min(2),
                    b":semihosting-features" => {
                        self.features_read = 0;
                        FEATURES_NUMBER
                    }
                    _ => FAILED,
                }
            }
            CLOSE => 0,
            LENGTH if core.word(place)? == FEATURES_NUMBER => FEATURES.len() as u32,
            LENGTH => 0,
            SEEK if core.word(place)? == FEATURES_NUMBER => {
                self.features_read = core.word(place + 4)? as usize;
                0
            }
            READ => {
                let (number, to) = (core.word(place)?, core.word(place + 4)?);
                let length = core.word(place + 8)?;
                if number != FEATURES_NUMBER {
                    // Nothing was read: the input is at its end.
                    return Ok(length);
                }
                let rest = FEATURES.get(self.features_read..).unwrap_or_default();
                let part = &rest[..rest.len().min(length as usize)];
                core.probe.write_memory(to, part)?;
                self.features_read += part.len();
                length - part.len() as u32
            }
            IS_TERMINAL => u32::from(TERMINAL.contains(&core.word(place)?)),
            CLOCK => (self.start.elapsed().as_millis() / 10) as u32,
            TIME => {
                let time = SystemTime::now().duration_since(UNIX_EPOCH);
                time.map_or(0, |time| time.as_secs() as u32)
            }
            ERROR_NUMBER => 0,
            COMMAND_LINE => {
                let (to, room) = (core.word(place)?, core.word(place + 4)?);
                if room == 0 {
                    return Ok(FAILED);
                }
                core.probe.write_memory(to, &[0])?;
                core.probe.write_memory(place + 4, &[0; 4])?;
                0
            }
            HEAP => {
                // Zeros let the program use its own places.
                let block = core.word(place)?;
                core.probe.write_memory(block, &[0; 16])?;
                0
            }
            _ => FAILED,
        })
    }

    /// Text up to a zero.
    fn text(&mut self, mut address: u32) -> Result<Vec<u8>> {
        const PART: u32 = 64;
        let mut text = Vec::new();
        while text.len() < MOST as usize {
            // Never beyond the end of a memory.
            let mut part = vec![0; (PART - address % PART) as usize];
            self.core.read_memory(address, &mut part)?;
            address = address.wrapping_add(part.len() as u32);
            if let Some(end) = part.iter().position(|byte| *byte == 0) {
                text.extend(&part[..end]);
                break;
            }
            text.extend(part);
        }
        Ok(text)
    }

    /// What was printed, without a letter that is not complete.
    pub(crate) fn take_printed(&mut self) -> Option<String> {
        let rest = match std::str::from_utf8(&self.printed) {
            Err(error) if error.error_len().is_none() => {
                self.printed.split_off(error.valid_up_to())
            }
            _ => Vec::new(),
        };
        let text = std::mem::replace(&mut self.printed, rest);
        (!text.is_empty()).then(|| String::from_utf8_lossy(&text).into_owned())
    }
}
