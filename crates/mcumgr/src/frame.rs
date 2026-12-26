//! Packets between the text of a console: lines of Base64 that begin with two
//! bytes which no text has.

use std::mem;

use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::packet::HEADER;

/// How packets travel over a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// Between the text of the program, as serial ports and the shell do it.
    Console,
    /// As they are, as Bluetooth and `CONFIG_MCUMGR_TRANSPORT_RAW_UART` do it.
    Raw,
}

const FIRST: [u8; 2] = [0x06, 0x09];
const NEXT: [u8; 2] = [0x04, 0x14];
/// Zephyr takes lines of 127 bytes: the two that mark it, 124 with Base64, and
/// the end of the line. They carry 93 bytes.
const CARRIED: usize = 93;
/// Others may send longer lines, but not without an end.
const LONGEST: usize = 4096;

/// CRC-16/XMODEM. It is zero over data that is followed by its own checksum.
fn checksum(data: &[u8]) -> u16 {
    data.iter().fold(0, |sum, byte| {
        (0..8).fold(sum ^ (u16::from(*byte) << 8), |sum, _| {
            let shifted = sum << 1;
            if sum & 0x8000 == 0 {
                shifted
            } else {
                shifted ^ 0x1021
            }
        })
    })
}

pub(crate) fn wrap(framing: Framing, packet: &[u8]) -> Vec<u8> {
    if framing == Framing::Raw {
        return packet.to_vec();
    }
    let length = u16::try_from(packet.len() + 2).expect("requests are built to fit a buffer");
    let mut content = length.to_be_bytes().to_vec();
    content.extend(packet);
    content.extend(checksum(packet).to_be_bytes());
    let mut lines = Vec::new();
    for (index, part) in content.chunks(CARRIED).enumerate() {
        lines.extend(if index == 0 { FIRST } else { NEXT });
        lines.extend(STANDARD.encode(part).as_bytes());
        lines.push(b'\n');
    }
    lines
}

/// Takes packets out of what arrives, and leaves the text.
pub(crate) struct Unwrapper {
    framing: Framing,
    /// A line that began with a mark, or the first byte of a mark.
    line: Vec<u8>,
    /// The packet so far, with its length and its checksum.
    content: Vec<u8>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Unwrapped {
    pub packets: Vec<Vec<u8>>,
    pub text: Vec<u8>,
}

impl Unwrapper {
    pub fn new(framing: Framing) -> Self {
        Self {
            framing,
            line: Vec::new(),
            content: Vec::new(),
        }
    }

    pub fn take(&mut self, data: &[u8]) -> Unwrapped {
        let mut found = Unwrapped::default();
        match self.framing {
            Framing::Console => {
                for byte in data {
                    self.take_byte(*byte, &mut found);
                }
            }
            Framing::Raw => self.take_raw(data, &mut found.packets),
        }
        found
    }

    fn take_byte(&mut self, byte: u8, found: &mut Unwrapped) {
        if byte == FIRST[0] || byte == NEXT[0] {
            // Text of another thread can cut a line off.
            give_back(&mem::take(&mut self.line), &mut found.text);
            self.line.push(byte);
            return;
        }
        let mark_ends = match self.line[..] {
            [] => {
                found.text.push(byte);
                return;
            }
            [start] => [start, byte] == FIRST || [start, byte] == NEXT,
            _ => true,
        };
        self.line.push(byte);
        if !mark_ends || self.line.len() > LONGEST {
            found.text.append(&mut self.line);
        } else if byte == b'\n' {
            let line = mem::take(&mut self.line);
            match self.take_line(&line) {
                Some(packet) => found.packets.extend(packet),
                None => give_back(&line, &mut found.text),
            }
        }
    }

    /// Nothing if the line is broken, else the packet if it is complete.
    fn take_line(&mut self, line: &[u8]) -> Option<Option<Vec<u8>>> {
        let (mark, coded) = line.split_at_checked(2)?;
        if mark == FIRST {
            self.content.clear();
        } else if self.content.is_empty() {
            return None;
        }
        let Ok(mut part) = STANDARD.decode(coded.trim_ascii_end()) else {
            self.content.clear();
            return None;
        };
        self.content.append(&mut part);
        let Some((length, packet)) = self.content.split_at_checked(2) else {
            self.content.clear();
            return None;
        };
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        if packet.len() < length {
            return Some(None);
        }
        let whole = packet.len() == length && length > 2 && checksum(packet) == 0;
        let packet = whole.then(|| packet[..length - 2].to_vec());
        self.content.clear();
        packet.map(Some)
    }

