//! The programs that one build of Zephyr makes: the one of the project, a
//! bootloader, and those for other cores of the chip.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    Project, System,
    system::{domains, main_output, setting, system},
};

/// Where a new key goes, seen from the project.
pub const KEY: &str = "keys/signing.pem";
const SETTINGS: &str = "sysbuild.conf";
const KEY_OPTION: &str = "SB_CONFIG_BOOT_SIGNATURE_KEY_FILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The one of the project, which is debugged.
    Program,
    Bootloader,
    /// Any other, such as the one for the radio.
    Other,
}

/// Who can make an update that the bootloader accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    /// Everybody, because the key comes with MCUboot.
    PublicKey(PathBuf),
    OwnKey(PathBuf),
    /// The bootloader takes everything.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub name: String,
    pub role: Role,
    pub board: String,
    /// Such as `cpunet`. Empty if the chip has only one.
    pub core: String,
    /// The file for the chip.
    pub file: Option<PathBuf>,
    /// The file for an update over a cable or the radio.
    pub update: Option<PathBuf>,
    pub signature: Option<Signature>,
    /// What the bootloader compares, such as `1.2.0+0`.
    pub version: String,
    /// The debug port of the program does not reach the flash of this core.
    pub needs_own_port: bool,
}

/// All images of the last build, the program of the project first.
pub fn images(folder: &Path, project: &Project) -> Vec<Image> {
    if system(folder) != System::Zephyr {
        return Vec::new();
    }
    let build = project.output_folder(folder);
    let mut folders = domains(&build);
    if folders.is_empty() && build.join("zephyr/.config").is_file() {
        folders.push(build);
    }
    let main = folders.first().map(|one| board(one)).unwrap_or_default();
    let read = |(index, folder): (usize, &PathBuf)| read(folder, index == 0, &main);
    folders.iter().enumerate().map(read).collect()
}

/// A program for the small core of an nRF54L that nothing starts: the main
/// program has to do it, and does so only if its devicetree says it.
pub fn never_started(folder: &Path, project: &Project) -> Option<String> {
    let all = images(folder, project);
    let small = all.iter().skip(1).find(|image| image.core == "cpuflpr")?;
    let main = main_output(&project.output_folder(folder)).join("zephyr.dts");
    let text = fs::read_to_string(main).ok()?;
    let (_, node) = text.split_once("cpuflpr_vpr: ")?;
    let status = node.lines().find(|line| line.contains("status ="))?;
    status.contains("\"disabled\"").then(|| small.name.clone())
}

/// The options of the program of the project, as the last build used them.
pub(crate) fn main_config(folder: &Path, project: &Project) -> PathBuf {
    main_output(&project.output_folder(folder)).join(".config")
}

fn board(build: &Path) -> String {
    setting(&build.join("zephyr/.config"), "CONFIG_BOARD_TARGET").unwrap_or_default()
}

fn read(build: &Path, is_main: bool, main: &str) -> Image {
    let output = build.join("zephyr");
    let config = output.join(".config");
    let value = |name: &str| setting(&config, name).filter(|value| !value.is_empty());
    let is_on = |name: &str| value(name).as_deref() == Some("y");
    let first = |names: &[&str]| {
        let mut files = names.iter().map(|name| output.join(name));
        files.find(|file| file.is_file())
    };
    let is_updated = is_on("CONFIG_BOOTLOADER_MCUBOOT");
    let board = board(build);
    let core = core(&board).to_owned();
    let name = build.file_name().unwrap_or_default().to_string_lossy();
    Image {
        name: match name.starts_with("build") && is_main {
            true => "app".into(),
            false => name.into_owned(),
        },
        role: match is_main {
            true => Role::Program,
            false if is_on("CONFIG_MCUBOOT") => Role::Bootloader,
            false => Role::Other,
        },
        needs_own_port: core == "cpunet" && self::core(main) != "cpunet",
        core,
        board,
        file: first(&["zephyr.signed.hex", "zephyr.hex", "zephyr.elf"]),
        update: first(&["zephyr.signed.bin"]),
        signature: is_updated.then(|| signature(value("CONFIG_MCUBOOT_SIGNATURE_KEY_FILE"))),
        version: match is_updated {
            true => value("CONFIG_MCUBOOT_IMGTOOL_SIGN_VERSION").unwrap_or_default(),
            false => String::new(),
        },
    }
}

