//! What a new run of CubeMX does to a repository. The files are made by hand
//! in the form that CubeMX writes.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::Digest as _;
use versions::Lost;

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", folder.join("../settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(arguments)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {errors}");
}

fn source(init: &str, code: &str) -> String {
    format!(
        "/* USER CODE BEGIN Includes */\n{code}\n/* USER CODE END Includes */\n{init}\n\
         /* USER CODE BEGIN 2 */\n\n/* USER CODE END 2 */\n"
    )
}

/// A folder with a repository, and the settings of Git beside it.
fn project(name: &str) -> PathBuf {
    let id = std::process::id();
    let place = std::env::temp_dir().join(format!("blinkwright-cubemx-{name}-{id}"));
    let folder = place.join("motor");
    fs::create_dir_all(folder.join("Core")).unwrap();
    let settings = "[user]\nname=Test\nemail=test@example.com\n[core]\nautocrlf=false\n";
    fs::write(place.join("settings"), settings).unwrap();
    git(&folder, &["init", "-q"]);
    folder
}

fn commit(folder: &Path, message: &str) {
    git(folder, &["add", "."]);
    git(folder, &["commit", "-qm", message]);
}

#[test]
fn tells_generated_changes_from_own_ones() {
    let folder = project("groups");
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    write("motor.ioc", "Mcu.Name=STM32F401R(D-E)Tx\n");
    write("own.c", "int own;\n");
    write("Core/main.c", &source("old();", "#include \"own.h\""));
    write("Core/gpio.c", &source("old();", ""));
    write("Core/usart.c", &source("old();", "int speed;"));
    commit(&folder, "First");

    write("motor.ioc", "Mcu.Name=STM32F401R(D-E)Tx\nMcu.Pin0=PA5\n");
    write("Core/main.c", &source("new();", "#include \"own.h\""));
    write("Core/gpio.c", &source("new();", "int mine;"));
    write(
        "Core/usart.c",
        "/* USER CODE BEGIN 0 */\n/* USER CODE END 0 */\n",
    );
    write("Core/tim.c", &source("tim();", ""));
    write("own.c", "int own = 1;\n");
    let changes = versions::changes(&folder).unwrap();
    let by_cubemx = changes.files.iter().filter(|file| file.generated);
    let by_cubemx: Vec<_> = by_cubemx.map(|file| file.path.as_str()).collect();
    assert_eq!(by_cubemx, ["Core/main.c", "motor.ioc", "Core/tim.c"]);
    assert_eq!(changes.files.len(), 6);
    let lost = Lost {
        path: "Core/usart.c".into(),
        section: Some("Includes".into()),
        code: "int speed;".into(),
    };
    assert_eq!(changes.lost, [lost]);

    // Without the project of CubeMX, the marks mean nothing.
    fs::remove_file(folder.join("motor.ioc")).unwrap();
    let changes = versions::changes(&folder).unwrap();
    assert!(changes.lost.is_empty() && changes.files.iter().all(|file| !file.generated));
    fs::remove_dir_all(folder.parent().unwrap()).ok();
}

/// This happened with CubeMX 6.19 and a line above `USER CODE BEGIN Includes`.
#[test]
fn warns_about_code_outside_of_the_places() {
    let folder = project("outside");
    let main = folder.join("Core/main.c");
    fs::write(folder.join("motor.ioc"), "a=1\n").unwrap();
    fs::write(folder.join(".mxproject"), "a\n").unwrap();
    fs::write(&main, source("old();", "")).unwrap();
    commit(&folder, "CubeMX");
    let own = format!("uint8_t test;\n{}", source("old();", ""));
    fs::write(&main, &own).unwrap();
    commit(&folder, "Own line");
    let lost = || versions::changes(&folder).unwrap().lost;

    // The user has deleted the line.
    fs::write(&main, source("old();", "")).unwrap();
    assert_eq!(lost(), []);
    // CubeMX did, together with a line of its own.
    fs::write(folder.join(".mxproject"), "b\n").unwrap();
    fs::write(&main, source("new();", "")).unwrap();
    let expected = Lost {
        path: "Core/main.c".into(),
        section: None,
        code: "uint8_t test;".into(),
    };
    assert_eq!(lost(), [expected]);
    // It is in a safe place now.
    fs::write(&main, source("new();", "uint8_t test;")).unwrap();
    assert_eq!(lost(), []);
    fs::remove_dir_all(folder.parent().unwrap()).ok();
}

