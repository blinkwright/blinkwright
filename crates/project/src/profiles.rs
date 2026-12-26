//! Several builds of a Zephyr project side by side: for other boards, or with
//! other options. Each has a folder of its own, so none has to begin again when
//! the user goes back to it. What stands in `[build]` and `[target]` is the
//! standard one, in the folder `build`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{BuildProfile, Project, System, build::plain, system};

/// How the build without a profile is called.
pub const STANDARD: &str = "standard";
const LONGEST_NAME: usize = 32;
const IGNORED: &str = "/build-*/";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// Zephyr's name of the board. Empty: that of the project.
    pub board: String,
    /// The chip, if the build does not tell the right name.
    pub chip: String,
    /// The probe of this board, as in `[debug]`. Empty: that of the project.
    pub probe: String,
    /// Zephyr's `FILE_SUFFIX`: `release` takes `prj_release.conf` instead of
    /// `prj.conf`.
    pub suffix: String,
    /// Files with options, after those that Zephyr takes by itself.
    pub options: Vec<String>,
    /// Overlays, after those that Zephyr takes by itself.
    pub overlays: Vec<String>,
}

/// What a new profile begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Same,
    Release,
    Debug,
}

impl Kind {
    fn options(self) -> &'static str {
        match self {
            Self::Same => "",
            Self::Release => "CONFIG_SIZE_OPTIMIZATIONS=y\nCONFIG_ASSERT=n\n",
            Self::Debug => "CONFIG_DEBUG_OPTIMIZATIONS=y\nCONFIG_ASSERT=y\n",
        }
    }
}

impl Profile {
    pub fn folder(&self) -> String {
        format!("build-{}", self.name)
    }

    /// All variables that tell Zephyr about the profile, also those without a
    /// value.
    fn variables(&self) -> [(&'static str, String); 3] {
        [
            ("FILE_SUFFIX", self.suffix.clone()),
            ("EXTRA_CONF_FILE", self.options.join(";")),
            ("EXTRA_DTC_OVERLAY_FILE", self.overlays.join(";")),
        ]
    }

    fn files(&self) -> impl Iterator<Item = &String> {
        self.options.iter().chain(&self.overlays)
    }
}

impl Project {
    /// The chosen profile. A build command of the user goes before it.
    pub fn profile(&self) -> Option<&Profile> {
        if !self.build.command.is_empty() || self.build.profile.is_empty() {
            return None;
        }
        self.profiles
            .iter()
            .find(|one| one.name == self.build.profile && check_name(&one.name).is_ok())
    }

    /// The project as the chosen profile wants it. Only to read: saved, it
    /// would change the standard build.
    pub fn with_profile(mut self) -> Self {
        let Some(profile) = self.profile().cloned() else {
            return self;
        };
        let target = &mut self.target;
        if !profile.board.is_empty() && profile.board != target.board {
            target.board = profile.board;
            // They belong to the other board.
            target.chip.clear();
            target.registers.clear();
            target.flash_loader.clear();
        }
        if !profile.chip.is_empty() {
            target.chip = profile.chip;
        }
        if !profile.probe.is_empty() {
            self.debug.probe = profile.probe;
        }
        self.build.program.clear();
        self
    }

    /// Where the last build of the chosen profile is.
    pub fn output_folder(&self, folder: &Path) -> PathBuf {
        let name = self.profile().map(Profile::folder);
        folder.join(name.as_deref().unwrap_or("build"))
    }

    /// Why the chosen profile cannot be built.
    pub fn profile_problem(&self, folder: &Path) -> Option<String> {
        let name = &self.build.profile;
        if name.is_empty() || !self.build.command.is_empty() {
            return None;
        }
        if let Err(why) = check_name(name) {
            return Some(why);
        }
        let Some(profile) = self.profile() else {
            return Some(format!(
                "There is no build profile {name}. Choose another one in the title bar, or with \
                 `blinkwright profiles`"
            ));
        };
        let is_plain = |file: &str| file.split('/').all(plain);
        let mut odd = profile.files().filter(|file| !is_plain(file));
        if let Some(file) = odd.next() {
            return Some(format!(
                "The profile {name} cannot use the file {file}. Give it a name with only \
                 letters, digits, - and _, inside the project"
            ));
        }
        let missing = profile.files().find(|file| !folder.join(file).is_file());
        missing.map(|file| {
            format!(
                "The profile {name} needs the file {file}, which is not there. Create it, or \
                 remove it from {}",
                crate::FILE_NAME
            )
        })
    }
}

/// A value that CMake keeps from the last time.
pub(crate) fn cached<'a>(cache: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = cache.lines().filter_map(|line| line.split_once('='));
    let is_it = |key: &str| key.split_once(':').is_some_and(|(key, _)| key == name);
    lines.find_map(|(key, value)| is_it(key).then_some(value.trim()))
}

