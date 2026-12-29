//! The licences of all that is compiled into the programs, for the packages.

use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write as _,
    fs,
    path::Path,
    process::Command,
};

use serde::Deserialize;

const PROGRAMS: [&str; 2] = ["gui", "cli"];
const LINE: &str =
    "================================================================================";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    source: Option<String>,
    license: Option<String>,
    authors: Vec<String>,
    manifest_path: String,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

/// What the programs contain on this system, with all texts.
pub fn text(root: &Path, target: &str) -> Result<String, String> {
    let output = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", target])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let metadata: Metadata =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    let read = |name| fs::read_to_string(root.join(name)).map_err(|error| error.to_string());
    let (mit, apache) = (read("LICENSE-MIT")?, read("LICENSE-APACHE")?);

    let mut texts = Texts::default();
    let own = [texts.number(&mit), texts.number(&apache)];
    let mut list = format!(
        "Blinkwright\n    MIT OR Apache-2.0, texts {} and {}\n\
         \nIt contains the following software of others.\n\
         \nRust standard library\n    MIT OR Apache-2.0, text {}\n    \
         https://github.com/rust-lang/rust\n",
        own[0], own[1], own[1],
    );
    for package in contained(&metadata)? {
        let licence = package.license.as_deref().unwrap_or("see the text");
        let mut found = Vec::new();
        collect(
            Path::new(&package.manifest_path).parent().unwrap(),
            &mut found,
        )
        .map_err(|error| format!("{}: {error}", package.name))?;
        if found.is_empty() {
            found.push(usual_text(package, &apache)?);
        }
        let numbers: Vec<_> = found.iter().map(|text| texts.number(text)).collect();
        let numbers = numbers.iter().map(usize::to_string).collect::<Vec<_>>();
        let (name, version) = (&package.name, &package.version);
        writeln!(
            list,
            "\n{name} {version}\n    {licence}, text {}\n    \
             https://crates.io/crates/{name}/{version}",
            numbers.join(", ")
        )
        .unwrap();
    }
    for (number, text) in texts.0.iter().enumerate() {
        write!(list, "\n{LINE}\nText {}\n{LINE}\n\n{}\n", number + 1, text).unwrap();
    }
    Ok(list)
}

/// Each text stands only once in the file.
#[derive(Default)]
struct Texts(Vec<String>);

impl Texts {
    fn number(&mut self, text: &str) -> usize {
        let text = text.replace("\r\n", "\n").trim_end().to_owned();
        let known = self.0.iter().position(|known| *known == text);
        known.unwrap_or_else(|| {
            self.0.push(text);
            self.0.len() - 1
        }) + 1
    }
}

/// Without what is only needed to build or to test.
fn contained(metadata: &Metadata) -> Result<Vec<&Package>, String> {
    let packages: BTreeMap<_, _> = metadata.packages.iter().map(|p| (&*p.id, p)).collect();
    let nodes: BTreeMap<_, _> = metadata.resolve.nodes.iter().map(|n| (&*n.id, n)).collect();
    let is_program = |p: &&Package| p.source.is_none() && PROGRAMS.contains(&&*p.name);
    let mut open: Vec<&str> = metadata
        .packages
        .iter()
        .filter(is_program)
        .map(|p| &*p.id)
        .collect();
    if open.len() != PROGRAMS.len() {
        return Err("The window or the command line is missing in the workspace.".into());
    }
    let mut seen = HashSet::new();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        let used = |d: &&Dependency| d.dep_kinds.iter().any(|kind| kind.kind.is_none());
        open.extend(nodes[id].deps.iter().filter(used).map(|d| &*d.pkg));
    }
    let mut all: Vec<_> = seen.into_iter().map(|id| packages[id]).collect();
    all.retain(|package| package.source.is_some());
    all.sort_by_key(|package| (&package.name, &package.version));
    Ok(all)
}

/// Also those of C sources in folders below.
fn collect(folder: &Path, found: &mut Vec<String>) -> std::io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy().to_uppercase();
        if path.is_dir() {
            if !["TESTS", "EXAMPLES", "BENCHES"].contains(&&*name) {
                collect(&path, found)?;
            }
        } else if is_licence(&name) {
            found.push(String::from_utf8_lossy(&fs::read(&path)?).into_owned());
        }
    }
    Ok(())
}

fn is_licence(name: &str) -> bool {
    let starts = [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "COPYRIGHT",
        "UNLICENSE",
        "NOTICE",
    ];
    let is_code = [".RS", ".SVG", ".C", ".H"]
        .iter()
        .any(|end| name.ends_with(end));
    starts.iter().any(|start| name.starts_with(start)) && !is_code
}

/// Some packages name their licence, but bring no text.
fn usual_text(package: &Package, apache: &str) -> Result<String, String> {
    let licence = package.license.as_deref().unwrap_or_default();
    let choices: Vec<_> = licence
        .split(" OR ")
        .flat_map(|part| part.split('/'))
        .collect();
    let offers = |name| choices.iter().any(|choice| choice.trim() == name);
    if offers("Apache-2.0") {
        return Ok(apache.to_owned());
    }
    if !offers("MIT") {
        return Err(format!(
            "{} {} ({licence}) brings no text of its licence. Add it to xtask/src/licences.rs.",
            package.name, package.version
        ));
    }
    let holders = match &package.authors[..] {
        [] => format!("the authors of {}", package.name),
        authors => authors.join(", "),
    };
    Ok(format!("MIT License\n\nCopyright (c) {holders}\n\n{MIT}"))
}

const MIT: &str = "\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
";

#[cfg(test)]
mod tests {
    use super::*;

    fn package(license: &str, authors: &[&str]) -> Package {
        Package {
            id: String::new(),
            name: "sample".into(),
            version: "1.0.0".into(),
            source: None,
            license: Some(license.into()),
            authors: authors.iter().map(|&author| author.into()).collect(),
            manifest_path: String::new(),
        }
    }

    #[test]
    fn a_missing_text_is_replaced_only_if_it_is_known() {
        let text = |license, authors| usual_text(&package(license, authors), "APACHE");
        assert_eq!(text("MIT/Apache-2.0", &[]).unwrap(), "APACHE");
        assert_eq!(text("Zlib OR Apache-2.0 OR MIT", &[]).unwrap(), "APACHE");
        assert!(
            text("MIT", &["Ada"])
                .unwrap()
                .contains("Copyright (c) Ada\n")
        );
        assert!(text("MIT", &[]).unwrap().contains("the authors of sample"));
        assert!(text("Apache-2.0 AND BSD-3-Clause", &[]).is_err());
        assert!(text("MPL-2.0", &[]).is_err());
    }

    #[test]
    fn every_part_of_the_programs_has_a_text() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for target in [
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
        ] {
            let text = text(root, target).unwrap();
            for part in ["\nserialport ", "\ngpui ", "\nclap ", "Lucide"] {
                assert!(text.contains(part), "{part} on {target}");
            }
            // The library for Bluetooth on Linux is compiled in.
            let has_dbus = text.contains("The Academic Free License");
            assert_eq!(has_dbus, target.contains("linux"));
        }
    }
}