/// The part of `nrf5340dk/nrf5340/cpunet` that names the core. `ns` is only
/// the part of a core without secrets.
fn core(board: &str) -> &str {
    let core = board.split('/').nth(2).unwrap_or_default();
    if ["ns", "w", "xip"].contains(&core) {
        return "";
    }
    core
}

fn signature(key: Option<String>) -> Signature {
    let Some(key) = key.map(PathBuf::from) else {
        return Signature::Nothing;
    };
    // MCUboot brings `root-rsa-2048.pem` and others, which are on the internet.
    let name = key.file_name().unwrap_or_default().to_string_lossy();
    match name.starts_with("root-") && name.ends_with(".pem") {
        true => Signature::PublicKey(key),
        false => Signature::OwnKey(key),
    }
}

/// How `imgtool` calls the kind of key that this project signs with.
pub fn key_kind(folder: &Path, project: &Project) -> Result<&'static str, String> {
    let config = project.output_folder(folder).join("zephyr/.config");
    let kind = setting(&config, "SB_CONFIG_SIGNATURE_TYPE").ok_or(
        "This project has no bootloader that checks signatures. Write \
         SB_CONFIG_BOOTLOADER_MCUBOOT=y into sysbuild.conf, and build once.",
    )?;
    match kind.as_str() {
        "RSA" => Ok("rsa-2048"),
        "ECDSA_P256" => Ok("ecdsa-p256"),
        "ED25519" => Ok("ed25519"),
        _ => Err(
            "The bootloader of this project checks no signature. Choose a kind first, such as \
             SB_CONFIG_BOOT_SIGNATURE_TYPE_ED25519=y in sysbuild.conf, and build once."
                .into(),
        ),
    }
}

/// Why no key can be made. One that is there may sign devices that are sold
/// already, so it is never replaced.
pub fn check_new_key(folder: &Path, project: &Project) -> Result<PathBuf, String> {
    let file = settings(folder, project);
    let text = fs::read_to_string(folder.join(&file)).unwrap_or_default();
    let line = text.lines().find(|line| names_key(line));
    let named = line.and_then(|line| line.split_once('='));
    // It can also come from a file of CMake or Kconfig.
    let built = images(folder, project).into_iter().find_map(|one| {
        let Some(Signature::OwnKey(key)) = one.signature else {
            return None;
        };
        Some(key.display().to_string())
    });
    if let Some(key) = named.map(|(_, key)| key.to_owned()).or(built) {
        return Err(format!(
            "The project already signs with {key}. Devices with its bootloader accept no other \
             key, so it stays. To change it, edit {file}."
        ));
    }
    let key = folder.join(KEY);
    match key.symlink_metadata() {
        Ok(_) => Err(format!(
            "{KEY} is already there and is not replaced, because devices may need it. To use it, \
             write {} into {file}.",
            key_line()
        )),
        Err(_) => Ok(key),
    }
}

/// Zephyr takes the file of the profile in place of the usual one.
fn settings(folder: &Path, project: &Project) -> String {
    let suffix = project.profile().map_or("", |profile| &profile.suffix);
    let own = format!("sysbuild_{suffix}.conf");
    match !suffix.is_empty() && folder.join(&own).is_file() {
        true => own,
        false => SETTINGS.into(),
    }
}

fn names_key(line: &str) -> bool {
    let rest = line.trim().strip_prefix(KEY_OPTION);
    rest.is_some_and(|rest| rest.trim_start().starts_with('='))
}

