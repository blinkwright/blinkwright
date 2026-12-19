//! The machine protocol of QEMU: one JSON object per line.

use std::io::{BufRead, BufReader, Write};

use probe::{Error, Result};
use serde_json::{Value, json};

use crate::{
    address::{Address, Stream},
    connection, gdb,
};

pub struct Monitor {
    reader: BufReader<Stream>,
}

impl Monitor {
    pub fn connect(address: &Address) -> Result<Self> {
        let mut monitor = Self {
            reader: BufReader::new(gdb::open(address)?),
        };
        monitor.line()?;
        monitor.execute("qmp_capabilities", json!({}))?;
        Ok(monitor)
    }

    fn line(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line).map_err(connection)? == 0 {
            return Err(connection("it has ended"));
        }
        serde_json::from_str(&line).map_err(connection)
    }

    fn execute(&mut self, command: &str, arguments: Value) -> Result<Value> {
        let mut text = json!({ "execute": command, "arguments": arguments }).to_string();
        text.push('\n');
        self.reader
            .get_mut()
            .write_all(text.as_bytes())
            .map_err(connection)?;
        loop {
            // Events can arrive between the command and its answer.
            let mut answer = self.line()?;
            if let Some(value) = answer.get_mut("return") {
                return Ok(value.take());
            }
            if let Some(error) = answer.get("error") {
                return Err(Error::Target(format!("emulator: {}", error["desc"])));
            }
        }
    }

    pub fn reset(&mut self) -> Result<()> {
        self.execute("system_reset", json!({})).map(|_| ())
    }

    /// Reads memory without stopping the program.
    pub fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        // Aligned words are read in one access, which peripherals need.
        let words = address.is_multiple_of(4) && data.len().is_multiple_of(4);
        let (count, unit) = if words {
            (data.len() / 4, "w")
        } else {
            (data.len(), "b")
        };
        let command = format!("xp /{count}x{unit} {address:#x}");
        let answer = self.execute("human-monitor-command", json!({ "command-line": command }))?;
        let text = answer.as_str().unwrap_or_default();
        let bytes = if words {
            parse(text, |word| word.to_le_bytes().to_vec())
        } else {
            parse(text, |byte| vec![byte as u8])
        };
        if bytes.len() != data.len() {
            return Err(Error::Target(format!("cannot read {address:#010x}")));
        }
        data.copy_from_slice(&bytes);
        Ok(())
    }
}

/// Reads lines such as `20000000: 0x4415e92b 0x4538f219`.
fn parse(text: &str, bytes: impl Fn(u32) -> Vec<u8>) -> Vec<u8> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .flat_map(|(_, values)| values.split_whitespace())
        .filter_map(|value| u32::from_str_radix(value.strip_prefix("0x")?, 16).ok())
        .flat_map(bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_memory_listing() {
        let text = "20000000: 0x00000001 0x41200000\r\n20000008: 0x000000ff\r\n";
        let bytes = parse(text, |word| word.to_le_bytes().to_vec());
        assert_eq!(bytes, [1, 0, 0, 0, 0, 0, 0x20, 0x41, 0xFF, 0, 0, 0]);
    }
}
