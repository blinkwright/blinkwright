//! Diagnostics shared by GCC, Clang and their linkers.
use api::Problem;
use std::path::{Path, PathBuf};

/// Reads the output line by line. The linkers spread one error over several.
#[derive(Default)]
pub(super) struct Reader {
    /// The object file whose errors GNU's linker lists next.
    object: Option<String>,
    /// What LLVM's linker misses or has twice. The places follow.
    symbol: Option<String>,
    /// Where the last error of the linker is.
    last: Option<(PathBuf, u32)>,
}

impl Reader {
    /// `folder` is where the build runs.
    pub fn problem(&mut self, folder: &Path, line: &str) -> Option<Problem> {
        let line = tools::without_colors(line);
        if let Some(found) = compiler(folder, &line) {
            return Some(found);
        }
        let (file, line, message) = match self.gnu(folder, &line) {
            None => self.llvm(folder, &line)?,
            Some(found) => found,
        };
        let place = (file.clone(), line);
        // Only what a missing function brings with it.
        let follows = self.last.as_ref() == Some(&place) && message.starts_with(RELOCATION);
        self.last = Some(place);
        (!follows).then_some(Problem {
            error: true,
            file,
            line,
            column: 1,
            message,
        })
    }

    /// `ld: main.o: in function `main':`, then
    /// `/p/main.c:5:(.text.main+0x6): undefined reference to `missing'`.
    fn gnu(&mut self, folder: &Path, line: &str) -> Option<(PathBuf, u32, String)> {
        let line = without_linker(line);
        if let Some((object, _)) = line.split_once(": in function ") {
            self.object = Some(object.to_owned());
            return None;
        }
        let (at, _) = GNU.iter().find_map(|text| {
            line.match_indices(text)
                .find(|(at, _)| line[..*at].ends_with(": "))
        })?;
        let (place, message) = (&line[..at - 2], &line[at..]);
        let (file, number) = self.place(folder, place)?;
        // It names where the first one is, with its object file.
        let message = match message.split_once("; ") {
            Some((twice, first)) => {
                let first = first.strip_suffix(": first defined here");
                let first = first.and_then(|first| self.place(folder, first));
                first.map_or(twice.to_owned(), |(file, line)| {
                    let file = file.strip_prefix(folder).unwrap_or(&file);
                    format!("{twice}, first defined in {}:{line}", file.display())
                })
            }
            None => message.to_owned(),
        };
        Some((file, number, message))
    }

    /// `main.o:/p/main.c:5:(.text+0x6)`, in which only one of the files is certain.
    fn place(&self, folder: &Path, place: &str) -> Option<(PathBuf, u32)> {
        let place = match place.rsplit_once(":(") {
            Some((place, section)) if section.ends_with(')') => place,
            _ => place,
        };
        let behind = |end| place.split_once(end).map(|(_, file)| file);
        let file = OBJECTS.into_iter().find_map(behind).unwrap_or(place);
        if let Some((file, line)) = file.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return Some((folder.join(file), line));
        }
        // A program without debug information has no lines.
        let object = match place.ends_with(".o") || place.ends_with(".obj") {
            true => place,
            false => self.object.as_deref()?,
        };
        Some((source(folder, object)?, 1))
    }

    /// `ld.lld: error: undefined symbol: missing`, then
    /// `>>> referenced by main.c:5 (/p/main.c:5)`.
    fn llvm(&mut self, folder: &Path, line: &str) -> Option<(PathBuf, u32, String)> {
        if let Some((_, message)) = line.split_once("lld: error: ") {
            let is_symbol = message.contains(" symbol: ");
            self.symbol = is_symbol.then(|| message.to_owned());
            return None;
        }
        let place = line
            .strip_prefix(">>> referenced by ")
            .or_else(|| line.strip_prefix(">>> defined at "))?;
        let message = self.symbol.clone()?;
        let (_, place) = place.strip_suffix(')')?.rsplit_once(" (")?;
        let (file, line) = place.rsplit_once(':')?;
        Some((folder.join(file), line.parse().ok()?, message))
    }
}

const RELOCATION: &str = "dangerous relocation: ";
const GNU: [&str; 4] = [
    "undefined reference to ",
    "multiple definition of ",
    "relocation truncated to fit: ",
    RELOCATION,
];
/// How an object file ends before the place in it, also inside a library.
const OBJECTS: [&str; 4] = [".obj:", ".o:", ".obj):", ".o):"];

