//! A board that begins with only a chip of Nordic. What is not connected is
//! left out, so nothing in it is a guess.

use std::fmt::{self, Write as _};

use serde::{Deserialize, Serialize};

use super::{Draft, check_name, check_title};

/// A chip in one of its packages or sizes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Chip {
    /// As a probe calls it, such as `nRF52832_xxAA`.
    pub name: &'static str,
    /// As Zephyr calls it, such as `nrf52832`.
    pub soc: &'static str,
    /// Its own description in Zephyr, and its option in Kconfig.
    file: &'static str,
    option: &'static str,
    pub flash_kib: u32,
    pub ram_kib: u32,
    /// How many pins the ports P0, P1 and P2 have.
    pins: [u8; 3],
}

const fn chip(
    name: &'static str,
    soc: &'static str,
    file: &'static str,
    option: &'static str,
    memory: (u32, u32),
    pins: [u8; 3],
) -> Chip {
    Chip {
        name,
        soc,
        file,
        option,
        flash_kib: memory.0,
        ram_kib: memory.1,
        pins,
    }
}

#[rustfmt::skip]
pub const CHIPS: [Chip; 15] = [
    chip("nRF51822_xxAA", "nrf51822", "nrf51822_qfaa", "SOC_NRF51822_QFAA", (256, 16), [32, 0, 0]),
    chip("nRF51822_xxAB", "nrf51822", "nrf51822_qfab", "SOC_NRF51822_QFAB", (128, 16), [32, 0, 0]),
    chip("nRF51822_xxAC", "nrf51822", "nrf51822_qfac", "SOC_NRF51822_QFAC", (256, 32), [32, 0, 0]),
    chip("nRF52805_xxAA", "nrf52805", "nrf52805_caaa", "SOC_NRF52805_CAAA", (192, 24), [32, 0, 0]),
    chip("nRF52810_xxAA", "nrf52810", "nrf52810_qfaa", "SOC_NRF52810_QFAA", (192, 24), [32, 0, 0]),
    chip("nRF52811_xxAA", "nrf52811", "nrf52811_qfaa", "SOC_NRF52811_QFAA", (192, 24), [32, 0, 0]),
    chip("nRF52820_xxAA", "nrf52820", "nrf52820_qdaa", "SOC_NRF52820_QDAA", (256, 32), [32, 0, 0]),
    chip("nRF52832_xxAA", "nrf52832", "nrf52832_qfaa", "SOC_NRF52832_QFAA", (512, 64), [32, 0, 0]),
    chip("nRF52832_CIAA", "nrf52832", "nrf52832_ciaa", "SOC_NRF52832_CIAA", (512, 64), [32, 0, 0]),
    chip("nRF52832_xxAB", "nrf52832", "nrf52832_qfab", "SOC_NRF52832_QFAB", (256, 32), [32, 0, 0]),
    chip("nRF52833_xxAA", "nrf52833", "nrf52833_qiaa", "SOC_NRF52833_QIAA", (512, 128), [32, 10, 0]),
    chip("nRF52840_xxAA", "nrf52840", "nrf52840_qiaa", "SOC_NRF52840_QIAA", (1024, 256), [32, 16, 0]),
    chip("nRF54L05", "nrf54l05", "nrf54l05_cpuapp", "SOC_NRF54L05_CPUAPP", (500, 96), [7, 17, 11]),
    chip("nRF54L10", "nrf54l10", "nrf54l10_cpuapp", "SOC_NRF54L10_CPUAPP", (1012, 192), [7, 17, 11]),
    chip("nRF54L15", "nrf54l15", "nrf54l15_cpuapp", "SOC_NRF54L15_CPUAPP", (1524, 256), [7, 17, 11]),
];

impl Chip {
    /// By any of its names, also without the package.
    pub fn find(name: &str) -> Option<&'static Self> {
        let wanted = name.to_ascii_lowercase();
        // A probe names the core too.
        let wanted = wanted.trim_end_matches("_m33");
        let mut chips = CHIPS.iter();
        let exact = chips.find(|chip| chip.name.eq_ignore_ascii_case(wanted));
        exact.or_else(|| CHIPS.iter().find(|chip| chip.soc == wanted))
    }

    /// The newer family has other memory and another way to its pins.
    fn is_54l(&self) -> bool {
        self.soc.starts_with("nrf54l")
    }

    fn is_51(&self) -> bool {
        self.soc.starts_with("nrf51")
    }

    /// Only the memory of this size can be erased at once, in KiB.
    fn page_kib(&self) -> u32 {
        if self.is_51() { 1 } else { 4 }
    }

    fn check(&self, pin: Pin, what: &str) -> Result<(), String> {
        let count = self.pins.get(usize::from(pin.port)).copied().unwrap_or(0);
        if pin.number < count {
            return Ok(());
        }
        Err(format!("{} has no pin {pin} for the {what}.", self.name))
    }
}

