//! `.ewp` of IAR Embedded Workbench for Arm.

use std::sync::LazyLock;

use regex::Regex;
use roxmltree::Node;

use super::{
    Candidate, Place, Tool, child, cmake, exact_chip,
    gcc::{self, Machine, Memory},
    is_library, is_source, left_out, text,
};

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
    let mut notes = Vec::new();
    let includes: Vec<_> = option("CCIncludePath2").into_iter().map(resolve).collect();
    let includes = includes.iter().map(String::as_str);
    let includes = place.paths("An include folder", includes, &mut notes);
    let files: Vec<_> = files(root, name).into_iter().map(resolve).collect();
    let files = files.iter().map(String::as_str);
    let (sources, others): (Vec<_>, Vec<_>) = files.partition(|path| is_source(path));
    let sources = place.paths("A file", sources, &mut notes);
    let libraries: Vec<_> = others.into_iter().filter(|path| is_library(path)).collect();
    left_out(place, &libraries, &mut notes);
    let defines = option("CCDefines")
        .into_iter()
        .filter(|define| !define.is_empty());
    let own_script = first("IlinkIcfOverride") == "1";
    let script = own_script
        .then(|| place.path(&resolve(&first("IlinkIcfFile"))))
        .flatten();
    let memory = match &script {
        Some(script) => memory(&gcc::read(&place.root.join(script)))
            .ok_or_else(|| format!("The memory in {script} is not written in plain numbers.")),
        None => {
            Err("The project has no linker file (.icf) of its own, which tells the memory.".into())
        }
    };
    let has_fpu = ["FPU", "FPU2"].iter().any(|name| {
        let value = first(name);
        !value.is_empty() && value != "0"
    });
    let candidate = Candidate {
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
        files: None,
    };
    let core = cmake::core(&candidate.device, None);
    let machine = Machine {
        core: core.map(str::to_owned),
        fpu: core
            .filter(|_| has_fpu)
            .and_then(|core| gcc::fpu(core, false)),
    };
    candidate.for_gcc(place.root, memory, machine)
}

static SYMBOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u)define\s+(?:exported\s+)?symbol\s+__ICFEDIT_(\w+?)__\s*=\s*(\w+)").unwrap()
});

/// The numbers that the editor of IAR writes into a linker file.
fn memory(text: &str) -> Option<Memory> {
    let symbol = |wanted: &str| {
        let mut all = SYMBOL.captures_iter(text);
        gcc::number(&all.find(|found| &found[1] == wanted)?[2])
    };
    let region = |name: &str| {
        let start = symbol(&format!("region_{name}_start"))?;
        let end = symbol(&format!("region_{name}_end"))?;
        Some((start, end.checked_sub(start)?.checked_add(1)?))
    };
    let named = |first: &str, second: &str| region(first).or_else(|| region(second));
    Some(Memory {
        flash: named("ROM", "IROM1").filter(|flash| flash.1 > 1)?,
        ram: named("RAM", "IRAM1").filter(|ram| ram.1 > 1)?,
        ram2: region("CCMRAM").filter(|ram| ram.1 > 1),
        stack: symbol("size_cstack"),
        heap: symbol("size_heap"),
    })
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
