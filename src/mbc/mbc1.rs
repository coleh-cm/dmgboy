//! MBC1 cartridge (type 0x01-0x03).
//!
//! Provides 16KB switchable ROM banking with optional 8KB/32KB/128KB RAM
//! banking. Up to 2 MB ROM (128 banks) and 32 KB RAM (4 banks). The 5-bit ROM
//! bank register and 2-bit RAM bank register combine to address large ROMs.

use super::{ram_size_bytes, rom_bank_count, Mbc};

pub struct Mbc1 {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub rom_bank_reg: u8,
    pub ram_bank_reg: u8,
    pub ram_enable: bool,
    /// 0 = simple ROM banking (RAM bank fixed to 0), 1 = RAM banking / advanced.
    pub banking_mode: u8,
    pub has_battery: bool,
    rom_bank_mask: u8,
    ram_present: bool,
}

impl Mbc1 {
    pub fn new(rom: Vec<u8>) -> Self {
        let ram_size_code = rom.get(0x149).copied().unwrap_or(0);
        let rom_size_code = rom.get(0x148).copied().unwrap_or(0);
        let cart_type = rom.get(0x147).copied().unwrap_or(0);
        let banks = rom_bank_count(rom_size_code);
        // Mask covers the number of ROM banks; MBC1 only has 7 bits of banking.
        let mask = (banks as u8).saturating_sub(1).min(0x7F);
        let ram_bytes = ram_size_bytes(ram_size_code);
        Mbc1 {
            rom,
            ram: vec![0xFF; ram_bytes],
            rom_bank_reg: 1,
            ram_bank_reg: 0,
            ram_enable: false,
            banking_mode: 0,
            has_battery: cart_type == 0x03,
            rom_bank_mask: mask,
            ram_present: ram_bytes > 0,
        }
    }

    /// Effective bank for the 0x0000-0x3FFF region.
    fn bank0(&self) -> u8 {
        if self.banking_mode == 1 && !self.ram_present {
            // Advanced ROM banking: upper bits select the low bank.
            ((self.ram_bank_reg & 0x03) << 5) & self.rom_bank_mask
        } else {
            0
        }
    }

    /// Effective bank for the 0x4000-0x7FFF region.
    fn bank_high(&self) -> u8 {
        let lower = self.rom_bank_reg & 0x1F;
        let lower = if lower == 0 { 1 } else { lower };
        let upper = if self.banking_mode == 1 && self.ram_present {
            0
        } else {
            (self.ram_bank_reg & 0x03) << 5
        };
        let bank = (lower | upper) & self.rom_bank_mask;
        if bank == 0 { 1 } else { bank }
    }

    fn ram_bank(&self) -> u8 {
        if self.banking_mode == 1 && self.ram_present {
            self.ram_bank_reg & 0x03
        } else {
            0
        }
    }
}

impl Mbc for Mbc1 {
    fn read_rom(&self, addr: u16) -> u8 {
        let bank = if addr < 0x4000 {
            self.bank0()
        } else {
            self.bank_high()
        };
        let off = (bank as usize) * 0x4000 + (addr & 0x3FFF) as usize;
        self.rom.get(off).copied().unwrap_or(0xFF)
    }

    fn write_rom(&mut self, addr: u16, val: u8) {
        match addr & 0xE000 {
            0x0000 => {
                // 0x0000-0x1FFF: RAM enable (0x0A enables).
                self.ram_enable = (val & 0x0F) == 0x0A;
            }
            0x2000 => {
                // 0x2000-0x3FFF: ROM bank select (lower 5 bits).
                self.rom_bank_reg = val & 0x1F;
            }
            0x4000 => {
                // 0x4000-0x5FFF: RAM bank / upper ROM bits.
                self.ram_bank_reg = val & 0x03;
            }
            0x6000 => {
                // 0x6000-0x7FFF: banking mode.
                self.banking_mode = val & 0x01;
            }
            _ => {}
        }
    }

    fn read_ram(&self, addr: u16) -> u8 {
        if self.ram.is_empty() || !self.ram_enable {
            return 0xFF;
        }
        let bank = self.ram_bank() as usize;
        let i = bank * 0x2000 + (addr - 0xA000) as usize;
        self.ram.get(i).copied().unwrap_or(0xFF)
    }

    fn write_ram(&mut self, addr: u16, val: u8) {
        if self.ram.is_empty() || !self.ram_enable {
            return;
        }
        let bank = self.ram_bank() as usize;
        let i = bank * 0x2000 + (addr - 0xA000) as usize;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn build_mbc1_rom(banks: usize, ram_size_code: u8, cart_type: u8) -> Vec<u8> {
        let size = banks * 0x4000;
        let mut rom = vec![0u8; size];
        rom[0x147] = cart_type;
        rom[0x148] = match banks {
            2 => 0x00,
            4 => 0x01,
            8 => 0x02,
            16 => 0x03,
            32 => 0x04,
            64 => 0x05,
            128 => 0x06,
            _ => 0x06,
        };
        rom[0x149] = ram_size_code;
        // Place a distinct marker byte at the start of each 16KB bank.
        for b in 0..banks {
            let marker = 0x10 + b as u8;
            rom[b * 0x4000] = marker;
        }
        rom
    }

    #[test]
    fn mbc1_default_bank_is_1() {
        let rom = build_mbc1_rom(4, 0, 0x01);
        let mbc = Mbc1::new(rom);
        assert_eq!(mbc.read_rom(0x4000), 0x11);
    }

    #[test]
    fn mbc1_select_bank_2() {
        let rom = build_mbc1_rom(4, 0, 0x01);
        let mut mbc = Mbc1::new(rom);
        mbc.write_rom(0x2000, 0x02);
        assert_eq!(mbc.read_rom(0x4000), 0x12);
    }

    #[test]
    fn mbc1_zero_bank_select_becomes_1() {
        let rom = build_mbc1_rom(4, 0, 0x01);
        let mut mbc = Mbc1::new(rom);
        mbc.write_rom(0x2000, 0x00);
        assert_eq!(mbc.read_rom(0x4000), 0x11);
    }

    #[test]
    fn mbc1_ram_save_load_roundtrip() {
        let rom = build_mbc1_rom(4, 0x02, 0x03); // 8KB RAM, battery
        let mut mbc = Mbc1::new(rom);
        mbc.write_rom(0x0000, 0x0A); // enable RAM
        mbc.write_ram(0xA000, 0xAB);
        mbc.write_ram(0xA001, 0xCD);
        let saved = mbc.save().expect("battery present");
        assert_eq!(&saved[..2], &[0xAB, 0xCD]);

        // Reload into a fresh MBC1.
        let rom2 = build_mbc1_rom(4, 0x02, 0x03);
        let mut mbc2 = Mbc1::new(rom2);
        mbc2.write_rom(0x0000, 0x0A); // enable RAM
        mbc2.load(&saved);
        assert_eq!(mbc2.read_ram(0xA000), 0xAB);
        assert_eq!(mbc2.read_ram(0xA001), 0xCD);
    }
}
