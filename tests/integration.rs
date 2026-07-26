//! Blargg cpu_instrs integration test.
//!
//! These compile against the skeleton's public API; they only PASS once the
//! CPU/MMU/Serial/Bus siblings land and are integrated. The ROM lives at
//! `tests/roms/cpu_instrs.gb` (retrio/gb-test-roms, cpu_instrs).
//!
//! `run_headless` uses skip-boot + fast serial and drains the serial output
//! each frame, stopping early on "Passed" or "Failed".

#[test]
fn blargg_cpu_instrs_passes() {
    let rom = std::fs::read("tests/roms/cpu_instrs.gb").expect("cpu_instrs.gb missing");
    let out = dmgboy::run_headless(rom, 600_000);
    assert!(
        out.contains("Passed"),
        "blargg cpu_instrs did not pass; serial output was:\n{out}"
    );
}

#[test]
fn blargg_cpu_instrs_does_not_crash() {
    let rom = std::fs::read("tests/roms/cpu_instrs.gb").expect("cpu_instrs.gb missing");
    // Just assert the headless runner returns without panicking within a
    // modest frame budget. It does not check for "Passed". A test passes if
    // it does not panic, so simply completing the call is sufficient.
    let _out = dmgboy::run_headless(rom, 10_000);
}
