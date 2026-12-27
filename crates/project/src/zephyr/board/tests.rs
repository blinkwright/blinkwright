use super::*;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("blinkwright-board-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn text(draft: &Draft, name: &str) -> String {
    let file = draft.files.iter().find(|(path, _)| path == Path::new(name));
    let (_, bytes) = file.unwrap_or_else(|| panic!("no {name}"));
    String::from_utf8(bytes.clone()).unwrap()
}

/// A board with two chips, whose files name each other.
fn kit() -> Folder {
    let root = Folder::new(&format!("kit-{:?}", std::thread::current().id()));
    let yml = "board:\n  name: dk\n  full_name: The DK\n  vendor: acme\n  socs:\n  - name: one\n    variants:\n    - name: ns\n      cpucluster: app\n  - name: one2\n  revision:\n    format: letter\n    default: \"B\"\nrunners:\n  run_once: x\n";
    root.write("acme/dk/board.yml", yml);
    root.write(
        "acme/dk/dk_one_app.dts",
        "#include <one.dtsi>\n#include \"dk_one-pins.dtsi\"\n#include \"../common/lights.dtsi\"\n/ {\n\tmodel = \"The DK\";\n\tcompatible = \"acme,dk-one\";\n};\n&x {\n\tmodel = \"part\";\n\tcompatible = \"acme,dk-header\";\n};\n",
    );
    root.write("acme/dk/dk_one-pins.dtsi", "&pins {};\n");
    root.write("acme/common/lights.dtsi", "#include \"more.dtsi\"\n");
    root.write("acme/common/more.dtsi", "/ { };\n");
    root.write("acme/dk/dk_one2.dts", "/ { };\n");
    root.write(
        "acme/dk/dk_one_app.yaml",
        "identifier: dk/one/app\nname: DK\n",
    );
    root.write("acme/dk/dk_one_app_defconfig", "CONFIG_GPIO=y\n");
    root.write(
        "acme/dk/Kconfig.dk",
        "config BOARD_DK\n\tselect SOC_ONE if BOARD_DK_ONE_APP\n\tselect SOC_ONE2 if BOARD_DK_ONE2\n\tselect BOARD_DKX\n",
    );
    root.write(
        "acme/dk/CMakeLists.txt",
        "if(CONFIG_BOARD_DK_ONE_APP)\nendif()\n",
    );
    root.write("acme/dk/doc/index.rst", "DK\n");
    root
}

/// As the extension of VS Code makes them.
#[test]
fn finds_the_board_of_an_old_project() {
    let project = Folder::new("old");
    project.write("CMakeLists.txt", "find_package(Zephyr)\nproject(x)\n");
    assert!(!needs_root(&project.0));
    project.write("boards/ACME/mine/board.yml", "board:\n  name: mine\n");
    project.write("boards/ACME/mine/mine.yml", "identifier: mine/nrf52810\n");
    assert!(needs_root(&project.0));
    assert_eq!(only(&project.0).as_deref(), Some("mine/nrf52810"));
    let command = |board: &str| {
        let mut settings = crate::Project::default();
        settings.target.board = board.into();
        crate::build_command(&project.0, &settings).unwrap()
    };
    assert_eq!(command(""), "west build -p auto -b mine/nrf52810");
    assert_eq!(command("other"), "west build -p auto -b other");
    project.write("build/CMakeCache.txt", "");
    project.write("build/build.ninja", "");
    assert_eq!(command(""), "west build");

    let lists = "list(APPEND BOARD_ROOT ${CMAKE_CURRENT_LIST_DIR})\nfind_package(Zephyr)\n";
    project.write("CMakeLists.txt", lists);
    assert!(needs_root(&project.0), "sysbuild does not read this line");
    project.write("boards/second/board.yml", "board:\n  name: second\n");
    assert_eq!(only(&project.0), None);
}

