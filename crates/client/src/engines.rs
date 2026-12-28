//! All engines of this user, for an update that replaces their program.

use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use crate::Client;

/// An engine that takes longer does something.
const ANSWER: Duration = Duration::from_secs(5);
/// An engine first sends its last lines.
const END: Duration = Duration::from_secs(5);

/// What an engine still does, or `None` if an update disturbs nobody. The
/// caller knows the work of its own project.
pub fn work(own: Option<&Path>) -> Option<String> {
    let own = own.and_then(engine::address);
    let mut engines = engine::addresses();
    engines.retain(|address| Some(address) != own.as_ref());
    engines.iter().find_map(|address| ask(address, true))
}

/// Ends all, or tells which work stands against it.
pub fn end() -> Result<(), String> {
    let engines = engine::addresses();
    // First all are asked, so that none ends in vain.
    if let Some(work) = engines.iter().find_map(|address| ask(address, true)) {
        return Err(work);
    }
    for address in &engines {
        if let Some(work) = ask(address, false) {
            return Err(work);
        }
        let begin = Instant::now();
        while engine::connect_address(address).is_ok() {
            if begin.elapsed() > END {
                return Err("The debug engine of a project does not end".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}

fn ask(address: &Path, only_ask: bool) -> Option<String> {
    // Nobody is there if this fails.
    let stream = engine::connect_address(address).ok()?;
    let client = Client::new(stream, |_, _| {});
    match client.wait(&api::EndIfIdle { only_ask }, ANSWER, || false) {
        Ok(work) => work,
        Err(_) => Some("A project is in use".into()),
    }
}
