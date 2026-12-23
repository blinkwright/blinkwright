//! `.cproject` of STM32CubeIDE, with the files that `.project` links.

use std::{fs, path::Path};

use roxmltree::{Document, Node};

use super::{Candidate, Place, Tool, cmake::Flags, exact_chip, is_source, join, text};

const VENDOR: &str = "com.st.stm32cube.ide.mcu";
/// Options that change nothing in the build, or that Blinkwright does itself.
const WITHOUT_EFFECT: [&str; 14] = [
    "target_mcu",
    "target_cpuid",
    "target_coreid",
    "target_board",
    "toolchain",
    "defaults",
    "cpuclock",
    "converthex",
    "convertbinary",
    "convertverilog",
    "convertsrec",
    "convertsymbolsrec",
    "showsize",
    "generatelist",
];
const MOST_FILES: usize = 20_000;

pub fn read(place: &Place, root: Node) -> Vec<Candidate> {
    let configurations = root.descendants().filter(|node| {
        let parent = node.attribute("parent").or(node.attribute("id"));
        node.has_tag_name("configuration") && parent.is_some_and(|name| name.starts_with(VENDOR))
    });
    let shared = Shared::read(place);
    let candidates = configurations.map(|node| candidate(place, &shared, node));
    candidates.collect()
}

/// What `.project` says for all configurations.
struct Shared {
    name: String,
    /// Names in the project, and where the files really are.
    links: Vec<(String, String)>,
    notes: Vec<String>,
}

impl Shared {
    fn read(place: &Place) -> Self {
        let mut shared = Self {
            name: String::new(),
            links: Vec::new(),
            notes: Vec::new(),
        };
        let path = place.root.join(&place.base).join(".project");
        let Ok(content) = super::read(&path) else {
            return shared;
        };
        let Ok(document) = Document::parse(&content) else {
            return shared;
        };
        let root = document.root_element();
        text(root, "name").clone_into(&mut shared.name);
        for link in root.descendants().filter(|node| node.has_tag_name("link")) {
            let place_of = match text(link, "locationURI") {
                "" => text(link, "location"),
                uri => uri,
            };
            let name = text(link, "name").to_owned();
            // Virtual folders only group files.
            if place_of.is_empty() || place_of.starts_with("virtual:") {
                continue;
            }
            match location(place_of).and_then(|path| place.path(&path)) {
                Some(path) => shared.links.push((name, path)),
                None => shared.notes.push(format!(
                    "A linked file outside of the project is left out: {name}"
                )),
            }
        }
        shared
    }
}

/// `PARENT-2-PROJECT_LOC/Core` is `../../Core`.
fn location(uri: &str) -> Option<String> {
    let (variable, rest) = uri.split_once('/').unwrap_or((uri, ""));
    if variable == "PROJECT_LOC" {
        return Some(format!("./{rest}"));
    }
    let up = variable
        .strip_prefix("PARENT-")?
        .strip_suffix("-PROJECT_LOC")?;
    let up: usize = up.parse().ok().filter(|up| *up < 32)?;
    Some(format!("{}{rest}", "../".repeat(up)))
}

struct Options<'a, 'i> {
    all: Vec<Node<'a, 'i>>,
}

impl<'a, 'i> Options<'a, 'i> {
    /// The last part of the name decides, for example `c.compiler.option.definedsymbols`.
    fn find(&self, ending: &str) -> Option<Node<'a, 'i>> {
        let mut all = self.all.iter();
        all.find(|option| kind(**option).ends_with(ending)).copied()
    }

    /// `fpv4-sp-d16` of `….option.fpu.value.fpv4-sp-d16`.
    fn choice(&self, ending: &str) -> Option<&'a str> {
        let value = self.find(ending)?.attribute("value")?;
        Some(
            value
                .rsplit_once(".value.")
                .map_or(value, |(_, choice)| choice),
        )
    }

    fn list(&self, ending: &str) -> Vec<&'a str> {
        let entries = self
            .find(ending)
            .into_iter()
            .flat_map(|option| option.children());
        let entries = entries.filter(|node| node.has_tag_name("listOptionValue"));
        entries
            .filter_map(|entry| entry.attribute("value"))
            .collect()
    }

    fn is_on(&self, ending: &str) -> Option<bool> {
        Some(self.find(ending)?.attribute("value")? == "true")
    }
}

