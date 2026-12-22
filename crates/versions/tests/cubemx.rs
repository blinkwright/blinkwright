//! What a new run of CubeMX does to a repository. The files are made by hand
//! in the form that CubeMX writes.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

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
