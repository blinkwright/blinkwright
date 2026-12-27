//! A name is a search suggestion. It grants no programming or debug capability.
use std::{collections::BTreeMap, env, fs, io::Read, path::Path};

use api::{
    BuildStarter, ChipEntry, CoreTarget, CubeVariant, MemoryBank, SdkBuildTarget, StarterLayout,
};

mod evidence;

const CUBE: &str = "STM32CubeMX";
const ZEPHYR: &str = "Zephyr SoC";
const IDF: &str = "ESP-IDF headers";
const STARTER: &str = "Starter";
const BLINKWRIGHT_VERSION: &str = env!("CARGO_PKG_VERSION");

fn field(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && !s.chars().any(char::is_control)
}

fn variant(node: roxmltree::Node<'_, '_>) -> CubeVariant {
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
    fn add(&mut self, name: &str, source: &str, version: Option<&str>) -> Option<&mut ChipEntry> {
        if !field(name) {
            return None;
        }
        let entry = self
            .0
            .entry(name.to_ascii_uppercase())
            .or_insert_with(|| ChipEntry {
                name: name.into(),
                ..Default::default()
            });
        if !entry.sources.iter().any(|s| s == source) {
            entry.sources.push(source.into());
        }
        if let Some(version) = version.filter(|s| field(s)) {
            entry.source_versions.insert(source.into(), version.into());
        }
        Some(entry)
    }

    fn starter(&mut self, starter: project::Starter) {
        let Some(chip) = self.add(starter.chip, STARTER, Some(BLINKWRIGHT_VERSION)) else {
            return;
        };
        chip.build_starters.push(BuildStarter {
            id: starter.id.into(),
            framework: starter.framework.into(),
            required_sdk_version: starter.cube.map(|cube| cube.version.into()),
        });
        if let Some(layout) = starter.memory_layout() {
            let bank = |bank: project::linker::Bank| MemoryBank {
                name: bank.name.into(),
                origin: bank.origin,
                length: bank.length,
            };
            chip.starter_layout = Some(StarterLayout {
                core: layout.core.into(),
                banks: layout.banks().into_iter().map(bank).collect(),
            });
        }
    }

    fn cube(&mut self, xml: &str, version: Option<&str>) {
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
                let detail = variant(node);
                if let Some(chip) = self.add(part, CUBE, version)
                    && detail != CubeVariant::default()
                    && chip.cube_variants.len() < 32
                    && !chip.cube_variants.contains(&detail)
                {
                    chip.cube_variants.push(detail);
                }
            }
        }
    }

    fn nordic(&mut self, workspace: &Path) {
        let root = workspace.join("zephyr/soc/nordic");
        let version = tools::zephyr_version(workspace);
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
                    self.add(&format!("nRF{suffix}"), ZEPHYR, version.as_deref());
                }
            }
        }
    }

    fn idf(&mut self, root: &Path) {
        let version = tools::idf_version(root);
        let Ok(entries) = fs::read_dir(root.join("components/soc")) else {
            return;
        };
        for entry in entries.take(512).flatten() {
            let name = entry.file_name();
            let Some(family) = name
                .to_str()
                .and_then(probe::esp::Family::of)
                .filter(|family| name == family.id)
            else {
                continue;
            };
            if !entry.path().join("include/soc/soc_caps.h").is_file() {
                continue;
            }
            let chip = self.add(family.name, IDF, version.as_deref());
            if let Some(chip) = chip
                && tools::idf_stable_target(root, family.id)
            {
                chip.sdk_build_targets.push(SdkBuildTarget {
                    sdk: "ESP-IDF".into(),
                    version: version.clone(),
                    target: family.id.into(),
                });
            }
        }
    }

    fn jlink(&mut self, version: &str, chips: &[probe_jlink::Chip]) {
        for one in chips {
            let name = &one.name;
            let Some(chip) = self.add(name, "J-Link", Some(version)) else {
                continue;
            };
            chip.manufacturer = tools::maker(&one.maker);
            if one.is_supported {
                chip.probes.push("J-Link".into());
            }
            let Some((parent, core)) = probe_jlink::core_device(name) else {
                continue;
            };
            let target = CoreTarget {
                device: name.clone(),
                core: core.into(),
                source: "J-Link".into(),
                version: version.into(),
            };
            if !chip.core_targets.contains(&target) {
                chip.core_targets.push(target.clone());
            }
            if let Some(parent) = parent
                && let Some(part) = self.0.get_mut(&parent.to_ascii_uppercase())
                && part.cube_variants.iter().any(|variant| {
                    variant.cores.len() > 1
                        && variant.cores.iter().any(|name| {
                            name.strip_prefix("Arm ")
                                .unwrap_or(name)
                                .eq_ignore_ascii_case(core)
                        })
                })
                && !part.core_targets.contains(&target)
            {
                part.core_targets.push(target);
            }
        }
    }

    fn hardware(&mut self, registry: &str) {
        if let Ok(records) = evidence::records(registry) {
            for (name, evidence) in records {
                if let Some(chip) = self.add(&name, "Recorded hardware", None) {
                    chip.hardware_evidence.push(evidence);
                }
            }
        }
    }

    fn finish(self) -> Vec<ChipEntry> {
        self.0
            .into_values()
            .map(|mut chip| {
                chip.discrepancies = discrepancies(&chip);
                complete(&mut chip);
                chip
            })
            .collect()
    }
}