/// `/tools/bin/arm-none-eabi-ld.exe: `, which GNU's linker puts before most lines.
fn without_linker(line: &str) -> &str {
    ["ld: ", "ld.exe: ", "ld.bfd: ", "ld.bfd.exe: "]
        .into_iter()
        .filter_map(|name| {
            let (before, rest) = line.split_once(name)?;
            let is_program = before.is_empty() || before.ends_with(['/', '\\', '-']);
            is_program.then_some(rest)
        })
        .next()
        .unwrap_or(line)
}

/// CMake makes `sub/CMakeFiles/app.dir/src/main.c.obj` of `sub/src/main.c`.
fn source(folder: &Path, object: &str) -> Option<PathBuf> {
    let object = object.replace('\\', "/");
    let (above, rest) = object.split_once("CMakeFiles/")?;
    let (_, name) = rest.split_once(".dir/")?;
    let name = name.strip_suffix(".obj").or(name.strip_suffix(".o"))?;
    let file = folder.join(above).join(name);
    file.is_file().then_some(file)
}

/// Reads `src/main.c:12:5: error: 'x' undeclared`, as GCC and Clang write it.
fn compiler(folder: &Path, line: &str) -> Option<Problem> {
    let (place, error, message) = [
        (": fatal error: ", true),
        (": error: ", true),
        (": warning: ", false),
    ]
    .into_iter()
    .find_map(|(mark, error)| {
        let (place, message) = line.split_once(mark)?;
        Some((place, error, message))
    })?;
    let mut numbers = place.rsplitn(3, ':');
    let last = numbers.next()?.parse().ok()?;
    // The linker gives only a line.
    let (line, column, file) = match numbers.next()?.parse() {
        Ok(line) => (line, last, numbers.next()?),
        Err(_) => (last, 1, place.rsplit_once(':')?.0),
    };
    Some(Problem {
        error,
        // Ninja and Make run in the build folder, but CMake gives whole paths.
        file: folder.join(file),
        line,
        column,
        message: message.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(folder: &Path, line: &str) -> Option<Problem> {
        Reader::default().problem(folder, line)
    }

    /// Reads what one build has written: file, line and message.
    fn read(folder: &Path, output: &str) -> Vec<(PathBuf, u32, String)> {
        let mut reader = Reader::default();
        let lines = output.lines();
        let found = lines.filter_map(|line| reader.problem(folder, line));
        found
            .inspect(|found| assert!(found.error))
            .map(|found| (found.file, found.line, found.message))
            .collect()
    }

    const LD: &str = "C:/tools/arm gnu/bin/../lib/gcc/arm-none-eabi/16.2.1/bin/ld.exe: ";

    #[test]
    fn understands_the_linker_of_gnu() {
        let output = format!(
            "{LD}CMakeFiles/app.dir/src/part.c.obj:C:/p/src/part.c:2: multiple definition of \
             `twice'; CMakeFiles/app.dir/src/main.c.obj:C:/p/src/main.c:3: first defined here\n\
             {LD}CMakeFiles/app.dir/src/main.c.obj: in function `main':\n\
             C:/p/src/main.c:5:(.text.main+0x6): undefined reference to `missing'\n\
             {LD}(missing): Unknown destination type (ARM/Thumb) in main.c.obj\n\
             C:/p/src/main.c:5:(.text.main+0x6): dangerous relocation: unsupported relocation\n\
             {LD}src/main.c:6:(.text.main+0x18): undefined reference to `other'\n\
             /usr/bin/ld: /p/old.c:7: undefined reference to `gone'\n\
             collect2.exe: error: ld returned 1 exit status"
        );
        // An absolute path of Windows is none elsewhere.
        let folder = Path::new("C:/p");
        let place = |file: &str| folder.join(file);
        let expected = [
            (
                place("C:/p/src/part.c"),
                2,
                "multiple definition of `twice', first defined in ",
            ),
            (
                place("C:/p/src/main.c"),
                5,
                "undefined reference to `missing'",
            ),
            (place("src/main.c"), 6, "undefined reference to `other'"),
            (place("/p/old.c"), 7, "undefined reference to `gone'"),
        ];
        let found = read(folder, &output);
        assert_eq!(found.len(), expected.len(), "{found:#?}");
        for (found, (file, line, message)) in found.iter().zip(expected) {
            assert_eq!((&found.0, found.1), (&file, line));
            assert!(found.2.starts_with(message), "{}", found.2);
        }
        assert!(found[0].2.ends_with("main.c:3"), "{}", found[0].2);
    }

    #[test]
    fn a_program_without_lines_still_names_its_files() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["src/main.c", "sub/part.c"] {
            let file = folder.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let output = "\
            /usr/bin/arm-none-eabi-ld: sub/CMakeFiles/part.dir/part.c.obj:(.data+0x0): multiple \
            definition of `twice'; CMakeFiles/app.dir/src/main.c.obj:(.data+0x0): first defined here\n\
            /usr/bin/arm-none-eabi-ld: CMakeFiles/app.dir/src/main.c.obj: in function `main':\n\
            main.c:(.text.main+0x6): undefined reference to `missing'\n\
            /usr/bin/arm-none-eabi-ld: libother.a(other.c.obj): in function `other':\n\
            other.c:(.text.other+0x6): undefined reference to `missing'";
        let found = read(folder.path(), output);
        let files: Vec<_> = found.iter().map(|(file, line, _)| (file, *line)).collect();
        let [main, part] = ["src/main.c", "sub/part.c"].map(|name| folder.path().join(name));
        assert_eq!(files, [(&part, 1), (&main, 1)]);
        let first = format!("first defined in {}:1", Path::new("src/main.c").display());
        assert!(found[0].2.ends_with(&first), "{}", found[0].2);
    }

    #[test]
    fn understands_the_linker_of_llvm() {
        let output = "\
            ld.lld: error: undefined symbol: missing\n\
            >>> referenced by main.c:5 (/p/src/main.c:5)\n\
            >>>               CMakeFiles/app.dir/src/main.c.obj:(main)\n\
            ld.lld: error: duplicate symbol: twice\n\
            >>> defined at main.c:3 (/p/src/main.c:3)\n\
            >>>            CMakeFiles/app.dir/src/main.c.obj:(twice)\n\
            >>> defined at part.c:2 (/p/src/part.c:2)\n\
            ld.lld: error: section '.text' will not fit in region 'FLASH': overflowed by 9 bytes\n\
            >>> referenced by main.c:5 (/p/src/main.c:5)\n\
            clang: error: linker command failed with exit code 1 (use -v to see invocation)";
        let folder = Path::new("/p");
        let place = |file: &str| folder.join(file);
        assert_eq!(
            read(folder, output),
            [
                (
                    place("/p/src/main.c"),
                    5,
                    "undefined symbol: missing".into()
                ),
                (place("/p/src/main.c"), 3, "duplicate symbol: twice".into()),
                (place("/p/src/part.c"), 2, "duplicate symbol: twice".into()),
            ]
        );
    }

    #[test]
    fn what_newlib_lacks_is_no_problem() {
        let output = "\
            /usr/bin/ld: libc.a(libc_a-closer.o): in function `_close_r':\n\
            closer.c:(.text._close_r+0xc): warning: _close is not implemented and will always fail\n\
            Memory region         Used Size  Region Size  %age Used";
        assert_eq!(read(Path::new("/p"), output), []);
    }

    #[test]
    fn accepts_colored_diagnostics_and_a_linker_without_columns() {
        let folder = Path::new("build");
        let colored = "\x1b[1msrc/a.c:21:4: \x1b[31merror: \x1b[0mmissing ;";
        let found = problem(folder, colored).unwrap();
        assert_eq!(found.file, folder.join("src/a.c"));
        assert_eq!((found.line, found.column), (21, 4));
        assert_eq!(found.message, "missing ;");
        let found = problem(folder, "src/main.c:18: warning: symbol missing").unwrap();
        assert_eq!((found.line, found.column), (18, 1));
        assert!(!found.error);
    }

    #[test]
    fn understands_the_compiler() {
        let read = |line: &str| problem(Path::new("/p"), line);
        let found = read("/p/src/main.c:12:5: error: 'x' undeclared").unwrap();
        assert_eq!(found.file, Path::new("/p/src/main.c"));
        assert_eq!((found.line, found.column, found.error), (12, 5, true));
        assert_eq!(found.message, "'x' undeclared");
        let found = read("src/a.c:3:1: warning: unused variable").unwrap();
        assert_eq!(found.file, Path::new("/p/src/a.c"));
        assert!(!found.error);
        assert_eq!(read("[3/7] Building C object main.c.obj"), None);
        assert_eq!(read("ninja: error: loading 'build.ninja'"), None);
    }
}
