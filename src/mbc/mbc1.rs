//! MBC1 cartridge stub (type 0x01-0x03). See `crate::mbc` for the contract.

use super::Mbc;

pub struct Mbc1 {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub rom_bank: u8,
    pub ram_bank: u8,
    pub ram_enable: bool,
    pub banking_mode: u8,
}

impl Mbc1 {
    pub fn new(rom: Vec<u8>) -> Self {
        Mbc1 {
            rom,
            ram: Vec::new(),
            rom_bank: 1,
            ram_bank: 0,
            ram_enable: false,
            banking_mode: 0,
        }
    }
}

impl Mbc for Mbc1 {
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
