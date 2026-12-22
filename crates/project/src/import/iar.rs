//! `.ewp` of IAR Embedded Workbench for Arm.

use roxmltree::Node;

use super::{Candidate, Place, Tool, child, exact_chip, is_source, keeps_its_build, text};

pub fn read(place: &Place, root: Node) -> Vec<Candidate> {
    let configurations = root.children().filter(|n| n.has_tag_name("configuration"));
    let arm = configurations.filter(|configuration| {
        let toolchain = child(*configuration, "toolchain");
        toolchain.is_some_and(|toolchain| text(toolchain, "name") == "ARM")
    });
    arm.map(|configuration| candidate(place, root, configuration))
        .collect()
}

fn candidate(place: &Place, root: Node, configuration: Node) -> Candidate {
    let name = child(configuration, "name")
        .and_then(|n| n.text())
        .unwrap_or_default();
    let option = |wanted: &str| states(configuration, wanted);
    let first = |wanted: &str| {
        option(wanted)
            .first()
            .copied()
            .unwrap_or_default()
            .to_owned()
    };
    let device = first("OGChipSelectEditMenu");
    let device = device
        .split('\t')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let resolve = |path: &str| {
        let path = path.replace("$PROJ_DIR$\\", "").replace("$PROJ_DIR$/", "");
        path.replace("$PROJ_DIR$", ".")
            .replace("$PROJ_FNAME$", &place.stem())
            .replace("$TARGET_BNAME$", &place.stem())
            .replace("$CONFIG_NAME$", name)
    };
    let library = first("GOutputBinary") == "1";
    let output = first("IlinkOutputFile");
    // IAR really spells it like this.
    let output = match output.is_empty() || output.contains("###Uni") {
        true => format!("{}.out", place.stem()),
        false => resolve(&output),
    };
    let program = place.path(&format!("{}/{output}", resolve(&first("ExePath"))));
    let program = program.filter(|_| !library);
    let mut notes = keeps_its_build(Tool::Iar, program.as_deref());
    let includes: Vec<_> = option("CCIncludePath2").into_iter().map(resolve).collect();
    let includes = includes.iter().map(String::as_str);
    let includes = place.paths("An include folder", includes, &mut notes);
    let files: Vec<_> = files(root, name).into_iter().map(resolve).collect();
    let files = files
        .iter()
        .map(String::as_str)
        .filter(|path| is_source(path));
    let sources = place.paths("A file", files, &mut notes);
    let defines = option("CCDefines")
        .into_iter()
        .filter(|define| !define.is_empty());
    let own_script = first("IlinkIcfOverride") == "1";
    let script = own_script
        .then(|| place.path(&resolve(&first("IlinkIcfFile"))))
        .flatten();
    Candidate {
        tool: Tool::Iar,
        file: place.file.clone(),
        configuration: name.to_owned(),
        chip: exact_chip(&device),
        device,
        sources,
        includes,
        defines: defines.map(str::to_owned).collect(),
        linker_script: script,
        program,
        notes,
        flags: None,
    }
}

/// All values of an option such as `CCDefines`.
fn states<'a>(configuration: Node<'a, '_>, wanted: &str) -> Vec<&'a str> {
    let mut options = configuration
        .descendants()
        .filter(|n| n.has_tag_name("option"));
    let option =
        options.find(|option| child(*option, "name").and_then(|name| name.text()) == Some(wanted));
    let states = option.into_iter().flat_map(|option| option.children());
    let states = states.filter(|node| node.has_tag_name("state"));
    states
        .map(|state| state.text().unwrap_or_default().trim())
        .collect()
}

/// Files, unless they or a group around them are switched off.
fn files<'a>(root: Node<'a, '_>, configuration: &str) -> Vec<&'a str> {
    let off = |node: Node| {
        let excluded = child(node, "excluded");
        excluded.is_some_and(|excluded| {
            let mut names = excluded.children().filter_map(|name| name.text());
            names.any(|name| name.trim() == configuration)
        })
    };
    let files = root.descendants().filter(|node| node.has_tag_name("file"));
    let files = files.filter(|file| !file.ancestors().any(off));
    files
        .filter_map(|file| child(file, "name")?.text())
        .collect()
}
