//! A name is a search suggestion. It grants no programming or debug capability.
use std::{
    collections::BTreeMap,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

use api::{ChipEntry, CubeVariant};

fn variant(node: roxmltree::Node<'_, '_>) -> CubeVariant {
    let field = |s: &str| !s.is_empty() && s.len() <= 96 && !s.chars().any(char::is_control);
    let attr = |key: &str| {
        node.attribute(key)
            .filter(|s| field(s))
            .unwrap_or_default()
            .to_owned()
    };
    let number = |key: &str| {
        let mut values = node.children().filter(|n| n.has_tag_name(key));
        let n = values.next()?.text()?.trim().parse::<u32>().ok()?;
        (n > 0 && values.next().is_none()).then_some(n)
    };
    CubeVariant {
        reference: attr("RefName"),
        package: attr("PackageName"),
        cores: node
            .children()
            .filter(|n| n.has_tag_name("Core"))
            .filter_map(|n| n.text())
            .map(str::trim)
            .filter(|s| field(s))
            .take(8)
            .map(String::from)
            .collect(),
        flash_kib: number("Flash"),
        ram_kib: number("Ram"),
    }
}

#[derive(Default)]
struct Catalog(BTreeMap<String, ChipEntry>);

impl Catalog {
    fn add(&mut self, name: &str, source: &str) {
        if name.is_empty() || name.len() > 96 || name.chars().any(char::is_control) {
            return;
        }
        let entry = self
            .0
            .entry(name.to_ascii_uppercase())
            .or_insert_with(|| ChipEntry {
                name: name.into(),
                sources: vec![],
                cube_variants: vec![],
            });
        if !entry.sources.iter().any(|s| s == source) {
            entry.sources.push(source.into());
        }
    }

    fn cube(&mut self, xml: &str) {
        let options = roxmltree::ParsingOptions {
            nodes_limit: 600_000,
            ..Default::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(xml, options) else {
            return;
        };
        for node in doc.descendants().filter(|n| n.has_tag_name("Mcu")) {
            if node.attribute("Visible") == Some("false") {
                continue;
            }
            if let Some(part) = node.attribute("RPN")
                && part.starts_with("STM32")
                && (11..=96).contains(&part.len())
                && part.bytes().all(|c| c.is_ascii_alphanumeric())
            {
                self.add(part, "STM32CubeMX");
                let detail = variant(node);
                if let Some(chip) = self.0.get_mut(&part.to_ascii_uppercase())
                    && detail != CubeVariant::default()
                    && chip.cube_variants.len() < 32
                    && !chip.cube_variants.contains(&detail)
                {
                    chip.cube_variants.push(detail);
                }
            }
        }
    }

    fn nordic(&mut self, root: &Path) {
        for series in ["nrf51", "nrf52", "nrf53", "nrf54"] {
            let Ok(entries) = fs::read_dir(root.join(series)) else {
                continue;
            };
            for entry in entries.take(512).flatten() {
                let name = entry.file_name();
                let Some(suffix) = name
                    .to_str()
                    .and_then(|n| n.strip_prefix("Kconfig.defconfig.nrf"))
                else {
                    continue;
                };
                if suffix.starts_with(&series[3..])
                    && suffix.len() <= 32
                    && suffix
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    && entry.file_type().is_ok_and(|t| t.is_file())
                {
                    self.add(&format!("nRF{suffix}"), "Zephyr SoC");
                }
            }
        }
    }

    fn idf(&mut self, root: &Path) {
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.take(512).flatten() {
            let name = entry.file_name();
            if let Some(id) = name.to_str()
                && let Some(family) = probe::esp::Family::of(id)
                && family.id == id
                && entry.path().join("include/soc/soc_caps.h").is_file()
            {
                self.add(family.name, "ESP-IDF headers");
            }
        }
    }
}

fn cube_database() -> Option<PathBuf> {
    if let Some(path) = env::var_os("STM32CUBEMX_DB") {
        return Some(path.into());
    }
    let mut roots = vec![
        PathBuf::from("/Applications/STMicroelectronics/STM32CubeMX.app/Contents/Resources"),
        PathBuf::from("/opt/st/stm32cubemx"),
        PathBuf::from("/usr/local/STMicroelectronics/STM32Cube/STM32CubeMX"),
    ];
    if let Some(home) = env::home_dir() {
        roots.push(home.join("STM32CubeMX"));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(var) {
            roots.push(PathBuf::from(root).join("STMicroelectronics/STM32Cube/STM32CubeMX"));
        }
    }
    roots
        .into_iter()
        .map(|root| root.join("db/mcu/families.xml"))
        .find(|p| p.is_file())
}

pub fn chips(folder: &Path) -> Vec<ChipEntry> {
    let mut catalog = Catalog::default();
    for starter in project::STARTERS {
        catalog.add(starter.chip, "Starter");
    }
    for chip in project::ESP_CHIPS {
        catalog.add(chip, "Blinkwright");
    }
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut xml = String::new();
    if let Some(path) = cube_database()
        && path.is_file()
        && let Ok(file) = fs::File::open(path)
        && file.take(LIMIT + 1).read_to_string(&mut xml).is_ok()
        && xml.len() as u64 <= LIMIT
    {
        catalog.cube(&xml);
    }
    if let Some(workspace) = tools::zephyr_workspace(folder) {
        catalog.nordic(&workspace.join("zephyr/soc/nordic"));
    }
    if let Some(idf) = tools::esp_idf() {
        catalog.idf(&idf.folder.join("components/soc"));
    }
    for chip in probe_jlink::chips().unwrap_or_default() {
        catalog.add(&chip, "J-Link");
    }
    catalog.0.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_package_variants_and_ambiguous_sizes_separate() {
        let mut c = Catalog::default();
        c.cube(r#"<Family>
        <Mcu RPN="STM32TEST01" RefName="STM32TEST01A" PackageName="QFN"><Core>M4</Core><Core>M0</Core><Flash>256</Flash><Ram>32</Ram></Mcu>
        <Mcu RPN="STM32TEST01" PackageName="BGA"><Flash>128</Flash><Flash>256</Flash><Ram>unknown</Ram></Mcu>
        <Mcu RPN="STM32TEST01" PackageName="BGA"><Flash>128</Flash><Flash>256</Flash><Ram>unknown</Ram></Mcu>
        </Family>"#);
        let chip = &c.0["STM32TEST01"];
        assert!(
            chip.matches_catalog("qfn")
                && chip.matches_catalog("m0")
                && chip.matches_catalog("bga")
        );
        assert!(chip.description("BGA").contains("BGA"));
        assert!(!chip.description("BGA").contains("QFN"));
        let variants = &chip.cube_variants;
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].cores, ["M4", "M0"]);
        assert_eq!(variants[0].flash_kib, Some(256));
        assert_eq!(variants[1].flash_kib, None);
        assert_eq!(variants[1].ram_kib, None);
    }

    #[test]
    fn catalogs_merge_local_metadata_without_a_probe() {
        let mut catalog = Catalog::default();
        catalog.cube(r#"<Family><Mcu RPN="STM32F401CC"/><Mcu RPN="STM32F401CC"/><Mcu RPN="STM32F401RE" Visible="false"/><Mcu RPN="STM32F401R(D-E)"/></Family>"#);
        catalog.cube("<broken");
        catalog.add("stm32f401cc", "J-Link");
        assert_eq!(catalog.0.len(), 1);
        assert_eq!(catalog.0["STM32F401CC"].sources, ["STM32CubeMX", "J-Link"]);
        let root = env::temp_dir().join(format!("blinkwright-catalog-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("nrf52")).unwrap();
        fs::write(root.join("nrf52/Kconfig.defconfig.nrf52832_QFAA"), "").unwrap();
        fs::write(root.join("nrf52/Kconfig.defconfig.nrf52832.bad"), "").unwrap();
        fs::create_dir_all(root.join("esp32c3/include/soc")).unwrap();
        fs::write(root.join("esp32c3/include/soc/soc_caps.h"), "").unwrap();
        catalog.nordic(&root);
        catalog.idf(&root);
        assert_eq!(catalog.0.len(), 3);
        assert_eq!(catalog.0["NRF52832_QFAA"].name, "nRF52832_QFAA");
        assert_eq!(catalog.0["ESP32-C3"].sources, ["ESP-IDF headers"]);
        fs::remove_dir_all(root).unwrap();
    }
}
