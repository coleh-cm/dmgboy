//! MBC2 cartridge (type 0x05-0x06).
//!
//! Up to 256 KB ROM (16 banks of 16 KB, 4-bit bank register) plus 512x4-bit
//! (256-byte nibble-addressed) work RAM embedded in the controller at
//! 0xA000-0xA1FF. RAM enable / ROM bank writes are distinguished by bit 8 of
//! the address (bit 8 = 0 -> RAM enable, bit 8 = 1 -> ROM bank).

use super::{rom_bank_count, Mbc};

pub struct Mbc2 {
    pub rom: Vec<u8>,
    /// 512 nibbles (lower 4 bits used) of built-in work RAM.
    pub ram: Vec<u8>,
    pub rom_bank_reg: u8,
    pub ram_enable: bool,
    pub has_battery: bool,
    rom_bank_mask: u8,
}

impl Mbc2 {
    pub fn new(rom: Vec<u8>) -> Self {
        let rom_size_code = rom.get(0x148).copied().unwrap_or(0);
        let cart_type = rom.get(0x147).copied().unwrap_or(0);
        let banks = rom_bank_count(rom_size_code).min(16);
        Mbc2 {
            rom,
            ram: vec![0x0F; 512],
            rom_bank_reg: 1,
            ram_enable: false,
            has_battery: cart_type == 0x06,
            rom_bank_mask: (banks as u8).saturating_sub(1).min(0x0F),
        }
    }

    fn bank_high(&self) -> u8 {
        let b = self.rom_bank_reg & 0x0F;
        let b = if b == 0 { 1 } else { b };
        b & self.rom_bank_mask
    }
}

impl Mbc for Mbc2 {
    fn read_rom(&self, addr: u16) -> u8 {
        let bank = if addr < 0x4000 { 0 } else { self.bank_high() };
        let off = (bank as usize) * 0x4000 + (addr & 0x3FFF) as usize;
        self.rom.get(off).copied().unwrap_or(0xFF)
    }

    fn write_rom(&mut self, addr: u16, val: u8) {
        if addr < 0x2000 {
            // RAM enable only when bit 8 of address is clear.
            if addr & 0x0100 == 0 {
                self.ram_enable = (val & 0x0F) == 0x0A;
            }
        } else if addr < 0x4000 {
            // ROM bank select only when bit 8 of address is set.
            if addr & 0x0100 != 0 {
                self.rom_bank_reg = val & 0x0F;
            }
        }
    }

    fn read_ram(&self, addr: u16) -> u8 {
        if !self.ram_enable {
            return 0xFF;
        }
        let i = (addr & 0x1FF) as usize;
        // MBC2 RAM is nibble-addressed; upper nibble reads as 1 (0x0F mask).
        self.ram.get(i).copied().unwrap_or(0x0F) & 0x0F
    }

    fn write_ram(&mut self, addr: u16, val: u8) {
        if !self.ram_enable {
            return;
        }
        let i = (addr & 0x1FF) as usize;
        if i < self.ram.len() {
            self.ram[i] = val & 0x0F;
        }
    }

    fn save(&self) -> Option<Vec<u8>> {
        if self.has_battery {
            Some(self.ram.clone())
        } else {
            None
        }
    }

    fn load(&mut self, data: &[u8]) {
        let n = data.len().min(self.ram.len());
        self.ram[..n].copy_from_slice(&data[..n]);
    }

    fn has_battery(&self) -> bool {
        self.has_battery
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_mbc2_rom(banks: usize) -> Vec<u8> {
        let size = banks * 0x4000;
        let mut rom = vec![0u8; size];
        rom[0x147] = 0x06;
        rom[0x148] = match banks {
            2 => 0x00,
            4 => 0x01,
            8 => 0x02,
            16 => 0x03,
            _ => 0x03,
        };
        for b in 0..banks {
            rom[b * 0x4000] = 0x20 + b as u8;
        }
        rom
    }

    #[test]
    fn mbc2_default_bank_1() {
        let rom = build_mbc2_rom(4);
        let mbc = Mbc2::new(rom);
        assert_eq!(mbc.read_rom(0x4000), 0x21);
    }

    #[test]
    fn mbc2_select_bank_3() {
        let rom = build_mbc2_rom(4);
        let mut mbc = Mbc2::new(rom);
        mbc.write_rom(0x2100, 0x03); // bit 8 set -> ROM bank select
        assert_eq!(mbc.read_rom(0x4000), 0x23);
    }

    #[test]
    fn mbc2_ram_nibble_roundtrip() {
        let rom = build_mbc2_rom(4);
        let mut mbc = Mbc2::new(rom);
        mbc.write_rom(0x0000, 0x0A); // enable RAM
        mbc.write_ram(0xA000, 0x05);
        assert_eq!(mbc.read_ram(0xA000), 0x05);
        // Upper nibble is masked.
        mbc.write_ram(0xA001, 0xFF);
        assert_eq!(mbc.read_ram(0xA001), 0x0F);
    }
}
