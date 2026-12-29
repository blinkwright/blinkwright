//! The boards that an installed Zephyr describes. Only its files are read, as
//! text: `west` needs some seconds for the same list.

use std::{
    cell::LazyCell,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    thread,
};

use serde::Serialize;

use crate::{Kept, at_once, family, maker, read_sdk_metadata};

const MOST_FOLDERS: usize = 4096;
const MOST_FILES: usize = 64;
/// A shorter name would fit chips that have nothing to do with it.
const SHORTEST_CHIP: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ZephyrBoard {
    /// What `west build -b` takes, such as `nrf52840dk/nrf52840`.
    pub id: String,
    /// Such as `nRF52840 DK`.
    pub name: String,
    /// Such as `nrf52840`.
    pub soc: String,
    /// Who makes the chip. The board can come from somebody else.
    pub manufacturer: String,
    /// The folder of Zephyr in which the board lies, such as `adafruit`.
    pub vendor: String,
    pub family: String,
    pub flash_kib: u32,
    pub ram_kib: u32,
    pub architecture: String,
    /// The board names a light, so a program can let it blink.
    pub has_led: bool,
    /// No installed Zephyr has it, but one that Blinkwright installs does.
    pub to_install: bool,
    /// Where its files lie.
    #[serde(skip)]
    pub folder: PathBuf,
}

impl ZephyrBoard {
    /// The board carries this chip, which a probe calls `nRF52840_xxAA`.
    pub fn has_chip(&self, chip: &str) -> bool {
        // `stm32f407xx` stands for all packages and sizes.
        let soc = self.soc.trim_end_matches('x');
        let rest = chip.get(..soc.len()).zip(chip.get(soc.len()..));
        let Some((start, rest)) = rest.filter(|_| soc.len() >= SHORTEST_CHIP) else {
            return false;
        };
        start.eq_ignore_ascii_case(soc) && !rest.starts_with('-')
    }

    pub fn hardware(&self) -> String {
        let memory = |kib: u32, name: &str| match kib {
            0 => String::new(),
            _ => format!(" · {kib}K {name}"),
        };
        let (flash, ram) = (memory(self.flash_kib, "flash"), memory(self.ram_kib, "RAM"));
        format!("{}{flash}{ram}", self.name)
    }
}

/// Counts the boards with a chip as [`ZephyrBoard::has_chip`] does, but quickly
/// for the many thousand chips that a probe knows.
pub struct Carriers(HashMap<String, usize>);

impl Carriers {
    pub fn of(boards: &[ZephyrBoard]) -> Self {
        let mut count = HashMap::new();
        for board in boards {
            let soc = board.soc.trim_end_matches('x').to_ascii_lowercase();
            *count.entry(soc).or_default() += 1;
        }
        Self(count)
    }

    pub fn count(&self, chip: &str) -> usize {
        let chip = chip.to_ascii_lowercase();
        let starts = (SHORTEST_CHIP..=chip.len()).filter_map(|end| chip.split_at_checked(end));
        let starts = starts.filter(|(_, rest)| !rest.starts_with('-'));
        starts.filter_map(|(soc, _)| self.0.get(soc)).sum()
    }
}

/// What `board.yml` tells about one board.
#[derive(Default)]
struct Description {
    id: String,
    name: String,
    socs: Vec<String>,
}

/// Reads them the first time, and again after the SDK has changed.
pub fn zephyr_boards(workspace: &Path) -> Vec<ZephyrBoard> {
    static KEPT: Kept<Vec<ZephyrBoard>> = Kept::new();
    KEPT.get(workspace, || read_boards(workspace))
}

fn read_boards(workspace: &Path) -> Vec<ZephyrBoard> {
    let (makers, folders) = thread::scope(|scope| {
        let makers = scope.spawn(|| chip_makers(workspace));
        let groups = ["zephyr/boards", "nrf/boards"].map(|name| children(&workspace.join(name)));
        let mut folders = at_once(&groups.concat(), |group| children(group)).concat();
        folders.truncate(MOST_FOLDERS);
        (makers.join().unwrap_or_default(), folders)
    });
    let boards = at_once(&folders, |folder| {
        let vendor = folder.parent().and_then(Path::file_name);
        let vendor = vendor.unwrap_or_default().to_string_lossy();
        let mut boards = in_folder(folder, &makers);
        for board in &mut boards {
            board.vendor = vendor.to_string();
        }
        boards
    });
    let mut boards = boards.concat();
    boards.sort_by(|a, b| a.id.cmp(&b.id));
    boards.dedup_by(|a, b| a.id == b.id);
    boards
}

