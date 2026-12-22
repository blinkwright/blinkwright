//! What a new run of CubeMX does to a repository. The files are made by hand
//! in the form that CubeMX writes.

use std::{fs, path::Path, process::Command};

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

#[test]
fn tells_generated_changes_from_own_ones() {
    let place = std::env::temp_dir().join(format!("blinkwright-cubemx-{}", std::process::id()));
    let folder = place.join("motor");
    fs::create_dir_all(folder.join("Core")).unwrap();
    let settings = "[user]\nname=Test\nemail=test@example.com\n[core]\nautocrlf=false\n";
    fs::write(place.join("settings"), settings).unwrap();
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    write("motor.ioc", "Mcu.Name=STM32F401R(D-E)Tx\n");
    write("own.c", "int own;\n");
    write("Core/main.c", &source("old();", "#include \"own.h\""));
    write("Core/gpio.c", &source("old();", ""));
    write("Core/usart.c", &source("old();", "int speed;"));
    git(&folder, &["init", "-q"]);
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-qm", "First"]);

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
        section: "Includes".into(),
    };
    assert_eq!(changes.lost, [lost]);

    // Without the project of CubeMX, the marks mean nothing.
    fs::remove_file(folder.join("motor.ioc")).unwrap();
    let changes = versions::changes(&folder).unwrap();
    assert!(changes.lost.is_empty() && changes.files.iter().all(|file| !file.generated));
    fs::remove_dir_all(&place).ok();
}