fn cache(build: &Path) -> Option<String> {
    fs::read_to_string(build.join("CMakeCache.txt")).ok()
}

/// How `west` builds the project, with the folder and the files of the profile.
pub(crate) fn west(folder: &Path, project: &Project) -> Option<String> {
    let project = project.clone().with_profile();
    let profile = project.profile();
    let built = cache(&project.output_folder(folder));
    let board = match project.target.board.is_empty() {
        true if built.is_some() => None,
        true => crate::zephyr::board::only(folder).or_else(|| {
            // A profile without a board is for that of the standard build.
            let standard = profile.and_then(|_| cache(&folder.join("build")))?;
            cached(&standard, "CACHED_BOARD").map(str::to_owned)
        }),
        false => Some(project.target.board.clone()),
    };
    // Zephyr reads them once, and then only from its cache.
    let variables = profile.map(Profile::variables).unwrap_or_default();
    let keeps = |(name, value): &(&str, String)| {
        let built = built.as_deref().unwrap_or_default();
        cached(built, name).unwrap_or_default() == value
    };
    let has_sysbuild = wants_sysbuild(folder, profile);
    let is_new = built.is_none();
    // Without a new beginning, west would ignore `--sysbuild` without a word.
    let lacks_sysbuild = || {
        let home = built
            .as_deref()
            .and_then(|text| cached(text, "CMAKE_HOME_DIRECTORY"));
        has_sysbuild && home.is_some_and(|home| !home.ends_with("share/sysbuild"))
    };
    let keeps_files = profile.is_none() || variables.iter().all(keeps);
    // After a first build that failed early, west would only look for what was
    // never made, also if the reason is gone.
    let build = project.output_folder(folder);
    let is_half = !["build.ninja", "Makefile"]
        .iter()
        .any(|name| build.join(name).is_file());
    let is_changed = !is_new && (!keeps_files || is_half || lacks_sysbuild());
    let mut command = String::from("west build");
    if is_changed {
        command += " -p always";
    } else if board.is_some() {
        command += " -p auto";
    }
    if let Some(profile) = profile {
        check_name(&profile.name).ok()?;
        command += &format!(" -d {}", profile.folder());
    }
    // A name such as `nrf5340dk/nrf5340/cpuapp`, also with a revision.
    let board = board.or_else(|| {
        let built = built.as_deref().filter(|_| is_changed)?;
        cached(built, "CACHED_BOARD").map(str::to_owned)
    });
    if let Some(board) = board {
        let name: String = board.replace(['/', '@'], "-");
        if !plain(&name) {
            return None;
        }
        command += &format!(" -b {board}");
    }
    if has_sysbuild {
        command += " --sysbuild";
    }
    if is_new || is_changed {
        let given = variables.iter().filter(|(_, value)| !value.is_empty());
        let given: Vec<_> = given
            .map(|(name, value)| format!(" \"-D{name}={value}\""))
            .collect();
        if !given.is_empty() {
            command += " --";
            command += &given.concat();
        }
    }
    Some(command)
}

/// Whether the project asks for more images, such as a bootloader. Nordic's SDK
/// always builds this way, Zephyr only when it is told.
fn wants_sysbuild(folder: &Path, profile: Option<&Profile>) -> bool {
    // These add images themselves, such as one for a second core. Without
    // sysbuild, Zephyr builds only the first and says nothing.
    let adds = [
        "sysbuild.cmake",
        "sysbuild/CMakeLists.txt",
        "Kconfig.sysbuild",
    ];
    if adds.iter().any(|name| folder.join(name).is_file()) {
        return true;
    }
    let suffix = profile.map_or("", |profile| &profile.suffix);
    let own = folder.join(format!("sysbuild_{suffix}.conf"));
    let text =
        fs::read_to_string(own).or_else(|_| fs::read_to_string(folder.join("sysbuild.conf")));
    let is_set = |line: &str| {
        let value = line.trim().strip_prefix("SB_CONFIG_");
        value
            .and_then(|line| line.split_once('='))
            .is_some_and(|(_, value)| value != "n")
    };
    text.is_ok_and(|text| text.lines().any(is_set))
}