/// Zephyr replaces the variable, so the project works in every folder.
fn key_line() -> String {
    format!("{KEY_OPTION}=\"${{APP_DIR}}/{KEY}\"")
}

/// Keeps the key out of Git. Before it is made, so that it is never seen there.
pub fn hide_key(folder: &Path) -> io::Result<()> {
    let file = folder.join("keys/.gitignore");
    fs::create_dir_all(folder.join("keys"))?;
    let text = fs::read_to_string(&file).unwrap_or_default();
    if text.lines().any(|line| line.trim() == "*.pem") {
        return Ok(());
    }
    storage::replace(&file, format!("{}*.pem\n", with_end(text)))
}

/// Signs with the new key from the next build on.
pub fn use_key(folder: &Path, project: &Project) -> io::Result<()> {
    let file = folder.join(settings(folder, project));
    let text = with_end(fs::read_to_string(&file).unwrap_or_default());
    let text = format!("{text}\n# Signs updates. Without this file, nobody can make one.\n");
    storage::replace(&file, format!("{text}{}\n", key_line()))
}

/// What a program needs to take updates with MCUmgr. The first are needed by the
/// others, which would be switched off without them.
const TAKES_UPDATES: [&str; 11] = [
    "CONFIG_NET_BUF=y",
    "CONFIG_ZCBOR=y",
    "CONFIG_CRC=y",
    "CONFIG_FLASH=y",
    "CONFIG_FLASH_MAP=y",
    "CONFIG_STREAM_FLASH=y",
    "CONFIG_IMG_MANAGER=y",
    "CONFIG_REBOOT=y",
    "CONFIG_MCUMGR=y",
    "CONFIG_MCUMGR_GRP_OS=y",
    "CONFIG_MCUMGR_GRP_IMG=y",
];
const OVER_SERIAL: [&str; 3] = [
    "CONFIG_BASE64=y",
    "CONFIG_UART_MCUMGR=y",
    "CONFIG_MCUMGR_TRANSPORT_UART=y",
];
/// With large packets: the usual ones do not even carry the first command.
/// The one with `CONTROL=y` asks for a faster connection during an update. The
/// last two are 4 s: with the 0.42 s of Zephyr, a computer whose Wi-Fi uses the
/// same radio, such as a Raspberry Pi, loses the connection again and again.
const OVER_BLUETOOTH: [&str; 9] = [
    "CONFIG_MCUMGR_TRANSPORT_BT=y",
    "CONFIG_MCUMGR_GRP_OS_MCUMGR_PARAMS=y",
    "CONFIG_MCUMGR_TRANSPORT_NETBUF_SIZE=512",
    "CONFIG_BT_L2CAP_TX_MTU=498",
    "CONFIG_BT_BUF_ACL_RX_SIZE=502",
    "CONFIG_BT_BUF_ACL_TX_SIZE=502",
    "CONFIG_MCUMGR_TRANSPORT_BT_CONN_PARAM_CONTROL=y",
    "CONFIG_BT_PERIPHERAL_PREF_TIMEOUT=400",
    "CONFIG_MCUMGR_TRANSPORT_BT_CONN_PARAM_CONTROL_TIMEOUT=400",
];
/// Together with the faster connection, an nRF54L15 took 170 kB in 25 s instead of 57.
/// Chips whose radio is not driven by Zephyr itself refuse this option.
const LARGE_PACKETS: &str = "CONFIG_BT_CTLR_DATA_LENGTH_MAX=251";
const WITH_MCUBOOT: &str = "SB_CONFIG_BOOTLOADER_MCUBOOT=y";

/// Whether others can connect with the program over Bluetooth, and whether it
/// takes updates that way.
pub fn ways(folder: &Path) -> (bool, bool) {
    let file = folder.join("prj.conf");
    let is_on = |name| setting(&file, name).as_deref() == Some("y");
    let is_visible = is_on("CONFIG_BT") && is_on("CONFIG_BT_PERIPHERAL");
    (is_visible, is_on("CONFIG_MCUMGR_TRANSPORT_BT"))
}

