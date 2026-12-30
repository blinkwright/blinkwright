//! Programs flash through ST's STM32CubeProgrammer, from its command line.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
};

use probe::{Error, Interface, Options, Result, external, image};
use tools::Tool;

/// Finds ST's program.
pub fn find() -> Result<PathBuf> {
    tools::find(Tool::StProgrammer, None).ok_or_else(|| {
        let how = match tools::download(Tool::StProgrammer) {
            Some(_) => {
                "Install it in Settings → Tools, or with `blinkwright install st-programmer`".into()
            }
            None => tools::from_its_website(Tool::StProgrammer),
        };
        Error::VendorLibrary(format!(
            "STM32CubeProgrammer is missing, which writes the flash of an STM32. {how}"
        ))
    })
}

/// With an ST-LINK/V2-1 and an STLINK-V3 connected, version 2.24 on macOS lists
/// only one of them, with the serial number of the other. It would write to the
/// wrong board. The version of the firmware tells them apart.
pub fn check_probe(
    program: &Path,
    serial: &str,
    hardware: u8,
    firmware: u8,
    share: bool,
) -> Result<()> {
    let list = |what: &str| {
        let output = tools::background(program)
            .args(["-l", what])
            .args(share.then_some("shared"))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Error::VendorLibrary(format!("{}: {e}", program.display())))?;
        Ok(listed_firmware(
            &String::from_utf8_lossy(&output.stdout),
            serial,
        ))
    };
    // The first one does not touch the chips. Old versions do not know it.
    let found = match list("st-link-only")? {
        Some(found) => Some(found),
        None => list("st-link")?,
    };
    let is_right = found.as_ref().is_some_and(|found| {
        let rest = found.strip_prefix(&format!("V{hardware}J{firmware}"));
        rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    if is_right {
        return Ok(());
    }
    let why = match found {
        Some(_) => "STM32CubeProgrammer mistakes another ST-LINK for this one",
        None => "STM32CubeProgrammer does not see this ST-LINK",
    };
    Err(Error::Target(format!(
        "{why}. Nothing was written. Unplug the other ST-LINK probes and try again"
    )))
}

/// Such as `V2J41M27`, from the list of the probes.
fn listed_firmware(output: &str, serial: &str) -> Option<String> {
    let output = plain(output);
    let lines = output.lines().filter_map(|line| line.split_once(':'));
    let mut lines = lines.map(|(name, value)| (name.trim(), value.trim()));
    lines.find(|(name, value)| *name == "ST-LINK SN" && value.eq_ignore_ascii_case(serial))?;
    let (name, value) = lines.next()?;
    (name == "ST-LINK FW").then(|| value.to_owned())
}

/// The board that this ST-LINK is a part of, such as `NUCLEO-F401RE`. Only ST's
/// program can tell it.
pub fn board_name(serial: &str) -> Option<String> {
    let output = tools::background(find().ok()?)
        .args(["-l", "st-link"])
        .output();
    listed_board(&String::from_utf8_lossy(&output.ok()?.stdout), serial)
}

fn listed_board(output: &str, serial: &str) -> Option<String> {
    let output = plain(output);
    let lines = output.lines().filter_map(|line| line.split_once(':'));
    let mut lines = lines.map(|(name, value)| (name.trim(), value.trim()));
    lines.find(|(name, value)| *name == "ST-LINK SN" && value.eq_ignore_ascii_case(serial))?;
    let mut own = lines.take_while(|(name, _)| *name != "ST-LINK SN");
    let (_, board) = own.find(|(name, _)| *name == "Board Name")?;
    (!board.is_empty()).then(|| board.to_owned())
}

pub fn program(program: &Path, serial: &str, options: &Options, elf: &Path) -> Result<()> {
    let mut work = loader(options, elf)?;
    work.extend(["-w".into(), elf.into(), "-v".into()]);
    run(program, serial, options, &work)
}

pub fn erase(program: &Path, serial: &str, options: &Options) -> Result<()> {
    run(program, serial, options, &["-e".into(), "all".into()])
}

/// Takes read protection level 1 away. The chip erases its flash for that, and
/// refuses to erase it in any other way.
pub fn unlock(program: &Path, serial: &str, options: &Options) -> Result<()> {
    run(program, serial, options, &["--readunprotect".into()])
}

/// ST's program also says that it succeeded if it knows no such option, so
/// whoever calls this reads them again.
pub fn option_arguments(changes: &[(String, u32)]) -> Result<Vec<OsString>> {
    let mut work = vec!["-ob".into()];
    for (name, value) in changes {
        let is_protection = name.eq_ignore_ascii_case("RDP");
        // The last one is level 1 of the families with TrustZone.
        if is_protection && ![0xAA, 0xBB, 0xDC].contains(value) {
            return Err(Error::Unsupported(
                "only the protection levels 0 and 1 are set, because others can be for ever".into(),
            ));
        }
        work.push(format!("{name}={value:#x}").into());
    }
    Ok(work)
}

/// Changes option bytes through a J-Link, for which ST's program brings a
/// library of SEGGER. Nobody else can use the probe meanwhile.
pub fn set_options_with_jlink(
    serial: &str,
    options: &Options,
    changes: &[(String, u32)],
) -> Result<()> {
    let work = option_arguments(changes)?;
    run_with(&find()?, &jlink_arguments(serial, options), &work)
}

pub fn run(program: &Path, serial: &str, options: &Options, work: &[OsString]) -> Result<()> {
    run_with(program, &arguments(serial, options), work)
}

fn run_with(program: &Path, connection: &[String], work: &[OsString]) -> Result<()> {
    let output = tools::background(program)
        .args(connection)
        .args(work)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::VendorLibrary(format!("{}: {e}", program.display())))?;
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(Error::Target(advice(&reason(&format!(
        "{stdout}\n{stderr}"
    )))))
}

