use super::*;

/// A project and a workspace, with the texts that Zephyr 4.5.1 printed.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("blinkwright-explain-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn explain(&self, output: &str) -> Explained {
        zephyr(&self.0, Some(&self.0), output)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn leads_to_the_option_that_cannot_be_set() {
    let folder = Folder::new("options");
    folder.write(
        "zephyr/west.yml",
        "    - name: segger\n      path: modules/debug/segger\n",
    );
    folder.write(".west/config", "[manifest]\nproject-filter = -.*,+cmsis\n");
    folder.write(
        "prj.conf",
        "CONFIG_GPIO=y\nCONFIG_RING_BUFFER=y\nCONFIG_USE_SEGGER_RTT=y\nCONFIG_LOG_BACKEND_RTT=y\n",
    );
    let kconfig = folder.write("boards/A/mine/Kconfig.defconfig", "config BT_CTLR\n");
    let output = format!(
        "warning: USE_SEGGER_RTT (defined at modules/segger/Kconfig:12) was assigned the value 'y' but got\n\
         the value 'n'. Check these unsatisfied dependencies: HAS_SEGGER_RTT (=n), 0 (=n). See\nhttp://x\n\n\n\
         warning: LOG_BACKEND_RTT (defined at subsys/logging/backends/Kconfig.rtt:4) was assigned the value\n\
         'y' but got the value 'n'. Check these unsatisfied dependencies: USE_SEGGER_RTT (=n). See\n\n\
         warning: Deprecated symbol RING_BUFFER is enabled.\n\n\n\
         warning: BT_CTLR (defined at {}:1) defined without a type\nParsing /x/Kconfig\n\
         {}:9: warning: attempt to assign the value 'y' to the undefined symbol WRONG_NAME\n",
        kconfig.display(),
        folder.0.join("prj.conf").display()
    );
    let found = folder.explain(&output).problems;
    let places: Vec<_> = found.iter().map(|p| (p.error, p.line)).collect();
    assert_eq!(
        places,
        [(true, 3), (true, 4), (false, 2), (true, 1), (true, 9)]
    );
    assert!(found[0].message.contains("the part \"segger\" of Zephyr"));
    let hints = folder.explain(&output).hints;
    assert_eq!(hints.len(), 1);
    assert!(hints[0].contains("needs: segger") && hints[0].contains("What it needs"));
    assert_eq!(folder.explain(&output).modules, ["segger"]);
    assert_eq!(
        found[1].message,
        "CONFIG_LOG_BACKEND_RTT=y needs CONFIG_USE_SEGGER_RTT, which is off"
    );
    assert_eq!(found[3].file, kconfig);
    assert!(found[4].message.contains("CONFIG_WRONG_NAME."));

    // With the part installed, only the condition is left.
    fs::create_dir_all(folder.0.join("modules/debug/segger")).unwrap();
    assert!(folder.explain(&output).hints.is_empty());
    let found = folder.explain(&output).problems;
    assert!(
        found[0]
            .message
            .ends_with("needs CONFIG_HAS_SEGGER_RTT, which is off")
    );
}

#[test]
fn leads_to_the_line_of_a_board_and_of_an_overlay() {
    let folder = Folder::new("board");
    let board = folder.write(
        "boards/A/mine/board.yml",
        "board:\n  name: mine\n  vendor: A\n",
    );
    let output = format!(
        "  Error message: ERROR: Malformed board YAML file:\n  {}\n\n  {{'name': 'mine'}} is not valid\n\n\
         devicetree error: /x/app.overlay:1 (column 18): parse error: malformed value\n\
         devicetree error: /x/app.overlay:2 (column 1): parse error: undefined node label 'i2c7'\n",
        board.display()
    );
    let found = folder.explain(&output).problems;
    assert_eq!((&found[0].file, found[0].line), (&board, 2));
    assert!(found[0].message.contains("`full_name: My board`"));
    assert_eq!((found[1].line, found[1].column), (1, 18));
    assert_eq!(found[1].message, "malformed value");
    assert!(found[2].message.contains("label i2c7"));
}

#[test]
fn says_what_is_missing_in_the_program() {
    let folder = Folder::new("program");
    folder.write(
        "build/zephyr/include/generated/zephyr/devicetree_generated.h",
        " * Node dependency ordering (ordinal and path):\n *   7   /soc\n *   77  /soc/i2c@40003000\n",
    );
    folder.write("build/zephyr/.config", "CONFIG_MINIMAL_LIBC=y\n");
    let output = "main.c:(.text.main+0x4): undefined reference to `__device_dts_ord_77'\n\
        ld: region `RAM' overflowed by 19200 bytes\n\
        a.c:1:2: error: implicit declaration of function 'atof'; did you mean 'atoi'?\n\
        a.c:1:2: error: implicit declaration of function 'strdup'; did you mean 'strcmp'?\n";
    let hints = folder.explain(output).hints;
    assert_eq!(hints.len(), 3);
    assert!(hints[0].contains("19200 bytes more than fit into RAM"));
    assert!(hints[1].contains("/soc/i2c@40003000") && hints[1].contains("`CONFIG_I2C=y`"));
    assert!(hints[2].contains("`atof`, `strdup`") && hints[2].contains("CONFIG_NEWLIB_LIBC=y"));

    folder.write("build/zephyr/.config", "CONFIG_NEWLIB_LIBC=y\n");
    let hints = folder.explain(output).hints;
    assert!(hints[2].starts_with("`strdup` belongs to POSIX"));
    assert_eq!(folder.explain("No board named 'x' found.").hints.len(), 1);
    let moved = "CMake Error: The current CMakeCache.txt directory /b/build/CMakeCache.txt is \
                 different than the directory /a/build where CMakeCache.txt was created.\n";
    assert!(folder.explain(moved).hints[0].contains("Delete its folder `build`"));
    assert_eq!(folder.explain("Built\n"), Explained::default());
}

