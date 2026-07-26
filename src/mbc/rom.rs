//! ROM-only / no-MBC cartridge (cartridge type 0x00).

use super::Mbc;

pub struct RomOnly {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
}

impl RomOnly {
    pub fn new(rom: Vec<u8>) -> Self {
        RomOnly {
            rom,
            ram: Vec::new(),
        }
    }
}

impl Mbc for RomOnly {
    fn read_rom(&self, addr: u16) -> u8 {
        let i = addr as usize;
        self.rom.get(i).copied().unwrap_or(0xFF)
    }
    fn write_rom(&mut self, _addr: u16, _val: u8) {}
    fn read_ram(&self, _addr: u16) -> u8 {
        0xFF
    }
    fn write_ram(&mut self, _addr: u16, _val: u8) {}
    fn save(&self) -> Option<Vec<u8>> {
        None
    }
    fn load(&mut self, _data: &[u8]) {}
    fn has_battery(&self) -> bool {
        false
    }
}