/// ST's program does not say that the flash is protected.
fn advice(reason: &str) -> String {
    if reason.contains("failed to erase") {
        return format!(
            "{reason}. Parts of the flash can be write-protected: look at the option bytes. \
             Otherwise check the connection"
        );
    }
    format!("{reason}. Check the connection and verify flash before retrying")
}

fn arguments(serial: &str, options: &Options) -> Vec<String> {
    let interface = match options.interface {
        Interface::Swd => "SWD",
        Interface::Jtag => "JTAG",
    };
    let mode = if options.under_reset { "UR" } else { "NORMAL" };
    let mut arguments = vec![
        "-c".into(),
        format!("port={interface}"),
        format!("sn={serial}"),
        format!("freq={}", options.speed_khz),
        format!("mode={mode}"),
    ];
    arguments.extend(options.share.then(|| "shared".into()));
    arguments
}

fn jlink_arguments(serial: &str, options: &Options) -> Vec<String> {
    let mode = if options.under_reset { "UR" } else { "NORMAL" };
    vec![
        "-c".into(),
        "port=JLINK".into(),
        format!("sn={serial}"),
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

/// Without colours.
fn plain(output: &str) -> String {
    let mut plain = String::new();
    let mut rest = output;
    while let Some((before, after)) = rest.split_once('\u{1b}') {
        plain.push_str(before);
        rest = after.split_once('m').map_or("", |(_, text)| text);
    }
    plain.push_str(rest);
    plain
}

/// The useful line of the output.
fn reason(output: &str) -> String {
    let plain = plain(output);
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
    fn finds_the_firmware_of_a_probe() {
        let list = "\u{1b}[39mST-Link Probe 0 :\n\u{1b}[90m   ST-LINK SN  : 0027001B33\n\
                    \u{1b}[90m   ST-LINK FW  : V2J41M27\n   Board Name  : 32F746GDISCOVERY\n";
        let found = |serial| listed_firmware(list, serial);
        assert_eq!(found("0027001b33").as_deref(), Some("V2J41M27"));
        assert_eq!(found("066FFF56"), None);
        // Version 2.24 has one more line, and a probe alone has no name.
        let list = "   ST-LINK SN  : 003A\n   ST-LINK FW  : V3J16\n   ST-LINK SN  : 0027001B33\n   \
                    ST-LINK FW  : V2J41M27\n   Access Port Number  : 1\n   Board Name  : NUCLEO-F401RE\n";
        let board = listed_board(list, "0027001b33");
        assert_eq!(board.as_deref(), Some("NUCLEO-F401RE"));
        assert_eq!(listed_board(list, "003A"), None);
    }

    /// The list is what version 2.24 said with two boards.
    #[cfg(unix)]
    #[test]
    fn refuses_a_probe_that_is_mistaken_for_another() {
        use std::os::unix::fs::PermissionsExt as _;

        let name = format!("blinkwright-programmer-{}", std::process::id());
        let tool = std::env::temp_dir().join(name);
        let script =
            "#!/bin/sh\necho '   ST-LINK SN  : 0027001B33'\necho '   ST-LINK FW  : V2J41M27'\n";
        std::fs::write(&tool, script).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let check = |serial, hardware, firmware| {
            let result = check_probe(&tool, serial, hardware, firmware, false);
            result.map_err(|error| error.to_string())
        };
        let right = check("0027001B33", 2, 41);
        let other = check("0027001B33", 3, 16);
        let shorter = check("0027001B33", 2, 4);
        let absent = check("066FFF56", 2, 41);
        std::fs::remove_file(&tool).unwrap();
        assert_eq!(right, Ok(()));
        assert!(other.unwrap_err().contains("mistakes another"));
        assert!(shorter.is_err());
        assert!(absent.unwrap_err().contains("does not see"));
    }

    #[test]
    fn finds_the_reason_in_coloured_output() {
        let output = "\u{1b}[36mheader\n\u{1b}[31mError: No debug probe detected.\u{1b}[0m\n";
        assert_eq!(
            reason(output),
            "STM32CubeProgrammer: No debug probe detected."
        );
    }

    #[test]
    fn a_flash_that_cannot_be_erased_leads_to_its_protection() {
        assert!(advice("STM32CubeProgrammer: failed to erase memory").contains("option bytes"));
        assert!(!advice("STM32CubeProgrammer: No USB device").contains("option bytes"));
    }

    #[test]
    fn never_asks_for_a_protection_that_is_for_ever() {
        let arguments = |name: &str, value| option_arguments(&[(name.into(), value)]);
        assert_eq!(arguments("BOR_LEV", 2).unwrap(), ["-ob", "BOR_LEV=0x2"]);
        assert_eq!(arguments("RDP", 0xBB).unwrap(), ["-ob", "RDP=0xbb"]);
        assert_eq!(arguments("RDP", 0xDC).unwrap(), ["-ob", "RDP=0xdc"]);
        for value in (0..=0x1FF).filter(|value| ![0xAA, 0xBB, 0xDC].contains(value)) {
            assert!(arguments("RDP", value).is_err() && arguments("rdp", value).is_err());
        }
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