/// Written as `P0.13`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pin {
    port: u8,
    number: u8,
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P{}.{:02}", self.port, self.number)
    }
}

impl From<Pin> for String {
    fn from(pin: Pin) -> Self {
        pin.to_string()
    }
}

impl TryFrom<String> for Pin {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl std::str::FromStr for Pin {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let short = text.trim().trim_start_matches(['P', 'p']);
        let pin = short.split_once('.').and_then(|(port, number)| {
            let is_number = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
            (is_number(port) && is_number(number)).then_some(())?;
            Some(Self {
                port: port.parse().ok()?,
                number: number.parse().ok()?,
            })
        });
        pin.ok_or_else(|| format!("Write the pin {text} with its port, such as P0.13."))
    }
}

/// What is connected to the chip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wiring {
    /// The serial port for messages. Without it there is no console.
    pub console_tx: Option<Pin>,
    pub console_rx: Option<Pin>,
    pub led: Option<Pin>,
    /// The light shines if its pin is high.
    pub led_is_high: bool,
    /// Connects its pin to ground.
    pub button: Option<Pin>,
    /// A crystal with 32.768 kHz, for exact time while the chip sleeps.
    pub crystal: bool,
    /// The coil for the DC/DC converter. Without the coil the chip does not
    /// start with it.
    pub converter: bool,
    /// Divide the flash for `MCUboot` and two versions of the program.
    pub bootloader: bool,
}

impl Wiring {
    fn check(&self, chip: &Chip) -> Result<(), String> {
        let pins = [
            (self.console_tx, "output of the serial port"),
            (self.console_rx, "input of the serial port"),
            (self.led, "light"),
            (self.button, "button"),
        ];
        let used: Vec<_> = pins
            .iter()
            .filter_map(|(pin, what)| Some(((*pin)?, *what)))
            .collect();
        for (index, (pin, what)) in used.iter().enumerate() {
            chip.check(*pin, what)?;
            if let Some((_, other)) = used[..index].iter().find(|(one, _)| one == pin) {
                return Err(format!("{pin} is both the {other} and the {what}."));
            }
            if self.crystal && self.is_for_crystal(chip, *pin) {
                return Err(format!(
                    "{pin} belongs to the crystal of 32 kHz, so it cannot be the {what}."
                ));
            }
        }
        if self.console_rx.is_some() && self.console_tx.is_none() {
            return Err("The serial port also needs a pin for its output.".into());
        }
        if chip.is_54l() {
            let ports = [self.console_tx, self.console_rx];
            if ports.into_iter().flatten().any(|pin| pin.port != 1) {
                return Err(format!(
                    "The console of an {} uses UART20, which only reaches the pins of port P1.",
                    chip.name
                ));
            }
            if self.button.is_some_and(|pin| pin.port == 2) {
                return Err(format!(
                    "Port P2 of an {} cannot tell that a button was pressed. Use P0 or P1.",
                    chip.name
                ));
            }
        }
        if self.converter && chip.is_51() {
            return Err("Leave out the converter: Zephyr does not use that of an nRF51.".into());
        }
        Ok(())
    }

    fn is_for_crystal(&self, chip: &Chip, pin: Pin) -> bool {
        let (port, numbers) = match (chip.is_54l(), chip.is_51()) {
            (true, _) => (1, [0, 1]),
            (_, true) => (0, [26, 27]),
            _ => (0, [0, 1]),
        };
        pin.port == port && numbers.contains(&pin.number)
    }
}

/// Where the parts of the flash begin, and how long they are, in KiB.
pub(super) fn partitions(
    chip: &Chip,
    has_bootloader: bool,
) -> Vec<(&'static str, &'static str, u32, u32)> {
    let page = chip.page_kib();
    let storage = match chip.flash_kib {
        0..=256 => 8,
        _ => 32,
    };
    let end = (chip.flash_kib - storage) / page * page;
    let mut parts = Vec::new();
    if has_bootloader {
        // What the boards of Nordic keep for it.
        let boot = if chip.is_54l() { 64 } else { 48 };
        let slot = (end - boot) / 2 / page * page;
        parts.push(("boot_partition", "mcuboot", 0, boot));
        parts.push(("slot0_partition", "image-0", boot, slot));
        parts.push(("slot1_partition", "image-1", boot + slot, slot));
    } else {
        parts.push(("slot0_partition", "image-0", 0, end));
    }
    parts.push(("storage_partition", "storage", end, storage));
    parts
}