#[test]
fn tells_why_a_project_of_another_tool_fails() {
    let folder = Folder::new("other");
    folder.write("CMakeLists.txt", "add_subdirectory(blink)\n");
    folder.write("blink/CMakeLists.txt", "add_executable(blink)\n");
    folder.write("module/app/prj.conf", "");
    let begins =
        "CMake Error in CMakeLists.txt:\n  No cmake_minimum_required command is present.\n";
    let hints = other(&folder.0.join("blink"), begins);
    assert!(hints[0].contains("part of a larger project"), "{hints:?}");
    let syscall = format!("  Unknown CMake command \"zephyr_library\".\n{begins}");
    let hints = other(&folder.0.join("module"), &syscall);
    assert!(hints[0].contains("Open the folder `app`"), "{hints:?}");

    let make = "make: /opt/gcc-6/bin/arm-none-eabi-gcc: No such file or directory\n";
    assert!(other(&folder.0, make)[0].contains("a compiler in /opt/gcc-6/bin,"));
    let old = "sysmem.c:63:1: error: unknown type name 'caddr_t'\n";
    assert!(other(&folder.0, old)[0].contains("sys/types.h"));
    folder.write(
        "idf/CMakeLists.txt",
        "include($ENV{IDF_PATH}/tools/cmake/project.cmake)\n",
    );
    let driver = "a.c:20:10: fatal error: driver/rmt.h: No such file or directory\n";
    let hints = other(&folder.0.join("idf"), driver);
    assert!(hints[0].contains("has no driver/rmt.h"), "{hints:?}");
    let full = "ld: region `FLASH' overflowed by 1616 bytes\n";
    assert!(other(&folder.0, full)[0].contains("1616 bytes more than fit into FLASH. Optimize"));
    assert!(other(&folder.0, "make: *** [all] Error 2\n").is_empty());
}

#[test]
fn explains_what_newer_compilers_and_other_computers_refuse() {
    let folder = std::path::Path::new("/nowhere");
    let one = |output: &str| {
        let hints = other(folder, output);
        assert_eq!(hints.len(), 1, "{hints:?}");
        hints[0].clone()
    };
    let old = "main.c:9:3: error: implicit declaration of function 'printf' \
               [-Wimplicit-function-declaration]\n";
    assert!(one(old).contains("<stdio.h>"));
    let kill = "signalr.c:(.text._kill_r+0xe): undefined reference to `_kill'\n";
    assert!(one(kill).contains("nosys.specs"));
    let windows = "'make' is not recognized as an internal or external command,\n";
    assert!(one(windows).contains("What it needs"));
}

#[test]
fn windows_misses_make_in_every_language() {
    let italian = "\"make\" non \u{fffd} riconosciuto come comando interno o esterno,\n";
    let german = "Der Befehl \"make\" ist entweder falsch geschrieben oder\n";
    assert!([italian, german].iter().all(|text| is_make_missing(text)));
    let running = "make: *** No rule to make target 'make'.  Stop.\n";
    assert!(!is_make_missing(running));
}

/// From an example of ST, deep in its repository.
#[test]
fn tells_that_a_path_is_too_long_for_windows() {
    let output = "[2/2] ar.exe qc libcmTC_6f711.a CMakeFiles/cmTC_6f711.dir/testCCompiler.c.obj\n\
                  arm-none-eabi-ar.exe: libcmTC_6f711.a: error reading \
                  CMakeFiles/cmTC_6f711.dir/testCCompiler.c.obj: No such file or directory\n";
    let deep = PathBuf::from(format!("C:/{}", "folder/".repeat(25)));
    assert!(
        super::long_path(&deep, output, false)
            .unwrap()
            .contains("178 letters")
    );
    assert_eq!(super::long_path(&deep, "error: expected ';'", false), None);
    let short = Path::new("C:/work");
    assert_eq!(super::long_path(short, output, false), None);
    let list = "sensor.c:86:1: fatal error: opening dependency file \
                zephyr\\drivers\\sensor.c.obj.d: No such file or directory\n";
    assert!(super::long_path(short, list, false).is_some());
    let header = "main.c:1:10: fatal error: sensor.h: No such file or directory\n";
    assert_eq!(super::long_path(&deep, header, false), None);
    let advice = super::long_path(&deep, output, true).unwrap();
    assert!(advice.contains("blinkwright allow-long-paths"));
    // There no program starts, also with long paths.
    let deepest = PathBuf::from(format!("C:/{}", "folder/".repeat(38)));
    assert!(!super::can_allow_long_paths(&deepest, output));
    let file = format!("C:/work/{}main.c", "folder/".repeat(36));
    let output = format!("fatal error: {file}: No such file or directory");
    assert!(super::long_path(short, &output, false).is_some());
}

/// As the build of a program for both cores of an nRF54L15 printed it.
#[test]
fn tells_that_a_core_needs_another_compiler() {
    let output = "arm-none-eabi-gcc: error: unrecognized argument in option '-mabi=ilp32e'\n";
    let hint = |is_installed| no_riscv(output, is_installed).unwrap();
    assert!(hint(false).contains("needs --install"));
    assert!(hint(true).contains("-p always"));
    let right = "riscv64-zephyr-elf-gcc -mabi=ilp32e\n";
    assert_eq!(no_riscv(right, false), None);
}