#[test]
fn copies_only_one_chip_of_a_board_and_renames_it() {
    let kit = kit();
    let draft = from_board(&kit.0.join("acme/dk"), "dk/one/app", "mine", "My board").unwrap();
    assert_eq!(draft.id, "mine/one/app");
    let mut names: Vec<_> = draft
        .files
        .iter()
        .map(|(n, _)| n.to_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "CMakeLists.txt",
            "Kconfig.mine",
            "board.yml",
            "lights.dtsi",
            "mine_one-pins.dtsi",
            "mine_one_app.dts",
            "mine_one_app.yaml",
            "mine_one_app_defconfig",
            "more.dtsi",
        ]
    );
    let tree = text(&draft, "mine_one_app.dts");
    assert!(tree.contains("#include \"mine_one-pins.dtsi\"\n#include \"lights.dtsi\"\n"));
    assert!(tree.contains("model = \"My board\";") && tree.contains("model = \"part\";"));
    // A binding belongs to this name.
    assert!(tree.contains("acme,dk-header"));
    let options = text(&draft, "Kconfig.mine");
    assert!(options.contains("config BOARD_MINE\n") && options.contains("if BOARD_MINE_ONE_APP\n"));
    assert!(options.contains("select BOARD_DKX"), "{options}");
    assert!(text(&draft, "CMakeLists.txt").contains("CONFIG_BOARD_MINE_ONE_APP"));
    assert!(text(&draft, "mine_one_app.yaml").contains("identifier: mine/one/app\n"));
    assert_eq!(
        text(&draft, "board.yml"),
        "board:\n  name: mine\n  full_name: \"My board\"\n  socs:\n    - name: one\n      variants:\n      - name: ns\n        cpucluster: app\n  revision:\n    format: letter\n    default: \"B\"\n"
    );
}

#[test]
fn refuses_what_cannot_be_a_board() {
    let kit = kit();
    let copy = |id: &str, name: &str, title: &str| {
        from_board(&kit.0.join("acme/dk"), id, name, title).unwrap_err()
    };
    assert!(copy("dk/one/app", "My-Board", "x").contains("small letters"));
    assert!(copy("dk/one/app", "shields", "x").contains("small letters"));
    assert!(copy("dk/one/app", "mine", "a \"b\"").contains("quotation"));
    assert!(copy("dk/three", "mine", "x").contains("no chip"));
    assert!(copy("other/one", "mine", "x").contains("does not describe"));
    kit.write(
        "acme/dk/CMakeLists.txt",
        "zephyr_library_sources(../x/a.c)\n",
    );
    assert!(copy("dk/one/app", "mine", "x").contains("another board"));
}

const LISTS: &str =
    "# find_package(Zephyr)\ncmake_minimum_required(VERSION 3.20)\nfind_package(Zephyr REQUIRED)\n";

#[test]
fn adds_a_board_to_a_project_and_builds_for_it() {
    let project = Folder::new("project");
    project.write("CMakeLists.txt", LISTS);
    project.write(
        crate::FILE_NAME,
        "# mine\n[target]\nchip = \"nRF52\"\nboard = \"old\"\n[debug]\nprobe = \"jlink\"\n",
    );
    let draft = Draft {
        name: "mine".into(),
        id: "mine/one".into(),
        files: vec![
            ("board.yml".into(), b"board:\n  name: mine\n".to_vec()),
            ("dts/a.dtsi".into(), Vec::new()),
        ],
    };
    let folder = write(&project.0, &draft, true).unwrap();
    assert_eq!(own(&project.0), [folder]);
    assert!(project.0.join("boards/mine/dts/a.dtsi").is_file());
    let lists = project.read("CMakeLists.txt");
    let root = "list(APPEND BOARD_ROOT ${CMAKE_CURRENT_LIST_DIR})\nfind_package(Zephyr REQUIRED)";
    assert!(lists.contains(root) && lists.starts_with("# find_package(Zephyr)\ncmake"));
    let file = project.read(crate::FILE_NAME);
    assert_eq!(
        file,
        "# mine\n[target]\nchip = \"\"\nboard = \"mine/one\"\n[debug]\nprobe = \"jlink\"\n"
    );
    assert!(
        write(&project.0, &draft, true)
            .unwrap_err()
            .contains("already")
    );
    let second = Draft {
        name: "two".into(),
        ..draft
    };
    write(&project.0, &second, false).unwrap();
    assert_eq!(project.read("CMakeLists.txt"), lists);
    assert_eq!(project.read(crate::FILE_NAME), file);
}