fn pin_group(name: &str, pins: &[(&str, Pin, bool)]) -> String {
    let mut text = String::new();
    for (state, sleeps) in [("default", false), ("sleep", true)] {
        let _ = writeln!(text, "\t{name}_{state}: {name}_{state} {{");
        for (index, (function, pin, pulls)) in pins.iter().enumerate() {
            let _ = writeln!(text, "\t\tgroup{} {{", index + 1);
            let (port, number) = (pin.port, pin.number);
            let _ = writeln!(
                text,
                "\t\t\tpsels = <NRF_PSEL({function}, {port}, {number})>;"
            );
            if *pulls && !sleeps {
                text += "\t\t\tbias-pull-up;\n";
            }
            if sleeps {
                text += "\t\t\tlow-power-enable;\n";
            }
            text += "\t\t};\n";
        }
        text += "\t};\n";
        if !sleeps {
            text.push('\n');
        }
    }
    text
}

fn gpio(pin: Pin, flags: &str) -> String {
    format!("<&gpio{} {} {flags}>", pin.port, pin.number)
}

fn switched_on(labels: &[String]) -> String {
    let blocks = labels
        .iter()
        .map(|label| format!("\n&{label} {{\n\tstatus = \"okay\";\n}};\n"));
    blocks.collect()
}

struct Source<'a> {
    chip: &'a Chip,
    wiring: &'a Wiring,
    name: &'a str,
    title: &'a str,
    /// Zephyr before 4.4 describes the parts of the flash in another way.
    is_mapped: bool,
}

