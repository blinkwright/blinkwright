//! Zephyr and Espressif's ESP-IDF bring their own tools and need variables to
//! find them. Their documents tell the user to run a script in every terminal.
//! Here it happens by itself.

use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

use crate::{
    Tool, children, choice, find, needs_riscv, nordic, platforms, program, search_path,
    wanted_zephyr, zephyr_compilers, zephyr_name, zephyr_workspace,
};

/// Git Bash sets it. ESP-IDF then refuses to work, although its programs for
/// Windows run there like everywhere else.
pub(crate) const GIT_BASH: &str = "MSYSTEM";

/// What a command needs to find the tools of a framework.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    /// Come first in the search path.
    pub folders: Vec<PathBuf>,
    pub variables: Vec<(String, OsString)>,
}

impl Environment {
    /// What `apply` with the usual tools gives a build as its search path.
    pub fn search_path(&self, compiler: Option<&Path>) -> OsString {
        let path = crate::search_path_for_builds(compiler);
        let all = self.folders.iter().cloned().chain(env::split_paths(&path));
        env::join_paths(all).unwrap_or(path)
    }

    /// Changes a command, whose search path is `path` without this.
    pub fn apply(&self, command: &mut Command, path: OsString) {
        let folders = self.folders.iter().cloned();
        let all = folders.chain(env::split_paths(&path));
        command.env("PATH", env::join_paths(all).unwrap_or(path));
        // Only Python programs of a terminal would understand it.
        command.env_remove("PYTHONHOME");
        // The user's own choice wins.
        if env::var_os(crate::LLVM_VARIABLE).is_none()
            && let Some(folder) = crate::llvm_folder()
        {
            command.env(crate::LLVM_VARIABLE, folder);
        }
        if let Some(folder) = crate::install::tools_folder() {
            command.env(crate::TOOLS_VARIABLE, folder);
        }
        if self.variables.iter().any(|(name, _)| name == "IDF_PATH") {
            command.env_remove(GIT_BASH);
        }
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
    }
}

pub(crate) fn homes(names: &[&str]) -> Vec<PathBuf> {
    let home = env::home_dir();
    home.map_or_else(Vec::new, |home| {
        let join = |name: &&str| {
            name.split('/')
                .fold(home.clone(), |path, one| path.join(one))
        };
        names.iter().map(join).collect()
    })
}

pub(crate) fn scripts(python: &Path) -> PathBuf {
    python.join(if cfg!(windows) { "Scripts" } else { "bin" })
}

/// `west` and the compiler for a Zephyr project.
pub fn zephyr(folder: &Path, compiler: Option<&Path>) -> io::Result<Environment> {
    let missing = |what: &str| {
        let guide = "https://docs.zephyrproject.org/latest/develop/getting_started/";
        io::Error::other(format!("{what}. Install Zephyr first, see {guide}"))
    };
    let workspace = zephyr_workspace(folder).ok_or_else(|| match wanted_zephyr(folder) {
        Some(id) => io::Error::other(format!(
            "This project wants {}, which is not installed. Install it, or choose another version \
             in Project settings → Target",
            zephyr_name(&id)
        )),
        None => missing("Zephyr was not found"),
    })?;
    let python = [workspace.join(".venv"), workspace.join("zephyr/.venv")];
    let own = python
        .into_iter()
        .find(|python| program(&scripts(python), "west").is_file());
    let mut environment = Environment::default();
    match own {
        Some(python) => {
            environment.folders.push(scripts(&python));
            environment.set("VIRTUAL_ENV", python);
        }
        None => {
            // It has `west` and a compiler, so nothing else is needed.
            if let Some(mut bundle) = nordic::environment(&workspace) {
                bundle.set("ZEPHYR_BASE", workspace.join("zephyr"));
                return Ok(bundle);
            }
            let mut everywhere = search_path();
            let there = everywhere.any(|folder| program(&folder, "west").is_file());
            if !there {
                return Err(missing("Zephyr's tool `west` was not found"));
            }
        }
    }
    environment.set("ZEPHYR_BASE", workspace.join("zephyr"));
    if env::var_os("ZEPHYR_TOOLCHAIN_VARIANT").is_some() {
        return Ok(environment);
    }
    let mut usual = environment.clone();
    let has_usual = choose_compiler(&mut usual, &workspace, compiler);
    if needs_riscv(folder)
        && !(has_usual && zephyr_builds_for(&usual, "riscv"))
        && let Some(own) = zephyr_compilers::own(&workspace)
    {
        environment.use_sdk(own);
        return Ok(environment);
    }
    match has_usual {
        true => Ok(usual),
        false => Err(missing("Zephyr has no compiler")),
    }
}

