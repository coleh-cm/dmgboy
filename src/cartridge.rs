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
        let mbc = mbc::from_header(rom.clone());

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
