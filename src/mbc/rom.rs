//! ROM-only / no-MBC cartridge (cartridge type 0x00).
//!
//! Also used as the fallback for unrecognised cartridge types. ROM is up to
//! 32 KB (0x0000-0x7FFF). Optional RAM (types 0x08/0x09) is allocated when the
//! RAM size code at 0x149 is non-zero; battery presence is derived from type.

use super::{ram_size_bytes, Mbc};

pub struct RomOnly {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub has_battery: bool,
}

impl RomOnly {
    pub fn new(rom: Vec<u8>) -> Self {
        let ram_size_code = rom.get(0x149).copied().unwrap_or(0);
        let cart_type = rom.get(0x147).copied().unwrap_or(0);
        let has_battery = cart_type == 0x09;
        RomOnly {
            ram: vec![0xFF; ram_size_bytes(ram_size_code)],
            rom,
            has_battery,
        }
    }
}

impl Mbc for RomOnly {
    fn read_rom(&self, addr: u16) -> u8 {
        let i = addr as usize;
        self.rom.get(i).copied().unwrap_or(0xFF)
    }
    fn write_rom(&mut self, _addr: u16, _val: u8) {}
    fn read_ram(&self, addr: u16) -> u8 {
        if self.ram.is_empty() {
            return 0xFF;
        }
        let i = (addr - 0xA000) as usize;
        self.ram.get(i).copied().unwrap_or(0xFF)
    }
    fn write_ram(&mut self, addr: u16, val: u8) {
        if self.ram.is_empty() {
            return;
        }
        let i = (addr - 0xA000) as usize;
        if i < self.ram.len() {
            self.ram[i] = val;
        }
    }
    fn save(&self) -> Option<Vec<u8>> {
        if self.has_battery && !self.ram.is_empty() {
            Some(self.ram.clone())
        } else {
            None
        }
    }
    fn load(&mut self, data: &[u8]) {
        if !self.ram.is_empty() {
            let n = data.len().min(self.ram.len());
            self.ram[..n].copy_from_slice(&data[..n]);
        }
    }
    fn has_battery(&self) -> bool {
        self.has_battery
    }
}
