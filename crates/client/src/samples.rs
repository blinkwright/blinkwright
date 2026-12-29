//! The samples that Zephyr and the nRF Connect SDK bring, and new projects from
//! them.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use project::Project;
use serde::Serialize;
use tools::{Kept, ZephyrBoard, ZephyrInstallation, at_once};

/// Folders with samples in an installation.
const PLACES: [&str; 2] = ["nrf/samples", "zephyr/samples"];
/// `samples/bluetooth/mesh/light` is as deep as they lie.
const DEEPEST: usize = 6;
const MOST_FILES: usize = 2000;
/// How the lists of boards are called, by version of Zephyr.
const LISTS: [&str; 3] = ["sample.yaml", "tests.yaml", "testcase.yaml"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sample {
    /// `zephyr/samples/basic/blinky`
    pub id: String,
    pub name: String,
    pub description: String,
    /// The version that it belongs to, such as `ncs-2.9.1`.
    pub version: String,
    /// Its files name the board.
    pub knows_board: bool,
    #[serde(skip)]
    pub folder: PathBuf,
}

/// The samples for a board that can become a project of their own, those that
/// name the board first. If two versions have the same one, the version that a
/// new project in this folder would use wins.
pub fn find(folder: &Path, board: &str, words: &str) -> Vec<Sample> {
    let words = words.to_lowercase();
    let mut found: Vec<Sample> = Vec::new();
    for one in installations_for(folder, board) {
        for sample in read(&one, board) {
            if !found.iter().any(|known| known.id == sample.id) {
                found.push(sample);
            }
        }
    }
    found.retain(|sample| {
        let text = format!("{} {} {}", sample.id, sample.name, sample.description);
        let text = text.to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    });
    found.sort_by(|a, b| {
        let key = |sample: &Sample| (!sample.knows_board, sample.name.to_lowercase());
        key(a).cmp(&key(b))
    });
    found
}

/// In how many samples of one installation each board is named, also a board that
/// only another version describes. Read again after the SDK has changed.
pub fn mentions(installation: &Path) -> HashMap<String, u32> {
    static KEPT: Kept<HashMap<String, u32>> = Kept::new();
    KEPT.get(installation, || {
        let mut boards = tools::zephyr_boards(installation);
        let own: HashSet<_> = boards.iter().map(|one| one.id.clone()).collect();
        let known = tools::known_boards().iter().map(|one| &one.board);
        // Nordic's samples name the nRF54LV10 DK, and its SDK only describes
        // another revision of it.
        boards.extend(known.filter(|one| !own.contains(&one.id)).cloned());
        count_mentions(installation, &boards)
    })
}

/// The makers of Zephyr build their samples for the boards that most people
/// have, so this tells which ones to offer first, also in versions that come
/// later.
pub fn count_mentions(installation: &Path, boards: &[ZephyrBoard]) -> HashMap<String, u32> {
    let mut ids: Vec<_> = boards.iter().map(|board| board.id.as_str()).collect();
    // The plainest variant comes last, and so stands for the short name.
    ids.sort_by_key(|id| std::cmp::Reverse(id.len()));
    // `esp32s3_devkitc/esp32s3/procpu` is also `esp32s3_devkitc_procpu`.
    let shorts = ids.iter().flat_map(|id| {
        let mut parts = id.split('/');
        let board = parts.next().unwrap_or(id).to_owned();
        let core = parts.nth(1).map(|core| format!("{board}_{core}"));
        [Some(board), core]
            .into_iter()
            .flatten()
            .map(|name| (name, *id))
    });
    let names = ids
        .iter()
        .flat_map(|id| [((*id).to_owned(), *id), (file_name(id), *id)]);
    let known: HashMap<String, &str> = shorts.chain(names).collect();
    let mut count = HashMap::new();
    let mut level = PLACES.map(|place| installation.join(place)).to_vec();
    for _ in 0..=DEEPEST {
        let found = at_once(&level, |folder| named_in(folder, &known));
        level.clear();
        for (boards, inner) in found {
            level.extend(inner);
            for board in boards {
                *count.entry(board.to_owned()).or_default() += 1;
            }
        }
    }
    count
}

/// The boards that the files of one folder name, and the folders in it. Most
/// folders have neither, so nothing is opened that the list does not show.
fn named_in<'a>(
    folder: &Path,
    known: &HashMap<String, &'a str>,
) -> (HashSet<&'a str>, Vec<PathBuf>) {
    let (mut named, mut inner) = (HashSet::new(), Vec::new());
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if name == "boards" {
                let files = fs::read_dir(&path).into_iter().flatten().flatten();
                let names = files.filter_map(|file| {
                    let path = file.path();
                    known.get(path.file_stem()?.to_str()?).copied()
                });
                named.extend(names);
            }
            inner.push(path);
        } else if LISTS.iter().any(|list| name == *list) {
            let text = fs::read_to_string(path).unwrap_or_default();
            named.extend(words(&text).filter_map(|word| known.get(word).copied()));
        }
    }
    (named, inner)
}

