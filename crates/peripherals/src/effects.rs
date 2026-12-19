//! Registers that change when they are read. The files of manufacturers
//! rarely say it, so the well-known ones are listed here.

/// Peripherals with a data register that is only a value.
const HARMLESS: [&str; 6] = ["RTC", "CRC", "GPIO", "BKP", "TAMP", "DBG"];

/// Registers that deliver received data, and forget it.
const DATA: [&str; 14] = [
    "DR", "DR8", "DR16", "RDR", "RXDR", "FIFO", "FIFOR", "RDATA", "DOUT", "DOUTR", "CDR", "RDWR",
    "RDATAR", // Of Nordic's chips.
    "RXD",
];

pub fn changes_when_read(peripheral: &str, register: &str) -> bool {
    let (peripheral, register) = (peripheral.to_uppercase(), register.to_uppercase());
    // The same peripheral, seen from the secure side.
    let peripheral = peripheral.strip_prefix("SEC_").unwrap_or(&peripheral);
    if HARMLESS.iter().any(|name| peripheral.starts_with(name)) {
        return false;
    }
    let is = |start: &str, names: &[&str]| {
        // Some files repeat the name of the peripheral, as in `USART_DR`.
        let last = register.rsplit('_').next().unwrap_or(&register);
        peripheral.contains(start) && names.contains(&last)
    };
    is("", &DATA)
        // Reading it ends the address phase.
        || is("I2C", &["SR2"])
        // Clears the last error.
        || is("CAN", &["PSR", "ECR"])
        // Takes a message.
        || is("", &["GRXSTSP"])
        // Counters of lost frames start again.
        || is("", &["DMAMFBOCR"])
        || is("SAI", &["ADR", "BDR"])
        || (peripheral.contains("DFSDM")
            && ["RDATAR", "JDATAR"].iter().any(|name| register.contains(name)))
}

/// Pending interrupts of STM32 chips: a one clears the flag.
pub fn writes_ones_to_clear(peripheral: &str, register: &str) -> bool {
    let register = register.rsplit('_').next().unwrap_or(register);
    let name = register.trim_end_matches(|c: char| c.is_ascii_digit());
    peripheral.to_uppercase().contains("EXTI") && ["PR", "RPR", "FPR"].contains(&name)
}

#[cfg(test)]
mod tests {
    use super::changes_when_read;

    #[test]
    fn data_is_not_taken_away() {
        for (peripheral, register) in [
            ("USART1", "DR"),
            ("USART3", "USART_RDR"),
            ("I2C1", "RXDR"),
            ("I2C1", "SR2"),
            ("ADC1", "DR"),
            ("UART0", "RXD"),
            ("FDCAN1", "PSR"),
            ("OTG_FS_GLOBAL", "FS_GRXSTSP"),
        ] {
            assert!(
                changes_when_read(peripheral, register),
                "{peripheral}.{register}"
            );
        }
        for (peripheral, register) in [
            ("RTC", "DR"),
            ("SEC_RTC", "DR"),
            ("CRC", "DR"),
            ("GPIOA", "ODR"),
            ("USART1", "SR"),
            ("TIM1", "CCR1"),
            ("SPI1", "SR2"),
        ] {
            assert!(
                !changes_when_read(peripheral, register),
                "{peripheral}.{register}"
            );
        }
    }
}
