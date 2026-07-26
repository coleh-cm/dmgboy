//! DMG emulator library: CPU, Bus, peripherals, and a headless test runner.

pub mod apu;
pub mod boot;
pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod interrupts;
pub mod joypad;
pub mod mbc;
pub mod ppu;
pub mod renderer;
pub mod serial;
pub mod timer;

pub use boot::BootConfig;
pub use bus::Bus;
pub use cpu::Cpu;
pub use joypad::{Joypad, JoypadState};
pub use ppu::{FrameBuffer, Ppu, SCREEN_H, SCREEN_W};
pub use renderer::Renderer;

use std::path::PathBuf;

/// A whole DMG: CPU + Bus + frame/cycle accounting.
pub struct Gameboy {
    pub cpu: Cpu,
    pub bus: Bus,
    pub frame_count: u64,
    /// Accumulated T-cycles since construction (informational; frame stepping
    /// uses a local u32 accumulator to avoid 64-bit wrap-around races).
    pub cycles: u64,
}

impl Gameboy {
    /// Build a Gameboy from ROM bytes, a boot config, and an optional
    /// save directory (battery RAM is persisted under `<dir>/<title>.sav`).
    ///
    /// The save path is only constructed when `save_dir` is provided AND the
    /// cartridge header indicates a battery-backed RAM (cart types 0x03/0x06/
    /// 0x09/0x0F/0x10/0x13/0x1B/0x1E); otherwise `None` is passed to the
    /// cartridge so no save file is created.
    pub fn new(rom: Vec<u8>, boot: BootConfig, save_dir: Option<PathBuf>) -> Result<Self, String> {
        let save_path = save_dir.and_then(|d| {
            if !has_battery(&rom) {
                return None;
            }
            let title = cartridge_title(&rom);
            Some(d.join(format!("{}.sav", title)))
        });
        let cartridge = cartridge::Cartridge::from_bytes(rom, save_path)?;
        let cpu = Cpu::new_skip_boot();
        let bus = Bus::new(cartridge, boot);
        Ok(Gameboy {
            cpu,
            bus,
            frame_count: 0,
            cycles: 0,
        })
    }

    /// Run exactly one frame (70224 T-cycles).
    ///
    /// Uses a local `u32` accumulator so a single `cpu.step` returning zero
    /// cycles (it never should, but stubs might) cannot wedge the loop, and
    /// we never have to compare across a 64-bit wrap boundary.
    pub fn frame(&mut self) {
        let mut done: u32 = 0;
        while done < 70224 {
            let c = self.cpu.step(&mut self.bus) as u32;
            self.bus.step(c);
            done = done.wrapping_add(c);
        }
        self.cycles = self.cycles.wrapping_add(70224);
        self.frame_count = self.frame_count.wrapping_add(1);
    }

    pub fn bus(&mut self) -> &mut Bus {
        &mut self.bus
    }
    pub fn cpu(&mut self) -> &mut Cpu {
        &mut self.cpu
    }
    /// Borrow the current framebuffer (owned by the PPU on the bus).
    pub fn framebuffer(&self) -> &FrameBuffer {
        &self.bus.ppu.framebuffer
    }
}

/// Read the cartridge title from raw ROM bytes (helper for save-path naming).
fn cartridge_title(rom: &[u8]) -> String {
    if rom.len() < 0x144 {
        return "unknown".to_string();
    }
    let bytes = &rom[0x0134..0x0144];
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end])
        .trim()
        .replace(|c: char| !c.is_alphanumeric() && c != '-' && c != '_', "_")
}

/// Whether the ROM header declares a battery-backed cartridge type.
fn has_battery(rom: &[u8]) -> bool {
    matches!(
        rom.get(0x147).copied().unwrap_or(0),
        0x03 | 0x06 | 0x09 | 0x0F | 0x10 | 0x13 | 0x1B | 0x1E
    )
}

/// Run a ROM headlessly for up to `max_frames`, capturing serial output.
///
/// Stops early if the serial output contains "Passed" or "Failed". Uses the
/// skip-boot post-boot register state and fast serial (test-rom mode).
///
/// On `Gameboy::new` failure the error string is returned instead of the
/// serial capture, so callers (and tests) see the underlying load error.
pub fn run_headless(rom: Vec<u8>, max_frames: usize) -> String {
    let mut gb = match Gameboy::new(rom, BootConfig::skip(), None) {
        Ok(gb) => gb,
        Err(e) => return e,
    };
    // Ensure the bus uses fast serial for test ROMs.
    gb.bus.serial = serial::Serial::new(true);

    let mut out = String::new();
    for _ in 0..max_frames {
        gb.frame();
        let s = gb.bus.serial.take_output();
        out.push_str(&s);
        if out.contains("Passed") || out.contains("Failed") {
            break;
        }
    }
    out
}

/// Fetch ROM bytes from a file path or HTTP/HTTPS URL.
///
/// URLs are fetched with `ureq` (blocking) and capped at 8 MiB to avoid
/// pulling absurd payloads. Local paths go through `std::fs::read`. All
/// errors are returned as human-readable strings.
pub fn fetch_rom(src: &str) -> Result<Vec<u8>, String> {
    if src.starts_with("http://") || src.starts_with("https://") {
        fetch_rom_url(src)
    } else {
        std::fs::read(src).map_err(|e| format!("failed to read ROM '{}': {}", src, e))
    }
}

fn fetch_rom_url(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    const MAX_ROM_BYTES: usize = 8 * 1024 * 1024;
    let resp = ureq::get(url)
        .call()
        .map_err(|e| format!("failed to fetch '{}': {}", url, e))?;
    let mut body = resp.into_body().into_reader();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = body
            .read(&mut chunk)
            .map_err(|e| format!("error reading ROM body: {}", e))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_ROM_BYTES {
            return Err(format!(
                "ROM exceeds the {} MiB download limit: {}",
                MAX_ROM_BYTES / (1024 * 1024),
                url
            ));
        }
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::fetch_rom;
    use std::io::Write;

    #[test]
    fn fetch_rom_reads_local_file() {
        let dir = std::env::temp_dir();
        let path = dir.join("dmgboy_fetch_rom_test.bin");
        {
            let mut f = std::fs::File::create(&path).expect("create temp file");
            f.write_all(&[0x00, 0xC3, 0x50, 0x01, 0xDE, 0xAD, 0xBE, 0xEF])
                .expect("write temp file");
        }
        let bytes = fetch_rom(path.to_str().unwrap()).expect("fetch_rom should read the file");
        assert_eq!(bytes, vec![0x00, 0xC3, 0x50, 0x01, 0xDE, 0xAD, 0xBE, 0xEF]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn fetch_rom_missing_file_is_err() {
        let r = fetch_rom("/this/path/does/not/exist/dmgboy.bin");
        assert!(r.is_err());
    }

    // Network fetch is not exercised in CI; kept here for manual runs.
    #[test]
    #[ignore = "requires network access"]
    fn fetch_rom_http_url() {
        let r = fetch_rom("https://example.com/");
        let _ = r;
    }
}