#[test]
fn a_problem_leaves_the_project_as_it_was() {
    let project = Folder::new("problem");
    project.write("CMakeLists.txt", LISTS);
    project.write(crate::FILE_NAME, "not toml");
    let draft = Draft {
        name: "mine".into(),
        id: "mine/one".into(),
        files: Vec::new(),
    };
    assert!(write(&project.0, &draft, true).is_err());
    assert!(own(&project.0).is_empty() && !project.0.join("boards/mine").exists());
    assert_eq!(project.read("CMakeLists.txt"), LISTS);
}

fn wiring() -> Wiring {
    Wiring {
        console_tx: Some("P0.06".parse().unwrap()),
        led: Some("0.9".parse().unwrap()),
        ..Wiring::default()
    }
}

#[test]
fn begins_with_a_chip_and_only_what_is_connected() {
    let chip = Chip::find("nrf52832_xxaa").unwrap();
    let draft = from_chip(chip, &wiring(), "mine", "Mine", true).unwrap();
    assert_eq!(draft.id, "mine/nrf52832");
    let tree = text(&draft, "mine_nrf52832.dts");
    for part in [
        "#include <nordic/nrf52832_qfaa.dtsi>",
        "zephyr,console = &uart0;",
        "gpios = <&gpio0 9 GPIO_ACTIVE_LOW>;",
        "nfct-pins-as-gpios;",
        "disable-rx;",
        "k32src = \"rc\";",
        "reg = <0x78000 0x8000>;",
    ] {
        assert!(tree.contains(part), "{part}\n{tree}");
    }
    assert!(!tree.contains("buttons") && !tree.contains("DCDC") && !tree.contains("mcuboot"));
    assert!(text(&draft, "mine-pinctrl.dtsi").contains("NRF_PSEL(UART_TX, 0, 6)"));
    let empty = from_chip(chip, &Wiring::default(), "mine", "Mine", false).unwrap();
    assert!(
        !empty
            .files
            .iter()
            .any(|(name, _)| name.ends_with("mine-pinctrl.dtsi"))
    );
    let tree = text(&empty, "mine_nrf52832.dts");
    assert!(tree.contains("compatible = \"fixed-partitions\";") && !tree.contains("aliases"));
}

#[test]
fn the_parts_of_the_flash_fill_it_without_gaps() {
    for chip in &CHIPS {
        for has_bootloader in [false, true] {
            let parts = chip::partitions(chip, has_bootloader);
            let mut end = 0;
            for (name, _, start, size) in parts {
                // Two equal slots can leave one page.
                assert!(start - end <= 4 && start % 4 == 0, "{} {name}", chip.name);
                assert!(size > 0 && size % 4 == 0, "{} {name}", chip.name);
                end = start + size;
            }
            assert_eq!(end, chip.flash_kib, "{}", chip.name);
        }
    }
}

#[test]
fn explains_pins_that_cannot_be_used() {
    let ask = |chip: &str, change: fn(&mut Wiring)| {
        let mut wiring = Wiring::default();
        change(&mut wiring);
        from_chip(Chip::find(chip).unwrap(), &wiring, "mine", "Mine", true).unwrap_err()
    };
    assert!(ask("nRF52832_xxAA", |w| w.led = "P1.00".parse().ok()).contains("no pin P1.00"));
    let twice = ask("nRF52832_xxAA", |w| {
        w.led = "P0.06".parse().ok();
        w.button = w.led;
    });
    assert!(twice.contains("both the light and the button"));
    let crystal = ask("nRF52832_xxAA", |w| {
        w.led = "P0.01".parse().ok();
        w.crystal = true;
    });
    assert!(crystal.contains("crystal"));
    assert!(ask("nRF54L15_M33", |w| w.console_tx = "P0.00".parse().ok()).contains("P1"));
    assert!(ask("nRF54L15", |w| w.button = "P2.01".parse().ok()).contains("P0 or P1"));
    assert!("13".parse::<Pin>().unwrap_err().contains("P0.13"));
    assert!("P0.1x".parse::<Pin>().is_err());
}