/// Whether there is one.
fn choose_compiler(
    environment: &mut Environment,
    workspace: &Path,
    compiler: Option<&Path>,
) -> bool {
    // Blinkwright puts the fitting one beside it.
    let beside = children(workspace, "zephyr-sdk-").into_iter().next();
    if let Some(sdk) = beside.or_else(zephyr_sdk) {
        environment.use_sdk(sdk);
    } else if let Some(root) = arm_compiler(compiler) {
        // Builds for all Arm chips too.
        environment.set("ZEPHYR_TOOLCHAIN_VARIANT", "gnuarmemb");
        environment.set("GNUARMEMB_TOOLCHAIN_PATH", root);
    } else {
        return false;
    }
    true
}

impl Environment {
    fn use_sdk(&mut self, sdk: PathBuf) {
        // Zephyr 3.7 fails without the name of the compiler.
        self.set("ZEPHYR_TOOLCHAIN_VARIANT", "zephyr");
        self.set("ZEPHYR_SDK_INSTALL_DIR", sdk);
    }

    fn set(&mut self, name: &str, value: impl Into<OsString>) {
        self.variables.push((name.into(), value.into()));
    }
}

/// The compilers that Zephyr offers, in one of the places that it knows.
fn zephyr_sdk() -> Option<PathBuf> {
    let chosen = env::var_os("ZEPHYR_SDK_INSTALL_DIR").map(PathBuf::from);
    let mut places = homes(&["", ".local", ".local/opt", "bin", "opt"]);
    places.extend(["/opt", "/usr/local"].map(PathBuf::from));
    let installed = places
        .iter()
        .flat_map(|place| children(place, "zephyr-sdk-"));
    let own = platforms::installed("zephyr").into_iter();
    let own = own.map(|own| children(&own, "zephyr-sdk-"));
    let all = chosen.into_iter().chain(installed);
    let all = all.chain(own.flatten());
    all.into_iter()
        .find(|folder| folder.join("sdk_version").is_file())
}

/// The folder that contains `bin/arm-none-eabi-gcc`.
fn arm_compiler(configured: Option<&Path>) -> Option<PathBuf> {
    let gcc = find(Tool::Compiler, configured)?;
    // Homebrew has links to it in another folder.
    let gcc = dunce::canonicalize(&gcc).unwrap_or(gcc);
    Some(gcc.parent()?.parent()?.to_owned())
}

/// An installation of ESP-IDF and the folder with its compilers.
#[derive(Clone, Debug, PartialEq)]
pub struct EspIdf {
    pub folder: PathBuf,
    pub tools: PathBuf,
}

/// The one that the user chose, or else the first. A wrong choice is not
/// replaced by another copy.
pub fn esp_idf() -> Option<EspIdf> {
    let mut all = esp_idfs();
    let Some(folder) = choice::from_settings(Tool::EspIdf) else {
        return (!all.is_empty()).then(|| all.swap_remove(0));
    };
    let real = dunce::canonicalize(&folder).ok()?;
    let is_it = |idf: &EspIdf| dunce::canonicalize(&idf.folder).is_ok_and(|own| own == real);
    all.into_iter().find(is_it).or_else(|| {
        let tools = env::var_os("IDF_TOOLS_PATH").map(PathBuf::from);
        let tools = tools.or_else(|| homes(&[".espressif"]).pop())?;
        let is_idf = folder.join("tools/idf.py").is_file();
        is_idf.then_some(EspIdf { folder, tools })
    })
}

/// All copies of ESP-IDF, best first.
pub fn esp_idfs() -> Vec<EspIdf> {
    let is_idf = |folder: &PathBuf| folder.join("tools/idf.py").is_file();
    let tools = env::var_os("IDF_TOOLS_PATH").map(PathBuf::from);
    let Some(usual) = homes(&[".espressif"]).pop() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    if let Some(folder) = env::var_os("IDF_PATH").map(PathBuf::from) {
        let tools = tools.clone().unwrap_or_else(|| usual.clone());
        all.push(EspIdf { folder, tools });
    }
    let own = platforms::own_idfs().into_iter();
    all.extend(own.map(|(folder, tools)| EspIdf { folder, tools }));
    all.extend(from_installer(&usual));
    let mut places = homes(&["esp/esp-idf", "opt/esp-idf", "esp-idf"]);
    let mut versions = homes(&["esp", ".espressif", ".espressif/frameworks"]);
    versions.extend([r"C:\Espressif\frameworks", r"C:\esp"].map(PathBuf::from));
    for folder in versions.iter().flat_map(|folder| children(folder, "")) {
        places.push(folder.join("esp-idf"));
        places.push(folder);
    }
    let windows = PathBuf::from(r"C:\Espressif");
    let tools = tools.unwrap_or(if windows.is_dir() { windows } else { usual });
    all.extend(places.into_iter().map(|folder| EspIdf {
        folder,
        tools: tools.clone(),
    }));
    let mut known = Vec::new();
    all.retain(|idf| {
        let Some(real) = dunce::canonicalize(&idf.folder).ok().filter(is_idf) else {
            return false;
        };
        let is_new = !known.contains(&real);
        known.push(real);
        is_new
    });
    all
}