    fn take_raw(&mut self, data: &[u8], packets: &mut Vec<Vec<u8>>) {
        self.content.extend(data);
        while self.content.len() >= HEADER {
            let length = u16::from_be_bytes([self.content[2], self.content[3]]);
            let length = HEADER + usize::from(length);
            if self.content.len() < length {
                return;
            }
            let rest = self.content.split_off(length);
            packets.push(mem::replace(&mut self.content, rest));
        }
    }

    /// Forgets half a packet, before a request is sent again.
    pub fn forget(&mut self) {
        self.line.clear();
        self.content.clear();
    }
}

/// A line that was none of a packet may have text of the program in it.
fn give_back(line: &[u8], text: &mut Vec<u8>) {
    let marked = line.starts_with(&FIRST) || line.starts_with(&NEXT);
    text.extend(&line[if marked { 2 } else { 0 }..]);
}

#[cfg(test)]
mod tests {
    use super::{Framing, Unwrapped, Unwrapper, checksum, wrap};

    fn take(data: &[u8]) -> Unwrapped {
        Unwrapper::new(Framing::Console).take(data)
    }

    #[test]
    fn has_the_checksum_of_xmodem() {
        assert_eq!(checksum(b"123456789"), 0x31C3);
        assert_eq!(checksum(b"123456789\x31\xC3"), 0);
    }

    #[test]
    fn keeps_to_the_longest_line_of_zephyr() {
        for length in 1..400 {
            let packet: Vec<u8> = (0..length).map(|n| n as u8).collect();
            let lines = wrap(Framing::Console, &packet);
            assert!(
                lines
                    .split_inclusive(|b| *b == b'\n')
                    .all(|l| l.len() <= 127)
            );
            assert_eq!(take(&lines).packets, [packet]);
        }
    }

    #[test]
    fn keeps_text_around_and_between_the_lines() {
        let packet = vec![7; 200];
        let lines = wrap(Framing::Console, &packet);
        let first = lines.iter().position(|b| *b == b'\n').unwrap() + 1;
        let data = [
            b"boot\r\nhalf a l",
            &lines[..first],
            b"ine\n",
            &lines[first..],
            b"$ ",
        ];
        let data = data.concat();
        let expected = Unwrapped {
            packets: vec![packet],
            text: b"boot\r\nhalf a line\n$ ".to_vec(),
        };
        assert_eq!(take(&data), expected);
        // The same if it arrives in single bytes.
        let mut unwrapper = Unwrapper::new(Framing::Console);
        let mut found = Unwrapped::default();
        for byte in data {
            let part = unwrapper.take(&[byte]);
            found.packets.extend(part.packets);
            found.text.extend(part.text);
        }
        assert_eq!(found, expected);
    }

    #[test]
    fn drops_what_was_damaged_and_goes_on() {
        let good = wrap(Framing::Console, b"12345678");
        // Text of an interrupt inside of a line.
        let mut mixed = good.clone();
        mixed.splice(8..8, *b"<err> no!\n");
        let found = take(&[&mixed[..], &good].concat());
        assert_eq!(found.packets, [b"12345678"]);
        assert!(found.text.windows(9).any(|part| part == b"<err> no!"));
        // Cut off, then sent again.
        let found = take(&[&good[..9], &good].concat());
        assert_eq!(found.packets, [b"12345678"]);
        // One letter was changed: only the checksum notices.
        let mut changed = good.clone();
        changed[7] = if changed[7] == b'A' { b'B' } else { b'A' };
        assert!(take(&changed).packets.is_empty());
    }

    #[test]
    fn survives_nonsense() {
        for data in [
            &b"\x06\x09\n"[..],
            b"\x06\x09AAA=\n",
            b"\x06\x09AAAA\n",
            b"\x06\x09//8=\n\x04\x14\n\x04\x14====\n",
            b"\x04\x14AAAA\n",
            b"\x06\x06\x09\x04\x04\x14\x06",
        ] {
            assert!(take(data).packets.is_empty(), "{data:?}");
        }
        let endless = [b"\x06\x09", &[b'A'; 10_000][..]].concat();
        let mut unwrapper = Unwrapper::new(Framing::Console);
        unwrapper.take(&endless);
        assert!(unwrapper.line.len() + unwrapper.content.len() < 5_000);
        assert_eq!(take(b"a\x06b\x04c").text, b"a\x06b\x04c");
    }

    #[test]
    fn puts_raw_packets_together() {
        let packet = [9, 0, 0, 2, 0, 0, 1, 0, 0xbf, 0xff];
        assert_eq!(wrap(Framing::Raw, &packet), packet);
        let mut unwrapper = Unwrapper::new(Framing::Raw);
        assert_eq!(unwrapper.take(&packet[..5]), Unwrapped::default());
        let rest = [&packet[5..], &packet].concat();
        assert_eq!(unwrapper.take(&rest).packets, [packet, packet]);
    }
}
