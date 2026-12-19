//! Programs flash through ST's STM32CubeProgrammer, from its command line.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use probe::{Error, Interface, Options, Result};
use tools::Tool;

/// Finds ST's program.
pub fn find() -> Result<PathBuf> {
    tools::find(Tool::StProgrammer, None).ok_or_else(|| {
        Error::VendorLibrary(
            "Install STM32CubeProgrammer from ST and run blinkwright doctor before writing STM32 flash".into(),
        )
    })
}

pub fn program(program: &Path, serial: &str, options: &Options, elf: &Path) -> Result<()> {
    let output = Command::new(program)
        .args(arguments(serial, options))
        .arg("-w")
        .arg(elf)
        .arg("-v")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::VendorLibrary(format!("{}: {e}", program.display())))?;
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(Error::Target(format!(
        "{}. Check the connection and verify flash before retrying",
        reason(&format!("{stdout}\n{stderr}"))
    )))
}

fn arguments(serial: &str, options: &Options) -> Vec<String> {
    let interface = match options.interface {
        Interface::Swd => "SWD",
        Interface::Jtag => "JTAG",
    };
    let mode = if options.under_reset { "UR" } else { "NORMAL" };
    [
        "-c".into(),
        format!("port={interface}"),
        format!("sn={serial}"),
        format!("freq={}", options.speed_khz),
        format!("mode={mode}"),
    ]
    .into()
}

/// The useful line of the output, without colours.
fn reason(output: &str) -> String {
    let mut plain = String::new();
    let mut rest = output;
    while let Some((before, after)) = rest.split_once('\u{1b}') {
        plain.push_str(before);
        rest = after.split_once('m').map_or("", |(_, text)| text);
    }
    plain.push_str(rest);
    plain
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Error:"))
        .next_back()
        .or_else(|| {
            plain
                .lines()
                .rev()
                .map(str::trim)
                .find(|line| !line.is_empty())
        })
        .map_or_else(
            || "STM32CubeProgrammer failed without a reason".into(),
            |text| format!("STM32CubeProgrammer: {}", text.trim()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_reason_in_coloured_output() {
        let output = "\u{1b}[36mheader\n\u{1b}[31mError: No debug probe detected.\u{1b}[0m\n";
        assert_eq!(
            reason(output),
            "STM32CubeProgrammer: No debug probe detected."
        );
    }

    #[test]
    fn preserves_plain_diagnostics() {
        assert_eq!(
            reason("progress\nNo USB device\n"),
            "STM32CubeProgrammer: No USB device"
        );
        assert_eq!(
            reason("Error: Failure\nsummary"),
            "STM32CubeProgrammer: Failure"
        );
    }

    #[test]
    fn passes_the_connection_settings() {
        let options = Options {
            under_reset: true,
            speed_khz: 1800,
            ..Options::default()
        };
        let arguments = arguments("48FF06", &options);
        assert_eq!(
            arguments,
            ["-c", "port=SWD", "sn=48FF06", "freq=1800", "mode=UR"]
        );
    }
}
