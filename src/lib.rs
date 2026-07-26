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
    /// Accumulated T-cycles since construction (drives frame stepping).
    pub cycles: u64,
}

impl Gameboy {
    /// Build a Gameboy from ROM bytes, a boot config, and an optional
    /// save directory (battery RAM is persisted under `<dir>/<title>.sav`).
    pub fn new(rom: Vec<u8>, boot: BootConfig, save_dir: Option<PathBuf>) -> Result<Self, String> {
        let save_path = save_dir.and_then(|d| {
            // Title is parsed from the header before the cartridge exists.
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

    /// Run exactly one frame (70224 T-cycles), regardless of stub peripherals.
    pub fn frame(&mut self) {
        let target = self.cycles + 70224;
        while self.cycles < target {
            let c = self.cpu.step(&mut self.bus) as u64;
            self.bus.step(c as u32);
            self.cycles += c;
        }
        self.frame_count += 1;
    }

    pub fn bus(&mut self) -> &mut Bus {
        &mut self.bus
    }
    pub fn cpu(&mut self) -> &mut Cpu {
        &mut self.cpu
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

/// Run a ROM headlessly for up to `max_frames`, capturing serial output.
///
/// Stops early if the serial output contains "Passed" or "Failed". Uses the
/// skip-boot post-boot register state and fast serial (test-rom mode).
pub fn run_headless(rom: Vec<u8>, max_frames: usize) -> String {
    let mut gb = match Gameboy::new(rom, BootConfig::skip(), None) {
        Ok(gb) => gb,
        Err(_) => return String::new(),
    };
    // Ensure the bus uses fast serial for test ROMs.
    gb.bus.serial = serial::Serial::new(true);

    let mut out = String::new();
    for _ in 0..max_frames {
        gb.frame();
        out.push_str(&gb.bus.serial.take_output());
        if out.contains("Passed") || out.contains("Failed") {
            break;
        }
    }
    out
}

/// Fetch ROM bytes from a file path or HTTP/HTTPS URL.
///
/// Skeleton: reads local files only. The main task fills in the ureq path.
pub fn fetch_rom(src: &str) -> Result<Vec<u8>, String> {
    if src.starts_with("http://") || src.starts_with("https://") {
        // Network fetch stub — main task implements ureq::get.
        Err("network ROM fetch is not yet implemented".to_string())
    } else {
        std::fs::read(src).map_err(|e| format!("failed to read ROM '{}': {}", src, e))
    }
}
