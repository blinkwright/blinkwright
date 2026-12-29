//! Workspace files on disk.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use gpui_kit::component::{
    highlighter::{LanguageConfig, LanguageRegistry},
    input::TabSize,
    tree::TreeItem,
};

/// `build` has its own entry for Zephyr, see `built.rs`.
const IGNORED: &[&str] = &["target", "build", "node_modules"];
/// Protects against very large folders such as a home folder.
const MAX_DEPTH: usize = 16;
const MAX_ENTRIES: usize = 50_000;

/// A file or folder. Unlike `TreeItem`, it can be made on another thread.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// `None` for files.
    pub children: Option<Vec<Entry>>,
}

/// Folders first, then files, by name.
pub fn scan(root: &Path) -> Vec<Entry> {
    scan_folder(root, 0, &mut 0)
}

fn scan_folder(folder: &Path, depth: usize, count: &mut usize) -> Vec<Entry> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // Blinkwright's own temporary files live only for a moment.
        let hidden = name.starts_with('.') || name.ends_with(TEMPORARY);
        // Each build profile of Zephyr has its own folder.
        let is_build = || {
            let cache = entry.path().join("CMakeCache.txt");
            name.starts_with("build-") && cache.is_file()
        };
        if hidden || (kind.is_dir() && (IGNORED.contains(&name.as_str()) || is_build())) {
            continue;
        }
        *count += 1;
        if *count > MAX_ENTRIES {
            break;
        }
        let path = entry.path();
        let children = kind.is_dir().then(|| {
            if depth < MAX_DEPTH {
                scan_folder(&path, depth + 1, count)
            } else {
                Vec::new()
            }
        });
        result.push(Entry {
            name,
            path,
            children,
        });
    }
    result.sort_by_cached_key(|entry| (entry.children.is_none(), entry.name.to_lowercase()));
    result
}

/// All files, without the folders.
pub fn flatten(entries: &[Entry]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in entries {
        match &entry.children {
            Some(children) => files.extend(flatten(children)),
            None => files.push(entry.path.clone()),
        }
    }
    files
}

/// Rows for the file panel. `expanded` holds the paths of the open folders.
pub fn tree_items(entries: &[Entry], expanded: &HashSet<PathBuf>) -> Vec<TreeItem> {
    entries
        .iter()
        .map(|entry| {
            let item = TreeItem::new(entry.path.to_string_lossy().into_owned(), &entry.name);
            match &entry.children {
                Some(children) => item
                    .folder(true)
                    .expanded(expanded.contains(&entry.path))
                    .children(tree_items(children, expanded)),
                None => item,
            }
        })
        .collect()
}

/// The folders that are open in the file panel.
pub fn expanded(items: &[TreeItem]) -> HashSet<PathBuf> {
    let mut result = HashSet::new();
    for item in items {
        if item.is_expanded() {
            result.insert(PathBuf::from(item.id.as_str()));
        }
        result.extend(expanded(&item.children));
    }
    result
}

/// The indentation a text already uses, or `default` if it shows none.
pub fn indentation(text: &str, default: usize) -> TabSize {
    const WIDTHS: [usize; 3] = [2, 4, 8];
    let (mut tabs, mut spaces, mut previous) = (0, [0; WIDTHS.len()], 0);
    for line in text.lines().take(2000) {
        let width = line.len() - line.trim_start_matches(' ').len();
        if line.starts_with('\t') {
            tabs += 1;
        } else if !line.trim().is_empty() {
            if let Some(index) = WIDTHS.iter().position(|w| *w == width.abs_diff(previous)) {
                spaces[index] += 1;
            }
            previous = width;
        }
    }
    let best = (0..WIDTHS.len()).max_by_key(|&i| (spaces[i], WIDTHS[i] == default));
    let (hard_tabs, tab_size) = match best {
        Some(i) if spaces[i] > tabs => (false, WIDTHS[i]),
        _ => (tabs > 0, default),
    };
    TabSize {
        tab_size,
        hard_tabs,
    }
}

/// Whether a `.clang-format` file applies to this file.
pub fn has_style(path: &Path) -> bool {
    path.ancestors().skip(1).any(|folder| {
        folder.join(".clang-format").is_file() || folder.join("_clang-format").is_file()
    })
}

