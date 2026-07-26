//! MBC3 cartridge (type 0x0F-0x13).
//!
//! Up to 2 MB ROM (128 banks of 16 KB, 7-bit bank register), optional RAM up
//! to 32 KB (4 banks), and an embedded real-time clock (RTC) for types
//! 0x0F/0x10/0x13. The 0x4000-0x5FFF region selects between RAM banks
//! (0x00-0x03) and RTC registers (0x08-0x0C). Writing 0x00 then 0x01 to
//! 0x6000-0x7FFF latches the live RTC values for reading.

use super::{ram_size_bytes, rom_bank_count, Mbc};

/// RTC register layout: seconds, minutes, hours, days-low, days-high.
const RTC_LEN: usize = 5;

pub struct Mbc3 {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub rom_bank_reg: u8,
    pub ram_rtc_select: u8,
    pub ram_enable: bool,
    pub has_battery: bool,
    pub has_rtc: bool,
    /// Live RTC registers: [seconds, minutes, hours, days_lo, days_hi].
    pub rtc: [u8; RTC_LEN],
    /// Latched snapshot read back through the 0xA000-0xBFFF region.
    pub rtc_latched: [u8; RTC_LEN],
    latch_stage: u8,
    rom_bank_mask: u8,
}

impl Mbc3 {
    pub fn new(rom: Vec<u8>) -> Self {
        let ram_size_code = rom.get(0x149).copied().unwrap_or(0);
        let rom_size_code = rom.get(0x148).copied().unwrap_or(0);
        let cart_type = rom.get(0x147).copied().unwrap_or(0);
        let banks = rom_bank_count(rom_size_code).min(128);
        let mask = (banks as u8).saturating_sub(1).min(0x7F);
        let has_battery = matches!(cart_type, 0x0F | 0x10 | 0x12 | 0x13);
        let has_rtc = matches!(cart_type, 0x0F | 0x10 | 0x13);
        Mbc3 {
            rom,
            ram: vec![0xFF; ram_size_bytes(ram_size_code)],
            rom_bank_reg: 1,
            ram_rtc_select: 0,
            ram_enable: false,
            has_battery,
            has_rtc,
            rtc: [0; RTC_LEN],
            rtc_latched: [0; RTC_LEN],
            latch_stage: 0,
            rom_bank_mask: mask,
        }
    }

    fn bank_high(&self) -> u8 {
        let b = self.rom_bank_reg & 0x7F;
        let b = if b == 0 { 1 } else { b };
        b & self.rom_bank_mask
    }
}

impl Mbc for Mbc3 {
    fn read_rom(&self, addr: u16) -> u8 {
        let bank = if addr < 0x4000 { 0 } else { self.bank_high() };
        let off = (bank as usize) * 0x4000 + (addr & 0x3FFF) as usize;
        self.rom.get(off).copied().unwrap_or(0xFF)
    }

    fn write_rom(&mut self, addr: u16, val: u8) {
        match addr & 0xE000 {
            0x0000 => {
                // 0x0000-0x1FFF: RAM/RTC enable.
                self.ram_enable = (val & 0x0F) == 0x0A;
            }
            0x2000 => {
                // 0x2000-0x3FFF: ROM bank select (7 bits).
                self.rom_bank_reg = val & 0x7F;
            }
            0x4000 => {
                // 0x4000-0x5FFF: RAM bank / RTC register select.
                self.ram_rtc_select = val;
            }
            0x6000 => {
                // 0x6000-0x7FFF: latch RTC (write 0x00 then 0x01).
                if !self.has_rtc {
                    return;
                }
                match (self.latch_stage, val) {
                    (0, 0x00) => self.latch_stage = 1,
                    (1, 0x01) => {
                        self.rtc_latched = self.rtc;
                        self.latch_stage = 0;
                    }
                    _ => self.latch_stage = 0,
                }
            }
            _ => {}
        }
    }

    fn read_ram(&self, addr: u16) -> u8 {
        if !self.ram_enable {
            return 0xFF;
        }
        let sel = self.ram_rtc_select;
        if sel <= 0x03 {
            if self.ram.is_empty() {
                return 0xFF;
            }
            let i = (sel as usize) * 0x2000 + (addr - 0xA000) as usize;
            self.ram.get(i).copied().unwrap_or(0xFF)
        } else if (0x08..=0x0C).contains(&sel) && self.has_rtc {
            self.rtc_latched[(sel - 0x08) as usize]
        } else {
            0xFF
        }
    }