fn kind<'a>(node: Node<'a, '_>) -> &'a str {
    node.attribute("superClass").unwrap_or_default()
}

fn candidate(place: &Place, shared: &Shared, node: Node) -> Candidate {
    let name = node.attribute("name").unwrap_or("Debug").to_owned();
    let mut notes = shared.notes.clone();
    let folders = node
        .children()
        .filter(|n| n.has_tag_name("folderInfo") || n.has_tag_name("fileInfo"));
    let (main, own): (Vec<_>, Vec<_>) = folders.partition(|info| {
        info.attribute("resourcePath")
            .unwrap_or_default()
            .is_empty()
    });
    for path in own.iter().filter_map(|info| info.attribute("resourcePath")) {
        notes.push(format!(
            "{path} has compiler options of its own, which are not converted."
        ));
    }
    let options = main.iter().flat_map(|info| info.descendants());
    let options = Options {
        all: options
            .filter(|n| n.has_tag_name("option") && kind(*n).starts_with(VENDOR))
            .collect(),
    };
    let resolve = |path: &str| resolve(path, &shared.name);
    let list = |ending: &str| {
        let list = options.list(ending).into_iter().map(resolve);
        list.collect::<Vec<_>>()
    };
    let mut include_list = list("c.compiler.option.includepaths");
    include_list.extend(list("cpp.compiler.option.includepaths"));
    let include_list = include_list.iter().map(String::as_str);
    let includes = place.paths("An include folder", include_list, &mut notes);
    let folders = list("linker.option.directories");
    let library_folders = place.paths(
        "A library folder",
        folders.iter().map(String::as_str),
        &mut notes,
    );
    let script = options.choice("linker.option.script").map(resolve);
    let linker_script = script.as_deref().and_then(|path| place.path(path));
    let mut defines: Vec<String> = Vec::new();
    for ending in [
        "c.compiler.option.definedsymbols",
        "cpp.compiler.option.definedsymbols",
    ] {
        for define in options.list(ending) {
            if !defines.iter().any(|known| known == define) {
                defines.push(define.to_owned());
            }
        }
    }
    let device = options
        .choice("option.target_mcu")
        .unwrap_or_default()
        .to_owned();
    let flags = Flags {
        core: None,
        fpu: options
            .choice("option.fpu")
            .filter(|fpu| *fpu != "none")
            .map(str::to_owned),
        float_abi: options
            .choice("option.floatabi")
            .unwrap_or("soft")
            .to_owned(),
        optimization: optimization(options.choice("c.compiler.option.optimization.level")),
        debug: options
            .choice("c.compiler.option.debuglevel")
            .unwrap_or("g3")
            .to_owned(),
        c_standard: standard(&options, "c.compiler.option.languagestandard", "gnu11"),
        cpp_standard: standard(&options, "cpp.compiler.option.languagestandard", "gnu++14"),
        c_flags: words(options.list("c.compiler.option.otherflags")),
        cpp_flags: words(options.list("cpp.compiler.option.otherflags")),
        linker_flags: words(options.list("linker.option.otherflags")),
        libraries: options
            .list("linker.option.libraries")
            .into_iter()
            .map(str::to_owned)
            .collect(),
        library_folders,
        print_floats: options.is_on("option.nanoprintffloat").unwrap_or(false),
        scan_floats: options.is_on("option.nanoscanffloat").unwrap_or(false),
        nano: options
            .choice("option.runtimelibrary_c")
            .is_none_or(|library| library.contains("nano") || library.contains("reduced")),
    };
    notes.extend(unknown_options(&options));
    let steps = [("prebuildStep", "before"), ("postbuildStep", "after")];
    for (step, when) in steps {
        if node
            .attribute(step)
            .is_some_and(|step| !step.trim().is_empty())
        {
            notes.push(format!(
                "The command {when} the build is not converted. Set it under Build commands."
            ));
        }
    }
    let library = node
        .attribute("artifactExtension")
        .is_some_and(|kind| kind == "a");
    let program = format!("{name}/{}.elf", shared.name);
    let sources = sources(place, shared, node, &mut notes);
    Candidate {
        tool: Tool::CubeIde,
        file: place.file.clone(),
        chip: exact_chip(&device),
        device,
        sources,
        includes,
        defines,
        linker_script,
        program: (!library).then(|| place.path(&program)).flatten(),
        notes,
        flags: Some(flags),
        files: None,
        configuration: name,
    }
}

