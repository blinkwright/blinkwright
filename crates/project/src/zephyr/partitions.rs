//! The names of the partitions of the flash, in words that need no manual.

const SUFFIX: &str = "_partition";

fn short(name: &str) -> &str {
    name.trim_end_matches(SUFFIX)
}

/// What a usual partition is for.
fn meaning(name: &str) -> Option<&'static str> {
    Some(match short(name) {
        "boot" => "Bootloader",
        "slot0" => "Program",
        "slot1" => "Next version",
        "storage" => "Settings",
        name if name.starts_with("scratch") => "Room to swap",
        _ => return None,
    })
}

/// What people read. `title` can be empty.
pub fn called(name: &str, title: &str) -> String {
    let title = match title.is_empty() {
        true => short(name),
        false => title,
    };
    meaning(name).unwrap_or(title).to_owned()
}

/// Both names, for texts that the window, the command line and assistants share.
pub fn full_name(name: &str, title: &str) -> String {
    let called = called(name, title);
    match called == name {
        true => called,
        false => format!("{called} ({name})"),
    }
}

#[test]
fn the_technical_name_stays_in_sight() {
    let name = full_name("storage_partition", "storage");
    assert_eq!(name, "Settings (storage_partition)");
    assert_eq!(full_name("files_partition", ""), "files (files_partition)");
    assert_eq!(
        full_name("/soc/flash/partition@0", "a"),
        "a (/soc/flash/partition@0)"
    );
    assert_eq!(called("lfs1_partition", "My files"), "My files");
}
