//! Decodes what a Cortex-M core sends over its SWO pin.
//!
//! The format is the one of the units ITM and DWT in Arm's manual of ARMv7-M.
//! It has no checksum, so a lost byte is only noticed by what follows. The
//! synchronisation that the core sends from time to time always helps.

/// A part of the stream with a meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packet {
    /// The program has written to a port, 1, 2 or 4 bytes at once.
    Data {
        port: u8,
        bytes: [u8; 4],
        length: u8,
    },
    Exception {
        number: u16,
        action: Action,
    },
    /// Where the program was. `None` while the core sleeps.
    Sample(Option<u32>),
    /// The instruction that uses the memory which a unit observes. The value
    /// follows.
    AccessPlace {
        unit: u8,
        place: u32,
    },
    Access {
        unit: u8,
        written: bool,
        bytes: [u8; 4],
        length: u8,
    },
    /// Cycles since the last one of these. Belongs to the packets before it.
    Time {
        cycles: u32,
        /// Not if this or the packet before had to wait for the pin.
        is_exact: bool,
    },
    /// The core had more to send than the pin can carry.
    Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enter,
    Leave,
    /// Back in this one, after another that was more important.
    Resume,
}

/// Zeros before the mark of a synchronisation.
const SYNC_ZEROS: u32 = 5;
const SYNC_MARK: u8 = 0x80;
const CONTINUES: u8 = 0x80;
/// Longest value with continued bytes.
const MOST_PARTS: u8 = 5;

const ID_EXCEPTION: u8 = 1;
const ID_SAMPLE: u8 = 2;

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Header,
    /// Bytes of a source, which follow without any mark.
    Source {
        header: u8,
        bytes: [u8; 4],
        length: u8,
        wanted: u8,
    },
    /// Seven bits in each byte, as long as the highest one is set.
    Parts {
        value: u64,
        count: u8,
        time: Option<bool>,
    },
}

#[derive(Debug, Default)]
pub struct Decoder {
    state: State,
    zeros: u32,
}

impl Decoder {
    /// Takes the next bytes, which can end anywhere.
    pub fn push(&mut self, data: &[u8], packets: &mut Vec<Packet>) {
        for &byte in data {
            if byte == SYNC_MARK && self.zeros >= SYNC_ZEROS {
                // Data can look like this only after a byte was lost, or with
                // seven zeros in a row, which is rare enough.
                self.state = State::Header;
                self.zeros = 0;
                continue;
            }
            self.zeros = if byte == 0 { self.zeros + 1 } else { 0 };
            packets.extend(self.next(byte));
        }
    }

    fn next(&mut self, byte: u8) -> Option<Packet> {
        match &mut self.state {
            State::Header => self.header(byte),
            State::Source {
                header,
                bytes,
                length,
                wanted,
            } => {
                bytes[usize::from(*length)] = byte;
                *length += 1;
                if length < wanted {
                    return None;
                }
                let packet = source(*header, *bytes, *length);
                self.state = State::Header;
                packet
            }
            State::Parts { value, count, time } => {
                *value |= u64::from(byte & !CONTINUES) << (7 * *count);
                *count += 1;
                if byte & CONTINUES != 0 && *count < MOST_PARTS {
                    return None;
                }
                let packet = time.map(|is_exact| Packet::Time {
                    cycles: *value as u32,
                    is_exact,
                });
                self.state = State::Header;
                packet
            }
        }
    }

    fn header(&mut self, byte: u8) -> Option<Packet> {
        let parts = |time| State::Parts {
            value: 0,
            count: 0,
            time,
        };
        match byte {
            // Part of a synchronisation.
            0 => None,
            0x70 => Some(Packet::Overflow),
            // The size is in the lowest bits of every source.
            _ if byte & 0b11 != 0 => {
                self.state = State::Source {
                    header: byte,
                    bytes: [0; 4],
                    length: 0,
                    wanted: 1 << ((byte & 0b11) - 1),
                };
                None
            }
            _ if byte & 0x0F == 0 && byte & CONTINUES == 0 => Some(Packet::Time {
                cycles: u32::from(byte >> 4),
                is_exact: true,
            }),
            _ if byte & 0xCF == 0xC0 => {
                self.state = parts(Some(byte & 0x30 == 0));
                None
            }
            // Global time and extensions, which nobody asks for.
            _ if byte & CONTINUES != 0 => {
                self.state = parts(None);
                None
            }
            _ => None,
        }
    }
}