/// Adds MCUboot and MCUmgr to the options of the project, where they are not
/// yet. Answers with the files that changed.
pub fn take_updates(
    folder: &Path,
    project: &Project,
    bluetooth: bool,
) -> Result<Vec<String>, String> {
    if system(folder) != System::Zephyr {
        return Err("only projects of Zephyr take updates this way".into());
    }
    if bluetooth && !ways(folder).0 {
        return Err(
            "The program cannot be found over Bluetooth yet. It needs CONFIG_BT=y and \
                    CONFIG_BT_PERIPHERAL=y in prj.conf, and code that makes it visible, as in \
                    Zephyr's sample bluetooth/peripheral_hr. Without that, updates come over the \
                    serial port"
                .into(),
        );
    }
    let (mut way, name) = match bluetooth {
        true => (OVER_BLUETOOTH.to_vec(), "Bluetooth"),
        false => (OVER_SERIAL.to_vec(), "the serial port"),
    };
    if bluetooth && project.target.board.starts_with("nrf5") {
        way.push(LARGE_PACKETS);
    }
    let sysbuild = settings(folder, project);
    let wanted = [
        ("prj.conf".to_owned(), [&TAKES_UPDATES[..], &way].concat()),
        (sysbuild, vec![WITH_MCUBOOT]),
    ];
    let mut changes = Vec::new();
    // Both are read before one is written.
    for (name, options) in wanted {
        let file = folder.join(&name);
        let missing = missing(&file, &options).map_err(|option| {
            format!("{name} switches {option} off, but updates need it. Remove that line first")
        })?;
        if !missing.is_empty() {
            changes.push((name, file, missing));
        }
    }
    let write = |(changed, file, missing): (String, PathBuf, Vec<&str>)| {
        let text = with_end(fs::read_to_string(&file).unwrap_or_default());
        let gap = if text.is_empty() { "" } else { "\n" };
        let lines: String = missing.iter().map(|one| format!("{one}\n")).collect();
        let text = format!("{text}{gap}# Takes updates over {name}.\n{lines}");
        storage::replace(&file, text)
            .map_err(|error| format!("Cannot change {changed}. {}", storage::explain(&error)))?;
        Ok(changed)
    };
    changes.into_iter().map(write).collect()
}

/// Those that the file does not set. An error names one that it switches off.
pub(super) fn missing<'a>(file: &Path, options: &[&'a str]) -> Result<Vec<&'a str>, &'a str> {
    let mut missing = Vec::new();
    for line in options {
        let option = line.split_once('=').map_or(*line, |(option, _)| option);
        match setting(file, option).as_deref() {
            None => missing.push(*line),
            Some("n") => return Err(option),
            Some(_) => {}
        }
    }
    Ok(missing)
}