/// Espressif's installation manager writes down what it has installed.
fn from_installer(usual: &Path) -> Option<EspIdf> {
    let places = [
        usual.join("tools/eim_idf.json"),
        r"C:\Espressif\tools\eim_idf.json".into(),
    ];
    let text = places
        .iter()
        .find_map(|file| fs::read_to_string(file).ok())?;
    read_installer(&serde_json::from_str(&text).ok()?)
}

fn read_installer(list: &Value) -> Option<EspIdf> {
    let all = list["idfInstalled"].as_array()?;
    let chosen = all.iter().find(|idf| idf["id"] == list["idfSelectedId"]);
    let idf = chosen.or(all.first())?;
    Some(EspIdf {
        folder: idf["path"].as_str()?.into(),
        tools: idf["idfToolsPath"].as_str()?.into(),
    })
}

impl EspIdf {
    /// The Python with the packages that ESP-IDF needs.
    pub fn python(&self) -> Option<PathBuf> {
        let all = children(&self.tools.join("python_env"), "idf");
        // The installation manager makes one for each version in its folder.
        let all = all.into_iter().chain([self.tools.join("python/venv")]);
        all.map(|python| program(&scripts(&python), "python"))
            .find(|python| python.is_file())
    }

    /// Asks ESP-IDF itself which tools belong to it.
    pub fn environment(
        &self,
        query: impl FnOnce(&mut Command) -> io::Result<Output>,
    ) -> io::Result<Environment> {
        let python = self.python().ok_or_else(|| {
            io::Error::other(format!(
                "ESP-IDF in {} is not installed completely; run its install script",
                self.folder.display()
            ))
        })?;
        let output = query(
            crate::background(&python)
                .arg(self.folder.join("tools/idf_tools.py"))
                .args(["export", "--format", "key-value"])
                .env("IDF_PATH", &self.folder)
                .env("IDF_TOOLS_PATH", &self.tools)
                .env_remove(GIT_BASH)
                .env("PATH", env::join_paths(search_path()).unwrap_or_default()),
        )?;
        if !output.status.success() {
            let why = String::from_utf8_lossy(&output.stderr);
            return Err(io::Error::other(format!("ESP-IDF: {}", why.trim())));
        }
        let mut environment = read_exports(&String::from_utf8_lossy(&output.stdout));
        environment.folders.push(self.folder.join("tools"));
        let home = python.parent().and_then(Path::parent);
        environment.set("IDF_PATH", &self.folder);
        environment.set("IDF_TOOLS_PATH", &self.tools);
        environment.set("IDF_PYTHON_ENV_PATH", home.unwrap_or(&self.tools));
        Ok(environment)
    }

    /// A command that adds some of Espressif's own packages.
    pub(crate) fn install_tools(&self, names: &[&str]) -> io::Result<Command> {
        let python = self.python().ok_or_else(|| {
            io::Error::other("ESP-IDF is not installed completely. Install it again first")
        })?;
        let mut command = crate::background(&python);
        command
            .arg(self.folder.join("tools/idf_tools.py"))
            .args(["--non-interactive", "install"])
            .args(names)
            .env("IDF_PATH", &self.folder)
            .env("IDF_TOOLS_PATH", &self.tools)
            .env_remove(GIT_BASH)
            .stdin(std::process::Stdio::null());
        Ok(command)
    }

    /// The compilers for all ESP32 chips that are installed.
    pub fn compilers(&self) -> Vec<PathBuf> {
        ["xtensa-esp-elf", "riscv32-esp-elf"]
            .iter()
            .filter_map(|name| {
                let newest = children(&self.tools.join("tools").join(name), "");
                Some(newest.first()?.join(name).join("bin"))
            })
            .filter(|folder| folder.is_dir())
            .collect()
    }

