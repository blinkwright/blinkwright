//! Programs flash through ST's STM32CubeProgrammer, from its command line.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use probe::{Error, Interface, Options, Result, external, image};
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
        .args(loader(options, elf)?)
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
    vec![
        "-c".into(),
        format!("port={interface}"),
        format!("sn={serial}"),
        format!("freq={}", options.speed_khz),
        format!("mode={mode}"),
    ]
}

/// A loader takes over pins of the chip, so it is used only if it is needed.
fn loader(options: &Options, elf: &Path) -> Result<Vec<OsString>> {
    let Some(loader) = &options.loader else {
        return Ok(Vec::new());
    };
    let parts = image::parts(elf)?;
    let is_needed = parts.iter().any(|part| external::is_outside(part.address));
    Ok(if is_needed {
        vec!["-el".into(), loader.file.clone().into()]
    } else {
        Vec::new()
    })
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
    fn uses_a_loader_only_for_parts_outside_of_the_chip() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/loader");
        let file = folder.join("SIMULATED_STM32F407.stldr");
        let options = Options {
            loader: Some(external::Loader::read(&file).unwrap()),
            ..Options::default()
        };
        let name = format!("blinkwright-loader-{}.hex", std::process::id());
        let hex = std::env::temp_dir().join(name);
        let arguments = |text: &str| {
            std::fs::write(&hex, text).unwrap();
            loader(&options, &hex).unwrap()
        };
        let inside = ":020000040800F2\n:0100000007F8\n:00000001FF\n";
        let outside = ":0200000490006A\n:0100000007F8\n:00000001FF\n";
        assert!(arguments(inside).is_empty());
        assert_eq!(arguments(outside), ["-el".into(), file.into_os_string()]);
        std::fs::remove_file(hex).unwrap();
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