/// What the name of a chip tells.
fn complete(chip: &mut ChipEntry) {
    if let Some(maker) = tools::maker_of(&chip.name) {
        chip.manufacturer = maker.into();
    } else if chip.manufacturer.is_empty() {
        chip.manufacturer = "Other".into();
    }
    chip.family = tools::family(&chip.name);
    if chip.name.starts_with("STM32") && !chip.name.starts_with("STM32MP")
        || probe::nordic::supports(&chip.name)
    {
        chip.probes.push("ST-LINK".into());
    }
    if let Some(family) = probe::esp::Family::of(&chip.name) {
        chip.probes.clear();
        if family.has_usb_probe {
            chip.probes.push("USB port of the chip".into());
        }
        chip.probes.push("ESP-Prog".into());
    }
}

fn discrepancies(chip: &ChipEntry) -> Vec<String> {
    let mut notes = Vec::new();
    for (index, variant) in chip.cube_variants.iter().enumerate() {
        if variant.reference.is_empty()
            || chip.cube_variants[..index].iter().any(|other| {
                other.reference == variant.reference && other.package == variant.package
            })
        {
            continue;
        }
        let differs = chip.cube_variants[index + 1..].iter().any(|other| {
            other.reference == variant.reference
                && other.package == variant.package
                && other != variant
        });
        if differs {
            notes.push(format!(
                "Review {}: CubeMX contains differing records for the same reference and package",
                variant.reference
            ));
        }
    }
    let Some(layout) = &chip.starter_layout else {
        return notes;
    };
    for variant in &chip.cube_variants {
        let name = if variant.reference.is_empty() {
            &variant.package
        } else {
            &variant.reference
        };
        let label = if name.is_empty() { &chip.name } else { name };
        for bank in &layout.banks {
            let total = match bank.name.as_str() {
                "FLASH" => variant.flash_kib,
                "RAM" => variant.ram_kib,
                _ => None,
            };
            if let Some(kib) = total
                && u64::from(kib) * 1024 != bank.length
            {
                notes.push(format!(
                    "Review {label}: CubeMX {} total {kib} KiB differs from starter range {} KiB",
                    bank.name,
                    bank.length / 1024
                ));
            }
        }
        if !variant.cores.is_empty()
            && (variant.cores.len() != 1
                || !variant.cores[0]
                    .strip_prefix("Arm ")
                    .unwrap_or(&variant.cores[0])
                    .eq_ignore_ascii_case(&layout.core))
        {
            notes.push(format!(
                "Review {label}: CubeMX cores {} differ from starter core {}",
                variant.cores.join(" + "),
                layout.core
            ));
        }
    }
    notes
}

fn read(path: &Path, limit: u64) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let mut xml = String::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_string(&mut xml)
        .ok()?;
    (xml.len() as u64 <= limit).then_some(xml)
}