/// Options without a translation are told, so that nobody misses them.
fn unknown_options(options: &Options) -> Vec<String> {
    const KNOWN: [&str; 20] = [
        "option.fpu",
        "option.floatabi",
        "option.optimization.level",
        "option.debuglevel",
        "c.compiler.option.languagestandard",
        "cpp.compiler.option.languagestandard",
        "c.compiler.option.otherflags",
        "cpp.compiler.option.otherflags",
        "linker.option.otherflags",
        "option.definedsymbols",
        "option.includepaths",
        "linker.option.script",
        "linker.option.libraries",
        "linker.option.directories",
        "option.nanoprintffloat",
        "option.nanoscanffloat",
        "option.runtimelibrary_c",
        "option.runtimelibrary_cpp",
        "option.additionalobjs",
        "option.systemcalls",
    ];
    let mut notes = Vec::new();
    for option in &options.all {
        let kind = kind(*option);
        let known = KNOWN.iter().any(|ending| kind.ends_with(ending));
        let last = kind.rsplit("option.").next().unwrap_or_default();
        let empty = option
            .attribute("value")
            .is_none_or(|value| value.is_empty() || value == "false")
            && !option.children().any(|n| n.has_tag_name("listOptionValue"));
        if known || empty || WITHOUT_EFFECT.contains(&last) {
            continue;
        }
        let name = option.attribute("name").unwrap_or(last);
        let note = format!("Not converted: {name}");
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// Paths begin in the folder of the build, which is one level inside.
fn resolve(path: &str, project: &str) -> String {
    let path = path
        .trim()
        .trim_matches('"')
        .replace("${ProjName}", project)
        .replace('\\', "/");
    for prefix in [
        format!("${{workspace_loc:/{project}/"),
        format!("${{workspace_loc:/{project}"),
        "${ProjDirPath}/".to_owned(),
        "${ProjDirPath}".to_owned(),
    ] {
        if let Some(rest) = path.strip_prefix(&prefix) {
            return format!("./{}", rest.replacen('}', "", 1).trim_start_matches('/'));
        }
    }
    match path.strip_prefix("..") {
        Some(rest) => format!("./{}", rest.trim_start_matches('/')),
        None => path,
    }
}

/// `o0`, `os` or `ofast`. Nothing means no optimization.
fn optimization(choice: Option<&str>) -> String {
    let level = choice.unwrap_or("o0").to_ascii_lowercase();
    format!("O{}", level.trim_start_matches('o'))
}

fn standard(options: &Options, ending: &str, usual: &str) -> String {
    let choice = options.choice(ending).unwrap_or(usual);
    let known = choice.starts_with("gnu") || choice.starts_with('c') || choice.starts_with("iso");
    if known {
        choice.to_owned()
    } else {
        usual.to_owned()
    }
}

fn words(lines: Vec<&str>) -> Vec<String> {
    let words = lines.into_iter().flat_map(str::split_whitespace);
    words.map(str::to_owned).collect()
}

fn sources(place: &Place, shared: &Shared, node: Node, notes: &mut Vec<String>) -> Vec<String> {
    let entries = node.descendants().filter(|n| n.has_tag_name("entry"));
    let entries = entries.filter(|n| n.attribute("kind") == Some("sourcePath"));
    let entries = entries.map(|entry| {
        let excluding = entry.attribute("excluding").unwrap_or_default();
        let excluding = excluding.split('|').filter(|pattern| !pattern.is_empty());
        let name = entry.attribute("name").unwrap_or_default();
        (
            name.trim_matches('/').to_owned(),
            excluding.map(str::to_owned).collect::<Vec<_>>(),
        )
    });
    let mut entries: Vec<_> = entries.collect();
    if entries.is_empty() {
        entries.push((String::new(), Vec::new()));
    }
    // The names in the project, and the paths in the opened folder.
    let mut files = Vec::new();
    let base = place.root.join(&place.base);
    walk(&base, "", &place.base, &mut files);
    for (name, path) in &shared.links {
        let real = place.root.join(path);
        if real.is_dir() {
            walk(&real, name, path, &mut files);
        } else {
            files.push((name.clone(), path.clone()));
        }
    }
    let used = |name: &str| {
        entries.iter().any(|(entry, excluding)| {
            let inside = match entry.as_str() {
                "" => Some(name),
                entry if entry == name => Some(""),
                entry => name
                    .strip_prefix(entry)
                    .and_then(|rest| rest.strip_prefix('/')),
            };
            inside.is_some_and(|inside| !excluding.iter().any(|pattern| fits(pattern, inside)))
        })
    };
    let mut found: Vec<_> = files
        .into_iter()
        .filter(|(name, path)| is_source(path) && used(name))
        .map(|(_, path)| path)
        .collect();
    found.sort();
    found.dedup();
    let missing = found
        .iter()
        .filter(|path| !place.root.join(path).is_file())
        .count();
    if missing > 0 {
        notes.push(format!("{missing} linked files are not on this computer."));
        found.retain(|path| place.root.join(path).is_file());
    }
    found
}

/// All files, without the folders of builds.
fn walk(folder: &Path, name: &str, path: &str, files: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if files.len() >= MOST_FILES {
            return;
        }
        let own = entry.file_name().to_string_lossy().into_owned();
        let build =
            entry.path().join("makefile").is_file() && entry.path().join("sources.mk").is_file();
        if own.starts_with('.') || build || own == "build" && name.is_empty() {
            continue;
        }
        let inside = if name.is_empty() {
            own.clone()
        } else {
            format!("{name}/{own}")
        };
        let path = join(path, &own);
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(&entry.path(), &inside, &path, files),
            Ok(kind) if kind.is_file() => files.push((inside, path)),
            _ => {}
        }
    }
}