/// The standard build and all profiles.
pub(crate) fn list(folder: &Path, project: &Project) -> Vec<BuildProfile> {
    let standard = Profile {
        name: STANDARD.into(),
        ..Profile::default()
    };
    let entry = |profile: &Profile| {
        let mut own = project.clone();
        own.build.profile.clone_from(&profile.name);
        if profile.name == STANDARD {
            own.build.profile.clear();
        } else {
            own.build.command.clear();
        }
        let program = system::program(folder, &own, System::Zephyr);
        let shown = |path: PathBuf| {
            let path = path.strip_prefix(folder).unwrap_or(&path).to_owned();
            path.to_string_lossy().replace('\\', "/")
        };
        BuildProfile {
            name: profile.name.clone(),
            configure: String::new(),
            command: crate::build_command(folder, &own).unwrap_or_default(),
            binary_dir: Some(shown(own.output_folder(folder))),
            suggested_program: program.map(shown),
            is_chosen: own.build.profile == project.profile().map_or("", |one| &one.name),
            board: own.with_profile().target.board,
            files: profile.files().cloned().collect(),
        }
    };
    [&standard]
        .into_iter()
        .chain(&project.profiles)
        .map(entry)
        .collect()
}

fn check_name(name: &str) -> Result<(), String> {
    let known = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    let is_name = name.len() <= LONGEST_NAME
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(known);
    match is_name && !name.eq_ignore_ascii_case(STANDARD) {
        true => Ok(()),
        false => Err(format!(
            "`{name}` cannot be the name of a profile. Use up to {LONGEST_NAME} letters, digits, \
             - and _, such as release"
        )),
    }
}

fn load(folder: &Path) -> Result<Project, String> {
    if system(folder) != System::Zephyr {
        return Err(
            "Only projects of Zephyr have profiles in blinkwright.toml. For CMake, add a \
                    preset to CMakePresets.json."
                .into(),
        );
    }
    let project = Project::load(folder).map_err(|e| storage::explain(&e))?;
    if !project.build.command.is_empty() {
        return Err(
            "This project has a build command of its own, which knows no profiles. Empty the \
             build command in the project settings first."
                .into(),
        );
    }
    Ok(project)
}

fn broken(file: &Path, error: &io::Error) -> String {
    format!("{}: {}", file.display(), storage::explain(error))
}

/// Adds a profile with a file for its options. A `prj_<name>.conf` that the
/// project has already is used as Zephyr means it.
pub fn add(folder: &Path, name: &str, board: &str, kind: Kind) -> Result<Profile, String> {
    let (name, board) = (name.trim(), board.trim());
    let mut project = load(folder)?;
    check_name(name)?;
    let is_same = |one: &Profile| one.name.eq_ignore_ascii_case(name);
    if project.profiles.iter().any(is_same) {
        return Err(format!(
            "There is a profile {name} already. Choose another name."
        ));
    }
    if !board.is_empty() && !plain(&board.replace(['/', '@'], "-")) {
        return Err(format!("`{board}` is not the name of a board of Zephyr."));
    }
    let mut profile = Profile {
        name: name.into(),
        board: board.into(),
        ..Profile::default()
    };
    if folder.join(profile.folder()).exists() {
        return Err(format!(
            "There is a folder {} already. Choose another name, or remove it.",
            profile.folder()
        ));
    }
    if folder.join(format!("prj_{name}.conf")).is_file() {
        profile.suffix = name.into();
    } else {
        let options = format!("{name}.conf");
        let file = folder.join(&options);
        if !file.exists() {
            storage::replace(&file, own_options(name, kind)).map_err(|e| broken(&file, &e))?;
        }
        profile.options.push(options);
    }
    if !board.is_empty() && board != project.target.board {
        keep_overlay_away(folder, board)?;
    }
    ignore_folders(folder)?;
    project.profiles.push(profile.clone());
    project.save(folder).map_err(|e| storage::explain(&e))?;
    Ok(profile)
}

