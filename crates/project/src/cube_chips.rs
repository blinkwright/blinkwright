//! The chips for which STM32CubeMX or STM32CubeMX2 can start a project, from
//! the files that both have on this computer.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;

use crate::cubemx::part_number;

const LARGEST: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CubeTool {
    CubeMx,
    CubeMx2,
}

impl CubeTool {
    pub fn name(self) -> &'static str {
        match self {
            Self::CubeMx => "STM32CubeMX",
            Self::CubeMx2 => "STM32CubeMX2",
        }
    }
}

/// One package of a chip, because the pins differ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CubeChip {
    /// The board of ST that carries it, such as `NUCLEO-G071RB`. CubeMX then sets
    /// up its lights, buttons and connections too. Empty for a chip alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub board: String,
    /// The settings of ST for the board.
    #[serde(skip)]
    pub board_file: PathBuf,
    /// Such as `STM32G071RB`, which is what a debug probe needs.
    pub part: String,
    /// The name in CubeMX, such as `STM32G071RBTx`.
    pub reference: String,
    /// Such as `LQFP64`. Empty if it is not known.
    pub package: String,
    pub core: String,
    pub flash_kib: u32,
    pub ram_kib: u32,
    pub tool: CubeTool,
    /// CubeMX asks something in its window, so nobody can do it from outside.
    pub asks: bool,
}

impl CubeChip {
    /// What the user looks for.
    pub fn name(&self) -> &str {
        match self.board.as_str() {
            "" => &self.part,
            board => board,
        }
    }

    /// How ST names the package with the drivers, as in `STM32Cube_FW_G0`.
    pub fn family(&self) -> &str {
        let code = self.part.get(5..).unwrap_or_default();
        let is_one = |names: &[&str]| names.iter().any(|name| code.starts_with(name));
        match code {
            _ if is_one(&["H7R", "H7S"]) => "H7RS",
            _ if is_one(&["WBA", "WB0", "WL3"]) => &code[..3],
            _ => code.get(..2).unwrap_or_default(),
        }
    }

    pub fn hardware(&self) -> String {
        let memory = |kib: u32, name: &str| match kib {
            0 => String::new(),
            _ => format!(" · {kib}K {name}"),
        };
        let (flash, ram) = (memory(self.flash_kib, "flash"), memory(self.ram_kib, "RAM"));
        format!("{}{flash}{ram}", self.core)
    }
}