impl Source<'_> {
    fn console(&self) -> &'static str {
        if self.chip.is_54l() {
            "uart20"
        } else {
            "uart0"
        }
    }

    /// The device that gives up the pins for NFC, if something else uses them.
    fn antenna(&self) -> Option<&'static str> {
        let (node, port, numbers) = match self.chip.soc {
            "nrf52832" | "nrf52833" | "nrf52840" => ("uicr", 0, [9, 10]),
            _ if self.chip.is_54l() => ("nfct", 1, [2, 3]),
            _ => return None,
        };
        let is_one = |pin: Pin| pin.port == port && numbers.contains(&pin.number);
        let wiring = self.wiring;
        let used = [
            wiring.console_tx,
            wiring.console_rx,
            wiring.led,
            wiring.button,
        ];
        used.into_iter().flatten().any(is_one).then_some(node)
    }

    fn root(&self) -> String {
        let (chip, wiring) = (self.chip, self.wiring);
        let (sram, flash) = match chip.is_54l() {
            true => ("cpuapp_sram", "cpuapp_rram"),
            false => ("sram0", "flash0"),
        };
        let mut text = format!(
            "\n/ {{\n\tmodel = \"{}\";\n\tcompatible = \"custom,{}\";\n\n\tchosen {{\n",
            self.title,
            self.name.replace('_', "-")
        );
        if wiring.console_tx.is_some() {
            let console = self.console();
            for use_ in ["console", "shell-uart"] {
                let _ = writeln!(text, "\t\tzephyr,{use_} = &{console};");
            }
        }
        if chip.is_54l() {
            text += "\t\tzephyr,flash-controller = &rram_controller;\n";
        }
        let _ = writeln!(text, "\t\tzephyr,sram = &{sram};");
        let _ = writeln!(text, "\t\tzephyr,flash = &{flash};");
        text += "\t\tzephyr,code-partition = &slot0_partition;\n\t};\n";
        let mut aliases = Vec::new();
        if let Some(pin) = wiring.led {
            let flags = if wiring.led_is_high { "HIGH" } else { "LOW" };
            let gpios = gpio(pin, &format!("GPIO_ACTIVE_{flags}"));
            let _ = write!(
                text,
                "\n\tleds {{\n\t\tcompatible = \"gpio-leds\";\n\n\t\tled0: led_0 {{\n\t\t\tgpios = {gpios};\n\t\t\tlabel = \"Light\";\n\t\t}};\n\t}};\n"
            );
            aliases.push("led0 = &led0;");
        }
        if let Some(pin) = wiring.button {
            let gpios = gpio(pin, "(GPIO_PULL_UP | GPIO_ACTIVE_LOW)");
            let _ = write!(
                text,
                "\n\tbuttons {{\n\t\tcompatible = \"gpio-keys\";\n\n\t\tbutton0: button_0 {{\n\t\t\tgpios = {gpios};\n\t\t\tlabel = \"Button\";\n\t\t\tzephyr,code = <INPUT_KEY_0>;\n\t\t}};\n\t}};\n"
            );
            aliases.push("sw0 = &button0;");
        }
        if !aliases.is_empty() {
            text += "\n\taliases {\n";
            for alias in aliases {
                let _ = writeln!(text, "\t\t{alias}");
            }
            text += "\t};\n";
        }
        text + "};\n"
    }

    fn devices(&self) -> String {
        let (chip, wiring) = (self.chip, self.wiring);
        let mut on: Vec<String> = Vec::new();
        for (port, _) in chip
            .pins
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
        {
            on.push(format!("gpio{port}"));
        }
        if chip.is_54l() {
            let more = [
                "cpuapp_sram",
                "gpiote20",
                "gpiote30",
                "regulators",
                "clock",
                "xo",
                "radio",
                "temp",
            ];
            on.extend(more.map(Into::into));
        } else {
            on.push("gpiote".into());
        }
        let mut text = switched_on(&on);
        if wiring.console_tx.is_some() {
            let console = self.console();
            let _ = write!(
                text,
                "\n&{console} {{\n\tstatus = \"okay\";\n\tcurrent-speed = <115200>;\n\tpinctrl-0 = <&{console}_default>;\n\tpinctrl-1 = <&{console}_sleep>;\n\tpinctrl-names = \"default\", \"sleep\";\n"
            );
            if wiring.console_rx.is_none() {
                text += "\tdisable-rx;\n";
            }
            text += "};\n";
        }
        if chip.is_54l() {
            text += "\n&grtc {\n\towned-channels = <0 1 2 3 4 5 6 7 8 9 10 11>;\n\t/* The radio needs channels that nothing can delay. */\n\tchild-owned-channels = <3 4 7 8 9 10 11>;\n\tstatus = \"okay\";\n};\n";
            text += "\n/* Take the capacitance from the data sheet of your crystal. */\n&hfxo {\n\tload-capacitors = \"internal\";\n\tload-capacitance-femtofarad = <15000>;\n};\n";
        }
        if wiring.crystal {
            if chip.is_54l() {
                text += "\n&lfxo {\n\tload-capacitors = \"internal\";\n\tload-capacitance-femtofarad = <17000>;\n};\n";
            }
            text += &switched_on(&["lfclk".into()]);
        } else {
            let accuracy = if chip.soc.starts_with("nrf52") {
                500
            } else {
                250
            };
            let _ = write!(
                text,
                "\n/* There is no crystal of 32 kHz. */\n&lfclk {{\n\tk32src = \"rc\";\n\tk32src-accuracy-ppm = <{accuracy}>;\n\tstatus = \"okay\";\n}};\n"
            );
        }
        if let Some(node) = self.antenna() {
            let _ = write!(
                text,
                "\n/* The pins of the antenna for NFC are used in another way. */\n&{node} {{\n\tnfct-pins-as-gpios;\n}};\n"
            );
        }
        if wiring.converter {
            let node = match chip.soc {
                "nrf52820" | "nrf52833" | "nrf52840" => "reg1",
                _ if chip.is_54l() => "vregmain",
                _ => "reg",
            };
            let on = if chip.is_54l() {
                "\tstatus = \"okay\";\n"
            } else {
                ""
            };
            let _ = write!(
                text,
                "\n&{node} {{\n{on}\tregulator-initial-mode = <NRF5X_REG_MODE_DCDC>;\n}};\n"
            );
        }
        text
    }

    fn flash(&self) -> String {
        let node = if self.chip.is_54l() {
            "cpuapp_rram"
        } else {
            "flash0"
        };
        let mut text = format!("\n&{node} {{\n\tpartitions {{\n");
        text += match self.is_mapped {
            true => "\t\tranges;\n",
            false => "\t\tcompatible = \"fixed-partitions\";\n",
        };
        text += "\t\t#address-cells = <1>;\n\t\t#size-cells = <1>;\n";
        for (label, name, start, size) in partitions(self.chip, self.wiring.bootloader) {
            let (start, size) = (start * 1024, size * 1024);
            let _ = write!(text, "\n\t\t{label}: partition@{start:x} {{\n");
            if self.is_mapped {
                text += "\t\t\tcompatible = \"zephyr,mapped-partition\";\n";
            }
            let _ = write!(
                text,
                "\t\t\tlabel = \"{name}\";\n\t\t\treg = <{start:#x} {size:#x}>;\n\t\t}};\n"
            );
        }
        text + "\t};\n};\n"
    }

    fn tree(&self) -> String {
        let mut text = format!("/dts-v1/;\n#include <nordic/{}.dtsi>\n", self.chip.file);
        text += "#include <zephyr/dt-bindings/gpio/gpio.h>\n";
        if self.wiring.button.is_some() {
            text += "#include <zephyr/dt-bindings/input/input-event-codes.h>\n";
        }
        if self.wiring.console_tx.is_some() {
            let _ = writeln!(text, "#include \"{}-pinctrl.dtsi\"", self.name);
        }
        text + &self.root() + &self.devices() + &self.flash()
    }

    fn options(&self) -> String {
        let mut text = String::from("CONFIG_GPIO=y\n");
        if !self.chip.is_51() && !["nrf52805"].contains(&self.chip.soc) {
            text += "CONFIG_ARM_MPU=y\n";
        }
        if self.wiring.console_tx.is_some() {
            text += "CONFIG_SERIAL=y\nCONFIG_CONSOLE=y\nCONFIG_UART_CONSOLE=y\n";
        }
        if !self.wiring.bootloader {
            text += "\n# The program must not grow into the stored settings.\nCONFIG_USE_DT_CODE_PARTITION=y\n";
        }
        text
    }

    fn pins(&self) -> Option<String> {
        let tx = self.wiring.console_tx?;
        let mut pins = vec![("UART_TX", tx, false)];
        pins.extend(self.wiring.console_rx.map(|pin| ("UART_RX", pin, true)));
        let group = pin_group(self.console(), &pins);
        Some(format!("&pinctrl {{\n{group}}};\n"))
    }
}

