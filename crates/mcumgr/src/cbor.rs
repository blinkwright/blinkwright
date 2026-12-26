//! What MCUmgr sends inside its packets: a map with texts as keys. The packets
//! of a console have at most 64 kB, which also limits what is read here.

use ciborium::{Value, de, ser};

use crate::{Error, Result};

/// Answers of MCUmgr have about four levels.
const DEEPEST: usize = 16;

pub(crate) fn encode(entries: Vec<(&str, Value)>) -> Vec<u8> {
    let entries = entries
        .into_iter()
        .map(|(key, value)| (Value::Text(key.into()), value));
    let mut bytes = Vec::new();
    ser::into_writer(&Value::Map(entries.collect()), &mut bytes)
        .expect("a map without foreign types can always be written to memory");
    bytes
}

/// Reads one map. Devices of all ages send an empty answer for "done".
pub(crate) fn decode(bytes: &[u8]) -> Result<Map> {
    if bytes.is_empty() {
        return Ok(Map(Vec::new()));
    }
    match de::from_reader_with_recursion_limit(bytes, DEEPEST) {
        Ok(Value::Map(entries)) => Ok(Map(entries)),
        Ok(_) => Err(Error::Unreadable("its answer is no map".into())),
        Err(error) => Err(Error::Unreadable(format!("CBOR: {error}"))),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Map(Vec<(Value, Value)>);

impl Map {
    fn get(&self, key: &str) -> Option<&Value> {
        let mut entries = self.0.iter();
        let found = entries.find(|(name, _)| name.as_text() == Some(key))?;
        Some(&found.1)
    }

    pub fn number(&self, key: &str) -> Option<u64> {
        self.get(key)?.as_integer()?.try_into().ok()
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key)?.as_text()
    }

    pub fn bytes(&self, key: &str) -> Option<&[u8]> {
        self.get(key)?.as_bytes().map(Vec::as_slice)
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key)?.as_bool()
    }

    pub fn map(&self, key: &str) -> Option<Map> {
        self.get(key)?.as_map().cloned().map(Map)
    }

    /// The maps in a list. What is no map is left out.
    pub fn maps(&self, key: &str) -> Option<Vec<Map>> {
        let list = self.get(key)?.as_array()?;
        let maps = list.iter().filter_map(Value::as_map);
        Some(maps.cloned().map(Map).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, decode, encode};

    #[test]
    fn reads_what_it_writes() {
        let bytes = encode(vec![
            ("off", 70_000.into()),
            ("data", vec![1u8, 2].into()),
            ("confirm", true.into()),
            ("d", "hi".into()),
        ]);
        // In the form that zcbor of Zephyr expects: a map of four, "off", 70000.
        assert_eq!(bytes[..10], *b"\xa4\x63off\x1a\x00\x01\x11\x70");
        let map = decode(&bytes).unwrap();
        assert_eq!(map.number("off"), Some(70_000));
        assert_eq!(map.bytes("data"), Some(&[1, 2][..]));
        assert_eq!(map.bool("confirm"), Some(true));
        assert_eq!(map.text("d"), Some("hi"));
        assert_eq!(map.number("d"), None);
        assert!(map.map("nothing").is_none());
    }

    /// Zephyr sends maps and lists without a length unless told otherwise.
    #[test]
    fn reads_maps_without_a_length() {
        let bytes = b"\xbf\x66images\x9f\xbf\x64slot\x01\xff\xff\xff";
        let map = decode(bytes).unwrap();
        assert_eq!(map.maps("images").unwrap()[0].number("slot"), Some(1));
        assert_eq!(decode(b"").unwrap().number("rc"), None);
    }

    #[test]
    fn refuses_hostile_input() {
        let deep = [&[0x81; 100_000][..], &[0]].concat();
        for bytes in [
            &b"\xa1"[..],
            b"\xff",
            b"\x01",
            b"\xa1\x61a",
            // Text, bytes, lists and maps that say to be larger than memory.
            b"\xa1\x61a\x7b\xff\xff\xff\xff\xff\xff\xff\xff",
            b"\xa1\x61a\x5b\x00\x00\xff\xff\xff\xff\xff\xff",
            b"\xa1\x61a\x9b\x00\x00\xff\xff\xff\xff\xff\xff",
            b"\xbb\x00\x00\xff\xff\xff\xff\xff\xff",
            // No UTF-8, and a value that does not exist.
            b"\xa1\x61a\x62\xff\xfe",
            b"\xa1\x61a\x1f",
            &deep,
        ] {
            assert!(
                decode(bytes).is_err(),
                "{:x?}",
                &bytes[..bytes.len().min(9)]
            );
        }
    }

    /// Whatever arrives, it must not end the program.
    #[test]
    fn survives_every_changed_byte() {
        let list = Value::Array(vec![1.into(), "x".into()]);
        let good = encode(vec![("images", list)]);
        for at in 0..good.len() {
            for value in 0..=255 {
                let mut bytes = good.clone();
                bytes[at] = value;
                decode(&bytes).ok();
                decode(&bytes[..at]).ok();
            }
        }
    }
}