/// CubeMX ships the database release separately from the program version.
fn cube_version(database: &Path) -> Option<String> {
    let mcu = database.parent()?;
    if mcu.file_name()? != "mcu" || database.file_name()? != "families.xml" {
        return None;
    }
    let xml = read(&mcu.parent()?.join("package.xml"), 64 * 1024)?;
    let document = roxmltree::Document::parse(&xml).ok()?;
    let root = document.root_element();
    if !root.has_tag_name("Package") {
        return None;
    }
    let mut descriptions = root
        .children()
        .filter(|node| node.has_tag_name("PackDescription"));
    let release = descriptions.next()?.attribute("Release")?;
    (field(release) && descriptions.next().is_none()).then(|| release.to_owned())
}

pub fn chips(folder: &Path) -> Vec<ChipEntry> {
    let mut catalog = Catalog::default();
    for starter in project::starters() {
        catalog.starter(*starter);
    }
    for chip in project::ESP_CHIPS {
        catalog.add(chip, "Blinkwright", Some(BLINKWRIGHT_VERSION));
    }
    if let Some(path) = tools::cube_database()
        && let Some(xml) = read(&path, 16 * 1024 * 1024)
    {
        catalog.cube(&xml, cube_version(&path).as_deref());
    }
    if let Some(workspace) = tools::zephyr_workspace(folder) {
        catalog.nordic(&workspace);
    }
    if let Some(idf) = tools::esp_idf() {
        catalog.idf(&idf.folder);
    }
    if let Ok((version, chips)) = probe_jlink::chips() {
        catalog.jlink(&version, &chips);
    }
    catalog.hardware(include_str!("../../../hardware.toml"));
    catalog.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_only_reported_core_devices_and_exact_hardware_records() {
        let mut catalog = Catalog::default();
        catalog.cube(
            r#"<Family>
            <Mcu RPN="STM32H745ZI"><Core>Arm Cortex-M7</Core><Core>Arm Cortex-M4</Core></Mcu>
            <Mcu RPN="STM32H745ZG"><Core>Arm Cortex-M7</Core><Core>Arm Cortex-M4</Core></Mcu>
            <Mcu RPN="STM32F401CC"><Core>Arm Cortex-M4</Core></Mcu>
        </Family>"#,
            Some("DB.1"),
        );
        let devices = [
            "STM32H745ZI_M4",
            "STM32H745ZI_M7",
            "STM32F401CC_M4",
            "nRF5340_xxAA_NET",
        ];
        let chip = |name: &str| probe_jlink::Chip {
            name: name.into(),
            maker: "ST".into(),
            is_supported: true,
        };
        catalog.jlink("10.14", &devices.map(chip));
        catalog.hardware(
            r#"
[[result]]
setup = "stm32-stlink-onboard"
board = "NUCLEO-F401RE"
chip = "STM32F401RE"
date = "2026-12-19"
version = "0.0.1+8"
computer = "macos aarch64"
probe = "ST-LINK/V2-1"
speed_khz = 4000
passed = ["program", "verify", "step"]
"#,
        );
        let zi = &catalog.0["STM32H745ZI"];
        assert_eq!(zi.core_targets.len(), 2);
        assert!(zi.matches_catalog("Cortex-M7"));
        assert_eq!(
            catalog.0["STM32H745ZI_M4"].manufacturer,
            "STMicroelectronics"
        );
        let known = catalog.0["STM32H745ZI"].clone();
        let known = Catalog(BTreeMap::from([(known.name.clone(), known)])).finish();
        assert_eq!(known[0].manufacturer, "STMicroelectronics");
        assert_eq!(
            (&*known[0].family, &*known[0].probes[0]),
            ("STM32H7", "ST-LINK")
        );
        let net = &catalog.0["NRF5340_XXAA_NET"];
        assert!(net.matches_catalog("Network"));
        assert!(catalog.0["STM32H745ZG"].core_targets.is_empty());
        assert!(catalog.0["STM32F401CC"].core_targets.is_empty());
        assert!(catalog.0["STM32F401CC"].hardware_evidence.is_empty());
        let tested = &catalog.0["STM32F401RE"];
        assert!(tested.description("STM32F401RE").contains("Recorded "));
        let evidence = &tested.hardware_evidence[0];
        assert_eq!(evidence.board, "NUCLEO-F401RE");
        assert!(evidence.flash.iter().any(|check| check.id == "verify"));
        assert!(!evidence.debug.iter().any(|check| check.id == "fault"));
        assert_eq!(evidence.version, "0.0.1+8");
    }

    #[test]
    fn keeps_package_variants_and_ambiguous_sizes_separate() {
        let mut c = Catalog::default();
        c.cube(r#"<Family>
        <Mcu RPN="STM32TEST01" RefName="STM32TEST01A" PackageName="QFN"><Core>M4</Core><Core>M0</Core><Flash>256</Flash><Ram>32</Ram></Mcu>
        <Mcu RPN="STM32TEST01" PackageName="BGA"><Flash>128</Flash><Flash>256</Flash><Ram>unknown</Ram></Mcu>
        <Mcu RPN="STM32TEST01" PackageName="BGA"><Flash>128</Flash><Flash>256</Flash><Ram>unknown</Ram></Mcu>
        </Family>"#, Some("DB.1.2.3"));
        let chip = &c.0["STM32TEST01"];
        assert_eq!(chip.source_versions[CUBE], "DB.1.2.3");
        assert!(
            chip.matches_catalog("qfn")
                && chip.matches_catalog("m0")
                && chip.matches_catalog("bga")
        );
        assert!(
            chip.description("QFN")
                .starts_with("STM32TEST01A · QFN · M4 + M0 · 256K flash · 32K RAM")
        );
        assert!(chip.description("BGA").contains("BGA"));
        assert!(!chip.description("BGA").contains("QFN"));
        let variants = &chip.cube_variants;
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].cores, ["M4", "M0"]);
        assert_eq!(variants[0].flash_kib, Some(256));
        assert_eq!(variants[1].flash_kib, None);
        assert_eq!(variants[1].ram_kib, None);
        assert!(chip.starter_layout.is_none());
        assert!(chip.build_starters.is_empty());
    }

    #[test]
    fn catalogs_merge_local_metadata_without_a_probe() {
        let mut catalog = Catalog::default();
        catalog.cube(r#"<Family><Mcu RPN="STM32F401CC"/><Mcu RPN="STM32F401CC"/><Mcu RPN="STM32F401RE" Visible="false"/><Mcu RPN="STM32F401R(D-E)"/></Family>"#, None);
        catalog.cube("<broken", Some("1"));
        catalog.add("stm32f401cc", "J-Link", Some("9.1"));
        assert_eq!(catalog.0.len(), 1);
        assert_eq!(catalog.0["STM32F401CC"].sources, ["STM32CubeMX", "J-Link"]);
        assert_eq!(catalog.0["STM32F401CC"].source_versions["J-Link"], "9.1");
        assert!(!catalog.0["STM32F401CC"].source_versions.contains_key(CUBE));
        let root = env::temp_dir().join(format!("blinkwright-catalog-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let nordic = root.join("zephyr/soc/nordic/nrf52");
        fs::create_dir_all(&nordic).unwrap();
        fs::write(nordic.join("Kconfig.defconfig.nrf52832_QFAA"), "").unwrap();
        fs::write(nordic.join("Kconfig.defconfig.nrf52832.bad"), "").unwrap();
        fs::write(
            root.join("zephyr/VERSION"),
            "VERSION_MAJOR = 4\nVERSION_MINOR = 2\nPATCHLEVEL = 1",
        )
        .unwrap();
        for id in ["esp32c3", "esp32c6"] {
            let soc = root.join("components/soc").join(id).join("include/soc");
            fs::create_dir_all(&soc).unwrap();
            fs::write(soc.join("soc_caps.h"), "").unwrap();
        }
        fs::create_dir_all(root.join("components/esp_common/include")).unwrap();
        fs::write(root.join("components/esp_common/include/esp_idf_version.h"),
            "#define ESP_IDF_VERSION_MAJOR 6\n#define ESP_IDF_VERSION_MINOR 1\n#define ESP_IDF_VERSION_PATCH 1").unwrap();
        fs::create_dir_all(root.join("tools/idf_py_actions")).unwrap();
        fs::write(
            root.join("tools/idf_py_actions/constants.py"),
            "SUPPORTED_TARGETS = ['esp32c3']\nPREVIEW_TARGETS = ['esp32c6']",
        )
        .unwrap();
        catalog.nordic(&root);
        catalog.idf(&root);
        assert_eq!(catalog.0.len(), 4);
        assert_eq!(catalog.0["NRF52832_QFAA"].name, "nRF52832_QFAA");
        assert_eq!(catalog.0["NRF52832_QFAA"].source_versions[ZEPHYR], "4.2.1");
        let c3 = &catalog.0["ESP32-C3"];
        assert_eq!(c3.sources, [IDF]);
        assert_eq!(c3.source_versions[IDF], "6.1.1");
        assert_eq!(c3.sdk_build_targets[0].target, "esp32c3");
        assert_eq!(c3.sdk_build_targets[0].version.as_deref(), Some("6.1.1"));
        assert!(catalog.0["ESP32-C6"].sdk_build_targets.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reviewed_ranges_survive_conflicting_vendor_totals() {
        let mut catalog = Catalog::default();
        let hal = project::starter("nucleo-f401re-hal").unwrap();
        let bare = [
            "stm32f031k6",
            "stm32f401cc",
            "stm32f401ce",
            "stm32f401re",
            "stm32f407vg",
            "stm32f446re",
        ];
        let bare = bare.map(|id| project::starter(id).unwrap());
        for starter in bare.into_iter().chain([hal]) {
            catalog.starter(*starter);
        }
        catalog.cube(r#"<Family>
        <Mcu RPN="STM32F401CC" RefName="STM32F401CCUx" PackageName="QFN"><Core>Arm Cortex-M4</Core><Flash>256</Flash><Ram>64</Ram></Mcu>
        <Mcu RPN="STM32F401CC" RefName="STM32F401CCUx" PackageName="QFN"><Core>Arm Cortex-M0</Core><Flash>512</Flash><Ram>64</Ram></Mcu>
        <Mcu RPN="STM32TEST04" RefName="STM32TEST04Ux"><Flash>512</Flash><Ram>64</Ram></Mcu>
        <Mcu RPN="STM32F031K6" RefName="STM32F031K6Ux"><Core>Arm Cortex-M0</Core><Flash>32</Flash><Ram>4</Ram></Mcu>
        </Family>"#, Some("DB.6.1"));
        let chips = catalog.finish();
        let find = |name| chips.iter().find(|c| c.name == name).unwrap();
        let cc = find("STM32F401CC");
        assert_eq!(cc.build_starters[0].id, "stm32f401cc");
        let layout = cc.starter_layout.as_ref().unwrap();
        assert_eq!(layout.core, "Cortex-M4");
        assert_eq!(layout.banks[0].origin, 0x0800_0000);
        assert_eq!(layout.banks[0].length, 256 * 1024);
        assert_eq!(layout.banks[1].origin, 0x2000_0000);
        assert_eq!(layout.banks[1].length, 64 * 1024);
        assert_eq!(cc.discrepancies.len(), 3);
        assert!(cc.description("STM32F401CC").contains("Review"));
        assert!(find("STM32TEST04").starter_layout.is_none());
        assert!(find("STM32F031K6").discrepancies.is_empty());
        let hal = find("STM32F401RE")
            .build_starters
            .iter()
            .find(|s| s.framework == "stm32-hal")
            .unwrap();
        assert_eq!(hal.required_sdk_version.as_deref(), Some("1.28.3"));
        assert_eq!(
            chips
                .iter()
                .filter(|chip| chip.starter_layout.is_some())
                .count(),
            6
        );
        let f407 = find("STM32F407VG").starter_layout.as_ref().unwrap();
        assert_eq!(f407.banks[2].name, "CCMRAM");
        assert_eq!(f407.banks[2].origin, 0x10000000);
        assert_eq!(f407.banks[2].length, 65536);
    }
}