    /// One of Espressif's own programs, such as OpenOCD, in its newest version.
    pub fn program(&self, name: &str) -> Option<PathBuf> {
        // QEMU has a package for each kind of core.
        let (package, folder) = match name.strip_prefix("qemu-system-") {
            Some(core) => (format!("qemu-{core}"), "qemu/bin"),
            None => ("openocd-esp32".into(), "openocd-esp32/bin"),
        };
        let versions = children(&self.tools.join("tools").join(package), "");
        let mut programs = versions
            .iter()
            .map(|version| program(&version.join(folder), name));
        programs.find(|path| path.is_file())
    }

    /// Espressif's OpenOCD and its version, which its folder tells.
    pub fn openocd(&self) -> Option<(PathBuf, String)> {
        let path = self.program("openocd")?;
        let version = path.ancestors().nth(3)?.file_name()?.to_str()?;
        let version = version.to_owned();
        Some((path, version))
    }

    /// Espressif's clangd, which also knows Xtensa chips.
    pub fn clangd(&self) -> Option<PathBuf> {
        let versions = children(&self.tools.join("tools/esp-clangd"), "");
        versions
            .iter()
            .map(|version| program(&version.join("esp-clangd/bin"), "clangd"))
            .find(|path| path.is_file())
    }
}

/// Lines such as `PATH=/a:/b:$PATH`.
fn read_exports(text: &str) -> Environment {
    let mut environment = Environment::default();
    for line in text.lines() {
        let Some((name, value)) = line.trim().split_once('=') else {
            continue;
        };
        if name.eq_ignore_ascii_case("PATH") {
            let folders = env::split_paths(value);
            let folders = folders.filter(|folder| folder.is_absolute());
            environment.folders.extend(folders);
        } else {
            environment.set(name, value);
        }
    }
    environment
}

/// All compilers that only these frameworks have. Their programs are named by
/// the projects that they build.
/// Whether one of the compilers that Zephyr would use knows this kind of core.
/// `architecture` is as in the files of Zephyr's boards.
pub fn zephyr_builds_for(environment: &Environment, architecture: &str) -> bool {
    let value = |name: &str| {
        let mut all = environment.variables.iter();
        all.find(|(own, _)| own == name).map(|(_, value)| value)
    };
    if value("ZEPHYR_TOOLCHAIN_VARIANT").is_some_and(|variant| variant == "gnuarmemb") {
        return matches!(architecture, "arm" | "");
    }
    let Some(sdk) = value("ZEPHYR_SDK_INSTALL_DIR") else {
        // The user chose another compiler. Only the build can tell.
        return true;
    };
    let start = match architecture {
        "riscv" => "riscv64-",
        "" => "arm-",
        other => other,
    };
    let places = [PathBuf::from(sdk).join("gnu"), PathBuf::from(sdk)];
    places
        .iter()
        .any(|place| !children(place, start).is_empty())
}

pub fn framework_compilers() -> Vec<PathBuf> {
    let mut folders = esp_idf().map_or_else(Vec::new, |idf| idf.compilers());
    if let Some(sdk) = zephyr_sdk() {
        // Since version 1, the compilers lie one folder deeper.
        for place in [sdk.join("gnu"), sdk] {
            let compilers = children(&place, "").into_iter();
            folders.extend(compilers.map(|f| f.join("bin")).filter(|f| f.is_dir()));
        }
    }
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn reads_what_the_framework_exports() {
        let found = read_exports("PATH=/a/bin:/b/bin:$PATH\nOPENOCD_SCRIPTS=/s\nnonsense\n");
        assert_eq!(found.folders, ["/a/bin", "/b/bin"].map(PathBuf::from));
        assert_eq!(found.variables, [("OPENOCD_SCRIPTS".into(), "/s".into())]);
    }

    #[test]
    fn esp_idf_does_not_notice_git_bash() {
        let mut environment = Environment::default();
        let removes = |environment: &Environment| {
            let mut command = Command::new("cmake");
            environment.apply(&mut command, "".into());
            command
                .get_envs()
                .any(|change| change == (GIT_BASH.as_ref(), None))
        };
        assert!(!removes(&environment));
        environment.set("IDF_PATH", Path::new("/idf"));
        assert!(removes(&environment));
    }

    #[test]
    fn takes_the_chosen_version() {
        let list = serde_json::json!({
            "idfSelectedId": "b",
            "idfInstalled": [
                { "id": "a", "path": "/a", "idfToolsPath": "/t" },
                { "id": "b", "path": "/b", "idfToolsPath": "/t" },
            ],
        });
        let found = read_installer(&list).unwrap();
        assert_eq!(found.folder, Path::new("/b"));
    }
}
