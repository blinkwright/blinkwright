//! `.uvprojx` of Keil µVision 5, and `.uvproj` of version 4.

use std::sync::LazyLock;

use regex::Regex;
use roxmltree::Node;

use super::{
    Candidate, Place, Tool, child, exact_chip,
    gcc::{self, Machine, Memory, Region},
    is_library, is_source, left_out, text,
};

pub fn read(place: &Place, root: Node) -> Vec<Candidate> {
    let targets = root
        .descendants()
        .filter(|node| node.has_tag_name("Target") && child(*node, "TargetName").is_some());
    targets.map(|target| candidate(place, target)).collect()
}

fn candidate(place: &Place, target: Node) -> Candidate {
    let device = text(target, "Device").to_owned();
    let folder = text(target, "OutputDirectory");
    let name = text(target, "OutputName");
    let library = text(target, "CreateLib") == "1";
    let program = (!library && !name.is_empty())
        .then(|| place.path(&format!("{folder}/{name}.axf")))
        .flatten();
    let mut notes = Vec::new();
    // The assembler and each file can have others, which only µVision uses.
    let compiler = target.descendants().find(|node| node.has_tag_name("Cads"));
    let controls = compiler.and_then(|node| child(node, "VariousControls"));
    let setting = |name| controls.map_or("", |controls| text(controls, name));
    let includes = place.paths(
        "An include folder",
        setting("IncludePath").split(';'),
        &mut notes,
    );
    let defines = setting("Define")
        .split([',', ' '])
        .filter(|define| !define.is_empty());
    let defines = defines.map(str::to_owned).collect();
    let (sources, others): (Vec<_>, Vec<_>) =
        files(target).into_iter().partition(|path| is_source(path));
    let sources = place.paths("A file", sources, &mut notes);
    let libraries: Vec<_> = others.into_iter().filter(|path| is_library(path)).collect();
    left_out(place, &libraries, &mut notes);
    let more = setting("MiscControls");
    if !more.is_empty() {
        notes.push(format!(
            "Options of Keil's compiler are not converted: {more}"
        ));
    }
    let script = text(target, "ScatterFile");
    if uses_packs(target) {
        notes.push("Files from Keil packs are not in the list of sources.".into());
    }
    let candidate = Candidate {
        tool: Tool::Keil,
        file: place.file.clone(),
        configuration: text(target, "TargetName").to_owned(),
        chip: exact_chip(&device),
        device,
        sources,
        includes,
        defines,
        linker_script: place.path(script),
        program,
        notes,
        flags: None,
        files: None,
    };
    candidate.for_gcc(place.root, memory(place, target), machine(target))
}

fn machine(target: Node) -> Machine {
    let core = CORE.captures(text(target, "Cpu"));
    let core = core.map(|found| found[1].to_lowercase().replace('+', "plus"));
    let unit = match text(target, "RvdsVP") {
        "2" => Some(false),
        "3" => Some(true),
        _ => None,
    };
    let fpu = unit.and_then(|is_double| gcc::fpu(core.as_deref()?, is_double));
    Machine { core, fpu }
}

static CORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?-u)CPUTYPE\("(Cortex-M\d+\+?)"#).unwrap());
/// `IRAM(0x20000000-0x2001FFFF)` or `IRAM(0x20000000,0x20000)`
static BUILT_IN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u)\b(IROM|IRAM2?)\((0[xX][0-9A-Fa-f]+)([-,])(0[xX][0-9A-Fa-f]+)\)").unwrap()
});
/// `RW_IRAM1 0x20000000 0x00018000 {`
static AREA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m-u)^\s*(\w+)\s+(0[xX][0-9A-Fa-f]+)\s+(0[xX][0-9A-Fa-f]+)\s*\{?").unwrap()
});

fn memory(place: &Place, target: Node) -> Result<Memory, String> {
    let from_dialog = text(target, "umfTarg") != "0";
    match place.path(text(target, "ScatterFile")) {
        Some(script) if !from_dialog => scatter(&gcc::read(&place.root.join(&script)))
            .ok_or_else(|| format!("The memory in {script} is not written in plain numbers.")),
        _ => dialog(target)
            .ok_or_else(|| "The project does not tell where its flash and its RAM are.".to_owned()),
    }
}

/// What *Options for Target → Target* shows.
fn dialog(target: Node) -> Option<Memory> {
    let area = |name: &str| -> Option<Region> {
        let node = target.descendants().find(|node| node.has_tag_name(name))?;
        let region = (
            gcc::number(text(node, "StartAddress"))?,
            gcc::number(text(node, "Size"))?,
        );
        (region.1 > 0).then_some(region)
    };
    let is_off = |name| text(target, name) == "0";
    let (first, second) = (area("OCR_RVCT9"), area("OCR_RVCT10"));
    let (ram, ram2) = match is_off("Im1Chk") && !is_off("Im2Chk") && second.is_some() {
        true => (second, first),
        false => (first, second),
    };
    let (flash, flash2) = (area("OCR_RVCT4"), area("OCR_RVCT5"));
    let flash = match is_off("Ir1Chk") && !is_off("Ir2Chk") && flash2.is_some() {
        true => flash2,
        false => flash,
    };
    // Without own numbers, those of the chip count.
    Some(Memory {
        flash: flash.or_else(|| built_in(target, "IROM"))?,
        ram: ram.or_else(|| built_in(target, "IRAM"))?,
        ram2: ram2.or_else(|| built_in(target, "IRAM2")),
        ..Memory::default()
    })
}

fn built_in(target: Node, name: &str) -> Option<Region> {
    let mut all = BUILT_IN.captures_iter(text(target, "Cpu"));
    let found = all.find(|found| &found[1] == name)?;
    let (start, second) = (gcc::number(&found[2])?, gcc::number(&found[4])?);
    let size = match &found[3] {
        "-" => second.checked_sub(start)?.checked_add(1)?,
        _ => second,
    };
    (size > 0).then_some((start, size))
}

/// A scatter file as µVision writes it: the flash first, then each RAM.
fn scatter(text: &str) -> Option<Memory> {
    let areas = AREA.captures_iter(text).map(|found| {
        let region = (gcc::number(&found[2]), gcc::number(&found[3]));
        (found[1].to_uppercase(), region)
    });
    let areas: Vec<_> = areas.collect();
    let flash = areas.iter().find(|(name, _)| name.starts_with("LR"))?.1;
    let mut ram = areas.iter().filter(|(name, _)| name.starts_with("RW"));
    let whole = |(start, size): (Option<u32>, Option<u32>)| Some((start?, size?));
    Some(Memory {
        flash: whole(flash)?,
        ram: whole(ram.next()?.1)?,
        ram2: ram.next().and_then(|(_, region)| whole(*region)),
        ..Memory::default()
    })
}

fn files<'a>(target: Node<'a, '_>) -> Vec<&'a str> {
    let used = |node: &Node| text(*node, "IncludeInBuild") != "0";
    let groups = target
        .descendants()
        .filter(|node| node.has_tag_name("Group"));
    let groups = groups.filter(|group| {
        let option = child(*group, "GroupOption");
        option.is_none_or(|option| used(&option))
    });
    let files = groups.flat_map(|group| group.descendants());
    let files = files.filter(|node| node.has_tag_name("File") && used(node));
    files.map(|file| text(file, "FilePath")).collect()
}

/// Groups such as `::CMSIS` come from packs.
fn uses_packs(target: Node) -> bool {
    let mut names = target
        .descendants()
        .filter(|node| node.has_tag_name("GroupName"));
    names.any(|name| name.text().is_some_and(|name| name.starts_with("::")))
}