fn folders(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let folders = entries.filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()));
    folders.map(|entry| entry.path())
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "\"',[]".contains(c))
}

/// The sample with this name.
pub fn get(folder: &Path, board: &str, id: &str) -> Result<Sample, String> {
    let mut all = find(folder, board, "").into_iter();
    all.find(|sample| sample.id == id).ok_or_else(|| {
        format!(
            "No installed version of Zephyr has the sample {id} and the board {board}. Search \
             with `blinkwright starters --samples`, and boards with `--zephyr`."
        )
    })
}

/// Each version of Zephyr has other boards.
fn installations_for(folder: &Path, board: &str) -> Vec<ZephyrInstallation> {
    let mut all = tools::zephyr_installations(folder);
    all.retain(|one| {
        let mut boards = tools::zephyr_boards(&one.folder).into_iter();
        board.is_empty() || boards.any(|known| known.id == board)
    });
    all
}

fn read(installation: &ZephyrInstallation, board: &str) -> Vec<Sample> {
    let mut samples = Vec::new();
    for place in PLACES {
        collect(&installation.folder.join(place), 0, &mut |folder| {
            let id = folder.strip_prefix(&installation.folder).ok()?;
            let id = id.to_string_lossy().replace('\\', "/");
            let text = fs::read_to_string(folder.join("README.rst")).unwrap_or_default();
            let (name, description) = describe(&text);
            samples.push(Sample {
                name: name.unwrap_or_else(|| id.rsplit('/').next().unwrap_or(&id).to_owned()),
                description,
                version: installation.id.clone(),
                knows_board: knows(folder, board),
                folder: folder.to_owned(),
                id,
            });
            Some(())
        });
    }
    samples
}

fn collect(folder: &Path, depth: usize, add: &mut impl FnMut(&Path) -> Option<()>) {
    if folder.join("CMakeLists.txt").is_file() && folder.join("prj.conf").is_file() {
        if stands_alone(folder) {
            add(folder);
        }
        return;
    }
    if depth < DEEPEST {
        for folder in folders(folder) {
            collect(&folder, depth + 1, add);
        }
    }
}

/// Some use files of the sample beside them, and cannot be built elsewhere.
fn stands_alone(folder: &Path) -> bool {
    let files = [
        "CMakeLists.txt",
        "Kconfig",
        "Kconfig.sysbuild",
        "sysbuild.cmake",
        "sysbuild/CMakeLists.txt",
    ];
    files.iter().all(|name| {
        let text = fs::read_to_string(folder.join(name)).unwrap_or_default();
        let mut lines = text.lines().filter(|line| !line.trim().starts_with('#'));
        // From the folder of Zephyr, the way is the same for each project.
        !lines.any(|line| line.contains("..") && !line.contains("BASE}/.."))
    })
}

/// Of the files in a sample that are only for this board.
fn file_name(board: &str) -> String {
    board.replace(['/', '@'], "_")
}

fn knows(folder: &Path, board: &str) -> bool {
    if board.is_empty() {
        return false;
    }
    let file = file_name(board);
    let own = ["overlay", "conf"].map(|kind| folder.join(format!("boards/{file}.{kind}")));
    let is_word = |text: String| words(&text).any(|word| word == board);
    let texts = LISTS.map(|name| fs::read_to_string(folder.join(name)));
    own.iter().any(|path| path.is_file()) || texts.into_iter().flatten().any(is_word)
}

