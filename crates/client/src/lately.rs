//! What the projects that were opened lately say about themselves.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        mpsc::{RecvTimeoutError, channel},
    },
    thread,
    time::{Duration, Instant},
};

use settings::History;

/// macOS lets a program wait at the first file on the desktop until the user has
/// allowed it, and a network drive can be gone. No list may wait for that.
const PATIENCE: Duration = Duration::from_secs(1);

/// Folders that did not answer, for as long as somebody still waits for them.
static SILENT: Mutex<Option<HashMap<PathBuf, Weak<()>>>> = Mutex::new(None);

/// The projects that the user of this computer opened, the last one first.
pub fn folders() -> Vec<PathBuf> {
    let history = settings::folder().map(|folder| History::load(&folder.join("history.toml")));
    history.unwrap_or_default().folders
}

/// Asks all at the same time. Those that do not answer in time are left out, and
/// not asked again before they do.
pub fn ask<T: Send + 'static>(
    folders: &[PathBuf],
    question: impl Fn(&Path) -> Option<T> + Copy + Send + 'static,
) -> Vec<(PathBuf, T)> {
    let begin = Instant::now();
    let (sender, receiver) = channel();
    let mut waiting = HashMap::new();
    for (place, folder) in folders.iter().enumerate() {
        if is_silent(folder) {
            continue;
        }
        let (sender, asked) = (sender.clone(), folder.clone());
        let asking = Arc::new(());
        waiting.insert(place, Arc::downgrade(&asking));
        thread::spawn(move || {
            sender.send((place, question(&asked))).ok();
            drop(asking);
        });
    }
    drop(sender);
    let mut answers = Vec::new();
    while !waiting.is_empty() {
        let left = PATIENCE.saturating_sub(begin.elapsed());
        match receiver.recv_timeout(left) {
            Ok((place, answer)) => {
                waiting.remove(&place);
                answers.extend(answer.map(|answer| (place, answer)));
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
    }
    let mut silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    let silent = silent.get_or_insert_default();
    silent.retain(|_, asking| asking.strong_count() > 0);
    silent.extend(
        waiting
            .into_iter()
            .map(|(place, asking)| (folders[place].clone(), asking)),
    );
    answers.sort_by_key(|(place, _)| *place);
    let answers = answers.into_iter();
    answers
        .map(|(place, answer)| (folders[place].clone(), answer))
        .collect()
}

/// False if the system holds everybody who looks into this folder.
pub fn answers(folder: &Path) -> bool {
    let look = |folder: &Path| Some(folder.read_dir().is_ok());
    !ask(&[folder.to_owned()], look).is_empty()
}

fn is_silent(folder: &Path) -> bool {
    let silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    let asking = silent.as_ref().and_then(|silent| silent.get(folder));
    asking.is_some_and(|asking| asking.strong_count() > 0)
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    /// A pipe that nobody writes holds its reader, as the desktop of macOS does.
    #[test]
    fn a_project_that_does_not_answer_holds_nobody() {
        let root = std::env::temp_dir().join(format!("blinkwright-lately-{}", std::process::id()));
        let folders = ["held", "first", "gone", "second"].map(|name| root.join(name));
        for folder in [&folders[0], &folders[1], &folders[3]] {
            fs::create_dir_all(folder).unwrap();
            fs::write(
                folder.join("name"),
                folder.file_name().unwrap().as_encoded_bytes(),
            )
            .unwrap();
        }
        let pipe = folders[0].join("name");
        fs::remove_file(&pipe).unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );

        let names = || {
            let read = |folder: &Path| fs::read_to_string(folder.join("name")).ok();
            let answers = ask(&folders, read);
            answers
                .into_iter()
                .map(|(_, name)| name)
                .collect::<Vec<_>>()
        };
        let begin = Instant::now();
        assert_eq!(names(), ["first", "second"]);
        assert!(begin.elapsed() < PATIENCE * 5, "{:?}", begin.elapsed());
        // The second time, nobody waits for it at all.
        let begin = Instant::now();
        assert_eq!(names(), ["first", "second"]);
        assert!(begin.elapsed() < PATIENCE / 2, "{:?}", begin.elapsed());

        // The user has answered the question of the system.
        fs::write(&pipe, "held").unwrap();
        while is_silent(&folders[0]) {
            assert!(begin.elapsed() < PATIENCE * 10);
            thread::sleep(Duration::from_millis(5));
        }
        fs::remove_file(&pipe).unwrap();
        fs::write(&pipe, "held").unwrap();
        assert_eq!(names(), ["held", "first", "second"]);
        fs::remove_dir_all(root).unwrap();
    }
}
