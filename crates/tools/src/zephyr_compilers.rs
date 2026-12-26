//! Zephyr's own compilers for Arm and RISC-V. Some chips have a small RISC-V
//! core beside an Arm one, and one build then needs both.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Tool, find, output_folder, platforms,
    sources::{Part, SEVEN_ZIP, Sources},
    workspaces,
};

/// The file that shows that it is there.
pub(crate) const START: &str = "sdk_version";
const FOLDER: &str = "zephyr-compilers-1.0.1";
const RELEASE: &str = "https://github.com/zephyrproject-rtos/sdk-ng/releases/tag/v1.0.1";

macro_rules! part {
    ($file:literal, $size:literal, $sha256:literal, $to:literal) => {
        part!($file, ".tar.xz", $size, $sha256, $to)
    };
    ($file:literal, $end:literal, $size:literal, $sha256:literal, $to:literal) => {
        Part {
            url: concat!(
                "https://github.com/zephyrproject-rtos/sdk-ng/releases/download/v1.0.1/",
                $file,
                $end
            ),
            size: $size,
            sha256: $sha256,
            from: "",
            to: $to,
        }
    };
}

const MAC: [Part; 3] = [
    part!(
        "zephyr-sdk-1.0.1_macos-aarch64_minimal",
        87_942_056,
        "867063901f39528a6175a80ebc20367bd6cb440593e7e2650eda30392f1f6b65",
        ""
    ),
    part!(
        "toolchain_gnu_macos-aarch64_arm-zephyr-eabi",
        89_958_448,
        "4008edb5d4840cd994aedd7f1309bfb63e7243729d57839ebf1cc83c1f17c886",
        "gnu/arm-zephyr-eabi"
    ),
    part!(
        "toolchain_gnu_macos-aarch64_riscv64-zephyr-elf",
        138_915_616,
        "bc9026ee24c34d79f89bb9f1eb7f86a60232ed8eb1b85d301178482f6544cee7",
        "gnu/riscv64-zephyr-elf"
    ),
];

const LINUX: [Part; 3] = [
    part!(
        "zephyr-sdk-1.0.1_linux-x86_64_minimal",
        70_650_944,
        "ca9bc0ff66fafca1dac9d592a36d953cf16d096a9d09b1c0357f021cf9f6a7eb",
        ""
    ),
    part!(
        "toolchain_gnu_linux-x86_64_arm-zephyr-eabi",
        101_752_776,
        "21b85981cb5a1818d9bc53d82af80f208946ec038b982ff1907287572ed3a634",
        "gnu/arm-zephyr-eabi"
    ),
    part!(
        "toolchain_gnu_linux-x86_64_riscv64-zephyr-elf",
        151_708_908,
        "01750834c471fbdb335c1b8b8aee17010a1968938957db85640c366235771a38",
        "gnu/riscv64-zephyr-elf"
    ),
];

const LINUX_ON_ARM: [Part; 3] = [
    part!(
        "zephyr-sdk-1.0.1_linux-aarch64_minimal",
        65_089_928,
        "d79c5bfc68e679488659bea289a4026e52a64f03338875c8c9c850fff13cee30",
        ""
    ),
    part!(
        "toolchain_gnu_linux-aarch64_arm-zephyr-eabi",
        97_253_908,
        "b9805b691f2f0a8926c92694cae378d05ba07b76abca745e216fcc52753cc4d6",
        "gnu/arm-zephyr-eabi"
    ),
    part!(
        "toolchain_gnu_linux-aarch64_riscv64-zephyr-elf",
        136_499_184,
        "7000feff1cdcf872b88bb987696035aab0807b566e9a9842881438187df6e848",
        "gnu/riscv64-zephyr-elf"
    ),
];

/// Each archive brings a folder of its own. That of the first one is the SDK,
/// so the others go into it.
const WINDOWS: [Part; 4] = [
    UNPACKER,
    part!(
        "zephyr-sdk-1.0.1_windows-x86_64_minimal",
        ".7z",
        104_319_274,
        "17a557e7c6cea5e5c589508fe45a3f26aca4fa2c6153fe3e7b03aeb4b93fea4b",
        ""
    ),
    part!(
        "toolchain_gnu_windows-x86_64_arm-zephyr-eabi",
        ".7z",
        79_217_349,
        "d08df2e83378dc8d28d0c67ab72d021ca633344b7a2bc053ababf9b8e677aa8d",
        "zephyr-sdk-1.0.1/gnu"
    ),
    part!(
        "toolchain_gnu_windows-x86_64_riscv64-zephyr-elf",
        ".7z",
        130_298_572,
        "8d816b4452c4e6e08630f7e9837a6cca7d80ec88584e26997f63a4442831003a",
        "zephyr-sdk-1.0.1/gnu"
    ),
];

/// The `tar` of Windows fails at two files with Cyrillic names.
const UNPACKER: Part = Part {
    url: platforms::UNPACKER_URL,
    size: platforms::UNPACKER_SIZE,
    sha256: platforms::UNPACKER_SHA256,
    from: "",
    to: SEVEN_ZIP,
};