/// All that are installed here, by name.
pub fn cube_chips() -> Vec<CubeChip> {
    let mut chips = Vec::new();
    if let Some(text) = tools::cube_mx().and_then(|_| read(&tools::cube_database()?)) {
        chips = families(&text);
        let boards = boards(&chips);
        chips.extend(boards);
    }
    if tools::cube_mx2().is_some() {
        let mut second: Vec<CubeChip> = Vec::new();
        let mut known = BTreeSet::new();
        // The newest version of a pack comes first.
        for text in tools::device_packs().iter().filter_map(|pack| about(pack)) {
            let new = self::pack(&text).into_iter();
            second.extend(new.filter(|chip| known.insert(chip.reference.clone())));
        }
        // STM32CubeMX sets up the same board, and needs one name for one thing.
        let mut known: BTreeSet<_> = chips.iter().map(|chip| chip.board.clone()).collect();
        for text in tools::board_packs().iter().filter_map(|pack| about(pack)) {
            let new = boards_of_pack(&text, &second);
            chips.extend(
                new.into_iter()
                    .filter(|one| known.insert(one.board.clone())),
            );
        }
        chips.extend(second);
    }
    chips.sort_by(|a, b| {
        let key = |chip: &'_ CubeChip| {
            (
                chip.board.clone(),
                chip.part.clone(),
                chip.reference.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    chips
}

/// The description in the folder of a pack.
fn about(pack: &Path) -> Option<String> {
    let files = fs::read_dir(pack).ok()?.flatten();
    let mut files = files.map(|entry| entry.path());
    read(&files.find(|path| path.extension().is_some_and(|kind| kind == "pdsc"))?)
}

/// Those whose name has this in it.
pub fn find_cube_chips(search: &str) -> Vec<CubeChip> {
    let search = search.trim().to_ascii_uppercase();
    let mut chips = cube_chips();
    chips.retain(|chip| {
        let is_in = |name: &str| name.to_ascii_uppercase().contains(&search);
        is_in(&chip.reference) || is_in(&chip.board)
    });
    chips
}

/// The chip that the user names, with or without its package, or a board of ST.
pub fn cube_chip(name: &str) -> Result<CubeChip, String> {
    pick(cube_chips(), name)
}

fn pick(chips: Vec<CubeChip>, name: &str) -> Result<CubeChip, String> {
    if chips.is_empty() && !tools::Tool::CubeMx.is_for_this_system() {
        return Err(
            "STM32CubeMX is not available for Linux on Arm. Begin without it, with a starter such \
             as stm32g071rb-hal"
                .into(),
        );
    }
    if chips.is_empty() {
        return Err(
            "Neither STM32CubeMX nor a family of STM32CubeMX2 was found. Install one: \
            https://www.st.com/en/development-tools/stm32cubemx.html, or begin without it, \
            with a starter such as stm32g071rb-hal"
                .into(),
        );
    }
    let is_it = |own: &str| own.eq_ignore_ascii_case(name);
    let mut found: Vec<_> = chips
        .into_iter()
        .filter(|c| match c.board.as_str() {
            "" => is_it(&c.part) || is_it(&c.reference),
            board => is_it(board),
        })
        .collect();
    if let Some(index) = found.iter().position(|chip| is_it(&chip.reference)) {
        return Ok(found.swap_remove(index));
    }
    match found.as_slice() {
        [] => Err(format!(
            "The installed STM32CubeMX does not know {name}. Write a chip such as STM32G071RB, or a \
             board such as NUCLEO-G071RB."
        )),
        [_] => Ok(found.remove(0)),
        several => {
            let names = several
                .iter()
                .map(|c| format!("{} ({})", c.reference, c.package));
            let names: Vec<_> = names.collect();
            Err(format!(
                "{name} has several packages. Name one: {}",
                names.join(", ")
            ))
        }
    }
}

fn read(path: &Path) -> Option<String> {
    let is_small = fs::metadata(path).ok()?.len() <= LARGEST;
    is_small.then(|| fs::read_to_string(path).ok()).flatten()
}

fn parse(text: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        nodes_limit: 2_000_000,
        ..Default::default()
    };
    Document::parse_with_options(text, options).ok()
}

/// The boards of ST in STM32CubeMX, with one of these chips.
fn boards(chips: &[CubeChip]) -> Vec<CubeChip> {
    let database = tools::cube_database();
    // db/mcu/families.xml
    let folder = database.as_deref().and_then(|file| file.ancestors().nth(2));
    let folder = folder.map(|db| db.join("plugins/boardmanager/boards"));
    let files = folder.and_then(|folder| fs::read_dir(folder).ok());
    let mut boards: Vec<CubeChip> = Vec::new();
    for file in files.into_iter().flatten().flatten() {
        // Others are the same board without its peripherals, or with TrustZone.
        let name = file.file_name();
        if !name.to_string_lossy().ends_with("_Board_AllConfig.ioc") {
            continue;
        }
        let new = read(&file.path()).and_then(|text| board(&text, &file.path(), chips));
        boards.extend(new.filter(|new| boards.iter().all(|one| one.board != new.board)));
    }
    boards
}

fn board(settings: &str, file: &Path, chips: &[CubeChip]) -> Option<CubeChip> {
    let mut lines = settings.lines().filter_map(|line| line.split_once('='));
    let mut value = |name: &str| {
        let mut lines = lines.by_ref().filter(|(key, _)| *key == name);
        lines.next().map(|(_, value)| value.trim().to_owned())
    };
    // The lines are in the order of the alphabet.
    let reference = value("Mcu.UserName")?;
    let board = value("board").filter(|name| is_board(name))?;
    let chip = chips.iter().find(|chip| chip.reference == reference)?;
    Some(CubeChip {
        board,
        board_file: file.to_owned(),
        ..chip.clone()
    })
}

/// CubeMX gets this name on its command line too.
fn is_board(name: &str) -> bool {
    let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    !name.is_empty() && !name.starts_with('-') && name.bytes().all(plain)
}

/// The boards in a pack of STM32CubeMX2, if the pack of their chip is there too.
fn boards_of_pack(text: &str, chips: &[CubeChip]) -> Vec<CubeChip> {
    let Some(document) = parse(text) else {
        return Vec::new();
    };
    let boards = document.descendants().filter(|n| n.has_tag_name("board"));
    let known = boards.filter_map(|node| {
        let board = node.attribute("name").filter(|name| is_board(name))?;
        let mut parts = node.children().filter(|n| n.has_tag_name("mountedDevice"));
        let chip = parts.find_map(|part| {
            let name = part.attribute("Dname")?;
            chips.iter().find(|chip| chip.reference == name)
        })?;
        Some(CubeChip {
            board: board.to_owned(),
            ..chip.clone()
        })
    });
    known.collect()
}

/// The database of STM32CubeMX.
fn families(text: &str) -> Vec<CubeChip> {
    let Some(document) = parse(text) else {
        return Vec::new();
    };
    let chips = document.descendants().filter(|n| n.has_tag_name("Mcu"));
    chips.filter_map(chip_of_family).collect()
}

fn chip_of_family(chip: Node) -> Option<CubeChip> {
    let name = |key| chip.attribute(key).filter(|name: &&str| is_plain(name));
    let part = name("RPN")?;
    // The processors for Linux are no microcontrollers.
    if chip.attribute("Visible") == Some("false") || part.starts_with("STM32MP") {
        return None;
    }
    let values = |key: &'static str| {
        let children = chip.children().filter(move |n| n.has_tag_name(key));
        children.filter_map(|n| n.text()).map(str::trim)
    };
    let cores: Vec<_> = values("Core")
        .map(|core| core.trim_start_matches("Arm "))
        .collect();
    let largest = |key| {
        values(key)
            .filter_map(|n| n.parse().ok())
            .max()
            .unwrap_or(0)
    };
    // About TrustZone, or about the memory protection of a Cortex-M7.
    let asks = |core: &&str| ["Cortex-M7", "Cortex-M33", "Cortex-M55"].contains(core);
    Some(CubeChip {
        board: String::new(),
        board_file: PathBuf::new(),
        part: part.to_owned(),
        reference: name("RefName")?.to_owned(),
        package: chip.attribute("PackageName").unwrap_or_default().to_owned(),
        asks: cores.len() > 1 || cores.iter().any(asks),
        core: cores.join(" + "),
        flash_kib: largest("Flash"),
        ram_kib: largest("Ram"),
        tool: CubeTool::CubeMx,
    })
}

/// CubeMX gets the name in a script.
fn is_plain(name: &str) -> bool {
    let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    (8..=40).contains(&name.len()) && name.starts_with("STM32") && name.bytes().all(plain)
}

/// The description of a pack of STM32CubeMX2, in the format of CMSIS. What
/// stands further outside counts for all inside.
fn pack(text: &str) -> Vec<CubeChip> {
    let Some(document) = parse(text) else {
        return Vec::new();
    };
    let variants = document.descendants().filter(|n| n.has_tag_name("variant"));
    variants.filter_map(chip_of_pack).collect()
}

fn chip_of_pack(variant: Node) -> Option<CubeChip> {
    let reference = variant
        .attribute("Dvariant")
        .filter(|name| is_plain(name))?;
    // The same chip, delivered on a reel.
    if reference.ends_with("TR") {
        return None;
    }
    let around = |tag: &'static str| {
        let nodes = variant.ancestors().flat_map(|node| node.children());
        nodes.filter(move |node| node.has_tag_name(tag))
    };
    let core = around("processor").find_map(|node| node.attribute("Dcore"))?;
    let size = |name: &str| {
        let banks = around("memory").filter(|bank| {
            let bank = bank.attribute("name").unwrap_or_default();
            bank.to_ascii_uppercase().contains(name)
        });
        let number = |bank: Node| {
            let digits = bank.attribute("size")?.strip_prefix("0x")?;
            u32::from_str_radix(digits, 16).ok()
        };
        banks.filter_map(number).max().unwrap_or(0) / 1024
    };
    Some(CubeChip {
        board: String::new(),
        board_file: PathBuf::new(),
        part: part_number(reference)?,
        reference: reference.to_owned(),
        package: String::new(),
        core: core.to_owned(),
        flash_kib: size("FLASH"),
        ram_kib: size("RAM"),
        tool: CubeTool::CubeMx2,
        asks: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_chips_of_cubemx() {
        let chips = families(
            r#"<Families><Family>
            <Mcu RefName="STM32G071RBTx" RPN="STM32G071RB" PackageName="LQFP64">
                <Core>Arm Cortex-M0+</Core><Ram>36</Ram><Flash>128</Flash></Mcu>
            <Mcu RefName="STM32G071RBIx" RPN="STM32G071RB" PackageName="UFBGA64" Visible="false"/>
            <Mcu RefName="STM32H745ZITx" RPN="STM32H745ZI" PackageName="LQFP144">
                <Core>Arm Cortex-M7</Core><Core>Arm Cortex-M4</Core></Mcu>
            <Mcu RefName="STM32MP157FADx" RPN="STM32MP157F"><Core>Arm Cortex-A7</Core></Mcu>
            <Mcu RefName="STM32 bad&#10;exit" RPN="STM32G071RB"/>
            </Family></Families>"#,
        );
        let names: Vec<_> = chips
            .iter()
            .map(|c| (c.reference.as_str(), c.asks))
            .collect();
        assert_eq!(names, [("STM32G071RBTx", false), ("STM32H745ZITx", true)]);
        assert_eq!(chips[0].hardware(), "Cortex-M0+ · 128K flash · 36K RAM");
        assert_eq!(chips[1].hardware(), "Cortex-M7 + Cortex-M4");
        assert_eq!((chips[0].family(), chips[1].family()), ("G0", "H7"));
        let find = |name: &str| pick(chips.clone(), name).map(|chip| chip.reference);
        assert_eq!(find("stm32g071rb").as_deref(), Ok("STM32G071RBTx"));
        assert!(find("STM32G071").unwrap_err().contains("does not know"));
        let mut both = chips.clone();
        both.push(CubeChip {
            reference: "STM32G071RBIx".into(),
            ..chips[0].clone()
        });
        let several = pick(both.clone(), "STM32G071RB").unwrap_err();
        assert!(several.contains("STM32G071RBIx"), "{several}");
        assert_eq!(
            pick(both, "STM32G071RBIx").unwrap().reference,
            "STM32G071RBIx"
        );
        let nothing = pick(Vec::new(), "STM32G071RB").unwrap_err();
        let has_cubemx = tools::Tool::CubeMx.is_for_this_system();
        assert_eq!(nothing.contains("Install"), has_cubemx, "{nothing}");
        assert!(families("no xml").is_empty());

        let ioc = "Mcu.UserName=STM32G071RBTx\nPA5.GPIO_Label=LED_GREEN\nboard=NUCLEO-G071RB\n";
        let file = Path::new("a_Board_AllConfig.ioc");
        let nucleo = board(ioc, file, &chips).unwrap();
        assert_eq!(
            (nucleo.name(), nucleo.part.as_str()),
            ("NUCLEO-G071RB", "STM32G071RB")
        );
        assert!(board(&ioc.replace("NUCLEO", "a b"), file, &chips).is_none());
        assert!(board("Mcu.UserName=STM32G071RBTx\n", file, &chips).is_none());
        // The board does not stand in the way of its chip.
        let all = vec![chips[0].clone(), nucleo];
        assert_eq!(pick(all.clone(), "STM32G071RB").unwrap().board, "");
        assert_eq!(pick(all, "nucleo-g071rb").unwrap().board, "NUCLEO-G071RB");
    }

    #[test]
    fn reads_the_chips_of_a_pack() {
        let chips = pack(
            r#"<package><devices><family Dfamily="STM32C5"><subFamily>
            <processor Dcore="Cortex-M33"/><memory name="SRAM" size="0x10000"/>
            <device Dname="STM32C531CB"><memory name="FLASH" size="0x20000"/>
                <variant Dvariant="STM32C531CBT6"/><variant Dvariant="STM32C531CBT6TR"/>
            </device></subFamily></family></devices></package>"#,
        );
        assert_eq!(chips.len(), 1);
        assert_eq!(
            (chips[0].part.as_str(), chips[0].tool),
            ("STM32C531CB", CubeTool::CubeMx2)
        );
        assert_eq!(chips[0].hardware(), "Cortex-M33 · 128K flash · 64K RAM");

        let nucleo = |name: &str, chip: &str| {
            let text = format!(
                r#"<package><boards><board name="{name}"><mountedDevice Dname="{chip}"/>
                </board></boards></package>"#
            );
            boards_of_pack(&text, &chips)
        };
        let boards = nucleo("NUCLEO-C531CB", "STM32C531CBT6");
        assert_eq!(boards.len(), 1);
        assert_eq!(boards[0].name(), "NUCLEO-C531CB");
        assert_eq!(boards[0].reference, "STM32C531CBT6");
        // Without its family, CubeMX2 would have to download it.
        assert!(nucleo("NUCLEO-G071RB", "STM32G071RBT6").is_empty());
        assert!(nucleo("--port", "STM32C531CBT6").is_empty());
    }
}