/// Whether this installation can build for a board.
pub fn zephyr_has_board(workspace: &Path, id: &str) -> bool {
    zephyr_boards(workspace).iter().any(|board| board.id == id)
}

/// The boards that a project brings itself, in `boards/`.
pub fn own_boards(project: &Path, workspace: &Path) -> Vec<ZephyrBoard> {
    let mut folders = children(&project.join("boards"));
    // VS Code sorts them by manufacturer.
    let inner: Vec<_> = folders.iter().flat_map(|folder| children(folder)).collect();
    folders.extend(inner);
    folders.retain(|folder| folder.join("board.yml").is_file());
    if folders.is_empty() {
        return Vec::new();
    }
    let makers = chip_makers(workspace);
    let boards = folders.iter().flat_map(|folder| in_folder(folder, &makers));
    let mut boards: Vec<_> = boards.collect();
    boards.sort_by(|a, b| a.id.cmp(&b.id));
    boards
}

fn children(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    folders.map(|entry| entry.path()).collect()
}

fn in_folder(folder: &Path, makers: &HashMap<String, String>) -> Vec<ZephyrBoard> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let files: Vec<_> = entries.map(|e| e.path()).take(MOST_FILES).collect();
    let has = |file: &Path, kinds: &[&str]| {
        let kind = file.extension().and_then(|kind| kind.to_str());
        kind.is_some_and(|kind| kinds.contains(&kind))
    };
    if !files.iter().any(|file| has(file, &["yaml", "yml"])) {
        return Vec::new();
    }
    let described = read_sdk_metadata(&folder.join("board.yml"));
    let described = described
        .map(|text| descriptions(&text))
        .unwrap_or_default();
    let mut boards: Vec<_> = files
        .iter()
        .filter(|file| has(file, &["yaml", "yml"]))
        .filter_map(|file| board(&read_sdk_metadata(file)?, &described, makers))
        .collect();
    let any_led = LazyCell::new(|| {
        let mut sources = files.iter().filter(|file| has(file, &["dts", "dtsi"]));
        sources.any(|file| names_light(file, folder, 0))
    });
    for board in &mut boards {
        // Of a Pico, the variant W has no light at a pin.
        let own = folder.join(board.id.replace('/', "_") + ".dts");
        board.has_led = match files.contains(&own) || own.is_file() {
            true => names_light(&own, folder, 0),
            false => *any_led,
        };
        board.folder = folder.to_owned();
    }
    boards
}

/// Boards of one family share files, which often lie in the folder beside theirs.
fn names_light(file: &Path, folder: &Path, depth: usize) -> bool {
    let Some(text) = read_sdk_metadata(file) else {
        return false;
    };
    if text.contains("led0 = ") {
        return true;
    }
    let lines = text.lines().map(str::trim_start);
    let mut names = lines.filter_map(|line| line.strip_prefix("#include \"")?.split('"').next());
    depth < 4 && names.any(|name| names_light(&folder.join(name), folder, depth + 1))
}

/// A file that describes one variant for Zephyr's own tests.
fn board(
    text: &str,
    described: &[Description],
    makers: &HashMap<String, String>,
) -> Option<ZephyrBoard> {
    let value = |key: &str| {
        let mut lines = text.lines().filter_map(|line| line.strip_prefix(key));
        let value = lines.next()?.strip_prefix(':')?.trim();
        lines.next().is_none().then_some(value)
    };
    let id = value("identifier")?;
    let plain = |c: u8| c.is_ascii_alphanumeric() || b"_-./@".contains(&c);
    let architecture = value("arch").unwrap_or_default();
    // Others are programs for a computer, or for larger processors.
    let is_known = ["arm", "riscv", "xtensa", ""].contains(&architecture);
    if id.is_empty()
        || id.len() > 128
        || !id.bytes().all(plain)
        || id.split(['/', '@']).any(|part| part.starts_with('.'))
        || !is_known
        || value("type").is_some_and(|kind| kind != "mcu")
    {
        return None;
    }
    let mut parts = id.split('/');
    let own = parts.next()?.split('@').next()?;
    let described = described.iter().find(|board| board.id == own);
    let soc = parts.next().filter(|soc| !soc.is_empty());
    let soc = soc.or_else(|| Some(described?.socs.first()?.as_str()));
    let soc = soc.unwrap_or_default().to_owned();
    let number = |key| value(key).and_then(|n| n.parse().ok()).unwrap_or(0);
    let name = described.map(|board| board.name.as_str());
    Some(ZephyrBoard {
        id: id.into(),
        name: name.filter(|name| !name.is_empty()).unwrap_or(own).into(),
        manufacturer: match makers.get(&soc) {
            Some(maker) => maker.clone(),
            None => crate::maker_of(&soc).unwrap_or("Other").into(),
        },
        family: family(&soc),
        soc,
        flash_kib: number("flash"),
        ram_kib: number("ram"),
        architecture: architecture.into(),
        has_led: false,
        to_install: false,
        vendor: String::new(),
        folder: PathBuf::new(),
    })
}