fn own_options(name: &str, kind: Kind) -> String {
    format!(
        "# Options only of the build profile {name}. They win over prj.conf.\n{}",
        kind.options()
    )
}

/// Zephyr gives `app.overlay` to every board without an overlay of its own, but
/// it names devices that another board does not have.
fn keep_overlay_away(folder: &Path, board: &str) -> Result<(), String> {
    let file = folder.join("boards").join(board_overlay(board));
    if !folder.join("app.overlay").is_file() || file.exists() {
        return Ok(());
    }
    let boards = folder.join("boards");
    fs::create_dir_all(&boards).map_err(|e| broken(&boards, &e))?;
    let text = format!("/* Devices of {board}. Zephyr uses this file instead of app.overlay. */\n");
    storage::replace(&file, text).map_err(|e| broken(&file, &e))
}

/// `nrf5340dk@2.0.0/nrf5340/cpuapp` is `nrf5340dk_nrf5340_cpuapp.overlay`.
pub fn board_overlay(board: &str) -> String {
    let (name, rest) = board.split_once('/').unwrap_or((board, ""));
    let name = name.split('@').next().unwrap_or(name);
    let mut parts = vec![name];
    parts.extend(rest.split('/').filter(|part| !part.is_empty()));
    format!("{}.overlay", parts.join("_"))
}