/// The name and one sentence, from the page that explains the sample.
fn describe(text: &str) -> (Option<String>, String) {
    let lines: Vec<_> = text.lines().collect();
    // Zephyr names it in one way, and newer pages of Nordic in another one.
    // Without them, the first headline of the page is the name.
    let names = [
        ("zephyr:code-sample::", ":name:"),
        ("ncs-sample::", ":title:"),
    ];
    let place = names.iter().find_map(|(block, key)| {
        let start = lines
            .iter()
            .position(|line| line.to_ascii_lowercase().contains(block))?;
        let mut rest = lines[start..].iter();
        let at = rest.position(|line| line.trim().starts_with(key))?;
        Some((start + at, *key))
    });
    let option = place.and_then(|(at, key)| lines[at].trim().strip_prefix(key));
    let is_rule = |line: &&str| line.len() > 2 && line.chars().all(|c| "#=*-~".contains(c));
    let rule = lines.iter().position(is_rule);
    let title = rule.and_then(|at| lines.get(at.checked_sub(1)?));
    let name = option.or(title.copied()).map(|name| name.trim().to_owned());
    // The first text that is no option and no mark.
    let after = place.map(|(at, _)| at).or(rule);
    let rest = &lines[after.map_or(0, |at| at + 1)..];
    let is_text = |line: &&&str| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with([':', '.', '|', '*', '#', '='])
    };
    // A headline has its rule in the next line.
    let begin =
        (0..rest.len()).find(|at| is_text(&&rest[*at]) && !rest.get(at + 1).is_some_and(is_rule));
    let words = begin.map_or(&[][..], |at| &rest[at..]);
    let words = words.iter().take_while(|line| !line.trim().is_empty());
    let text: Vec<_> = words.map(|line| line.trim()).collect();
    (
        name.filter(|name| !name.is_empty()),
        sentence(&plain(&text.join(" "))),
    )
}

/// Without the marks of the page: ``:ref:`text <target>` `` becomes `text`.
fn plain(text: &str) -> String {
    let mut parts = text.split('`');
    let mut plain = String::new();
    let mut is_after_quote = false;
    while let Some(part) = parts.next() {
        // The end of a link, such as `text <address>`_.
        let part = match is_after_quote {
            true => part.trim_start_matches('_'),
            false => part,
        };
        is_after_quote = true;
        let role = part.rfind(' ').map_or(0, |at| at + 1);
        let is_role = part.len() > role + 1 && part[role..].starts_with(':') && part.ends_with(':');
        plain.push_str(if is_role { &part[..role] } else { part });
        if let Some(quoted) = parts.next() {
            plain.push_str(quoted.split(" <").next().unwrap_or(quoted).trim());
        }
    }
    plain.replace("**", "").replace("|NCS|", "nRF Connect SDK")
}

fn sentence(text: &str) -> String {
    let end = text.find(". ").map_or(text.len(), |at| at + 1);
    text[..end].trim_end_matches([':', ' ']).to_owned()
}

/// Copies a sample into a new folder, with the board and the version that build
/// it.
pub fn create(parent: &Path, name: &str, sample: &Sample, board: &str) -> Result<PathBuf, String> {
    project::validate_name(name)?;
    let folder = parent.join(name);
    fs::create_dir(&folder).map_err(|why| {
        let folder = folder.display();
        format!("Cannot create {folder} ({why}). Choose a new name in a writable folder.")
    })?;
    let mut files = 0;
    let result = copy(&sample.folder, &folder, &mut files).and_then(|()| {
        let mut project = Project::default();
        project.target.board = board.into();
        project.build.zephyr.clone_from(&sample.version);
        project.save(&folder)?;
        let ignored = folder.join(".gitignore");
        if ignored.exists() {
            return Ok(());
        }
        fs::write(ignored, "/build/\n")
    });
    result.map(|()| folder.clone()).map_err(|why| {
        // The folder is new, so nothing in it belongs to the user.
        fs::remove_dir_all(&folder).ok();
        format!("Cannot copy the sample ({why}). Check free space and permissions.")
    })
}