/// The list that CubeMX2 keeps of its files, with what it made last.
fn write_list(folder: &Path, files: &[(&str, &str, &str)]) {
    let entries = files.iter().map(|(group, file, text)| {
        let digest = digest_of(text);
        format!(
            r#"{{"fileGroup": "{group}", "file": "{file}",
                 "checksum": {{"algo": "sha256", "digest": "{digest}"}}}}"#
        )
    });
    let entries: Vec<_> = entries.collect();
    let text = format!(r#"{{"files": [{}]}}"#, entries.join(","));
    write(folder, ".settings/exported-files.json", &text);
}

fn digest_of(text: &str) -> String {
    let digest = sha2::Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Its projects have no `USER CODE`. CubeMX2 1.2.0 did the same with a real one.
#[test]
fn knows_the_files_of_cubemx2() {
    let root = project("cubemx2");
    let folder = root.join("hello_cmake");
    let clock = "generated/hal/mx_rcc.c";
    let (spi, script) = ("generated/hal/mx_spi.c", "user_modifiable/flash.ld");
    let first = [
        ("generated", clock, "clock(1);\n"),
        ("generated", spi, "spi();\n"),
        ("RTE", script, "FLASH = 1\n"),
        ("project_file", "cmake/target.cmake", "set(A 1)\n"),
        ("user_code", "main.c", "int main;\n"),
    ];
    write(&root, "hello.ioc2", "1");
    write(&folder, "CMakeLists.txt", "project(hello)\n");
    for (_, name, text) in first {
        write(&folder, name, text);
    }
    write_list(&folder, &first);
    commit(&root, "CubeMX2");
    write(&folder, clock, "clock(1);\nmine();\n");
    write(&folder, "main.c", "int main;\nint own;\n");
    commit(&root, "Own lines");

    // The user lets CubeMX2 replace the clock, but not the linker script.
    let second = [
        ("generated", clock, "clock(2);\n"),
        ("RTE", script, "FLASH = 2\n"),
        ("project_file", "cmake/target.cmake", "set(A 2)\n"),
        ("user_code", "main.c", "int main;\n"),
    ];
    write(&root, "hello.ioc2", "2");
    write_list(&folder, &second);
    write(&folder, clock, second[0].2);
    write(&folder, &format!("{clock}_bckp"), "clock(1);\nmine();\n");
    write(&folder, script, "FLASH = 1\nRAM = 3\n");
    write(&folder, "cmake/target.cmake", second[2].2);
    write(&folder, "main.c", "int main;\nint own = 2;\n");
    fs::remove_file(folder.join(spi)).unwrap();
    // The outer folder tells the same as the project in it.
    for opened in [&root, &folder] {
        let changes = versions::changes(opened).unwrap();
        let own = changes.files.iter().filter(|file| !file.generated);
        let own: Vec<_> = own.map(|file| file.path.as_str()).collect();
        assert_eq!(
            own,
            ["hello_cmake/main.c", "hello_cmake/user_modifiable/flash.ld"]
        );
        assert_eq!(changes.files.len(), 8);
        let lost = Lost {
            path: Path::new("hello_cmake").join(clock),
            section: None,
            code: "mine();".into(),
        };
        assert_eq!(changes.lost, [lost]);
    }
    fs::remove_dir_all(root.parent().unwrap()).ok();
}