/// Git must not take the new folders. Without such a file, the project decides
/// it elsewhere.
fn ignore_folders(folder: &Path) -> Result<(), String> {
    let file = folder.join(".gitignore");
    let Ok(text) = fs::read_to_string(&file) else {
        return Ok(());
    };
    let is_known = |line: &str| line.trim().trim_matches('/') == IGNORED.trim_matches('/');
    if text.lines().any(is_known) {
        return Ok(());
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = match text.is_empty() || text.ends_with('\n') {
        true => "",
        false => end,
    };
    let text = format!("{text}{gap}{IGNORED}{end}");
    storage::replace(&file, text).map_err(|e| broken(&file, &e))
}

/// Builds this profile from now on. Tells whether another one was chosen before.
pub fn choose(folder: &Path, name: &str) -> Result<bool, String> {
    let mut project = load(folder)?;
    let name = if name == STANDARD { "" } else { name };
    if !name.is_empty() && !project.profiles.iter().any(|one| one.name == name) {
        return Err(format!("There is no build profile {name}."));
    }
    if project.build.profile == name {
        return Ok(false);
    }
    project.build.profile = name.into();
    project.save(folder).map_err(|e| storage::explain(&e))?;
    Ok(true)
}

/// Removes a profile with what it built. Files that the user changed stay, and
/// their names are returned.
pub fn remove(folder: &Path, name: &str) -> Result<Vec<String>, String> {
    let mut project = load(folder)?;
    let place = project.profiles.iter().position(|one| one.name == name);
    let Some(place) = place else {
        return Err(format!("There is no build profile {name}."));
    };
    let profile = project.profiles.remove(place);
    if project.build.profile == name {
        project.build.profile.clear();
    }
    project.save(folder).map_err(|e| storage::explain(&e))?;
    let build = folder.join(profile.folder());
    let is_folder = fs::symlink_metadata(&build).is_ok_and(|about| about.is_dir());
    // Never something else that only has the name.
    if check_name(name).is_ok() && is_folder && build.join("CMakeCache.txt").is_file() {
        fs::remove_dir_all(&build).map_err(|e| broken(&build, &e))?;
    }
    let is_ours = |text: &str| {
        let kinds = [Kind::Same, Kind::Release, Kind::Debug];
        kinds.iter().any(|kind| own_options(name, *kind) == text)
    };
    let mut left = Vec::new();
    for file in profile.files() {
        let path = folder.join(file);
        match fs::read_to_string(&path) {
            Ok(text) if is_ours(&text) => {
                fs::remove_file(&path).map_err(|e| broken(&path, &e))?;
            }
            Ok(_) => left.push(file.clone()),
            Err(_) => {}
        }
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{build_command, build_profiles, program_file, tests::folder};

    fn project(name: &str) -> PathBuf {
        let folder = folder(name);
        fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        write("CMakeLists.txt", "find_package(Zephyr)\n");
        write(".gitignore", "/build/");
        write("app.overlay", "&uart1 { };\n");
        write(
            "blinkwright.toml",
            "# Mine\n[target]\nboard = \"nrf52840dk/nrf52840\" # the kit\nchip = \"nRF52840_xxAA\"\n",
        );
        folder
    }

    fn command(folder: &Path) -> String {
        build_command(folder, &Project::load(folder).unwrap()).unwrap()
    }

    #[test]
    fn builds_side_by_side() {
        let folder = project("side-by-side");
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let standard = "west build -p auto -b nrf52840dk/nrf52840";
        assert_eq!(command(&folder), standard);
        add(&folder, "release", "", Kind::Release).unwrap();
        add(&folder, "small", "nrf52833dk@1.0/nrf52833", Kind::Same).unwrap();
        // Adding one does not change what is built.
        assert_eq!(command(&folder), standard);
        assert_eq!(read(".gitignore"), "/build/\n/build-*/\n");
        assert!(read("release.conf").contains("CONFIG_SIZE_OPTIMIZATIONS=y\n"));
        assert!(read("boards/nrf52833dk_nrf52833.overlay").contains("app.overlay"));

        assert_eq!(choose(&folder, "release"), Ok(true));
        assert_eq!(choose(&folder, "release"), Ok(false));
        let text = read("blinkwright.toml");
        assert!(
            text.starts_with("# Mine") && text.contains("# the kit"),
            "{text}"
        );
        let release = "west build -p auto -d build-release -b nrf52840dk/nrf52840";
        let files = " -- \"-DEXTRA_CONF_FILE=release.conf\"";
        assert_eq!(command(&folder), format!("{release}{files}"));
        fs::write(
            folder.join("sysbuild.conf"),
            "# SB_CONFIG_A=y\nSB_CONFIG_B=n\n",
        )
        .unwrap();
        assert_eq!(command(&folder), format!("{release}{files}"));
        fs::write(
            folder.join("sysbuild.conf"),
            "SB_CONFIG_BOOTLOADER_MCUBOOT=y\n",
        )
        .unwrap();
        assert_eq!(command(&folder), format!("{release} --sysbuild{files}"));
        fs::create_dir_all(folder.join("build")).unwrap();
        choose(&folder, "standard").unwrap();
        assert!(
            !fs::read_to_string(folder.join("blinkwright.toml"))
                .unwrap()
                .contains("[build]")
        );
        let home = |home: &str| {
            let text = format!("CMAKE_HOME_DIRECTORY:INTERNAL={home}\n");
            fs::write(folder.join("build/CMakeCache.txt"), text).unwrap();
        };
        // The first build failed before it could make anything.
        home("C:/zephyr/share/sysbuild");
        let anew = standard.replace("auto", "always");
        assert_eq!(command(&folder), format!("{anew} --sysbuild"));
        fs::write(folder.join("build/build.ninja"), "").unwrap();
        // It was built before the project asked for a bootloader.
        home("C:/app");
        assert_eq!(command(&folder), format!("{anew} --sysbuild"));
        home("C:/zephyr/share/sysbuild");
        assert_eq!(command(&folder), format!("{standard} --sysbuild"));
        fs::remove_file(folder.join("sysbuild.conf")).unwrap();
        assert_eq!(command(&folder), standard);
        // It adds the program of a second core.
        fs::write(folder.join("sysbuild.cmake"), "").unwrap();
        assert_eq!(command(&folder), format!("{standard} --sysbuild"));
        fs::remove_file(folder.join("sysbuild.cmake")).unwrap();
        choose(&folder, "release").unwrap();
        let chosen = Project::load(&folder).unwrap().with_profile();
        assert_eq!(chosen.target.chip, "nRF52840_xxAA");

        // Zephyr keeps the files, so the next builds need not configure again.
        let build = folder.join("build-release");
        fs::create_dir_all(build.join("zephyr")).unwrap();
        fs::write(build.join("build.ninja"), "").unwrap();
        let cache = |file: &str| {
            let text =
                format!("CACHED_BOARD:STRING=x\nEXTRA_CONF_FILE:UNINITIALIZED={file}\nA:B=\n");
            fs::write(build.join("CMakeCache.txt"), text).unwrap();
        };
        cache("release.conf");
        assert_eq!(command(&folder), release);
        cache("old.conf");
        let again = release.replace("auto", "always");
        assert_eq!(command(&folder), format!("{again}{files}"));
        assert_eq!(program_file(&folder, &chosen), None);
        fs::write(build.join("zephyr/zephyr.elf"), "").unwrap();
        let program = Some(build.join("zephyr/zephyr.elf"));
        assert_eq!(program_file(&folder, &chosen), program);

        choose(&folder, "small").unwrap();
        let small = Project::load(&folder).unwrap();
        assert!(command(&folder).contains("-d build-small -b nrf52833dk@1.0/nrf52833 --"));
        let small = small.with_profile();
        assert_eq!(small.target.chip, "");
        assert_eq!(small.clone().with_profile(), small);
        assert_eq!(program_file(&folder, &small), None);

        let list = build_profiles(&folder, &Project::load(&folder).unwrap()).unwrap();
        let about = |one: &BuildProfile| (one.name.clone(), one.is_chosen, one.board.clone());
        let kit = "nrf52840dk/nrf52840".to_owned();
        let wanted = [
            ("standard".into(), false, kit.clone()),
            ("release".into(), false, kit),
            ("small".into(), true, "nrf52833dk@1.0/nrf52833".into()),
        ];
        assert_eq!(list.iter().map(about).collect::<Vec<_>>(), wanted);
        assert_eq!(
            list[1].suggested_program.as_deref(),
            Some("build-release/zephyr/zephyr.elf")
        );
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn removes_only_what_it_made() {
        let folder = project("remove-profile");
        for name in ["release", "tuned"] {
            add(&folder, name, "", Kind::Release).unwrap();
            let build = folder.join(format!("build-{name}"));
            fs::create_dir_all(&build).unwrap();
            if name == "release" {
                fs::write(build.join("CMakeCache.txt"), "").unwrap();
            }
        }
        choose(&folder, "release").unwrap();
        fs::write(folder.join("tuned.conf"), "CONFIG_LOG=n\n").unwrap();
        assert_eq!(remove(&folder, "release"), Ok(Vec::new()));
        assert!(!folder.join("build-release").exists() && !folder.join("release.conf").exists());
        assert_eq!(remove(&folder, "tuned"), Ok(vec!["tuned.conf".into()]));
        // It is no build, so somebody else made it.
        assert!(folder.join("build-tuned").is_dir() && folder.join("tuned.conf").is_file());
        let now = Project::load(&folder).unwrap();
        assert!(now.profiles.is_empty() && now.build.profile.is_empty());
        assert!(remove(&folder, "release").is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn refuses_what_cannot_work() {
        let folder = project("odd-profile");
        for name in ["", "standard", "a b", "../x", "-d", "x;y", "ä"] {
            assert!(add(&folder, name, "", Kind::Same).is_err(), "{name}");
        }
        assert!(add(&folder, "a", "x; rm y", Kind::Same).is_err());
        fs::write(folder.join("prj_release.conf"), "").unwrap();
        let own = add(&folder, "release", "", Kind::Release).unwrap();
        assert_eq!(
            (&*own.suffix, own.options.len(), own.overlays.len()),
            ("release", 0, 0)
        );
        assert!(add(&folder, "Release", "", Kind::Same).is_err());
        choose(&folder, "release").unwrap();
        assert!(command(&folder).ends_with(" -- \"-DFILE_SUFFIX=release\""));

        let mut project = Project::load(&folder).unwrap();
        assert_eq!(project.profile_problem(&folder), None);
        project.profiles[0].overlays.push("gone.overlay".into());
        let why = project.profile_problem(&folder).unwrap();
        assert!(why.contains("gone.overlay"), "{why}");
        project.profiles[0].overlays[0] = "../a\";b".into();
        assert!(project.profile_problem(&folder).is_some());
        project.build.profile = "other".into();
        assert!(project.profile_problem(&folder).is_some());
        // A command of the user knows no profiles.
        project.build.command = "west build".into();
        assert_eq!(project.profile_problem(&folder), None);
        assert_eq!(project.output_folder(&folder), folder.join("build"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