fn source(header: u8, bytes: [u8; 4], length: u8) -> Option<Packet> {
    let id = header >> 3;
    if header & 0b100 == 0 {
        return Some(Packet::Data {
            port: id,
            bytes,
            length,
        });
    }
    match (id, length) {
        (ID_EXCEPTION, 2) => {
            let value = u16::from_le_bytes([bytes[0], bytes[1]]);
            let action = match value >> 12 & 0b11 {
                1 => Action::Enter,
                2 => Action::Leave,
                3 => Action::Resume,
                _ => return None,
            };
            Some(Packet::Exception {
                number: value & 0x1FF,
                action,
            })
        }
        // Bits 1 and 2 are the number of the unit.
        (0b01000 | 0b01010 | 0b01100 | 0b01110, 4) => Some(Packet::AccessPlace {
            unit: id >> 1 & 0b11,
            place: u32::from_le_bytes(bytes),
        }),
        (0b10000..=0b10111, _) => Some(Packet::Access {
            unit: id >> 1 & 0b11,
            written: id & 1 == 1,
            bytes,
            length,
        }),
        (ID_SAMPLE, 1) => Some(Packet::Sample(None)),
        (ID_SAMPLE, 4) => Some(Packet::Sample(Some(u32::from_le_bytes(bytes)))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(cycles: u32) -> Packet {
        Packet::Time {
            cycles,
            is_exact: true,
        }
    }

    fn decode(data: &[u8]) -> Vec<Packet> {
        let mut packets = Vec::new();
        Decoder::default().push(data, &mut packets);
        packets
    }

    fn data(port: u8, text: &[u8]) -> Packet {
        let mut bytes = [0; 4];
        bytes[..text.len()].copy_from_slice(text);
        Packet::Data {
            port,
            bytes,
            length: text.len() as u8,
        }
    }

    #[test]
    fn reads_text_of_every_size() {
        assert_eq!(
            decode(b"\x01H\x02el\x03lo!\n\x09x"),
            [
                data(0, b"H"),
                data(0, b"el"),
                data(0, b"lo!\n"),
                data(1, b"x")
            ]
        );
    }

    #[test]
    fn reads_exceptions_and_their_time() {
        let packets = decode(&[0x0E, 0x26, 0x10, 0x30, 0x0E, 0x26, 0x20, 0xC0, 0xE8, 0x07]);
        let exception = |action| Packet::Exception { number: 38, action };
        assert_eq!(
            packets,
            [
                exception(Action::Enter),
                time(3),
                exception(Action::Leave),
                time(1000),
            ]
        );
    }

    #[test]
    fn reads_samples_and_overflows() {
        let packets = decode(&[0x17, 0x10, 0x02, 0x00, 0x08, 0x15, 0x00, 0x70]);
        assert_eq!(
            packets,
            [
                Packet::Sample(Some(0x0800_0210)),
                Packet::Sample(None),
                Packet::Overflow
            ]
        );
    }

    #[test]
    fn reads_accesses_to_memory() {
        // Unit 1 writes a word, unit 2 reads a byte.
        let packets = decode(&[0x57, 0x10, 2, 0, 8, 0x9F, 0xE7, 3, 0, 0, 0xA5, 7]);
        let access = |unit, written, bytes, length| Packet::Access {
            unit,
            written,
            bytes,
            length,
        };
        assert_eq!(
            packets,
            [
                Packet::AccessPlace {
                    unit: 1,
                    place: 0x0800_0210
                },
                access(1, true, [0xE7, 3, 0, 0], 4),
                access(2, false, [7, 0, 0, 0], 1),
            ]
        );
    }

    #[test]
    fn skips_what_nobody_asks_for() {
        // An address of the data trace, a global time and an extension.
        let bytes = [0x4E, 1, 2, 0x94, 0x85, 0x01, 0x88, 0x81, 0x02, 0x01, b'a'];
        assert_eq!(decode(&bytes), [data(0, b"a")]);
    }

    #[test]
    fn continues_after_a_synchronisation() {
        // The rest of a packet that waits for more, and then the mark.
        let mut bytes = vec![0x03, b'?'];
        bytes.extend([0, 0, 0, 0, 0, 0, 0, 0x80, 0x01, b'a']);
        assert_eq!(decode(&bytes).last(), Some(&data(0, b"a")));
    }

    #[test]
    fn parts_can_arrive_one_by_one() {
        let bytes = [0x03, b'a', b'b', b'c', b'd', 0xC0, 0x90, 0x01, 0x50];
        let mut decoder = Decoder::default();
        let mut packets = Vec::new();
        for byte in bytes {
            decoder.push(&[byte], &mut packets);
        }
        assert_eq!(packets, decode(&bytes));
        assert_eq!(packets.len(), 3);
    }
}
