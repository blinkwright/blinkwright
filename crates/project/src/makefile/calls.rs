//! What `make` would run, without running it.

use std::path::{Path, PathBuf};

/// How one file is compiled.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub folder: PathBuf,
    pub file: String,
    pub arguments: Vec<String>,
}

/// The command that only prints what a build of all files would run. `None` if
/// the build is more than one call of make.
pub fn dry_run(command: &str) -> Option<String> {
    let first = command.split_whitespace().next()?;
    let is_make = matches!(first, "make" | "gmake" | "mingw32-make");
    let is_one = !command.contains(['&', '|', ';', '<', '>', '`', '\n']);
    // Later options win, so nothing mixes the lines.
    (is_make && is_one).then(|| format!("{command} -n -B -w -j1"))
}

/// The calls of a compiler in the output of [`dry_run`].
pub fn calls(folder: &Path, output: &str) -> Vec<Call> {
    let mut calls: Vec<Call> = Vec::new();
    let mut folders = vec![folder.to_owned()];
    let joined = output.replace("\\\r\n", " ").replace("\\\n", " ");
    for line in joined.lines() {
        if let Some(entered) = between(line, ": Entering directory ") {
            folders.push(entered.into());
            continue;
        }
        if between(line, ": Leaving directory ").is_some() {
            folders.pop();
            continue;
        }
        let mut here = folders.last().cloned().unwrap_or_else(|| folder.to_owned());
        for words in commands(line) {
            if let [cd, to] = &words[..]
                && cd == "cd"
            {
                here = here.join(to);
                continue;
            }
            for call in compiled(&here, words) {
                let is_same = |old: &Call| old.file == call.file && old.folder == call.folder;
                if !calls.iter().any(is_same) {
                    calls.push(call);
                }
            }
        }
    }
    calls
}

/// Make quotes the folder as `x', or in newer versions as 'x'.
fn between<'a>(line: &'a str, words: &str) -> Option<&'a str> {
    let (make, folder) = line.split_once(words)?;
    let is_make = make.contains("make") && !make.contains(' ');
    is_make.then(|| folder.trim().trim_matches(['`', '\'']))
}

/// One call for each source, also if the program is built in one step.
fn compiled(folder: &Path, words: Vec<String>) -> Vec<Call> {
    let is_compiler = |word: &String| {
        let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
        let name = name.strip_suffix(".exe").unwrap_or(name);
        let ends = ["gcc", "g++", "clang", "clang++"];
        ends.iter().any(|end| {
            let rest = name.strip_suffix(end);
            rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('-'))
        })
    };
    // Before it can stand variables or a program such as ccache.
    let Some(start) = words.iter().take(4).position(is_compiler) else {
        return Vec::new();
    };
    let words = &words[start..];
    let takes_value = |word: &String| {
        let known = [
            "-o", "-MF", "-MT", "-MQ", "-I", "-D", "-include", "-T", "-x", "-u",
        ];
        known.contains(&word.as_str())
    };
    let is_source = |word: &String| {
        let ending = word.rsplit_once('.').map(|(_, ending)| ending);
        let known = ["c", "s", "S", "cpp", "cc", "cxx", "C", "asm"];
        !word.starts_with('-') && ending.is_some_and(|ending| known.contains(&ending))
    };
    let sources: Vec<usize> = (1..words.len())
        .filter(|at| is_source(&words[*at]) && !takes_value(&words[at - 1]))
        .collect();
    let without_others = |at: usize| {
        let kept = words.iter().enumerate();
        let kept = kept.filter(|(other, _)| *other == at || !sources.contains(other));
        kept.map(|(_, word)| word.clone()).collect()
    };
    let call = |at: &usize| Call {
        folder: folder.to_owned(),
        file: words[*at].clone(),
        arguments: without_others(*at),
    };
    sources.iter().map(call).collect()
}

/// The words of one command.
pub(crate) fn split(line: &str) -> Vec<String> {
    commands(line).into_iter().flatten().collect()
}

/// The commands of a line in words, as a shell splits them.
fn commands(line: &str) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('\''), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            // On Windows it also stands in paths.
            (_, '\\') => match chars.peek() {
                Some(next) if "\\\"$`'() ;&|<>#".contains(*next) => {
                    let keeps = quote.is_some() && !"\\\"$`".contains(*next);
                    let word = word.get_or_insert_default();
                    if keeps {
                        word.push('\\');
                    }
                    word.extend(chars.next());
                }
                _ => word.get_or_insert_default().push('\\'),
            },
            (None, ' ' | '\t') => all.last_mut().expect("never empty").extend(word.take()),
            (None, ';' | '&' | '|') => {
                all.last_mut().expect("never empty").extend(word.take());
                all.push(Vec::new());
            }
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    all.last_mut().expect("never empty").extend(word);
    all.retain(|words| !words.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_make_what_it_would_run() {
        assert_eq!(
            dry_run("make -j8 GCC_PATH=").as_deref(),
            Some("make -j8 GCC_PATH= -n -B -w -j1")
        );
        for other in [
            "./build.sh",
            "make && rm x",
            "cmake --build build",
            "make; x",
            "",
        ] {
            assert_eq!(dry_run(other), None, "{other}");
        }
    }

    #[test]
    fn finds_the_calls_of_the_compiler() {
        let output = "mkdir -p build\n\
            /x/bin/arm-none-eabi-gcc -c -DA=1 '-D__weak=__attribute__((weak))' -DN=\\\"a\\\" \\\n  -Wa,-a=build/main.lst -MF\"build/main.d\" Src/main.c -o build/main.o\n\
            echo Compiling b.c\n\
            make[1]: Entering directory `/p/lib'\n\
            cd sub && ccache arm-none-eabi-g++ -c a.cpp; echo done\n\
            make[1]: Leaving directory `/p/lib'\n\
            arm-none-eabi-gcc -T x.ld one.c two.s -o app.elf\n\
            arm-none-eabi-gcc build/main.o -o app.elf\n\
            arm-none-eabi-objcopy app.elf app.bin\n";
        let calls = calls(Path::new("/p"), output);
        let files: Vec<_> = calls
            .iter()
            .map(|call| (call.folder.clone(), call.file.as_str()))
            .collect();
        let project = PathBuf::from("/p");
        let library = PathBuf::from("/p/lib/sub");
        assert_eq!(
            files,
            [
                (project.clone(), "Src/main.c"),
                (library, "a.cpp"),
                (project.clone(), "one.c"),
                (project, "two.s"),
            ]
        );
        let first = &calls[0].arguments;
        assert!(first.contains(&"-D__weak=__attribute__((weak))".to_owned()));
        assert!(first.contains(&"-DN=\"a\"".to_owned()));
        assert!(first.contains(&"-MFbuild/main.d".to_owned()));
        assert!(!calls[2].arguments.contains(&"two.s".to_owned()));
    }
}
