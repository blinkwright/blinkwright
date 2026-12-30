//! Access to the memory before the library connects.
//!
//! The library tries only once to find the core. If the core sleeps and does
//! not answer, it resets the chip without asking, and the state of the program
//! that the user wants to look at is lost. So the core is woken up before.

use probe::{Error, Result, cortex_m::Words};

use crate::library::{Library, Port};

/// Registers of the debug port.
const ABORT: u8 = 0;
const CONTROL: u8 = 1;
const SELECT: u8 = 2;
/// Registers of the access port.
const MODE: u8 = 0;
const ADDRESS: u8 = 1;
const DATA: u8 = 3;

const CLEAR_ERRORS: u32 = 0x1E;
const POWER_UP: u32 = 0x5000_0000;
const POWERED: u32 = 0xA000_0000;
/// Words, always at the same address, with the rights of a debugger.
const SAME_WORD: u32 = 0x2300_0002;

/// The number that Nordic's own access port has in common with all its chips.
const NORDIC: u32 = 0x0288_0000;
const MAKER_AND_KIND: u32 = 0x0FFF_0000;
/// Where it is: 1 in an nRF52, 2 in an nRF54L.
const PLACES: [u32; 4] = [1, 2, 3, 4];

/// Whether a chip of Nordic hangs at the wires whose core cannot be reached.
/// Its own port answers also when it is locked.
pub fn is_nordic(library: &Library) -> bool {
    PLACES.iter().any(|place| {
        // The number stands in the last register of each port.
        let number = library
            .write_port(Port::Debug, SELECT, place << 24 | 0xF0)
            .and_then(|()| library.read_port(Port::Access, 3));
        number.is_ok_and(|number| number & MAKER_AND_KIND == NORDIC)
    })
}

/// Whether an RP2040 hangs at the wires, without a change of any chip.
///
/// It has three debug ports at the same wires, and as long as nobody chooses one,
/// all of them listen. The third is there for a rescue: when it is asked for
/// power, the chip stays in reset until the request is taken back, or the board
/// has no power for a moment. A program that does not know the chip, such as
/// SEGGER's library with another name, asks all of them.
pub fn is_rp2040(library: &Library) -> bool {
    const FIRST_CORE: u32 = 0x0100_2927;
    const ITS_PORT: u32 = 0x0BC1_2477;
    const CHOOSE: u32 = 0x99;
    const READ_NUMBER: u32 = 0xA5;
    const OKAY: u32 = 0b001;
    let mut bits = Bits::default();
    // More than 50 ones let each port begin anew.
    bits.send(u32::MAX, 32).send(u32::MAX, 28).send(0, 4);
    // Nobody answers to a choice.
    bits.send(CHOOSE, 8).leave(5).send(FIRST_CORE, 32);
    bits.send(FIRST_CORE.count_ones() & 1, 1).send(0, 4);
    bits.send(READ_NUMBER, 8);
    let answer = bits.count;
    bits.leave(3 + 32 + 1 + 2).send(0, 4);
    let read = library.exchange_bits(&bits.driven, &bits.values, bits.count, answer);
    read.is_ok_and(|(okay, number)| okay == OKAY && number == ITS_PORT)
}

/// What goes over the wire for data, the lowest bit first.
#[derive(Default)]
struct Bits {
    /// Whether the probe or the chip drives the wire.
    driven: Vec<u8>,
    values: Vec<u8>,
    count: usize,
}

impl Bits {
    fn push(&mut self, driven: bool, value: bool) {
        if self.count.is_multiple_of(8) {
            self.driven.push(0);
            self.values.push(0);
        }
        let (byte, bit) = (self.count / 8, self.count % 8);
        self.driven[byte] |= u8::from(driven) << bit;
        self.values[byte] |= u8::from(value) << bit;
        self.count += 1;
    }

    fn send(&mut self, value: u32, count: usize) -> &mut Self {
        (0..count).for_each(|bit| self.push(true, value >> bit & 1 != 0));
        self
    }

    /// The chip speaks, or nobody.
    fn leave(&mut self, count: usize) -> &mut Self {
        (0..count).for_each(|_| self.push(false, false));
        self
    }
}

pub struct Raw<'a>(&'a Library);

impl<'a> Raw<'a> {
    /// Only for SWD.
    pub fn open(library: &'a Library) -> Result<Self> {
        library.start_raw()?;
        // Reading the number of the port must come first.
        library.read_port(Port::Debug, 0)?;
        library.write_port(Port::Debug, ABORT, CLEAR_ERRORS)?;
        library.write_port(Port::Debug, SELECT, 0)?;
        library.write_port(Port::Debug, CONTROL, POWER_UP)?;
        if library.read_port(Port::Debug, CONTROL)? & POWERED != POWERED {
            return Err(Error::Target("the debug port has no power".into()));
        }
        library.write_port(Port::Access, MODE, SAME_WORD)?;
        Ok(Self(library))
    }
}

impl Words for Raw<'_> {
    fn read_word(&mut self, address: u32) -> Result<u32> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        self.0.read_port(Port::Access, DATA)
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        self.0.write_port(Port::Access, DATA, value)
    }

    fn read_again(&mut self, address: u32, count: usize) -> Result<Vec<u32>> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        (0..count)
            .map(|_| self.0.read_port(Port::Access, DATA))
            .collect()
    }

    fn write_again(&mut self, address: u32, value: u32, count: usize) -> Result<()> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        (0..count).try_for_each(|_| self.0.write_port(Port::Access, DATA, value))
    }
}