pub(super) fn with_end(text: String) -> String {
    match text.is_empty() || text.ends_with('\n') {
        true => text,
        false => text + "\n",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    #[test]
    fn a_project_learns_to_take_updates() {
        let folder = folder("takes-updates");
        fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
        let options = folder.join("prj.conf");
        fs::write(&options, "CONFIG_FLASH=y").unwrap();
        let project = Project::default();
        let changed = take_updates(&folder, &project, false).unwrap();
        assert_eq!(changed, ["prj.conf", "sysbuild.conf"]);
        let text = fs::read_to_string(&options).unwrap();
        assert!(text.starts_with("CONFIG_FLASH=y\n\n#") && text.contains("CONFIG_MCUMGR=y\n"));
        assert_eq!(text.matches("CONFIG_FLASH=y").count(), 1);
        let sysbuild = fs::read_to_string(folder.join("sysbuild.conf")).unwrap();
        assert!(sysbuild.ends_with("SB_CONFIG_BOOTLOADER_MCUBOOT=y\n"));
        assert!(take_updates(&folder, &project, false).unwrap().is_empty());

        // What somebody switched off on purpose stays, and nothing else changes.
        fs::write(&options, "CONFIG_MCUMGR=n\n").unwrap();
        fs::remove_file(folder.join("sysbuild.conf")).unwrap();
        let refused = take_updates(&folder, &project, false).unwrap_err();
        assert!(refused.contains("CONFIG_MCUMGR off"), "{refused}");
        assert!(!folder.join("sysbuild.conf").exists());

        // Bluetooth only for a program that can be found.
        fs::write(&options, "CONFIG_BT=y\n").unwrap();
        let refused = take_updates(&folder, &project, true).unwrap_err();
        assert!(refused.contains("CONFIG_BT_PERIPHERAL=y"), "{refused}");
        let own = "CONFIG_BT=y\nCONFIG_BT_PERIPHERAL=y\nCONFIG_BT_L2CAP_TX_MTU=247\n";
        fs::write(&options, own).unwrap();
        assert_eq!(ways(&folder), (true, false));
        take_updates(&folder, &project, true).unwrap();
        assert_eq!(ways(&folder), (true, true));
        let text = fs::read_to_string(&options).unwrap();
        assert!(text.starts_with(own) && !text.contains("UART"), "{text}");
        assert_eq!(text.matches("CONFIG_BT_L2CAP_TX_MTU").count(), 1);
        assert!(!text.contains(LARGE_PACKETS));
        // A radio that is shared with Wi-Fi is silent for longer than 0.42 s.
        assert!(text.contains("_PREF_TIMEOUT=400") && text.contains("_CONTROL_TIMEOUT=400"));
        let mut nordic = project.clone();
        nordic.target.board = "nrf52dk/nrf52832".into();
        assert_eq!(take_updates(&folder, &nordic, true).unwrap(), ["prj.conf"]);
        let text = fs::read_to_string(&options).unwrap();
        assert!(text.ends_with(&format!("{LARGE_PACKETS}\n")), "{text}");
    }

    #[test]
    fn tells_the_images_of_a_build() {
        let folder = folder("images");
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("CMakeLists.txt", "find_package(Zephyr)\n");
        let project = Project::default();
        assert_eq!(images(&folder, &project), []);
        write(
            "build/domains.yaml",
            "default: radio\ndomains:\n  - name: radio\n  - name: mcuboot\n  - name: remote\n",
        );
        let app = "CONFIG_BOARD_TARGET=\"nrf5340dk/nrf5340/cpuapp/ns\"\n";
        write(
            "build/radio/zephyr/.config",
            &format!(
                "{app}CONFIG_BOOTLOADER_MCUBOOT=y\nCONFIG_MCUBOOT_IMGTOOL_SIGN_VERSION=\"1.2.0+0\"\n\
                 CONFIG_MCUBOOT_SIGNATURE_KEY_FILE=\"/sdk/mcuboot/root-rsa-2048.pem\"\n"
            ),
        );
        write("build/radio/zephyr/zephyr.signed.bin", "");
        write("build/radio/zephyr/zephyr.signed.hex", "");
        write("build/radio/zephyr/zephyr.hex", "");
        write(
            "build/mcuboot/zephyr/.config",
            "CONFIG_BOARD_TARGET=\"nrf5340dk/nrf5340/cpuapp\"\nCONFIG_MCUBOOT=y\n",
        );
        write(
            "build/remote/zephyr/.config",
            "CONFIG_BOARD_TARGET=\"nrf5340dk/nrf5340/cpunet\"\n",
        );
        let all = images(&folder, &project);
        let about = |one: &Image| (one.name.clone(), one.role, one.needs_own_port);
        assert_eq!(
            all.iter().map(about).collect::<Vec<_>>(),
            [
                ("radio".into(), Role::Program, false),
                ("mcuboot".into(), Role::Bootloader, false),
                ("remote".into(), Role::Other, true),
            ]
        );
        let key = PathBuf::from("/sdk/mcuboot/root-rsa-2048.pem");
        assert_eq!(all[0].signature, Some(Signature::PublicKey(key)));
        assert_eq!(all[0].version, "1.2.0+0");
        assert!(all[0].file.as_ref().unwrap().ends_with("zephyr.signed.hex"));
        assert_eq!((&all[1].signature, &all[1].file), (&None, &None));
        assert_eq!(core("rpi_pico/rp2040/w"), "");
        assert_eq!(
            signature(Some("/app/keys/signing.pem".into())),
            Signature::OwnKey("/app/keys/signing.pem".into())
        );
        assert_eq!(signature(None), Signature::Nothing);
        fs::remove_dir_all(folder).unwrap();
    }

    /// With the lines that Zephyr 4.4.2 wrote for an nRF54L15-DK.
    #[test]
    fn tells_that_nothing_starts_the_second_core() {
        let folder = folder("second-core");
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("CMakeLists.txt", "find_package(Zephyr)\n");
        let list = "default: two\ndomains:\n  - name: two\n  - name: remote\n";
        write("build/domains.yaml", list);
        for (name, core) in [("two", "cpuapp"), ("remote", "cpuflpr")] {
            let config = format!("CONFIG_BOARD_TARGET=\"nrf54l15dk/nrf54l15/{core}\"\n");
            write(&format!("build/{name}/zephyr/.config"), &config);
        }
        let project = Project::default();
        let node = |status: &str| {
            let text = format!(
                "cpuflpr_vpr: vpr@4c000 {{\n\treg = < 0x4c000 0x1000 >;\n\tstatus = \"{status}\"; \
                 /* in nrf54l_05_10_15.dtsi:179 */\n}};\nother {{\n\tstatus = \"disabled\";\n}};\n"
            );
            write("build/two/zephyr/zephyr.dts", &text);
            never_started(&folder, &project)
        };
        assert_eq!(node("disabled").as_deref(), Some("remote"));
        assert_eq!(node("okay"), None);
        // The debug port of the main core reaches its memory.
        assert!(!images(&folder, &project)[1].needs_own_port);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn never_replaces_a_key() {
        let folder = folder("signing-key");
        let settings = folder.join(SETTINGS);
        fs::write(&settings, "SB_CONFIG_BOOTLOADER_MCUBOOT=y").unwrap();
        let project = Project::default();
        assert!(key_kind(&folder, &project).is_err());
        fs::create_dir_all(folder.join("build/zephyr")).unwrap();
        let config = folder.join("build/zephyr/.config");
        fs::write(&config, "SB_CONFIG_SIGNATURE_TYPE=\"ED25519\"\n").unwrap();
        assert_eq!(key_kind(&folder, &project), Ok("ed25519"));
        fs::write(&config, "SB_CONFIG_SIGNATURE_TYPE=\"NONE\"\n").unwrap();
        assert!(key_kind(&folder, &project).is_err());

        let key = check_new_key(&folder, &project).unwrap();
        hide_key(&folder).unwrap();
        hide_key(&folder).unwrap();
        let ignored = fs::read_to_string(folder.join("keys/.gitignore")).unwrap();
        assert_eq!(ignored, "*.pem\n");
        fs::write(key, "secret").unwrap();
        let why = check_new_key(&folder, &project).unwrap_err();
        assert!(why.contains("not replaced"), "{why}");
        use_key(&folder, &project).unwrap();
        let text = fs::read_to_string(&settings).unwrap();
        assert!(text.starts_with("SB_CONFIG_BOOTLOADER_MCUBOOT=y\n\n#"));
        assert!(text.ends_with("KEY_FILE=\"${APP_DIR}/keys/signing.pem\"\n"));
        fs::remove_file(folder.join(KEY)).unwrap();
        let why = check_new_key(&folder, &project).unwrap_err();
        assert!(why.contains("already signs"), "{why}");
        fs::remove_dir_all(folder).unwrap();
    }
}
