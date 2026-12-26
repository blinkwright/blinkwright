//! Runs the tests of a project of Zephyr in QEMU, as the window and the command
//! line do. Skipped without Zephyr, without QEMU, or if Blinkwright has never
//! run a test before, because Python packages would then be downloaded.

use std::{
    fs,
    path::PathBuf,
    sync::mpsc::channel,
    thread,
    time::{Duration, Instant},
};

use api::*;
use client::Client;

struct Tests {
    client: Client,
    folder: PathBuf,
}

impl Drop for Tests {
    fn drop(&mut self) {
        self.client.call(&Shutdown {}).ok();
        fs::remove_dir_all(&self.folder).ok();
    }
}

impl Tests {
    fn new() -> Option<Self> {
        let folder = std::env::temp_dir().join(format!("blinkwright-tests-{}", std::process::id()));
        if tools::twister_packages().is_none()
            || tools::find(tools::Tool::Emulator, None).is_none()
            || tools::zephyr(&std::env::temp_dir(), None).is_err()
        {
            eprintln!("skipped: Zephyr, QEMU or the packages of Twister are missing");
            return None;
        }
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
        let folder = dunce::canonicalize(folder).unwrap();
        let served = folder.clone();
        thread::spawn(move || engine::serve(&served).unwrap());
        let begin = Instant::now();
        let client = loop {
            match Client::connect_existing(&folder, |_| {}) {
                Ok(client) => break client,
                Err(error) if begin.elapsed() > Duration::from_secs(5) => panic!("{error}"),
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        };
        Some(Self { client, folder })
    }

    fn all() -> RunTests {
        RunTests {
            device: false,
            port: String::new(),
            tests: Vec::new(),
            board: String::new(),
        }
    }
}

#[test]
fn runs_a_passing_and_a_failing_test_and_cancels() {
    let Some(tests) = Tests::new() else {
        return;
    };
    let call = &tests.client;
    assert!(call.call(&ListTests {}).unwrap().tests.is_empty());
    assert!(call.call(&Tests::all()).is_err());
    let source = tests.folder.join(call.call(&CreateTest {}).unwrap());
    let found = call.call(&ListTests {}).unwrap();
    assert_eq!(found.tests[0].name, "app.first");
    assert!(found.board.unwrap().runs);

    let text = fs::read_to_string(&source).unwrap();
    let wrong = "\nZTEST(first, test_wrong)\n{\n\tzassert_true(false, \"on purpose\");\n}\n";
    fs::write(&source, text + wrong).unwrap();
    let report = call.call(&Tests::all()).unwrap();
    assert!(!report.success && !report.cancelled, "{report:?}");
    assert_eq!(
        (report.counts.passed, report.counts.failed),
        (1, 1),
        "{report:?}"
    );
    let mut cases = report.suites[0].cases.iter();
    let failed = cases
        .find(|case| case.outcome == TestOutcome::Failed)
        .unwrap();
    assert!(failed.reason.contains("on purpose"), "{failed:?}");
    assert_eq!(failed.place.as_ref().unwrap().file, source);

    let (sender, receiver) = channel();
    call.request(&Tests::all(), move |answer| sender.send(answer).unwrap());
    // Twister removes the old results when it begins.
    let results = tests.folder.join("twister-out/twister.json");
    let begin = Instant::now();
    while results.exists() {
        assert!(begin.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_secs(2));
    call.call(&CancelBuild { own_only: true }).unwrap();
    let report = receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert!(report.cancelled && !report.success && report.suites.is_empty());
}
