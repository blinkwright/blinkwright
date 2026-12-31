# STM32 and ST-LINK

For `crates/probe-stlink`, option bytes, and everything that debugs an STM32.

## Chips that sleep

- The emulator hides what only real chips do. An STM32F4 switches its bus off while it sleeps, and then every read returns old bytes without an error. See `crates/probe/src/sleep.rs`.
- Even with its bus kept on, about 3 of 10000 words read while an STM32F4 fell asleep or woke up were zero. Only `DBG_SLEEP` prevents that. A check of memory needs thousands of reads to find such errors.
- The option registers of an STM32F4 read as zeros or as the word before while its bus is off, also after a reset by the watchdog, which cancels a halt too. Written back, zeros mean read protection. Read them only through `crates/probe/src/option_bytes.rs`, and let ST's program write them.
- In an STM32F7 also the registers of the core are lost while it sleeps, so not even a halt arrives. A single access from the computer nearly never meets it awake. `BusClock::wake` lets the probe repeat it a few hundred times, and trusts only a word that differs from the one before. As long as the chip is not known, as in `find-target`, `read_awake` only reads in the same way.
- An STM32C5 answers with zeros while its program sleeps, and a program can crash while it is read. `DBG_SLEEP` alone does not help, although the reference manual says so. The clock of LPDMA1 does. A Cortex-M33 has no addresses for single bits, so the core is halted once to switch it on.
- The STM32F0 keeps its bus on while it sleeps. Other families were not tried.

## Stop and Standby

- In Stop, the bits of `DBGMCU_CR` keep the connection, but not the memory. On an STM32F401 with an ST-LINK, RAM, flash and all peripherals read as zero without an error, whatever clocks of AHB1 are on, and writes are lost. On an STM32F446 with a J-Link, the first 16 KB of the RAM are right, and everything else repeats the last word that was on the bus. A test with a few variables looks right there, because they lie at the beginning. The registers of the core are always right. So `Core::fetch` in `crates/engine/src/core.rs` asks `dbgmcu::rest` whether the chip was awake. Read the memory of a program that may run only with `fetch`, and write it with `store`. What is read within `glance` is not certain before `first_slept` was asked.
- What looks like a clock that is off can be such a zero. `BusClock::keep` once halted the core to switch it on, and each halt ends the `WFI`: it woke the program every 20 ms.
- Take the bits back last. Without them the chip does not answer in Stop, so its breakpoints would stay, and the program would stand still at the first one. See `Probe::clear_at_end`.
- In Standby with `DBG_STANDBY`, the chip holds its core in reset: `S_RESET_ST` of DHCSR is set again after each read, no halt arrives, and a reset over `AIRCR` does nothing. Only the reset pin ends it.
- On the small families, `DBGMCU_CR` ignores everything until its clock in the RCC is on, and a reset switches that off again. The register with this clock also has clocks of the program, so it is changed only while the core is halted.
- Without a debugger, an STM32F401 whose program sleeps for long does not answer either, not even in Sleep. After a session its registers can all read as zero, also `CPUID`.

## Other traps of the chips

- The first Cortex-M7 (r0p1, as in an STM32F746) enters an interrupt that was already waiting when it halted, even with `C_MASKINTS`, PRIMASK or the interrupt switched off. `step` in `crates/probe/src/cortex_m.rs` lets it end and steps again.
- While a program reads a slow external memory all the time, an STM32F7 lets no access of an ST-LINK through above 950 kHz. The driver slows down by itself.
- ST's description of the STM32C5 names registers with their peripheral, such as `TIM_CR1`, and its headers without, as `CR1`. See `name_in_code` in `crates/peripherals/src/lib.rs`.

## Option bytes and STM32CubeProgrammer

- STM32CubeProgrammer ends without an error if `-ob` names an option that it does not know, and has one name for each write-protected sector, such as `WRP3`. See `names_for_st` in `crates/engine/src/option_plan.rs`. In its files, the STM32F1 has other widths for reading than for writing.
- STM32CubeProgrammer clears the breakpoints in the chip when it changes option bytes. What gives the probe to a program of a manufacturer calls `forget_points` of `crates/engine/src/session.rs`, and then sets them again. QEMU keeps them, so only a board shows it.
- In ST's files, newer families have a list of option bytes for each variant of the chip, some conditions name an address inside of a word, and the STM32G0B1 has two names mixed up. The test `no_file_of_st_offers_what_is_for_ever` looks at each variant as a new chip: run it with `--nocapture` after each new version of STM32CubeProgrammer.
- STM32CubeProgrammer with `mode=HOTPLUG` shows zeros as option bytes, without an error, if an STM32C5 sleeps. Before a change, connect with `mode=NORMAL`, as `crates/probe-stlink/src/programmer.rs` does.
- STM32CubeProgrammer 2.14 and 2.24 list one probe with the serial number of the other if an ST-LINK/V2-1 and an STLINK-V3 are connected to a Mac. `sn=` then reaches the wrong board. `check_probe` in `crates/probe-stlink/src/programmer.rs` refuses to write.

## The ST-LINK

- An ST-LINK takes no command while an answer is left in it, and no answer arrives after a stall until `clear_halt`. But `clear_halt` without a stall loses the next answer. See `crates/probe-stlink/src/usb.rs`.
- An ST-LINK that is shared through ST's server keeps a session for each program. Without its own `ENTER`, a program gets 0x30 for each access, and without `EXIT` its session stays also after it ended. An ST-LINK/V2-1 has ten, answers 0x31 to the next, and only pulling the cable helps. So end programs that share a probe in order, also in tests. ST's server leaves old bytes behind the serial number. See `crates/probe-stlink/src/shared.rs`.
- The ST-LINK/V2-ISOL has GND only on pins 12, 18 and 20. On pin 4, which is GND on an ST-LINK/V2, it measured between 0.2 and 3.2 V, and the chip answered now and then.