    fn write_ram(&mut self, addr: u16, val: u8) {
        if !self.ram_enable {
            return;
        }
        let sel = self.ram_rtc_select;
        if sel <= 0x03 {
            if self.ram.is_empty() {
                return;
            }
            let i = (sel as usize) * 0x2000 + (addr - 0xA000) as usize;
            if i < self.ram.len() {
                self.ram[i] = val;
            }
        } else if (0x08..=0x0C).contains(&sel) && self.has_rtc {
            self.rtc[(sel - 0x08) as usize] = val;
        }
    }

    fn save(&self) -> Option<Vec<u8>> {
        if !self.has_battery {
            return None;
        }
        let mut out = Vec::new();
        if !self.ram.is_empty() {
            out.extend_from_slice(&self.ram);
        }
        if self.has_rtc {
            out.extend_from_slice(&self.rtc);
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    fn load(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let ram_len = self.ram.len();
        if ram_len > 0 && data.len() >= ram_len {
            self.ram.copy_from_slice(&data[..ram_len]);
            if self.has_rtc && data.len() >= ram_len + RTC_LEN {
                self.rtc.copy_from_slice(&data[ram_len..ram_len + RTC_LEN]);
                self.rtc_latched = self.rtc;
            }
        } else if ram_len > 0 {
            let n = data.len().min(ram_len);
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

    fn build_mbc3_rom(banks: usize, ram_size_code: u8, cart_type: u8) -> Vec<u8> {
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
        for b in 0..banks {
            rom[b * 0x4000] = 0x30 + b as u8;
        }
        rom
    }

    #[test]
    fn mbc3_default_bank_1() {
        let rom = build_mbc3_rom(4, 0x02, 0x10);
        let mbc = Mbc3::new(rom);
        assert_eq!(mbc.read_rom(0x4000), 0x31);
    }

    #[test]
    fn mbc3_select_bank_3() {
        let rom = build_mbc3_rom(4, 0x02, 0x10);
        let mut mbc = Mbc3::new(rom);
        mbc.write_rom(0x2000, 0x03);
        assert_eq!(mbc.read_rom(0x4000), 0x33);
    }

    #[test]
    fn mbc3_ram_roundtrip() {
        let rom = build_mbc3_rom(4, 0x02, 0x10);
        let mut mbc = Mbc3::new(rom);
        mbc.write_rom(0x0000, 0x0A); // enable RAM
        mbc.write_ram(0xA000, 0x77);
        assert_eq!(mbc.read_ram(0xA000), 0x77);
    }

    #[test]
    fn mbc3_rtc_latch_and_read() {
        let rom = build_mbc3_rom(4, 0x02, 0x13); // RTC + battery
        let mut mbc = Mbc3::new(rom);
        mbc.write_rom(0x0000, 0x0A); // enable RAM/RTC
        // Select seconds register (0x08) and write a value into live RTC.
        mbc.write_rom(0x4000, 0x08);
        mbc.write_ram(0xA000, 42);
        // Latch: 0x00 then 0x01.
        mbc.write_rom(0x6000, 0x00);
        mbc.write_rom(0x6000, 0x01);
        // Read back the latched seconds.
        mbc.write_rom(0x4000, 0x08);
        assert_eq!(mbc.read_ram(0xA000), 42);
    }

    #[test]
    fn mbc3_save_load_with_rtc() {
        let rom = build_mbc3_rom(4, 0x02, 0x13);
        let mut mbc = Mbc3::new(rom);
        mbc.write_rom(0x0000, 0x0A);
        mbc.write_ram(0xA000, 0x11);
        mbc.write_rom(0x4000, 0x08);
        mbc.write_ram(0xA000, 30); // seconds
        let saved = mbc.save().expect("battery");
        assert_eq!(saved.len(), 0x2000 + RTC_LEN);

        let rom2 = build_mbc3_rom(4, 0x02, 0x13);
        let mut mbc2 = Mbc3::new(rom2);
        mbc2.write_rom(0x0000, 0x0A);
        mbc2.load(&saved);
        mbc2.write_rom(0x4000, 0x00); // RAM bank 0
        assert_eq!(mbc2.read_ram(0xA000), 0x11);
        mbc2.write_rom(0x4000, 0x08);
        mbc2.write_rom(0x6000, 0x00);
        mbc2.write_rom(0x6000, 0x01);
        assert_eq!(mbc2.read_ram(0xA000), 30);
    }
}