/// One board, or several as a list. How far a line is indented tells what its
/// name means: a board, a chip, or a variant of it.
fn descriptions(text: &str) -> Vec<Description> {
    let mut boards: Vec<Description> = Vec::new();
    let mut board_depth = None;
    let mut soc_depth = None;
    let mut in_socs = false;
    for line in text.lines() {
        let content = line.trim_start_matches([' ', '-']);
        let depth = line.len() - content.len();
        let Some((key, value)) = content.split_once(':') else {
            continue;
        };
        let value = value.split(" #").next().unwrap_or_default();
        let value = value.trim().trim_matches(['"', '\'']);
        if depth == 0 {
            in_socs = false;
            board_depth = None;
            soc_depth = None;
            continue;
        }
        if board_depth.is_none() && key == "name" {
            board_depth = Some(depth);
        }
        if board_depth == Some(depth) {
            in_socs = key == "socs";
            soc_depth = None;
            match (key, boards.last_mut()) {
                ("name", _) => boards.push(Description {
                    id: value.into(),
                    ..Description::default()
                }),
                ("full_name", Some(board)) => board.name = value.into(),
                _ => {}
            }
        } else if in_socs
            && key == "name"
            && *soc_depth.get_or_insert(depth) == depth
            && let Some(board) = boards.last_mut()
        {
            board.socs.push(value.into());
        }
    }
    boards
}

/// Zephyr sorts its descriptions of chips by manufacturer.
fn chip_makers(workspace: &Path) -> HashMap<String, String> {
    let zephyr = workspace.join("zephyr");
    let names = fs::read_to_string(zephyr.join("dts/bindings/vendor-prefixes.txt"));
    let names = names.unwrap_or_default();
    let long_name = |short: &str| {
        let mut lines = names.lines().filter_map(|line| line.split_once('\t'));
        lines.find(|(own, _)| *own == short).map(|(_, long)| long)
    };
    let of_one = |folder: &PathBuf| {
        let short = folder.file_name().unwrap_or_default().to_string_lossy();
        let mut name = maker(&short);
        if name == short {
            name = maker(long_name(&short).unwrap_or(&short));
        }
        let mut makers = Vec::new();
        for file in descriptions_of_chips(folder, 3) {
            let text = read_sdk_metadata(&file).unwrap_or_default();
            let lines = text.lines().map(str::trim);
            let socs = lines.filter_map(|line| line.strip_prefix("- name:"));
            makers.extend(socs.map(|soc| (soc.trim().to_owned(), name.clone())));
        }
        makers
    };
    let makers = at_once(&children(&zephyr.join("soc")), of_one);
    makers.into_iter().flatten().collect()
}

