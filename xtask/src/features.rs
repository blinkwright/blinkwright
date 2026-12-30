//! Turns `features.toml` into the pages and pictures that present it.

use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::hardware;

const NOTICE: &str =
    "<!-- Written by `cargo xtask features` from features.toml. Do not edit. -->\n";
const README_START: &str = "<!-- progress: written by `cargo xtask features` -->\n";
const README_END: &str = "<!-- /progress -->";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    step: Vec<Step>,
    area: Vec<Area>,
}

/// A part of the work, in the order in which it is done.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    id: String,
    name: String,
    goal: String,
    work: Vec<String>,
}

/// Features that belong together for the user.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    name: String,
    features: Vec<Feature>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feature {
    id: String,
    step: String,
    name: String,
    #[serde(default)]
    status: Status,
    note: Option<String>,
    proof: Option<Proofs>,
}

/// A test runs with each change, and a board shows that a real chip does the
/// same. A function can have both.
#[derive(Deserialize)]
#[serde(untagged)]
enum Proofs {
    One(Proof),
    Many(Vec<Proof>),
}

impl Proofs {
    fn all(&self) -> &[Proof] {
        match self {
            Self::One(proof) => std::slice::from_ref(proof),
            Self::Many(all) => all,
        }
    }
}

/// What shows that a function works.
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Proof {
    /// A test, a picture or a script.
    Name(String),
    /// A check of `hardware.toml` that passed on this board.
    Board { board: String, check: String },
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Status {
    #[default]
    Planned,
    Preview,
    Done,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Planned => "○ Planned",
            Self::Preview => "◐ Preview",
            Self::Done => "● Done",
        }
    }
}

#[derive(Default)]
struct Count {
    done: usize,
    preview: usize,
    total: usize,
}

impl Count {
    fn of<'a>(features: impl Iterator<Item = &'a Feature>) -> Self {
        let mut count = Self::default();
        for feature in features {
            count.total += 1;
            match feature.status {
                Status::Done => count.done += 1,
                Status::Preview => count.preview += 1,
                Status::Planned => {}
            }
        }
        count
    }
}

