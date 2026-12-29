//! Prints the lists that `cargo xtask boards` compares, from the files of the
//! SDKs: `boards <Pico SDK> <folder of an SDK>...`. The last ones are named such
//! as `zephyr-4.5.1` or `ncs-3.4.3`, and the newest of each kind comes first.

use std::{
    collections::{BTreeMap, HashSet},
    env,
    path::PathBuf,
};

use tools::ZephyrBoard;

struct Found {
    board: ZephyrBoard,
    samples: u32,
    /// The oldest series with it, for each kind.
    since: BTreeMap<String, String>,
    /// Each version so far had it.
    is_open: HashSet<String>,
}

fn main() {
    let folders: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let Some((pico, sdks)) = folders.split_first() else {
        eprintln!("usage: boards <pico-sdk> <sdk>...");
        std::process::exit(2);
    };
    let mut all = BTreeMap::<String, Found>::new();
    let mut seen = HashSet::new();
    for folder in sdks {
        let id = folder.file_name().unwrap_or_default().to_string_lossy();
        let (kind, _) = id.split_once('-').expect("a name such as ncs-3.4.3");
        let is_newest = seen.insert(kind.to_owned());
        let mut boards = tools::zephyr_boards(folder);
        // Nordic's SDK brings the drivers of other chips no longer.
        boards.retain(|one| kind != "ncs" || one.manufacturer == tools::FIRST_MAKERS[0]);
        if !is_newest {
            let own: HashSet<_> = boards.iter().map(|one| one.id.as_str()).collect();
            // One that is missing in between has gone, and came back later.
            for one in all.values_mut() {
                let has_all = one.is_open.contains(kind);
                if has_all && own.contains(one.board.id.as_str()) {
                    one.since.insert(kind.into(), tools::series(&id).into());
                } else {
                    one.is_open.remove(kind);
                }
            }
            continue;
        }
        let samples = client::samples::count_mentions(folder, &boards);
        for board in boards {
            let count = samples.get(&board.id).copied().unwrap_or(0);
            let one = all.entry(board.id.clone()).or_insert(Found {
                board,
                samples: 0,
                since: BTreeMap::new(),
                is_open: HashSet::new(),
            });
            one.samples = one.samples.max(count);
            one.since.insert(kind.into(), tools::series(&id).into());
            one.is_open.insert(kind.into());
        }
    }
    for one in all.values() {
        let board = &one.board;
        let since: Vec<_> = one.since.values().rev().map(String::as_str).collect();
        let light = if board.has_led { "light" } else { "-" };
        println!(
            "zephyr {}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{light}\t{}\t{}",
            board.id,
            board.name,
            board.soc,
            board.manufacturer,
            board.vendor,
            board.architecture,
            board.flash_kib,
            board.ram_kib,
            one.samples,
            // Zephyr before Nordic.
            since.join(",")
        );
    }
    for board in tools::pico_boards(pico) {
        println!("pico {} {}", board.id, board.chip);
    }
}
