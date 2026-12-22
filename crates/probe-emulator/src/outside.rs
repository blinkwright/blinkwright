//! A simulated flash memory beside the chip. QEMU has no such memory, so only
//! the debugger sees it. The emulated program cannot read it.

use std::collections::BTreeMap;

use probe::{Error, Result, external::Loader, image::Part};

const EMPTY: u8 = 0xFF;

pub struct Outside {
    loader: Loader,
    /// Only those that are not empty, by their address.
    sectors: BTreeMap<u32, Vec<u8>>,
}

impl Outside {
    pub fn new(loader: Loader) -> Self {
        Self {
            loader,
            sectors: BTreeMap::new(),
        }
    }

    pub fn has(&self, address: u32) -> bool {
        address
            .checked_sub(self.loader.address)
            .is_some_and(|offset| offset < self.loader.size)
    }

    /// The sector of an address, and the place in it.
    fn place(&self, address: u32) -> (u32, usize) {
        let offset = (address - self.loader.address) % self.loader.sector;
        (address - offset, offset as usize)
    }

    /// Returns false if the bytes belong to the chip itself.
    pub fn read(&self, address: u32, data: &mut [u8]) -> bool {
        let last = address.checked_add(data.len().saturating_sub(1) as u32);
        if !self.has(address) || !last.is_some_and(|last| self.has(last)) {
            return false;
        }
        for (byte, at) in data.iter_mut().zip(address..) {
            let (sector, index) = self.place(at);
            *byte = self.sectors.get(&sector).map_or(EMPTY, |s| s[index]);
        }
        true
    }

    /// Writes what belongs together, such as the parts of one file. Erases all
    /// their sectors first, as a real flash needs it.
    pub fn write(&mut self, parts: &[Part]) -> Result<()> {
        if !parts.iter().all(|part| self.loader.holds(part)) {
            return Err(Error::Target(format!(
                "the program does not fit into {}",
                self.loader.name
            )));
        }
        let bytes = || parts.iter().flat_map(|p| (p.address..).zip(&p.data));
        for (at, _) in bytes() {
            self.sectors.remove(&self.place(at).0);
        }
        let size = self.loader.sector as usize;
        for (at, byte) in bytes() {
            let (sector, index) = self.place(at);
            let content = self.sectors.entry(sector);
            content.or_insert_with(|| vec![EMPTY; size])[index] = *byte;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erases_whole_sectors_and_keeps_the_others() {
        let mut outside = Outside::new(Loader {
            file: "a.stldr".into(),
            name: "a".into(),
            address: 0x9000_0000,
            size: 0x4000,
            sector: 0x1000,
            is_flash: true,
        });
        let part = |address, data: &[u8]| Part {
            address,
            data: data.into(),
        };
        let first = [part(0x9000_0FFE, &[1, 2, 3, 4]), part(0x9000_0100, &[6])];
        outside.write(&first).unwrap();
        outside.write(&[part(0x9000_1008, &[5])]).unwrap();
        let mut found = [0; 4];
        assert!(outside.read(0x9000_0FFE, &mut found));
        assert_eq!(found, [1, 2, EMPTY, EMPTY]);
        assert!(outside.read(0x9000_1008, &mut found[..1]) && found[0] == 5);
        assert!(!outside.read(0x9000_3FFE, &mut found));
        assert!(outside.write(&[part(0x9000_3FFF, &[1, 2])]).is_err());
    }
}
