//! The tools of the nRF Connect SDK. Nordic's installers put them into a
//! bundle with its own `west`, Python and compiler, and a list of variables.

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{Environment, children, frameworks::homes, program};

/// Where the installers put the versions of the SDK, as `v3.1.0`, and the
/// bundles, in `toolchains`.
pub(crate) fn places() -> Vec<PathBuf> {
    let mut places = homes(&["ncs"]);
    places.extend(["/opt/nordic/ncs", r"C:\ncs"].map(PathBuf::from));
    places
}

/// The tools for a workspace with Nordic's SDK. `None` for any other.
pub(crate) fn environment(workspace: &Path) -> Option<Environment> {
    let version = version(workspace)?;
    let beside = workspace.parent().map(Path::to_owned);
    let places = beside.into_iter().chain(places());
    let mut lists = places.map(|place| place.join("toolchains"));
    lists.find_map(|list| read(&bundle(&list, &version)?))
}

/// `nrf` is the name of the SDK's own repository.
pub(crate) fn version(workspace: &Path) -> Option<String> {
    let text = fs::read_to_string(workspace.join("nrf/VERSION")).ok()?;
    let text = text.trim();
    // Since 2.8, it has the form of Zephyr's file.
    let field = |name: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        let (_, value) = lines.find(|(key, _)| key.trim() == name)?;
        Some(value.trim().to_owned())
    };
    let fields = ["VERSION_MAJOR", "VERSION_MINOR", "PATCHLEVEL"].map(field);
    match fields {
        [Some(major), Some(minor), Some(patch)] => Some(format!("{major}.{minor}.{patch}")),
        _ => Some(text.lines().next()?.trim_start_matches('v').to_owned()),
    }
}

/// The bundle that Nordic's list names for this version, or else the one that
/// was installed last.
fn bundle(folder: &Path, version: &str) -> Option<PathBuf> {
    let is_bundle = |folder: &PathBuf| folder.join("environment.json").is_file();
    let list = fs::read_to_string(folder.join("toolchains.json")).ok();
    let list: Option<Value> = list.and_then(|text| serde_json::from_str(&text).ok());
    let named = list.and_then(|list| named(&list, version));
    if let Some(found) = named.map(|id| folder.join(id)).filter(is_bundle) {
        return Some(found);
    }
    let all = children(folder, "").into_iter().filter(is_bundle);
    all.max_by_key(|folder| fs::metadata(folder).and_then(|data| data.modified()).ok())
}

/// Nordic does not document the form of the list. Whatever is around it, an
/// entry has the versions of the SDK and the name of the bundle.
fn named(list: &Value, version: &str) -> Option<String> {
    let inner: Vec<&Value> = match list {
        Value::Array(values) => values.iter().collect(),
        Value::Object(fields) => fields.values().collect(),
        _ => return None,
    };
    let versions = list.get("ncs_versions").and_then(Value::as_array);
    let is_wanted = |one: &Value| {
        let one = one.as_str().unwrap_or_default();
        one.trim_start_matches('v') == version
    };
    if versions.is_some_and(|versions| versions.iter().any(is_wanted)) {
        let id = list.get("bundle_id");
        let id = id.or_else(|| list.pointer("/identifier/bundle_id"));
        return id?.as_str().map(str::to_owned);
    }
    inner.into_iter().find_map(|value| named(value, version))
}

/// Reads `environment.json`. Its paths start at the bundle.
fn read(bundle: &Path) -> Option<Environment> {
    let text = fs::read_to_string(bundle.join("environment.json")).ok()?;
    let list: Value = serde_json::from_str(&text).ok()?;
    let mut environment = Environment::default();
    for one in list["env_vars"].as_array()? {
        let Some(name) = one["key"].as_str() else {
            continue;
        };
        if let Some(value) = one["value"].as_str() {
            environment.variables.push((name.into(), value.into()));
            continue;
        }
        let values = one["values"].as_array().into_iter().flatten();
        let mut folders: Vec<_> = values
            .filter_map(|value| Some(bundle.join(value.as_str()?)))
            .collect();
        if name.eq_ignore_ascii_case("PATH") {
            environment.folders.append(&mut folders);
            continue;
        }
        if one["existing_value_treatment"] == "prepend_to"
            && let Some(old) = env::var_os(name)
        {
            folders.extend(env::split_paths(&old));
        }
        let value: OsString = env::join_paths(folders).ok()?;
        environment.variables.push((name.into(), value));
    }
    let mut folders = environment.folders.iter();
    let has_west = folders.any(|folder| program(folder, "west").is_file());
    has_west.then_some(environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle_in(folder: &Path, name: &str) {
        let west = program(&folder.join(name).join("opt/bin"), "west");
        fs::create_dir_all(west.parent().unwrap()).unwrap();
        fs::write(west, "").unwrap();
        let text = r#"{ "env_vars": [
            { "type": "relative_paths", "key": "PATH", "values": ["bin", "opt/bin"],
              "existing_value_treatment": "prepend_to" },
            { "type": "string", "key": "ZEPHYR_TOOLCHAIN_VARIANT", "value": "zephyr",
              "existing_value_treatment": "overwrite" },
            { "type": "relative_paths", "key": "ZEPHYR_SDK_INSTALL_DIR",
              "values": ["opt/zephyr-sdk"], "existing_value_treatment": "overwrite" } ] }"#;
        fs::write(folder.join(name).join("environment.json"), text).unwrap();
    }

    /// The files are made by hand, in the form that three other programs read.
    #[test]
    fn finds_the_bundle_of_the_nrf_connect_sdk() {
        let name = format!("blinkwright-ncs-{}", std::process::id());
        let root = env::temp_dir().join(name);
        let workspace = root.join("v3.1.0");
        fs::create_dir_all(workspace.join("nrf")).unwrap();
        assert!(environment(&workspace).is_none());
        fs::write(workspace.join("nrf/VERSION"), "3.1.0\n").unwrap();
        let toolchains = root.join("toolchains");
        bundle_in(&toolchains, "b8efef2ad5");
        bundle_in(&toolchains, "ef4fc6722e");
        let list = r#"[{ "version": "2", "toolchains": [
            { "identifier": { "bundle_id": "b8efef2ad5" }, "ncs_versions": ["v3.1.0"] },
            { "identifier": { "bundle_id": "ef4fc6722e" }, "ncs_versions": ["v2.9.0"] } ] }]"#;
        fs::write(toolchains.join("toolchains.json"), list).unwrap();

        let found = environment(&workspace).unwrap();
        let bundle = toolchains.join("b8efef2ad5");
        assert_eq!(found.folders, [bundle.join("bin"), bundle.join("opt/bin")]);
        let sdk = bundle.join("opt/zephyr-sdk").into_os_string();
        assert_eq!(
            found.variables,
            [
                ("ZEPHYR_TOOLCHAIN_VARIANT".into(), "zephyr".into()),
                ("ZEPHYR_SDK_INSTALL_DIR".into(), sdk),
            ]
        );
        let newer = "VERSION_MAJOR = 2\nVERSION_MINOR = 9\nPATCHLEVEL = 0\nEXTRAVERSION =\n";
        fs::write(workspace.join("nrf/VERSION"), newer).unwrap();
        let found = environment(&workspace).unwrap();
        assert!(found.folders[0].starts_with(toolchains.join("ef4fc6722e")));
        fs::remove_dir_all(root).unwrap();
    }
}