/// None for Macs with Intel processors, which the project does not support any
/// more.
pub(crate) fn sources(os: &str, arch: &str) -> Option<Sources> {
    let parts: &'static [Part] = match (os, arch) {
        ("macos", "aarch64") => &MAC,
        ("linux", "x86_64") => &LINUX,
        ("linux", "aarch64") => &LINUX_ON_ARM,
        ("windows", "x86_64") => &WINDOWS,
        _ => return None,
    };
    Some(Sources {
        folder: FOLDER,
        release: RELEASE,
        programs: "",
        parts,
    })
}

/// Blinkwright's package, if this Zephyr can use it.
pub(crate) fn own(workspace: &Path) -> Option<PathBuf> {
    let folder = find(Tool::ZephyrCompilers, None)?.parent()?.to_owned();
    fits(workspace).then_some(folder)
}

/// Older versions of Zephyr do not take a compiler of version 1.
pub fn fits(workspace: &Path) -> bool {
    let wanted = fs::read_to_string(workspace.join("zephyr/SDK_VERSION")).unwrap_or_default();
    wanted.trim().starts_with("1.")
}

/// Whether some program of this project runs on a RISC-V core: its last build
/// had one, or its files name one of Nordic's small cores.
pub fn needs_riscv(folder: &Path) -> bool {
    was_built(&output_folder(folder)) || names_small_core(folder)
}

fn was_built(build: &Path) -> bool {
    let images = crate::children(build, "").into_iter();
    let mut configs = images
        .chain([build.to_owned()])
        .map(|image| image.join("zephyr/.config"));
    configs.any(|config| {
        let text = fs::read_to_string(config).unwrap_or_default();
        text.lines().any(|line| line == "CONFIG_RISCV=y")
    })
}

fn names_small_core(folder: &Path) -> bool {
    const CORES: [&str; 4] = ["cpuflpr", "cpuppr", "nordic-flpr", "nordic-ppr"];
    let project = fs::read_to_string(folder.join("blinkwright.toml")).unwrap_or_default();
    let has_core = |text: &str| {
        let lines = text.lines().map(str::trim_start);
        let mut lines = lines.filter(|line| !line.starts_with('#'));
        lines.any(|line| CORES.iter().any(|core| line.contains(core)))
    };
    // The files of a sample can name the cores of many chips.
    let has_chip = ["nrf54", "nrf71"].iter().any(|chip| project.contains(chip));
    let files = ["sysbuild.cmake", "sysbuild.conf", "Kconfig.sysbuild"];
    let mut files = files.iter().map(|name| folder.join(name));
    has_core(&project)
        || has_chip && files.any(|file| has_core(&fs::read_to_string(file).unwrap_or_default()))
}

/// Whether a board is one of these small cores, such as
/// `nrf54l15dk/nrf54l15/cpuflpr`.
pub fn is_small_core(board: &str) -> bool {
    board
        .split('/')
        .any(|part| ["cpuflpr", "cpuppr"].contains(&part))
}

pub(crate) fn version(path: &Path) -> Option<String> {
    let folder = path.parent()?.file_name().and_then(OsStr::to_str)?;
    let text = fs::read_to_string(path).ok();
    let own = folder.rsplit_once('-').map(|(_, version)| version.into());
    text.map(|text| text.trim().to_owned()).or(own)
}

/// Whether this Zephyr can be given the compilers for a RISC-V core.
pub fn can_have_riscv(folder: &Path) -> bool {
    workspaces::zephyr_workspace(folder).is_some_and(|workspace| own(&workspace).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_can_unpack_its_archives() {
        let parts = sources("windows", "x86_64").unwrap().parts;
        assert_eq!(parts[0].to, SEVEN_ZIP);
        assert!(parts[1..].iter().all(|part| part.url.ends_with(".7z")));
        assert_eq!(sources("macos", "x86_64"), None);
    }

    #[test]
    fn knows_which_projects_need_riscv() {
        let root = std::env::temp_dir().join(format!("blinkwright-riscv-{}", std::process::id()));
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "Kconfig.sysbuild",
            "default \"$(BOARD)/nrf54l15/cpuflpr\"\n",
        );
        write("blinkwright.toml", "[target]\nboard = \"nrf5340dk\"\n");
        assert!(!needs_riscv(&root));
        write(
            "blinkwright.toml",
            "[target]\nboard = \"nrf54l15dk/nrf54l15/cpuapp\"\n",
        );
        assert!(needs_riscv(&root));
        write("Kconfig.sysbuild", "# cpuflpr\n");
        assert!(!needs_riscv(&root));
        write("build/remote/zephyr/.config", "CONFIG_RISCV=y\n");
        assert!(needs_riscv(&root));
        write("zephyr/SDK_VERSION", "1.0.1\n");
        assert!(fits(&root));
        write("zephyr/SDK_VERSION", "0.17.0\n");
        assert!(!fits(&root));
        assert!(is_small_core("nrf54l15dk/nrf54l15/cpuflpr"));
        assert!(!is_small_core("nrf54l15dk/nrf54l15/cpuapp"));
        fs::remove_dir_all(root).unwrap();
    }
}
