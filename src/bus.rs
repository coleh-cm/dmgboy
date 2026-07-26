//! The Bus owns every peripheral and dispatches all CPU memory accesses.
//!
//! Memory map (see decision 52819ef0):
//!   0x0000-0x00FF  -> boot ROM if boot_enabled, else cartridge ROM
//!   0x0100-0x3FFF  -> cartridge ROM bank 0
//!   0x4000-0x7FFF  -> cartridge ROM (switchable bank)
//!   0x8000-0x9FFF  -> PPU VRAM
//!   0xA000-0xBFFF  -> cartridge RAM (MBC)
//!   0xC000-0xDFFF  -> WRAM
//!   0xE000-0xFDFF  -> WRAM echo
//!   0xFE00-0xFE9F  -> PPU OAM
//!   0xFEA0-0xFEFF  -> unusable (0xFF)
//!   0xFF00-0xFF7F  -> IO registers
//!   0xFF80-0xFFFE  -> HRAM
//!   0xFFFF         -> IE

use crate::apu::Apu;
use crate::boot::BootConfig;
use crate::cartridge::Cartridge;
use crate::joypad::{Joypad, JoypadState};
use crate::ppu::Ppu;
use crate::serial::Serial;
use crate::timer::Timer;

pub struct Bus {
    pub cartridge: Cartridge,
    pub wram: [u8; 0x2000],
    pub hram: [u8; 0x7F],
    pub ppu: Ppu,
    pub timer: Timer,
    pub apu: Apu,
    pub joypad: Joypad,
    pub serial: Serial,
    pub ie: u8,
    pub if_reg: u8,
    pub boot_enabled: bool,
    pub boot_rom: Option<Box<[u8; 256]>>,
}

impl Bus {
    pub fn new(cartridge: Cartridge, boot: BootConfig) -> Self {
        let (boot_enabled, boot_rom) = match boot.mode {
            crate::boot::BootMode::Skip => (false, None),
            crate::boot::BootMode::Bios(path) => {
                match std::fs::read(&path) {
                    Ok(bytes) if bytes.len() == 256 => {
                        let mut arr = [0u8; 256];
                        arr.copy_from_slice(&bytes);
                        (true, Some(Box::new(arr)))
                    }
                    _ => (false, None),
                }
            }
        };
        Bus {
            cartridge,
            wram: [0u8; 0x2000],
            hram: [0u8; 0x7F],
            ppu: Ppu::new(),
            timer: Timer::new(),
            apu: Apu::new(),
            joypad: Joypad::new(),
            serial: Serial::new(true),
            ie: 0,
            if_reg: 0xE1,
            boot_enabled,
            boot_rom,
        }
    }

    /// Read a byte from the address space.
    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            // ROM region: boot ROM shadows the first 256 bytes while enabled.
            0x0000..=0x3FFF => {
                if self.boot_enabled && (0x0000..=0x00FF).contains(&addr) {
                    if let Some(rom) = &self.boot_rom {
                        return rom[addr as usize];
                    }
                }
                self.cartridge.read_rom(addr)
            }
            0x4000..=0x7FFF => self.cartridge.read_rom(addr),
            0x8000..=0x9FFF => self.ppu.read_vram(addr),
            0xA000..=0xBFFF => self.cartridge.read_ram(addr),
            // WRAM + echo
            0xC000..=0xDFFF => self.wram[(addr - 0xC000) as usize],
            0xE000..=0xFDFF => self.wram[(addr - 0xE000) as usize],
            0xFE00..=0xFE9F => self.ppu.read_oam(addr),
            0xFEA0..=0xFEFF => 0xFF,
            0xFF00..=0xFF7F => self.read_io(addr),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize],
            0xFFFF => self.ie,
        }
    }

    /// Write a byte to the address space.
    pub fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x0000..=0x3FFF => {
                if self.boot_enabled && (0x0000..=0x00FF).contains(&addr) {
                    // Boot ROM is read-only; ignore writes while enabled.
                    return;
                }
                self.cartridge.write_rom(addr, val);
            }
            0x4000..=0x7FFF => self.cartridge.write_rom(addr, val),
            0x8000..=0x9FFF => self.ppu.write_vram(addr, val),
            0xA000..=0xBFFF => self.cartridge.write_ram(addr, val),
            0xC000..=0xDFFF => self.wram[(addr - 0xC000) as usize] = val,
            0xE000..=0xFDFF => self.wram[(addr - 0xE000) as usize] = val,
            0xFE00..=0xFE9F => self.ppu.write_oam(addr, val),
            0xFEA0..=0xFEFF => {}
            0xFF00..=0xFF7F => self.write_io(addr, val),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize] = val,
            0xFFFF => self.ie = val,
        }
    }

    fn read_io(&self, addr: u16) -> u8 {
        match addr {
            0xFF00 => self.joypad.read_reg(),
            0xFF01 | 0xFF02 => self.serial.read_reg(addr),
            0xFF04..=0xFF07 => self.timer.read_reg(addr),
            0xFF0F => self.if_reg,
            0xFF10..=0xFF3F => self.apu.read_reg(addr),
            0xFF40..=0xFF4B => self.ppu.read_reg(addr),
            _ => 0xFF,
        }
    }

    fn write_io(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF00 => self.joypad.write_reg(val),
            0xFF01 | 0xFF02 => self.serial.write_reg(addr, val),
            0xFF04..=0xFF07 => self.timer.write_reg(addr, val),
            0xFF0F => self.if_reg = val,
            0xFF10..=0xFF3F => self.apu.write_reg(addr, val),
            0xFF46 => {
                // OAM DMA: copy 160 bytes from (val << 8) into OAM immediately.
                // This is the test-rom-friendly immediate form; scheduling is
                // not needed for correctness of the supported test ROMs.
                let src_base = (val as u16) << 8;
                let mut buf = [0u8; 160];
                for i in 0..160u16 {
                    buf[i as usize] = self.read(src_base.wrapping_add(i));
                }
                for i in 0..160u16 {
                    self.ppu.write_oam(0xFE00 + i, buf[i as usize]);
                }
            }
            0xFF40..=0xFF4B => self.ppu.write_reg(addr, val),
            0xFF50 => {
                // Disable boot ROM; the ROM is now visible at 0x0000-0x00FF.
                self.boot_enabled = false;
            }
            _ => {}
        }
    }

    /// Advance all peripherals by `cycles` T-cycles and OR in pending IF bits.
    pub fn step(&mut self, cycles: u32) {
        let mut irq: u8 = 0;
        irq |= self.ppu.step(cycles);
        irq |= self.timer.step(cycles);
        irq |= self.serial.step(cycles);
        self.apu.step(cycles);
        self.if_reg |= irq;
    }

    /// Request an interrupt by setting the corresponding IF bit.
    pub fn request_interrupt(&mut self, bit: u8) {
        self.if_reg |= 1 << bit;
    }

    /// Return the highest-priority (bit 0..4) interrupt vector if IE & IF
    /// have the matching bit set, else `None`.
    pub fn check_interrupts(&self) -> Option<u16> {
        let pending = self.ie & self.if_reg;
        if pending == 0 {
            return None;
        }
        for bit in 0..=4u8 {
            if (pending >> bit) & 1 == 1 {
                return Some(crate::interrupts::vector_for(bit));
            }
        }
        None
    }

    /// Push the current joypad state into the joypad peripheral.
    pub fn set_joypad(&mut self, state: JoypadState) {
        if self.joypad.set_state(state) {
            self.request_interrupt(crate::interrupts::JOYPAD);
        }
    }
}