fn descriptions_of_chips(folder: &Path, depth: u32) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && depth > 0 {
            files.extend(descriptions_of_chips(&entry.path(), depth - 1));
        } else if !is_folder && entry.file_name() == "soc.yml" {
            files.push(entry.path());
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_boards_as_each_of_them_says() {
        let boards: Vec<_> = crate::known_boards()
            .iter()
            .map(|one| one.board.clone())
            .collect();
        let carriers = Carriers::of(&boards);
        let own = boards.iter().map(|board| board.soc.clone());
        let others = [
            "nRF52840_xxAA",
            "nRF5340_xxAA_APP",
            "STM32F407VG",
            "stm32h745zi_m4",
            "ESP32-C6",
            "ESP32",
            "RP2350A_M33_0",
            "LPC1768",
            "nRF5",
            "",
            "µC-nrf52840",
            "nrf52840µ",
        ];
        let mut most = 0;
        for chip in own.chain(others.map(str::to_owned)) {
            let count = boards.iter().filter(|board| board.has_chip(&chip)).count();
            assert_eq!(carriers.count(&chip), count, "{chip}");
            most = most.max(count);
        }
        assert!(most > 20);
    }

    #[test]
    fn reads_boards_with_their_chip_and_its_manufacturer() {
        let root = std::env::temp_dir().join(format!("blinkwright-boards-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let path = root.join("zephyr").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "soc/nordic/soc.yml",
            "family:\n  - name: nrf\n    series:\n      - name: nrf53\n        socs:\n          - name: nrf5340\n            cpuclusters:\n              - name: cpuapp\n",
        );
        write(
            "soc/ti/simplelink/soc.yml",
            "family:\n- name: ti\n  socs:\n  - name: cc2652\n",
        );
        write(
            "boards/nordic/dk/board.yml",
            "board:\n  name: dk\n  full_name: nRF5340 DK\n  vendor: nordic\n  socs:\n    - name: nrf5340\n      variants:\n        - name: ns\n",
        );
        let app =
            "identifier: dk/nrf5340/cpuapp\nname: x\ntype: mcu\narch: arm\nram: 448\nflash: 1024\n";
        write("boards/nordic/dk/dk_cpuapp.yaml", app);
        write("boards/nordic/dk/dk.dts", "aliases { led0 = &led; };");
        write(
            "boards/acme/two/board.yml",
            "boards:\n\n  - name: one\n    full_name: \"First\"\n    socs:\n      - name: cc2652\n  - name: two\n    full_name: Second\n    socs:\n      - name: nrf52840\n",
        );
        write("boards/acme/two/one.yaml", "identifier: one\narch: arm\n");
        write(
            "boards/acme/two/two.yaml",
            "identifier: two@2/nrf52840\narch: arm\n",
        );
        for (name, text) in [
            ("a", "identifier: ../bad/nrf52840\n"),
            ("b", "identifier: dk/nrf52840;echo\n"),
            ("c", "identifier: a/b\nidentifier: c/d\n"),
            ("d", "identifier: pc/x86\narch: x86\n"),
            ("e", "identifier: q/m3\narch: arm\ntype: qemu\n"),
        ] {
            write(&format!("boards/acme/two/{name}.yaml"), text);
        }
        write(
            "boards/acme/three/three.yaml",
            "identifier: three/nrf52840\narch: arm\n",
        );
        write(
            "boards/acme/three/three_w.yaml",
            "identifier: three/nrf52840/w\narch: arm\n",
        );
        write(
            "boards/acme/three/three_nrf52840.dts",
            "#include \"../common/light.dtsi\"\n",
        );
        write("boards/acme/three/three_nrf52840_w.dts", "/dts-v1/;\n");
        write("boards/acme/common/light.dtsi", "aliases { led0 = &led; };");
        let mut boards = zephyr_boards(&root);
        let lights = boards.iter().filter(|board| board.id.starts_with("three"));
        let lights: Vec<_> = lights.map(|board| board.has_led).collect();
        assert_eq!(
            lights,
            [true, false],
            "a shared file names the light of one"
        );
        boards.retain(|board| !board.id.starts_with("three"));
        let short: Vec<_> = boards
            .iter()
            .map(|b| (&*b.id, &*b.name, &*b.manufacturer, &*b.family, b.has_led))
            .collect();
        assert_eq!(
            short,
            [
                (
                    "dk/nrf5340/cpuapp",
                    "nRF5340 DK",
                    "Nordic Semiconductor",
                    "nRF53",
                    true
                ),
                ("one", "First", "Texas Instruments", "CC26", false),
                (
                    "two@2/nrf52840",
                    "Second",
                    "Nordic Semiconductor",
                    "nRF52",
                    false
                ),
            ]
        );
        assert!(boards[0].has_chip("nRF5340_xxAA_APP") && !boards[0].has_chip("nRF52840_xxAA"));
        assert_eq!(boards[1].vendor, "acme");
        assert_eq!(boards[0].hardware(), "nRF5340 DK · 1024K flash · 448K RAM");
        fs::remove_dir_all(root).unwrap();
    }
}
