//! `.uvprojx` of Keil µVision 5.

use roxmltree::Node;

use super::{Candidate, Place, Tool, child, exact_chip, is_source, keeps_its_build, text};

pub fn read(place: &Place, root: Node) -> Vec<Candidate> {
    let targets = root
        .descendants()
        .filter(|node| node.has_tag_name("Target"));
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
    let mut notes = keeps_its_build(Tool::Keil, program.as_deref());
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
    let sources = place.paths("A file", files(target), &mut notes);
    let script = text(target, "ScatterFile");
    if uses_packs(target) {
        notes.push("Files from Keil packs are not in the list of sources.".into());
    }
    Candidate {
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
    }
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
    let paths = files.map(|file| text(file, "FilePath"));
    paths.filter(|path| is_source(path)).collect()
}

/// Groups such as `::CMSIS` come from packs.
fn uses_packs(target: Node) -> bool {
    let mut names = target
        .descendants()
        .filter(|node| node.has_tag_name("GroupName"));
    names.any(|name| name.text().is_some_and(|name| name.starts_with("::")))
}
