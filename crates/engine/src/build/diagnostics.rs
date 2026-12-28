//! Diagnostics shared by GCC, Clang and their linkers.
use api::Problem;
use std::path::Path;

/// Reads `src/main.c:12:5: error: 'x' undeclared`, as GCC and Clang write it.
pub(super) fn problem(folder: &Path, line: &str) -> Option<Problem> {
    let line = tools::without_colors(line);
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