/// A file in `folder` with the name that it has on the disk. Disks of macOS and
/// Windows also find `Src/main.c` as `src/main.c`, and with both names it would
/// be open twice.
pub fn as_named(folder: &Path, file: &Path) -> Option<PathBuf> {
    if !folder.join(file).is_file() {
        return None;
    }
    let inside = file.strip_prefix(folder).unwrap_or(file);
    if inside.is_absolute() {
        return Some(file.into());
    }
    let mut path = folder.to_path_buf();
    for part in inside {
        let names = fs::read_dir(&path).into_iter().flatten().flatten();
        let names: Vec<_> = names.map(|entry| entry.file_name()).collect();
        let is_same = |name: &&OsString| name.eq_ignore_ascii_case(part);
        let name = match names.iter().any(|name| name == part) {
            true => None,
            false => names.iter().find(is_same),
        };
        path.push(name.map_or(part, |name| name.as_os_str()));
    }
    Some(path)
}

/// Creates an empty file, but never replaces one.
pub fn create(path: &Path) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::File::create_new(path).map(drop)
}

/// Renames a file or folder, but never replaces another one.
pub fn rename(old: &Path, new: &Path) -> io::Result<()> {
    // On disks that ignore case, "Main.c" and "main.c" are the same file.
    let same = |a: &Path, b: &Path| dunce::canonicalize(a).ok() == dunce::canonicalize(b).ok();
    if new.exists() && !same(old, new) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(old, new)
}

pub fn move_to_trash(path: &Path) -> Result<(), trash::Error> {
    #[allow(unused_mut)]
    let mut context = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    {
        // The other method controls the Finder and needs the user's permission.
        use trash::macos::{DeleteMethod, TrashContextExtMacos as _};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path)
}

/// The trash of each system has errors of its own, some with a number.
pub fn why_not_deleted(error: &trash::Error) -> String {
    match error {
        trash::Error::Os { description, .. } | trash::Error::Unknown { description } => {
            storage::explain(&io::Error::other(description.clone()))
        }
        trash::Error::CouldNotAccess { .. } | trash::Error::CanonicalizePath { .. } => {
            storage::explain(&io::ErrorKind::NotFound.into())
        }
        trash::Error::TargetedRoot => "This is a whole disk. Choose a folder in it.".into(),
        _ => "The trash does not take it. Delete it with the file manager of your system.".into(),
    }
}

/// Reads a text file. Binary files are refused rather than shown damaged.
pub fn read(path: &Path) -> io::Result<String> {
    let data = fs::read(path)?;
    if data.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file contains binary data",
        ));
    }
    String::from_utf8(data)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a text file"))
}

const TEMPORARY: &str = ".blinkwright-tmp";

/// Writes through a temporary file, so a failure cannot leave half a file.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    storage::replace(path, text)
}

pub fn external_project(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "ioc" | "ioc2" | "ewp" | "eww" | "uvprojx" | "uvmpw"
    )
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn icon(path: &Path) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as I;
    if path
        .file_name()
        .is_some_and(|s| s == "CMakeLists.txt" || s == "Makefile")
    {
        return I::Hammer;
    }
    match extension(path).as_str() {
        "ioc" | "ioc2" => I::CircuitBoard,
        "ewp" | "eww" | "uvprojx" | "uvmpw" => I::FileBox,
        "md" | "markdown" => I::BookOpenText,
        "ld" | "icf" | "sct" => I::MemoryStick,
        "map" => I::Map,
        "elf" | "axf" => I::Cpu,
        "hex" | "ihex" | "srec" | "s19" => I::FileDigit,
        "svd" | "dts" | "dtsi" | "overlay" => I::Microchip,
        "cmake" | "mk" => I::Hammer,
        "c" | "cc" | "cpp" | "cxx" | "s" | "asm" => I::FileCode,
        "h" | "hpp" | "hh" => I::FileBraces,
        "toml" | "conf" | "yaml" | "yml" | "json" | "xml" => I::FileCog,
        "py" | "sh" | "ps1" | "bat" => I::FileTerminal,
        "txt" | "log" => I::FileText,
        _ if project::bytes::binary(path) => I::Binary,
        _ => I::File,
    }
}

pub fn language(path: &Path) -> &'static str {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match path.extension().and_then(|e| e.to_str()) {
        Some("c" | "h") => "c",
        Some("cpp" | "cc" | "cxx" | "hpp" | "hh") => "cpp",
        Some("cmake") => "cmake",
        Some("s" | "S" | "asm") => "asm",
        Some("ld" | "lds") => "linker",
        // CMake fills in a template of it.
        Some("in") if name.ends_with(".ld.in") => "linker",
        Some("dts" | "dtsi" | "overlay") => "devicetree",
        Some("conf") => "options",
        _ if name == "CMakeLists.txt" => "cmake",
        _ if name == ".config" || name.ends_with("_defconfig") => "options",
        _ => "text",
    }
}