/// Updates all files and returns a summary.
pub fn write(root: &Path) -> Result<String, String> {
    let (files, count) = generate(root)?;
    for (path, text) in files {
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(format!(
        "{} features: {} done, {} in preview, {} planned",
        count.total,
        count.done,
        count.preview,
        count.total - count.done - count.preview
    ))
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn generate(root: &Path) -> Result<(Vec<(PathBuf, String)>, Count), String> {
    let registry: Registry =
        toml::from_str(&read(&root.join("features.toml"))?).map_err(|e| e.to_string())?;
    let proofs = registry.check(root)?;

    let docs = root.join("docs");
    let readme = root.join("README.md");
    let files = vec![
        (docs.join("features.md"), registry.features_page(&proofs)),
        (docs.join("roadmap.md"), registry.roadmap_page()),
        (
            docs.join("images/progress-dark.svg"),
            registry.picture(&DARK),
        ),
        (
            docs.join("images/progress-light.svg"),
            registry.picture(&LIGHT),
        ),
        (readme.clone(), registry.readme(&read(&readme)?)?),
    ];
    Ok((files, Count::of(registry.features())))
}

/// From the folder of the documents.
fn link(proof: &str) -> String {
    match proof.strip_prefix("docs/") {
        Some(page) if page.contains('#') => page.to_owned(),
        _ => format!("../{proof}"),
    }
}

impl Registry {
    fn features(&self) -> impl Iterator<Item = &Feature> {
        self.area.iter().flat_map(|area| &area.features)
    }

    fn in_step<'a>(&'a self, step: &'a Step) -> impl Iterator<Item = &'a Feature> {
        self.features()
            .filter(move |feature| feature.step == step.id)
    }

    /// Finds mistakes, and returns where the proof of each function is.
    fn check(&self, root: &Path) -> Result<BTreeMap<&str, Vec<String>>, String> {
        let tests = tests(root)?;
        let boards = hardware::Registry::load(root)?;
        let mut ids = HashSet::new();
        let mut proofs = BTreeMap::new();
        for feature in self.features() {
            let id = &feature.id;
            if !ids.insert(id) {
                return Err(format!("{id} is listed twice"));
            }
            if !self.step.iter().any(|step| step.id == feature.step) {
                return Err(format!("{id}: there is no step {:?}", feature.step));
            }
            let all = feature.proof.as_ref().map_or(&[][..], Proofs::all);
            match (all, feature.status) {
                ([], Status::Done) => return Err(format!("{id} is done but has no proof")),
                ([], _) => {}
                (_, Status::Done) => {
                    let links = all.iter().map(|proof| match proof {
                        Proof::Name(name) => file_of(root, &tests, name).ok_or(format!(
                            "no picture or script {name:?}, and no test that runs without being \
                             asked for"
                        )),
                        Proof::Board { board, check } => boards
                            .passed(board, check)
                            .map(|place| format!("docs/hardware.md#{place}")),
                    });
                    let links: Result<Vec<_>, _> = links.collect();
                    let links = links.map_err(|why| format!("{id}: {why}"))?;
                    proofs.insert(id.as_str(), links);
                }
                _ => return Err(format!("{id} has a proof but is not done")),
            }
        }
        Ok(proofs)
    }

    fn features_page(&self, proofs: &BTreeMap<&str, Vec<String>>) -> String {
        let count = Count::of(self.features());
        let mut page = format!(
            "{NOTICE}\n# Features\n\n\
             **{} of {} done**, {} in preview. The order of work is in the [roadmap](roadmap.md).\n\n\
             | | Meaning |\n| --- | --- |\n\
             | {} | Works. The links open the test, the picture or the result on a real board that \
             show it |\n\
             | {} | Can be tried, but a test is missing. The note says which |\n\
             | {} | Not there yet |\n",
            count.done,
            count.total,
            count.preview,
            Status::Done.label(),
            Status::Preview.label(),
            Status::Planned.label(),
        );
        for area in &self.area {
            let count = Count::of(area.features.iter());
            write!(
                page,
                "\n## {}\n\n{} of {} done\n\n| Function | Status | Step |\n| --- | --- | --- |\n",
                area.name, count.done, count.total
            )
            .unwrap();
            for feature in &area.features {
                let mut status = feature.status.label().to_owned();
                if let Some([first, more @ ..]) = proofs.get(feature.id.as_str()).map(Vec::as_slice)
                {
                    status = format!("[{status}]({})", link(first));
                    for proof in more {
                        write!(status, ", [on a board]({})", link(proof)).unwrap();
                    }
                }
                let step = self.step.iter().find(|s| s.id == feature.step).unwrap();
                let name = description(feature);
                writeln!(page, "| {name} | {status} | {} |", step.name).unwrap();
            }
        }
        page
    }

    fn roadmap_page(&self) -> String {
        let mut page = format!(
            "{NOTICE}\n# Roadmap\n\n\
             The steps are in the order of work and have no dates. \
             All functions by area are in [features](features.md).\n"
        );
        for (index, step) in self.step.iter().enumerate() {
            let count = Count::of(self.in_step(step));
            write!(
                page,
                "\n## {}. {}\n\n**Goal:** {}\n\n{} of {} functions done, {} in preview.\n\n\
                 ### Work to do\n\n",
                index + 1,
                step.name,
                step.goal,
                count.done,
                count.total,
                count.preview
            )
            .unwrap();
            for (index, work) in step.work.iter().enumerate() {
                writeln!(page, "{}. {work}", index + 1).unwrap();
            }
            page.push_str("\n### Functions\n\n");
            for feature in self.in_step(step) {
                let mark = if feature.status == Status::Done {
                    "x"
                } else {
                    " "
                };
                let preview = if feature.status == Status::Preview {
                    " *(preview)*"
                } else {
                    ""
                };
                writeln!(page, "- [{mark}] {}{preview}", feature.name).unwrap();
            }
        }
        page
    }

    fn readme(&self, readme: &str) -> Result<String, String> {
        let missing = || "README.md has no place for the progress".to_owned();
        let (before, rest) = readme.split_once(README_START).ok_or_else(missing)?;
        let (_, after) = rest.split_once(README_END).ok_or_else(missing)?;
        let count = Count::of(self.features());
        let steps: Vec<String> = self
            .step
            .iter()
            .map(|step| {
                let count = Count::of(self.in_step(step));
                format!("{} {} of {}", step.name, count.done, count.total)
            })
            .collect();
        Ok(format!(
            "{before}{README_START}\
             **{} of {} functions are done** and {} can be tried as a preview.\n\n\
             <picture>\n  \
             <source media=\"(prefers-color-scheme: dark)\" srcset=\"docs/images/progress-dark.svg\">\n  \
             <img src=\"docs/images/progress-light.svg\" alt=\"Functions done in each step: {}\">\n\
             </picture>\n{README_END}{after}",
            count.done,
            count.total,
            count.preview,
            steps.join(", ")
        ))
    }

    /// One bar for each step: done, preview and the rest.
    fn picture(&self, colors: &Colors) -> String {
        const WIDTH: usize = 720;
        const BAR_LEFT: usize = 190;
        const BAR_WIDTH: usize = 440;
        const ROW: usize = 30;
        const TOP: usize = 44;
        let Colors {
            text,
            quiet,
            done,
            preview,
            track,
        } = colors;
        let height = TOP + ROW * self.step.len();
        let mut picture = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {WIDTH} {height}\" \
             width=\"{WIDTH}\" height=\"{height}\" \
             font-family=\"system-ui, -apple-system, 'Segoe UI', sans-serif\" font-size=\"14\">\n"
        );
        let mut left = BAR_LEFT;
        for (name, color) in [("Done", done), ("Preview", preview), ("Planned", track)] {
            writeln!(
                picture,
                "<rect x=\"{left}\" y=\"9\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{color}\"/>\
                 <text x=\"{}\" y=\"19\" font-size=\"12\" fill=\"{quiet}\">{name}</text>",
                left + 16
            )
            .unwrap();
            left += 84;
        }
        for (index, step) in self.step.iter().enumerate() {
            let count = Count::of(self.in_step(step));
            let top = TOP + ROW * index;
            // All bars have the same width, with one cell for each function.
            let width = (BAR_WIDTH + 2) as f32 / count.total.max(1) as f32;
            write!(
                picture,
                "<text x=\"0\" y=\"{}\" fill=\"{text}\">{}</text>",
                top + 13,
                step.name
            )
            .unwrap();
            for cell in 0..count.total {
                let color = if cell < count.done {
                    done
                } else if cell < count.done + count.preview {
                    preview
                } else {
                    track
                };
                write!(
                    picture,
                    "<rect x=\"{:.1}\" y=\"{top}\" width=\"{:.1}\" height=\"16\" rx=\"2\" \
                     fill=\"{color}\"/>",
                    BAR_LEFT as f32 + width * cell as f32,
                    width - 2.
                )
                .unwrap();
            }
            writeln!(
                picture,
                "<text x=\"{WIDTH}\" y=\"{}\" text-anchor=\"end\" fill=\"{quiet}\">{} of {}</text>",
                top + 13,
                count.done,
                count.total
            )
            .unwrap();
        }
        picture.push_str("</svg>\n");
        picture
    }
}

/// GitHub shows the picture on its own dark or light page.
struct Colors {
    text: &'static str,
    quiet: &'static str,
    done: &'static str,
    preview: &'static str,
    track: &'static str,
}

const DARK: Colors = Colors {
    text: "#DCE4DF",
    quiet: "#9AA8A1",
    done: "#E0A93B",
    preview: "#7D6230",
    track: "#26302C",
};

const LIGHT: Colors = Colors {
    text: "#17201C",
    quiet: "#56635D",
    done: "#A87008",
    preview: "#DDB978",
    track: "#E4E9E6",
};

fn description(feature: &Feature) -> String {
    match &feature.note {
        Some(note) => format!("{}<br><sub>{note}</sub>", feature.name),
        None => feature.name.clone(),
    }
}

/// A picture, a script that GitHub runs, or a test.
fn file_of(root: &Path, tests: &BTreeMap<String, String>, name: &str) -> Option<String> {
    let picture = format!("docs/images/{name}");
    if name.ends_with(".png") && root.join(&picture).is_file() {
        return Some(picture);
    }
    let is_script = ["assets/", ".github/workflows/"].map(|folder| name.starts_with(folder));
    if is_script.contains(&true) && root.join(name).is_file() {
        return Some(name.to_owned());
    }
    tests.get(name).cloned()
}

/// All tests of the workspace that run without being asked for, by name, with
/// their file relative to `root`.
fn tests(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut tests = BTreeMap::new();
    let mut folders: Vec<PathBuf> = ["apps", "crates", "xtask"]
        .iter()
        .map(|name| root.join(name))
        .collect();
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let file = path.strip_prefix(root).unwrap().to_string_lossy();
                for name in test_names(&read(&path)?) {
                    tests.insert(name, file.replace('\\', "/"));
                }
            }
        }
    }
    Ok(tests)
}

