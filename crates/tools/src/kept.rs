//! An SDK has thousands of small files, and a virus scanner looks into each one
//! that is opened. So they are read by several threads, and only once.

use std::{
    collections::BTreeMap,
    fs,
    num::NonZero,
    panic,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::SystemTime,
};

const MOST_THREADS: usize = 8;

/// What tells that somebody has changed an SDK, without looking at each file.
type Stamp = Vec<(PathBuf, Option<SystemTime>)>;
type Place<T> = Arc<Mutex<Option<(Stamp, T)>>>;

/// What was read from each installation of Zephyr, until it changes or the
/// program ends.
pub struct Kept<T>(Mutex<BTreeMap<PathBuf, Place<T>>>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Kept<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }
}

impl<T: Clone> Kept<T> {
    /// Who asks while another thread reads waits for the answer of that one.
    pub fn get(&self, workspace: &Path, read: impl FnOnce() -> T) -> T {
        let place = lock(&self.0).entry(workspace.into()).or_default().clone();
        let mut known = lock(&place);
        let now = stamp(workspace);
        if let Some((then, value)) = known.as_ref()
            && *then == now
        {
            return value.clone();
        }
        let value = read();
        *known = Some((now, value.clone()));
        value
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Each version that `west` or Git takes out leaves a line in `logs/HEAD`. The
/// time of a folder tells that a file in it is new, gone or replaced.
fn stamp(workspace: &Path) -> Stamp {
    let time = |path: PathBuf| {
        let changed = fs::metadata(&path).and_then(|about| about.modified());
        (path, changed.ok())
    };
    let mut stamp: Stamp = [
        "zephyr/VERSION",
        "zephyr/.git/logs/HEAD",
        "nrf/.git/logs/HEAD",
    ]
    .into_iter()
    .map(|name| time(workspace.join(name)))
    .collect();
    for boards in ["zephyr/boards", "nrf/boards"] {
        let vendors = folders_in(&workspace.join(boards));
        let boards = vendors.iter().flat_map(|(vendor, _)| folders_in(vendor));
        stamp.extend(boards);
    }
    stamp.sort();
    stamp
}

/// Each folder is asked itself. The time that Windows tells together with the
/// names stays the old one until somebody opens the folder.
fn folders_in(folder: &Path) -> Stamp {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let folders = folders.map(|entry| {
        let path = entry.path();
        let changed = fs::metadata(&path).and_then(|about| about.modified());
        (path, changed.ok())
    });
    folders.collect()
}

/// Does the same with each of them on all cores, and returns the results in the
/// order of `items`.
pub fn at_once<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    // Also a single core gains, because most of the time files are waited for.
    let count = cores.clamp(2, MOST_THREADS).min(items.len());
    let next = AtomicUsize::new(0);
    let until_all_are_done = || {
        let mut done = Vec::new();
        loop {
            let place = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(place) else {
                return done;
            };
            done.push((place, work(item)));
        }
    };
    let mut results: Vec<_> = thread::scope(|scope| {
        let threads: Vec<_> = (0..count)
            .map(|_| scope.spawn(until_all_are_done))
            .collect();
        let results = threads.into_iter().map(|thread| thread.join());
        results
            .flat_map(|result| result.unwrap_or_else(|why| panic::resume_unwind(why)))
            .collect()
    });
    results.sort_by_key(|(place, _)| *place);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn an_sdk_is_read_again_only_after_a_change() {
        let root = tempfile::tempdir().unwrap();
        let board = root.path().join("zephyr/boards/acme/one");
        fs::create_dir_all(&board).unwrap();
        fs::create_dir_all(root.path().join("zephyr/.git/logs")).unwrap();
        let (kept, reads) = (Kept::new(), Cell::new(0));
        let read = || {
            kept.get(root.path(), || {
                reads.set(reads.get() + 1);
                reads.get()
            })
        };
        assert_eq!((read(), read()), (1, 1));
        // Times are exact to some milliseconds on many systems.
        let wait = || thread::sleep(std::time::Duration::from_millis(20));
        wait();
        fs::write(board.join("one.yaml"), "identifier: one").unwrap();
        assert_eq!((read(), read()), (2, 2), "a file is new");
        fs::create_dir(root.path().join("zephyr/boards/acme/two")).unwrap();
        assert_eq!((read(), read()), (3, 3), "a board is new");
        fs::write(root.path().join("zephyr/.git/logs/HEAD"), "pull").unwrap();
        assert_eq!((read(), read()), (4, 4), "Git took out another version");
        // Another installation has its own.
        let other = tempfile::tempdir().unwrap();
        assert_eq!(kept.get(other.path(), || 9), 9);
        assert_eq!(read(), 4);
    }

    #[test]
    fn who_comes_later_waits_for_the_first_one() {
        let root = tempfile::tempdir().unwrap();
        let (kept, reads) = (Kept::new(), AtomicUsize::new(0));
        let all = at_once(&[(); 4], |()| {
            kept.get(root.path(), || {
                thread::sleep(std::time::Duration::from_millis(50));
                reads.fetch_add(1, Ordering::Relaxed)
            })
        });
        assert_eq!((all, reads.into_inner()), (vec![0; 4], 1));
    }

    #[test]
    fn the_order_stays() {
        let numbers: Vec<u32> = (0..500).collect();
        let twice = at_once(&numbers, |number| number * 2);
        assert!(
            twice
                .iter()
                .eq(numbers.iter().map(|n| n * 2).collect::<Vec<_>>().iter())
        );
        assert!(at_once(&[] as &[u32], |n| *n).is_empty());
    }
}
