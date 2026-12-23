//! Who makes a chip, and to which family it belongs. SEGGER, ST and Zephyr
//! write the same manufacturer in different ways.

/// The name that is shown, then how others call it, in small letters.
const MAKERS: [(&str, &[&str]); 27] = [
    ("Nordic Semiconductor", &["nordic", "nordic semi"]),
    ("STMicroelectronics", &["st"]),
    ("Espressif", &["espressif systems"]),
    ("Raspberry Pi", &["raspberrypi", "raspberry pi foundation"]),
    ("Alif Semiconductor", &["alif", "alifsemiconductor"]),
    ("Ambiq", &["ambiqmicro", "ambiq micro, inc."]),
    ("Analog Devices", &["analog", "adi", "analog devices, inc."]),
    (
        "Andes Technology",
        &["andestech", "andes technology corporation"],
    ),
    ("Arm", &["arm ltd."]),
    ("Atmosic", &["atmosic technologies"]),
    ("GigaDevice", &["gd", "gigadevice semiconductor"]),
    ("Infineon", &["cypress", "infineon technologies"]),
    (
        "Microchip",
        &["atmel", "atmel corporation", "microchip technology inc."],
    ),
    ("Nuvoton", &["nuvoton technology corporation"]),
    ("NXP", &["nxp semiconductors"]),
    ("onsemi", &["on semiconductor"]),
    ("Qorvo", &["qorvo, inc."]),
    ("Realtek", &["realtek semiconductor corp."]),
    ("Renesas", &["renesas electronics corporation"]),
    (
        "Renode",
        &["antmicro's open source simulation and virtual development framework"],
    ),
    ("Silicon Labs", &["silabs", "silicon laboratories"]),
    ("Telink", &["telink semiconductor"]),
    ("Texas Instruments", &["ti"]),
    ("Toshiba", &["toshiba corporation"]),
    ("WCH", &["nanjing qinheng microelectronics co., ltd."]),
    (
        "AMD",
        &["xilinx", "xlnx", "advanced micro devices (amd), inc."],
    ),
    (GENERIC_MAKER, &["unspecified"]),
];

/// For names such as `Cortex-M4`, which fit a chip that no list knows.
pub const GENERIC_MAKER: &str = "Any manufacturer";

/// Those for which Blinkwright creates projects stand first in lists.
pub const FIRST_MAKERS: [&str; 4] = [MAKERS[0].0, MAKERS[1].0, MAKERS[2].0, MAKERS[3].0];

/// One name for a manufacturer, however others write it.
pub fn maker(name: &str) -> String {
    let small = name.trim().to_lowercase();
    let known = MAKERS
        .iter()
        .find(|(own, others)| own.to_lowercase() == small || others.contains(&small.as_str()));
    known.map_or_else(|| short(name), |(own, _)| (*own).to_owned())
}

/// Without the legal form, such as `Inc.`.
fn short(name: &str) -> String {
    const FORMS: [&str; 7] = ["Inc.", "Inc", "Corp.", "Corporation", "Co.", "Ltd", "LLC"];
    let name = name.split([',', '(']).next().unwrap_or_default().trim();
    let last = name
        .rsplit_once(' ')
        .filter(|(_, last)| FORMS.contains(last));
    last.map_or(name, |(start, _)| start).to_owned()
}

/// The manufacturer of a chip whose name tells it.
pub fn maker_of(chip: &str) -> Option<&'static str> {
    let chip = chip.to_ascii_uppercase();
    let starts = [("NRF", 0), ("STM32", 1), ("ESP32", 2), ("RP2", 3)];
    let found = starts.iter().find(|(start, _)| chip.starts_with(start));
    found.map(|(_, index)| MAKERS[*index].0)
}

/// Chips that people look for together, such as `STM32F4` or `nRF52`.
pub fn family(chip: &str) -> String {
    let upper = chip.to_ascii_uppercase();
    let first = |length: usize| upper.chars().take(length).collect::<String>();
    if let Some(rest) = upper.strip_prefix("NRF") {
        // The nRF54L and the nRF54H have little in common.
        let length = if rest.starts_with("54") { 3 } else { 2 };
        return format!("nRF{}", rest.chars().take(length).collect::<String>());
    }
    if let Some(rest) = upper.strip_prefix("STM32") {
        let long = ["WBA", "WB0", "WL3", "H7R", "H7S", "MP1", "MP2"];
        let long = long.iter().any(|start| rest.starts_with(start));
        return first(if long { 8 } else { 7 });
    }
    if upper.starts_with("ESP32") {
        return "ESP32".into();
    }
    if upper.starts_with("RP2") {
        return first(6);
    }
    if upper.starts_with("CORTEX") {
        return "Cortex-M".into();
    }
    // Others copy the names of ST: GD32F1, AT32F4.
    if let Some(at) = upper.find("32").filter(|at| *at <= 3) {
        let rest = upper[at + 2..].chars();
        let rest: String = rest
            .take(2)
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        return format!("{}{rest}", &upper[..at + 2]);
    }
    let letters = upper.chars().take_while(|c| !c.is_ascii_digit()).count();
    let digits = upper.chars().skip(letters);
    let digits = digits.take_while(char::is_ascii_digit).take(2).count();
    first(letters + digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_for_each_manufacturer() {
        assert_eq!(maker("ST"), maker("STMicroelectronics"));
        assert_eq!(maker("Nordic Semi"), maker("nordic"));
        assert_eq!(maker_of("nRF52840_xxAA"), Some("Nordic Semiconductor"));
        assert_eq!(maker_of("LPC1768"), None);
        assert_eq!(maker("Holtek"), "Holtek");
        assert_eq!(
            maker("Allwinner Technology Co., Ltd."),
            "Allwinner Technology"
        );
    }

    #[test]
    fn puts_similar_chips_together() {
        for (chip, expected) in [
            ("nRF52840_xxAA", "nRF52"),
            ("nrf54l15", "nRF54L"),
            ("nRF5340_xxAA_APP", "nRF53"),
            ("STM32F407VG", "STM32F4"),
            ("STM32WBA55CG", "STM32WBA"),
            ("ESP32-C6", "ESP32"),
            ("RP2350A_M33_0", "RP2350"),
            ("GD32F103C8", "GD32F1"),
            ("LPC1768", "LPC17"),
            ("ATSAMD21G18", "ATSAMD21"),
            ("Cortex-M4", "Cortex-M"),
        ] {
            assert_eq!(family(chip), expected);
        }
    }
}