fn copy(from: &Path, to: &Path, files: &mut usize) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, name) = (entry.file_type()?, entry.file_name());
        let target = to.join(&name);
        if kind.is_dir() {
            // What a build in the folder of the SDK left.
            if name == "build" {
                continue;
            }
            fs::create_dir(&target)?;
            copy(&entry.path(), &target, files)?;
        } else if kind.is_file() {
            *files += 1;
            if *files > MOST_FILES {
                return Err(io::Error::other("it has too many files"));
            }
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_tells_name_and_purpose() {
        let zephyr = ".. zephyr:code-sample:: blinky\n   :name: Blinky\n   :relevant-api: gpio\n\n   \
                      Blink an LED\n   with the :ref:`GPIO API <gpio>`. More.\n\nOverview\n********\n";
        let (name, about) = describe(zephyr);
        assert_eq!(name.as_deref(), Some("Blinky"));
        assert_eq!(about, "Blink an LED with the GPIO API.");
        let nordic = ".. _peripheral_uart:\n\nBluetooth: Peripheral UART\n#######\n\n.. contents::\n   \
                      :local:\n   :depth: 2\n\nThe sample uses the :ref:`nus_service`.\nIt sends data.\n";
        let (name, about) = describe(nordic);
        assert_eq!(name.as_deref(), Some("Bluetooth: Peripheral UART"));
        assert_eq!(about, "The sample uses the nus_service.");
        // Its first headline is not the name.
        let newer = ".. _tfm_psa_template:\n\n.. ncs-sample::\n   :title: TF-M: PSA template\n\n   \
                     A template for Arm's `Security (PSA)`_ practices.\n\nRequirements\n************\n\n\
                     The sample supports the following development kits:\n";
        let (name, about) = describe(newer);
        assert_eq!(name.as_deref(), Some("TF-M: PSA template"));
        assert_eq!(about, "A template for Arm's Security (PSA) practices.");
        let bare =
            ".. zephyr:Code-sample:: simple\n   :name: Simple\n\nOverview\n********\n\nIt waits.\n";
        assert_eq!(describe(bare), (Some("Simple".into()), "It waits.".into()));
        assert_eq!(describe(""), (None, String::new()));
    }

    #[test]
    fn a_sample_becomes_a_project() {
        let name = format!("blinkwright-samples-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let light = "zephyr/samples/basic/light";
        write(&format!("{light}/CMakeLists.txt"), "project(light)\n");
        write(&format!("{light}/prj.conf"), "CONFIG_GPIO=y\n");
        write(&format!("{light}/src/main.c"), "int main(void) {}\n");
        write(&format!("{light}/build/old.o"), "");
        write(&format!("{light}/tests.yaml"), "  - acme_board/cpu\n");
        let other = "nrf/samples/part";
        write(&format!("{other}/CMakeLists.txt"), "add(../common)\n");
        write(&format!("{other}/prj.conf"), "");
        let installation = ZephyrInstallation {
            id: "ncs-2.9.1".into(),
            name: String::new(),
            zephyr: None,
            folder: root.clone(),
        };
        let samples = read(&installation, "acme_board/cpu");
        assert_eq!(samples.len(), 1, "one needs the files beside it");
        assert_eq!(
            (samples[0].id.as_str(), samples[0].knows_board),
            (light, true)
        );
        assert!(!knows(&root.join(light), "acme_board"));

        write(&format!("{light}/boards/acme_board_cpu.overlay"), "");
        write("zephyr/samples/basic/boards/other_board.conf", "");
        let board = |id: &str| ZephyrBoard {
            id: id.into(),
            ..ZephyrBoard::default()
        };
        let boards = ["acme_board/cpu", "other_board", "third"].map(board);
        let count = count_mentions(&root, &boards);
        // A list and a file of the same sample count once.
        assert_eq!(count["acme_board/cpu"], 1);
        write("zephyr/samples/basic/more/tests.yaml", "  - acme_board\n");
        assert_eq!(count_mentions(&root, &boards)["acme_board/cpu"], 2);
        assert_eq!(count["other_board"], 1);
        // This installation does not describe the board, but its samples name it.
        let known = "nrf54lv10dk/nrf54lv10a/cpuapp";
        assert!(tools::known_board(known).is_some());
        write("nrf/samples/radio/sample.yaml", &format!("  - {known}\n"));
        assert_eq!(mentions(&root)[known], 1);
        assert_eq!(count.get("third"), None);

        let folder = create(&root, "mine", &samples[0], "acme_board/cpu").unwrap();
        assert!(folder.join("src/main.c").is_file() && !folder.join("build").exists());
        let project = Project::load(&folder).unwrap();
        assert_eq!(project.target.board, "acme_board/cpu");
        assert_eq!(project.build.zephyr, "ncs-2.9.1");
        assert!(create(&root, "mine", &samples[0], "").is_err());
        assert!(folder.join("src/main.c").is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