/// `is_mapped` tells how the installed Zephyr describes the parts of the flash.
pub fn from_chip(
    chip: &Chip,
    wiring: &Wiring,
    name: &str,
    title: &str,
    is_mapped: bool,
) -> Result<Draft, String> {
    check_name(name)?;
    check_title(title)?;
    wiring.check(chip)?;
    let source = Source {
        chip,
        wiring,
        name,
        title,
        is_mapped,
    };
    let core = if chip.is_54l() { "/cpuapp" } else { "" };
    let id = format!("{name}/{}{core}", chip.soc);
    let file = id.replace('/', "_");
    let upper = name.to_uppercase();
    let device = if chip.is_54l() {
        "nRF54L15_M33".to_owned()
    } else {
        let short = chip.name.split('_').next().unwrap_or_default();
        let kind = chip.name.rsplit('_').next().unwrap_or_default();
        let kind = if kind == "CIAA" { "xxAA" } else { kind };
        format!("{short}_{kind}")
    };
    let mut files = vec![
        (
            "board.yml".into(),
            format!(
                "board:\n  name: {name}\n  full_name: \"{title}\"\n  socs:\n    - name: {}\n",
                chip.soc
            ),
        ),
        (
            format!("Kconfig.{name}"),
            format!("config BOARD_{upper}\n\tselect {}\n", chip.option),
        ),
        (
            "board.cmake".into(),
            format!(
                "board_runner_args(jlink \"--device={device}\" \"--speed=4000\")\ninclude(${{ZEPHYR_BASE}}/boards/common/jlink.board.cmake)\n"
            ),
        ),
        (
            // Nordic puts several devices at one address.
            "pre_dt_board.cmake".into(),
            "list(APPEND EXTRA_DTC_FLAGS \"-Wno-unique_unit_address_if_enabled\")\n".into(),
        ),
        (format!("{file}.dts"), source.tree()),
        (format!("{file}_defconfig"), source.options()),
        (
            format!("{file}.yaml"),
            format!(
                "identifier: {id}\nname: \"{title}\"\ntype: mcu\narch: arm\ntoolchain:\n  - zephyr\n  - gnuarmemb\nram: {}\nflash: {}\n",
                chip.ram_kib, chip.flash_kib
            ),
        ),
    ];
    files.extend(
        source
            .pins()
            .map(|text| (format!("{name}-pinctrl.dtsi"), text)),
    );
    let files = files.into_iter();
    Ok(Draft {
        name: name.into(),
        id,
        files: files
            .map(|(name, text)| (name.into(), text.into_bytes()))
            .collect(),
    })
}
