//! Espressif's OpenOCD with Spike, the simulator of a RISC-V core by its
//! inventors. Everything except the flash is as with a board.
//!
//! `BLINKWRIGHT_SPIKE=/path/to/spike cargo test -p probe-esp`

use std::{env, net::TcpListener, path::Path, thread, time::Duration};

use probe::{Access, Architecture, Halt, Probe, Watchpoint, esp::Family, process::Process};
use probe_esp::Esp;

const CODE: u32 = 0x8000_0100;
const DATA: u32 = 0x8000_0200;
/// Counts in `t0` and writes it to the address in `a1`, for ever.
const LOOP: [u32; 3] = [0x0012_8293, 0x0055_A023, 0xFF9F_F06F];

fn wait(esp: &mut Esp) -> Halt {
    for _ in 0..100 {
        if let Some(reason) = esp.halted().unwrap() {
            return reason;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("it does not stop");
}

/// Goes on from a breakpoint as the engine does, which runs the instruction
/// there before the breakpoint comes back.
fn go_on_from(esp: &mut Esp, address: u32) {
    esp.clear_breakpoint(address).unwrap();
    esp.step().unwrap();
    esp.set_breakpoint(address).unwrap();
    esp.run().unwrap();
}

#[test]
fn controls_a_simulated_core() {
    let Some(spike) = env::var_os("BLINKWRIGHT_SPIKE") else {
        return;
    };
    let openocd = tools::esp_idf().and_then(|idf| idf.program("openocd"));
    let openocd = openocd.expect("OpenOCD of ESP-IDF");
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let port = port.unwrap().port();
    let arguments = [
        "--isa=rv32imac".to_owned(),
        "-m0x80000000:0x10000".into(),
        "--halted".into(),
        "--dm-sba=32".into(),
        format!("--rbb-port={port}"),
        "none".into(),
    ];
    let _spike = Process::start(Path::new(&spike), &arguments).unwrap();
    thread::sleep(Duration::from_millis(500));
    let setup = format!(
        "adapter driver remote_bitbang; remote_bitbang host localhost; \
         remote_bitbang port {port}; transport select jtag; \
         jtag newtap riscv cpu -irlen 5 -expected-id 0xdeadbeef; \
         target create riscv.cpu riscv -chain-position riscv.cpu"
    );
    let family = Family::of("ESP32-C3").unwrap();
    let esp = &mut Esp::connect(&openocd, &["-c".into(), setup], family).unwrap();
    assert!(esp.version().starts_with("OpenOCD v"), "{}", esp.version());
    esp.halt().unwrap();
    assert_eq!(esp.halted().unwrap(), Some(Halt::Request));

    let register = |name| Architecture::RiscV.register(name).unwrap();
    let pc = Architecture::RiscV.pc();
    let code: Vec<u8> = LOOP.iter().flat_map(|word| word.to_le_bytes()).collect();
    esp.write_memory(CODE, &code).unwrap();
    let mut back = vec![0; code.len()];
    esp.read_memory(CODE, &mut back).unwrap();
    assert_eq!(back, code);
    // Not aligned, and an odd number of bytes.
    esp.write_memory(DATA + 1, &[1, 2, 3]).unwrap();
    assert_eq!(esp.read_u32(DATA).unwrap(), 0x0302_0100);
    esp.write_register(pc, CODE).unwrap();
    esp.write_register(register("t0"), 0).unwrap();
    esp.write_register(register("a1"), DATA).unwrap();
    esp.write_register(register("s0"), 7).unwrap();
    assert_eq!(esp.read_register(register("s0")).unwrap(), 7);

    esp.step().unwrap();
    assert_eq!(esp.read_register(pc).unwrap(), CODE + 4);

    esp.set_breakpoint(CODE + 8).unwrap();
    esp.run().unwrap();
    assert_eq!(wait(esp), Halt::Breakpoint);
    assert_eq!(esp.read_register(pc).unwrap(), CODE + 8);
    assert_eq!(esp.read_u32(DATA).unwrap(), 1);
    go_on_from(esp, CODE + 8);
    assert_eq!(wait(esp), Halt::Breakpoint);
    assert_eq!(esp.read_u32(DATA).unwrap(), 2);
    esp.clear_breakpoint(CODE + 8).unwrap();

    let watchpoint = Watchpoint {
        address: DATA,
        size: 4,
        access: Access::Write,
    };
    esp.set_watchpoint(&watchpoint).unwrap();
    for expected in [3, 4] {
        esp.run().unwrap();
        assert_eq!(wait(esp), Halt::Watchpoint);
        assert_eq!(esp.watchpoint_hit().unwrap(), Some(DATA));
        // After the access, as with the other probes.
        assert_eq!(esp.read_u32(DATA).unwrap(), expected);
        assert_eq!(esp.read_register(pc).unwrap(), CODE + 8);
    }
    esp.clear_watchpoint(&watchpoint).unwrap();

    esp.run().unwrap();
    assert_eq!(esp.halted().unwrap(), None);
    // While it runs.
    esp.set_breakpoint(CODE).unwrap();
    assert_eq!(wait(esp), Halt::Breakpoint);
    esp.clear_breakpoint(CODE).unwrap();
    esp.run().unwrap();
    let first = esp.read_u32(DATA).unwrap();
    thread::sleep(Duration::from_millis(50));
    assert!(esp.read_u32(DATA).unwrap() > first);
    esp.halt().unwrap();
    assert_eq!(esp.halted().unwrap(), Some(Halt::Request));
    assert!(esp.read_memory(0x10_0000, &mut [0; 4]).is_err());
    esp.reset_and_halt().unwrap();
    assert!(esp.halted().unwrap().is_some());
}