/// Teaches the editor the languages that it does not know.
pub fn register_languages() {
    for grammar in grammars::all() {
        let language = grammar.language;
        let config = LanguageConfig::new(
            grammar.name,
            language,
            Vec::new(),
            grammar.highlights,
            "",
            "",
        );
        LanguageRegistry::singleton().register(grammar.name, &config);
    }
}

/// For people, where `language` is for the highlighter.
pub fn language_name(path: &Path) -> &'static str {
    match language(path) {
        "c" => "C",
        "cpp" => "C++",
        "cmake" => "CMake",
        "asm" => "Assembly",
        "linker" => "Linker script",
        "devicetree" => "Devicetree",
        "options" => "Options",
        _ => "Text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reads_back() {
        let folder = std::env::temp_dir().join(format!("blinkwright-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.c");
        write(&file, "int x;\n").unwrap();
        write(&file, "int y;\n").unwrap();
        assert_eq!(read(&file).unwrap(), "int y;\n");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "no leftovers");
        fs::write(&file, [0xFF, 0xFE]).unwrap();
        assert!(read(&file).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_has_the_name_that_is_on_the_disk() {
        let folder = std::env::temp_dir().join(format!("blinkwright-named-{}", std::process::id()));
        fs::create_dir_all(folder.join("Src")).unwrap();
        let file = folder.join("Src").join("main.c");
        fs::write(&file, "").unwrap();
        let named = |path: &str| as_named(&folder, Path::new(path));
        assert_eq!(named("Src/main.c").as_ref(), Some(&file));
        assert_eq!(as_named(&folder, &file).as_ref(), Some(&file));
        // Other disks have no such file.
        assert!(named("src/main.c").is_none_or(|path| path == file));
        assert_eq!(named("src/other.c"), None);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn colors_files_of_firmware() {
        register_languages();
        for (name, language) in [
            ("startup_stm32f401xe.s", "asm"),
            ("stm32f407.ld", "linker"),
            ("memory.ld.in", "linker"),
            ("main.c", "c"),
        ] {
            let found = super::language(Path::new(name));
            assert_eq!(found, language);
            let known = LanguageRegistry::singleton().language(found);
            assert!(known.is_some_and(|one| one.language.is_some()), "{name}");
        }
        // Every query fits its grammar.
        let text = gpui_kit::component::Rope::from("Reset_Handler:\n  ldr r0, =1\n");
        let mut colors = gpui_kit::component::highlighter::SyntaxHighlighter::new("asm");
        colors.update(None, &text, None);
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_dark();
        let styles = colors.styles(&(0..text.len()), &*theme);
        assert!(styles.iter().any(|(_, style)| style.color.is_some()));
    }

    #[test]
    fn finds_the_indentation_in_use() {
        let of = |text| {
            let found = indentation(text, 4);
            (found.tab_size, found.hard_tabs)
        };
        assert_eq!(
            of("int main(void)\n{\n  if (x)\n  {\n    y();\n  }\n}\n"),
            (2, false)
        );
        assert_eq!(of("{\n\tx();\n\ty();\n}\n"), (4, true));
        assert_eq!(of(""), (4, false));
    }

    #[test]
    fn never_replaces_another_file() {
        let folder = std::env::temp_dir().join(format!("blinkwright-names-{}", std::process::id()));
        let (a, b) = (folder.join("sub/a.c"), folder.join("sub/b.c"));
        create(&a).unwrap();
        create(&b).unwrap();
        assert!(create(&a).is_err());
        assert!(rename(&a, &b).is_err());
        rename(&a, &folder.join("sub/c.c")).unwrap();
        let entries = scan(&folder);
        assert_eq!(entries[0].name, "sub");
        assert_eq!(flatten(&entries), [b, folder.join("sub/c.c")]);
        let open = HashSet::from([folder.join("sub")]);
        assert_eq!(expanded(&tree_items(&entries, &open)), open);
        fs::remove_dir_all(&folder).unwrap();
    }
}

#[test]
fn firmware_icons_are_bundled_and_vendor_open_is_explicit() {
    use gpui_kit::AssetSource;
    for name in [
        "CMakeLists.txt",
        "board.IOC",
        "p.ewp",
        "README.md",
        "memory.ld",
        "main.map",
        "motor.elf",
        "image.hex",
        "device.svd",
        "main.c",
        "motor.h",
        "project.toml",
        "script.py",
        "notes.txt",
        "data.bin",
        "other",
    ] {
        let id = icon(Path::new(name)).path();
        assert!(
            crate::assets::Assets.load(&id).unwrap().is_some(),
            "{name} {id}"
        );
    }
    assert!(external_project(Path::new("motor.IOC")));
    assert!(!external_project(Path::new("motor.ioc.exe")));
}
