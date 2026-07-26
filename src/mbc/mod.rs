//! Memory Bank Controller abstraction.
//!
//! Dispatches on the cartridge type byte at header offset 0x147 to build the
//! appropriate `Mbc` implementation. RAM/battery presence is derived from the
//! header by each implementation (RAM size code at 0x149, type code at 0x147).

pub mod rom;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;

/// Behavior shared by every MBC implementation.
pub trait Mbc: Send {
    fn read_rom(&self, addr: u16) -> u8;
    fn write_rom(&mut self, addr: u16, val: u8);
    fn read_ram(&self, addr: u16) -> u8;
    fn write_ram(&mut self, addr: u16, val: u8);
    /// Persist battery-backed state (RAM + RTC registers) to a byte blob.
    fn save(&self) -> Option<Vec<u8>>;
    /// Restore battery-backed state previously produced by `save`.
    fn load(&mut self, data: &[u8]);
    fn has_battery(&self) -> bool;
}

/// Decode the RAM size code at header offset 0x149 into a byte count.
pub fn ram_size_bytes(code: u8) -> usize {
    match code {
        0x00 => 0,
        0x01 => 0x800,       // 2 KB
        0x02 => 0x2000,      // 8 KB
        0x03 => 0x8000,      // 32 KB
        0x04 => 0x20000,     // 128 KB
        0x05 => 0x10000,     // 64 KB
        _ => 0,
    }
}

/// Decode the ROM size code at header offset 0x148 into a bank count (16KB banks).
pub fn rom_bank_count(code: u8) -> usize {
    if code <= 0x07 {
        2usize << code
    } else {
        // Extended sizes (0x52-0x54) are uncommon; fall back to 2 banks.
        match code {
            0x52 => 72,
            0x53 => 80,
            0x54 => 96,
            _ => 2,
        }
    }
}

/// Dispatch on the cartridge type byte at header offset 0x147.
pub fn from_header(rom: Vec<u8>) -> Box<dyn Mbc> {
    let cart_type = rom.get(0x147).copied().unwrap_or(0);
    match cart_type {
        0x00 => Box::new(rom::RomOnly::new(rom)),
        0x01 | 0x02 | 0x03 => Box::new(mbc1::Mbc1::new(rom)),
        0x05 | 0x06 => Box::new(mbc2::Mbc2::new(rom)),
        0x0F | 0x10 | 0x11 | 0x12 | 0x13 => Box::new(mbc3::Mbc3::new(rom)),
        other => {
            eprintln!(
                "mbc: unrecognised cartridge type 0x{:02X}; falling back to ROM-only",
                other
            );
            Box::new(rom::RomOnly::new(rom))
        }
    }
}
