//! What went wrong with a file, in words that tell what to do next.

use std::io::{Error, ErrorKind};

/// Another program has the file open. The standard library has no kind for it.
const WINDOWS_IN_USE: [i32; 2] = [32, 33];

/// Whole sentences, to follow others: `Cannot open main.c. It was moved…`.
/// Errors with words of their own keep them.
pub fn explain(error: &Error) -> String {
    let text = error.to_string();
    // Some libraries only put the path around the words of the system.
    let is_own = error.get_ref().is_some() && !text.contains(CODE);
    if is_own {
        return sentence(&text);
    }
    if cfg!(windows) && error.raw_os_error().is_some_and(is_in_use) {
        return IN_USE.into();
    }
    match plain(error.kind()) {
        Some(words) => words.into(),
        None => sentence(&without_code(&text)),
    }
}

const CODE: &str = " (os error ";
const IN_USE: &str = "Another program is using it. Close it there, then try again.";

fn is_in_use(code: i32) -> bool {
    WINDOWS_IN_USE.contains(&code)
}

fn plain(kind: ErrorKind) -> Option<&'static str> {
    Some(match kind {
        ErrorKind::NotFound => {
            "The file or its folder was moved, renamed or deleted. Look where it is now, or \
             restore it."
        }
        ErrorKind::PermissionDenied => denied(cfg!(windows)),
        ErrorKind::ReadOnlyFilesystem => {
            "This disk can only be read. Choose a folder on another one."
        }
        ErrorKind::IsADirectory => "This is a folder, not a file. Choose a file in it.",
        ErrorKind::NotADirectory => {
            "A part of its path is a file, not a folder. Check the path, or rename that file."
        }
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            "The disk is full. Delete something you do not need, then try again."
        }
        ErrorKind::AlreadyExists => {
            "Something with this name is there already. Choose another name."
        }
        ErrorKind::DirectoryNotEmpty => "The folder is not empty. Look at what is in it first.",
        ErrorKind::InvalidFilename => {
            "The name is too long, or has a letter that is not allowed. Choose another name."
        }
        ErrorKind::ResourceBusy | ErrorKind::ExecutableFileBusy => IN_USE,
        _ => return None,
    })
}

/// Windows gives the same error for a missing right and for a file that another
/// program keeps open. The one that is quicker to try comes first.
fn denied(on_windows: bool) -> &'static str {
    if on_windows {
        "Another program is using it, or you are not allowed to do this. Close it there and try \
         again. If that does not help, check who may read and change the file and its folder."
    } else {
        "You are not allowed to do this. Check who may read and change the file and its folder."
    }
}

/// The number of an error helps only those who write the system.
fn without_code(text: &str) -> String {
    let Some(start) = text.find(CODE) else {
        return text.into();
    };
    let end = text[start..]
        .find(')')
        .map_or(text.len(), |i| start + i + 1);
    format!("{}{}", &text[..start], &text[end..])
}

fn sentence(text: &str) -> String {
    let text = text.trim();
    // Names of files stay as they are.
    let is_word = text
        .split(' ')
        .next()
        .is_some_and(|word| word.chars().all(char::is_alphabetic));
    let mut letters = text.chars();
    let mut result: String = match letters.next() {
        Some(first) if is_word => first.to_uppercase().chain(letters).collect(),
        _ => text.into(),
    };
    if !result.ends_with(['.', '!', '?']) {
        result.push('.');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_happened_and_what_to_do() {
        let folder = tempfile::tempdir().unwrap();
        let missing = std::fs::read(folder.path().join("motor.c")).unwrap_err();
        let text = explain(&missing);
        assert!(text.contains("moved, renamed or deleted"), "{text}");
        assert!(!text.contains("os error"), "{text}");
        let wrapped = crate::snapshot(&folder.path().join("gone"), "a", "").unwrap_err();
        assert_eq!(explain(&wrapped), text);
        for (kind, words) in [
            (ErrorKind::PermissionDenied, "not allowed"),
            (ErrorKind::IsADirectory, "is a folder"),
            (ErrorKind::StorageFull, "disk is full"),
            (ErrorKind::AlreadyExists, "Choose another name"),
            (ErrorKind::ReadOnlyFilesystem, "only be read"),
        ] {
            assert!(explain(&kind.into()).contains(words), "{kind:?}");
        }
    }

    #[test]
    fn names_both_reasons_only_where_the_system_mixes_them() {
        assert!(denied(true).starts_with("Another program is using it, or you are not allowed"));
        assert!(denied(true).contains("Close it there"));
        assert!(!denied(false).contains("program"));
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_is_no_file() {
        let folder = tempfile::tempdir().unwrap();
        let error = std::fs::read(folder.path()).unwrap_err();
        assert!(explain(&error).starts_with("This is a folder"));
    }

    #[test]
    fn keeps_the_words_of_others_without_the_number() {
        let own = Error::new(ErrorKind::NotFound, "blinkwright.toml: line 3 is wrong");
        assert_eq!(explain(&own), "blinkwright.toml: line 3 is wrong.");
        let own = Error::other("choose a file inside a writable folder");
        assert_eq!(explain(&own), "Choose a file inside a writable folder.");
        let odd = "Device not configured (os error 6)";
        assert_eq!(without_code(odd), "Device not configured");
        assert_eq!(without_code("a (os error 6) at b"), "a at b");
    }
}
