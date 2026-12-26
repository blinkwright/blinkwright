//! The packets of the Simple Management Protocol (SMP): a header of 8 bytes,
//! then CBOR.

/// The second one tells in errors which part of the device refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    V1,
    V2,
}

pub(crate) const HEADER: usize = 8;

/// The groups of commands.
pub(crate) const OS: u16 = 0;
pub(crate) const IMAGE: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Command {
    pub write: bool,
    pub group: u16,
    pub id: u8,
}

pub(crate) const ECHO: Command = write(OS, 0);
pub(crate) const RESET: Command = write(OS, 5);
pub(crate) const PARAMETERS: Command = read(OS, 6);
pub(crate) const IMAGES: Command = read(IMAGE, 0);
pub(crate) const SET_IMAGE: Command = write(IMAGE, 0);
pub(crate) const UPLOAD: Command = write(IMAGE, 1);
pub(crate) const ERASE: Command = write(IMAGE, 5);

const fn read(group: u16, id: u8) -> Command {
    Command {
        write: false,
        group,
        id,
    }
}

const fn write(group: u16, id: u8) -> Command {
    Command {
        write: true,
        group,
        id,
    }
}

impl Command {
    pub fn request(self, protocol: Protocol, sequence: u8, body: &[u8]) -> Vec<u8> {
        let operation = if self.write { 2 } else { 0 };
        let version = if protocol == Protocol::V2 { 1 << 3 } else { 0 };
        let length = u16::try_from(body.len()).expect("requests are built to fit a buffer");
        let mut packet = vec![operation | version, 0];
        packet.extend(length.to_be_bytes());
        packet.extend(self.group.to_be_bytes());
        packet.extend([sequence, self.id]);
        packet.extend(body);
        packet
    }

    /// The content of the answer, if this packet is the one to this request.
    pub fn answer(self, sequence: u8, packet: &[u8]) -> Option<&[u8]> {
        let (header, body) = packet.split_at_checked(HEADER)?;
        let operation = if self.write { 3 } else { 1 };
        let length = usize::from(u16::from_be_bytes([header[2], header[3]]));
        let group = u16::from_be_bytes([header[4], header[5]]);
        let fits = header[0] & 7 == operation
            && group == self.group
            && header[6] == sequence
            && header[7] == self.id;
        if fits { body.get(..length) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::{ECHO, IMAGES, Protocol};

    #[test]
    fn has_the_header_of_zephyr() {
        let packet = IMAGES.request(Protocol::V2, 7, b"\xa0");
        assert_eq!(packet, [0x08, 0, 0, 1, 0, 1, 7, 0, 0xa0]);
        assert_eq!(ECHO.request(Protocol::V1, 0, b"")[0], 2);
    }

    #[test]
    fn takes_only_its_own_answer() {
        let answer = [0x09, 0, 0, 1, 0, 1, 7, 0, 0xa0];
        assert_eq!(IMAGES.answer(7, &answer), Some(&[0xa0][..]));
        assert_eq!(IMAGES.answer(6, &answer), None);
        assert_eq!(ECHO.answer(7, &answer), None);
        // Shorter than it says, and shorter than a header.
        assert_eq!(IMAGES.answer(7, &answer[..8]), None);
        assert_eq!(IMAGES.answer(7, &answer[..3]), None);
    }
}
