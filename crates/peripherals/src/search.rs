//! Finds registers by a part of their name, and by how C code names them.

use crate::{Device, Field, Peripheral, Register};

/// What a piece of code such as `TIM2->CR1` or `TIM_CR1_CEN` means.
#[derive(Clone, Debug, PartialEq)]
pub struct Meaning<'a> {
    pub peripheral: &'a Peripheral,
    pub register: &'a Register,
    pub field: Option<&'a Field>,
    /// The code names this very peripheral, and not a kind of them.
    pub exact: bool,
}

/// What vendors add to the name of a field.
const ENDINGS: [&str; 5] = ["_Msk", "_Pos", "_MASK", "_SHIFT", "_Position"];

impl Device {
    /// Registers with this text in their name or description, the best first.
    /// `TIM2.CR` looks only in TIM2, and `TIM2` gives all that it has.
    pub fn find(&self, text: &str) -> Vec<(&Peripheral, &Register)> {
        let text = text.trim().replace("->", ".").to_lowercase();
        let (inside, part) = match text.split_once('.') {
            Some((peripheral, register)) => (Some(peripheral), register),
            None => (None, text.as_str()),
        };
        if part.is_empty() && inside.is_none_or(str::is_empty) {
            return Vec::new();
        }
        let mut found = Vec::new();
        for peripheral in &self.peripherals {
            let name = peripheral.name.to_lowercase();
            let short = plain(&peripheral.name).to_lowercase();
            let is_inside = |inside| name.starts_with(inside) || short.starts_with(inside);
            let is_wanted = inside.is_none() && (name == part || short == part);
            if inside.is_some_and(|inside| !is_inside(inside)) {
                continue;
            }
            for register in &peripheral.registers {
                let name = register.name.to_lowercase();
                let in_code = peripheral.name_in_code(register).to_lowercase();
                let rank = if name == part || in_code == part {
                    0
                } else if name.starts_with(part) || in_code.starts_with(part) || is_wanted {
                    1
                } else if name.contains(part) {
                    2
                } else if inside.is_none() && register.description.to_lowercase().contains(part) {
                    3
                } else {
                    continue;
                };
                found.push((rank, peripheral, register));
            }
        }
        // Stable, so that the peripherals stay in their order.
        found.sort_by_key(|(rank, ..)| *rank);
        found.into_iter().map(|(_, p, r)| (p, r)).collect()
    }

    /// Understands `TIM2->CR1`, `NRF_TIMER1->CC[0]` and names of bits such as `TIM_CR1_CEN_Msk`.
    pub fn explain(&self, code: &str) -> Option<Meaning<'_>> {
        let code = code.trim();
        if let Some((base, register)) = code.split_once("->").or_else(|| code.split_once('.')) {
            // Nordic writes NRF_P0 for P0.
            let base = base.strip_prefix("NRF_").unwrap_or(base);
            let peripheral = self.named_in_code(base)?;
            // `CC[0]` is described as CC0, and `CH[1].EEP` as CH1_EEP.
            let register = register.replace("].", "_").replace(['[', ']'], "");
            let one = peripheral.register(&register).ok();
            // Of `CC[i]`, only `CC` is known here.
            let first = || peripheral.register(&format!("{register}0")).ok();
            return Some(Meaning {
                peripheral,
                exact: one.is_some(),
                register: one.or_else(first)?,
                field: None,
            });
        }
        let ending = ENDINGS.iter().find_map(|ending| code.strip_suffix(ending));
        self.bits(ending.unwrap_or(code))
    }

    /// The code for an nRF54L writes `TIMER20` for `GLOBAL_TIMER20_S`, which is
    /// also there as `GLOBAL_TIMER20_NS` for the part that is not secure.
    fn named_in_code(&self, base: &str) -> Option<&Peripheral> {
        if let Ok(peripheral) = self.peripheral(base) {
            return Some(peripheral);
        }
        let is_open = |name: &str| name.ends_with("_NS");
        let same = |one: &&Peripheral| plain(&one.name) == plain(base);
        let mut all = self.peripherals.iter().filter(same);
        let first = all.clone().next()?;
        all.find(|one| is_open(&one.name) == is_open(base))
            .or(Some(first))
    }

    /// `RCC_CFGR_SW_PLL`: a peripheral or its kind, a register and a field.
    fn bits(&self, code: &str) -> Option<Meaning<'_>> {
        let mut best: Option<Meaning> = None;
        for peripheral in &self.peripherals {
            let exact = after(code, &peripheral.name);
            let Some(rest) = exact.or_else(|| after(code, kind(plain(&peripheral.name)))) else {
                continue;
            };
            let registers = peripheral.registers.iter();
            for register in registers.filter(|register| !register.name.is_empty()) {
                let name = peripheral.name_in_code(register);
                let field = match after(rest, name) {
                    Some(rest) => {
                        let fields = register.fields.iter();
                        let fields = fields.filter(|field| {
                            rest == field.name || after(rest, &field.name).is_some()
                        });
                        // CEN must not win over CENTER.
                        match fields.max_by_key(|field| field.name.len()) {
                            Some(field) => Some(field),
                            None => continue,
                        }
                    }
                    None if rest == name => None,
                    None => continue,
                };
                let length = |meaning: &Meaning| {
                    let field = meaning.field.map_or(0, |field| field.name.len());
                    (meaning.exact, meaning.register.name.len() + field)
                };
                let meaning = Meaning {
                    peripheral,
                    register,
                    field,
                    exact: exact.is_some(),
                };
                if best
                    .as_ref()
                    .is_none_or(|best| length(&meaning) > length(best))
                {
                    best = Some(meaning);
                }
            }
        }
        best
    }
}