fn test_names(source: &str) -> Vec<String> {
    let mut lines = source.lines().map(str::trim);
    let mut names = Vec::new();
    while let Some(line) = lines.next() {
        if !matches!(line, "#[test]" | "#[gpui_kit::test]") {
            continue;
        }
        // Other attributes can stand between.
        let mut is_ignored = false;
        let function = lines.find_map(|line| {
            is_ignored |= line.starts_with("#[ignore");
            line.strip_prefix("fn ")
        });
        let name = function.and_then(|line| Some(line.split_once('(')?.0.to_owned()));
        names.extend(name.filter(|_| !is_ignored));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails when a proof is missing, or after an edit of `features.toml`
    /// without `cargo xtask features`.
    #[test]
    fn feature_pages_are_up_to_date() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (files, _) = generate(root).unwrap();
        for (path, text) in files {
            assert!(
                read(&path).unwrap_or_default() == text,
                "{} is out of date. Run `cargo xtask features`",
                path.display()
            );
        }
    }

    #[test]
    fn finds_test_names() {
        let source = "#[test]\n#[cfg(unix)]\nfn one() {}\nfn two() {}\n\
                      #[test]\n#[ignore = \"by hand\"]\nfn three() {}\n#[test]\nfn four() {}\n";
        assert_eq!(test_names(source), ["one", "four"]);
    }
}
