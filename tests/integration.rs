//! Blargg cpu_instrs integration test.
//!
//! This compiles in the skeleton; it only passes once the CPU/MMU/serial
//! implementation tasks land. The ROM lives at tests/roms/cpu_instrs.gb.

#[test]
fn blargg_cpu_instrs() {
    let rom = std::fs::read("tests/roms/cpu_instrs.gb").expect("cpu_instrs.gb missing");
    let out = dmgboy::run_headless(rom, 200_000);
    assert!(
        out.contains("Passed"),
        "serial output was: {out}"
    );
}