/// What follows `name_`.
fn after<'a>(code: &'a str, name: &str) -> Option<&'a str> {
    let rest = code.strip_prefix(name)?.strip_prefix('_')?;
    (!name.is_empty() && !rest.is_empty()).then_some(rest)
}

/// Without what the descriptions of newer Nordic chips add to a name.
fn plain(name: &str) -> &str {
    let name = name.strip_prefix("GLOBAL_").unwrap_or(name);
    let short = name.strip_suffix("_NS").or_else(|| name.strip_suffix("_S"));
    short.unwrap_or(name)
}

/// `TIM` for TIM2, `GPIO` for GPIOA.
fn kind(name: &str) -> &str {
    let short = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if short.len() == name.len() && name.starts_with("GPIO") {
        return "GPIO";
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Device {
        let field = |name: &str, offset| Field {
            name: name.into(),
            offset,
            width: 1,
            ..Field::default()
        };
        let register = |name: &str, description: &str, fields: &[&str]| Register {
            name: name.into(),
            description: description.into(),
            fields: (0..)
                .zip(fields)
                .map(|(at, name)| field(name, at))
                .collect(),
            ..Register::default()
        };
        let peripheral = |name: &str, registers: Vec<Register>| Peripheral {
            name: name.into(),
            registers,
            ..Peripheral::default()
        };
        let timer = |name, fields: &[&str]| {
            peripheral(
                name,
                vec![
                    register("CR1", "control register 1", fields),
                    register("CR10", "", &["CEN"]),
                ],
            )
        };
        Device {
            name: "TEST".into(),
            peripherals: vec![
                peripheral(
                    "GPIOA",
                    vec![register("ODR", "output data register", &["ODR5"])],
                ),
                peripheral("RCC", vec![register("CFGR", "clocks", &["SW", "SWS"])]),
                timer("TIM1", &["CEN"]),
                timer("TIM2", &["CEN", "CENTER"]),
            ],
        }
    }

    #[test]
    fn code_leads_to_the_register_and_field() {
        let device = device();
        let meaning = |code: &str| {
            let found = device.explain(code)?;
            let field = found.field.map_or("", |field| &field.name);
            let path = format!("{}.{}", found.peripheral.name, found.register.name);
            Some((path, field.to_owned(), found.exact))
        };
        for (code, path, field, exact) in [
            ("TIM2->CR1", "TIM2.CR1", "", true),
            ("GPIOA->ODR", "GPIOA.ODR", "", true),
            ("NRF_TIM1->CR10", "TIM1.CR10", "", true),
            ("TIM_CR1_CEN", "TIM1.CR1", "CEN", false),
            ("TIM_CR1_CENTER_Pos", "TIM2.CR1", "CENTER", false),
            ("GPIO_ODR_ODR5_Msk", "GPIOA.ODR", "ODR5", false),
            ("RCC_CFGR_SWS_PLL", "RCC.CFGR", "SWS", true),
            ("RCC_CFGR", "RCC.CFGR", "", true),
        ] {
            let expected = (path.to_owned(), field.to_owned(), exact);
            assert_eq!(meaning(code), Some(expected), "{code}");
        }
        for code in [
            "TIM2",
            "TIM_CR1_FOO",
            "motor->CR1",
            "RCC_",
            "",
            "_",
            "count",
        ] {
            assert_eq!(meaning(code), None, "{code}");
        }
    }

    #[test]
    fn code_leads_to_one_of_several_equal_registers() {
        let mut device = device();
        for name in ["CC0", "CC1", "CH1_EEP"] {
            let register = Register {
                name: name.into(),
                ..Register::default()
            };
            device.peripherals[2].registers.push(register);
        }
        let name = |code: &str| Some(device.explain(code)?.register.name.as_str());
        assert_eq!(name("NRF_TIM1->CC[1]"), Some("CC1"));
        assert_eq!(name("TIM1->CH[1].EEP"), Some("CH1_EEP"));
        assert_eq!(name("TIM1->CC[7]"), None);
        let one_of_them = device.explain("NRF_TIM1->CC").unwrap();
        assert_eq!(
            (&*one_of_them.register.name, one_of_them.exact),
            ("CC0", false)
        );
    }

    #[test]
    fn code_names_the_registers_of_an_stm32c5_shorter() {
        let mut device = device();
        for peripheral in &mut device.peripherals {
            let kind = kind(&peripheral.name).to_owned();
            for register in &mut peripheral.registers {
                register.name = format!("{kind}_{}", register.name);
            }
        }
        let name = |code: &str| {
            let found = device.explain(code)?;
            let field = found.field.map_or("", |field| &field.name);
            Some((found.register.name.as_str(), field))
        };
        assert_eq!(name("TIM2->CR1"), Some(("TIM_CR1", "")));
        assert_eq!(name("GPIOA->ODR"), Some(("GPIO_ODR", "")));
        assert_eq!(name("TIM_CR1_CEN_Msk"), Some(("TIM_CR1", "CEN")));
        assert_eq!(name("RCC_CFGR"), Some(("RCC_CFGR", "")));
        assert_eq!(name("TIM2->CR2"), None);
        let tim2 = device.peripheral("TIM2").unwrap();
        assert_eq!(tim2.register("cr1").unwrap().name, "TIM_CR1");
        assert_eq!(tim2.register("TIM_CR1").unwrap().name, "TIM_CR1");
        assert_eq!(device.find("tim2.cr1")[0].1.name, "TIM_CR1");
    }

    #[test]
    fn finds_registers_by_name_before_descriptions() {
        let device = device();
        let names = |text: &str| {
            let found = device.find(text).into_iter();
            let names = found.map(|(p, r)| format!("{}.{}", p.name, r.name));
            names.collect::<Vec<_>>()
        };
        let all = ["TIM1.CR1", "TIM2.CR1", "TIM1.CR10", "TIM2.CR10"];
        assert_eq!(names("cr1"), all);
        assert_eq!(names("tim2.cr1"), ["TIM2.CR1", "TIM2.CR10"]);
        assert_eq!(names("GPIOA->"), ["GPIOA.ODR"]);
        assert_eq!(names("output"), ["GPIOA.ODR"]);
        assert_eq!(names("tim2"), ["TIM2.CR1", "TIM2.CR10"]);
        assert!(names("").is_empty() && names(".").is_empty());
    }

    #[test]
    fn finds_the_registers_of_newer_nordic_chips() {
        let mut device = device();
        let mut timer = device.peripherals[2].clone();
        device.peripherals.clear();
        for name in ["GLOBAL_TIMER20_NS", "GLOBAL_TIMER20_S"] {
            timer.name = name.into();
            device.peripherals.push(timer.clone());
        }
        let name = |code: &str| Some(device.explain(code)?.peripheral.name.as_str());
        assert_eq!(name("NRF_TIMER20->CR1"), Some("GLOBAL_TIMER20_S"));
        assert_eq!(name("NRF_TIMER20_NS->CR1"), Some("GLOBAL_TIMER20_NS"));
        assert_eq!(name("NRF_TIMER2->CR1"), None);
        assert!(name("TIMER_CR1_CEN_Msk").is_some());
        assert_eq!(device.find("timer20.cr1").len(), 4);
    }
}