/// Whether a pattern of Eclipse excludes a file: a file, a folder, or with
/// `*`, `?` and `**`.
fn fits(pattern: &str, name: &str) -> bool {
    let pattern: Vec<_> = pattern.trim_matches('/').split('/').collect();
    let name: Vec<_> = name.split('/').collect();
    parts_fit(&pattern, &name)
}

fn parts_fit(pattern: &[&str], name: &[&str]) -> bool {
    match (pattern.split_first(), name.split_first()) {
        // A folder excludes everything in it.
        (None, _) => true,
        (Some((&"**", rest)), _) => (0..=name.len()).any(|skip| parts_fit(rest, &name[skip..])),
        (Some((first, rest)), Some((own, inside))) => {
            part_fits(first.as_bytes(), own.as_bytes()) && parts_fit(rest, inside)
        }
        (Some(_), None) => false,
    }
}

fn part_fits(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.split_first(), name.split_first()) {
        (None, None) => true,
        (Some((b'*', rest)), _) => (0..=name.len()).any(|skip| part_fits(rest, &name[skip..])),
        (Some((b'?', rest)), Some((_, inside))) => part_fits(rest, inside),
        (Some((a, rest)), Some((b, inside))) => a == b && part_fits(rest, inside),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, location, resolve};

    #[test]
    fn excludes_files_folders_and_patterns() {
        assert!(fits("Src/main.c", "Src/main.c") && fits("Src", "Src/a/main.c"));
        assert!(fits("**/*_template.c", "a/b/x_template.c") && fits("*.s", "x.s"));
        assert!(!fits("Src/main.c", "Src/main.cpp") && !fits("*.s", "a/x.s"));
    }

    #[test]
    fn paths_leave_the_folder_of_the_build() {
        for (path, expected) in [
            ("../Core/Inc", "./Core/Inc"),
            ("../../Core/Inc", "./../Core/Inc"),
            ("${workspace_loc:/${ProjName}/a.ld}", "./a.ld"),
            ("\"${workspace_loc:/${ProjName}/My Inc}\"", "./My Inc"),
            ("${ProjDirPath}/lib", "./lib"),
            ("${workspace_loc:/Other/x}", "${workspace_loc:/Other/x}"),
        ] {
            assert_eq!(resolve(path, "Blink"), expected);
        }
        assert_eq!(location("PARENT-2-PROJECT_LOC/a.c").unwrap(), "../../a.c");
        assert_eq!(location("EXTERNAL/a.c"), None);
    }
}
