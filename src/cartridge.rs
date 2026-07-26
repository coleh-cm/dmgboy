//! Cartridge loader wrapping an MBC.
//!
//! The skeleton parses the title and header bytes and dispatches to the
//! `mbc` module; the MMU task refines the per-type construction. Save/load
//! round-trips through `Mbc::save` / `Mbc::load`.

use std::path::PathBuf;

use crate::mbc::{self, Mbc};

/// A loaded Game Boy cartridge.
pub struct Cartridge {
    rom: Vec<u8>,
    mbc: Box<dyn Mbc>,
    title: String,
    ram_size: u8,
    has_battery: bool,
    save_path: Option<PathBuf>,
}

impl Cartridge {
    /// Build a cartridge from ROM bytes plus an optional on-disk save path.
    pub fn from_bytes(rom: Vec<u8>, save_path: Option<PathBuf>) -> Result<Self, String> {
        if rom.len() < 0x150 {
            return Err("ROM too small to contain a valid header".to_string());
        }
        let title = read_title(&rom);
        let cart_type = rom[0x147];
        let ram_size = rom.get(0x149).copied().unwrap_or(0);
        let has_battery = matches!(
            cart_type,
            0x03 | 0x06 | 0x09 | 0x0F | 0x10 | 0x13 | 0x1B | 0x1E
        );
        let mut mbc = mbc::from_header(rom.clone());

        // Restore battery-backed state from disk if a save exists.
        if has_battery {
            if let Some(p) = &save_path {
                if let Ok(data) = std::fs::read(p) {
                    mbc.load(&data);
                }
            }
        }

        Ok(Cartridge {
            rom,
            mbc,
            title,
            ram_size,
            has_battery,
            save_path,
        })
    }

    pub fn read_rom(&self, addr: u16) -> u8 {
        self.mbc.read_rom(addr)
    }
    pub fn write_rom(&mut self, addr: u16, val: u8) {
        self.mbc.write_rom(addr, val);
    }
    pub fn read_ram(&self, addr: u16) -> u8 {
        self.mbc.read_ram(addr)
    }
    pub fn write_ram(&mut self, addr: u16, val: u8) {
        self.mbc.write_ram(addr, val);
    }

    /// Persist battery-backed RAM to disk if the cartridge supports it.
    pub fn save(&self) -> Result<(), String> {
        if !self.has_battery {
            return Ok(());
        }
        let data = match self.mbc.save() {
            Some(d) => d,
            None => return Ok(()),
        };
        if let Some(p) = &self.save_path {
            std::fs::write(p, &data).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

/// Read the cartridge title from the header (0x0134-0x0143, CGB-aware).
fn read_title(rom: &[u8]) -> String {
    let bytes = &rom[0x0134..0x0144];
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_path() -> String {
        "tests/roms/cpu_instrs.gb".to_string()
    }

    #[test]
    fn loads_cpu_instrs_header() {
        let bytes = std::fs::read(rom_path()).expect("cpu_instrs.gb missing");
        let cart = Cartridge::from_bytes(bytes, None).expect("parse");
        assert_eq!(cart.title(), "CPU_INSTRS");
        // Cartridge type 0x01 (MBC1, no RAM, no battery).
        assert_eq!(cart.rom[0x147], 0x01);
        // 64 KB ROM (4 banks of 16 KB).
        assert_eq!(cart.rom[0x148], 0x01);
        // Entry point at 0x0100 is 0x00 (NOP).
        assert_eq!(cart.read_rom(0x0100), 0x00);
        // First title byte at 0x134 is 'C'.
        assert_eq!(cart.read_rom(0x0134), b'C');
        // MBC1 type 0x01 has no battery and no save data.
        assert!(!cart.has_battery);
        assert!(cart.mbc.save().is_none());
    }

    #[test]
    fn save_roundtrip_with_mbc1_battery() {
        // Build a 64KB MBC1+RAM+battery ROM image.
        let banks = 4usize;
        let mut rom = vec![0u8; banks * 0x4000];
        rom[0x147] = 0x03; // MBC1 + RAM + BATT
        rom[0x148] = 0x01; // 64KB
        rom[0x149] = 0x02; // 8KB RAM
        for b in 0..banks {
            rom[b * 0x4000] = 0x10 + b as u8;
        }

        let tmp = std::env::temp_dir().join(format!(
            "dmgboy_cartridge_test_{}.sav",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);

        // First load: write some RAM, persist.
        {
            let cart = Cartridge::from_bytes(rom.clone(), Some(tmp.clone()))
                .expect("parse");
            // The MBC receives writes through the cartridge interface.
            let mut cart = cart;
            cart.write_rom(0x0000, 0x0A); // enable RAM
            cart.write_ram(0xA000, 0xDE);
            cart.write_ram(0xA001, 0xAD);
            cart.save().expect("save");
        }

        // Reload from the same ROM + save path; RAM should be restored.
        {
            let mut cart = Cartridge::from_bytes(rom.clone(), Some(tmp.clone()))
                .expect("parse");
            cart.write_rom(0x0000, 0x0A); // enable RAM so reads return stored data
            assert_eq!(cart.read_ram(0xA000), 0xDE);
            assert_eq!(cart.read_ram(0xA001), 0xAD);
        }
        let _ = std::fs::remove_file(&tmp);
    }
}
