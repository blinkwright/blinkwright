//! Exercise the real child entry point without opening USB or loading SEGGER.
use std::{
    io::Write as _,
    process::{Command, Stdio},
};

#[test]
fn jlink_helper_rejects_an_invalid_serial_before_opening_usb() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
        .arg("--blinkwright-jlink-helper")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({"Open":[
        {"id":"jlink:invalid","kind":"j-link","serial":"invalid","vendor_id":0,"product_id":0},
        {"chip":"STM32F407VG","interface":"swd","speed_khz":4000,"under_reset":false,"unlock":false}
    ]})
    .to_string();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(&(request.len() as u32).to_le_bytes())
        .unwrap();
    input.write_all(request.as_bytes()).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let (size, reply) = output.stdout.split_at(4);
    assert_eq!(
        u32::from_le_bytes(size.try_into().unwrap()) as usize,
        reply.len()
    );
    let error: serde_json::Value = serde_json::from_slice(reply).unwrap();
    assert_eq!(error["Err"]["ProbeNotFound"], "jlink:invalid");
}
