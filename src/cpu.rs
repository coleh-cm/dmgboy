//! Sharp LR35902 CPU for the DMG emulator.
//!
//! This module exposes the register file and the per-instruction step entry
//! point. The skeleton implementation here returns a fixed 4 T-cycles per step
//! and advances PC by one; the parallel CPU task fills in the real decode.

/// Bit positions of flags inside the F register.
const FLAG_Z: u8 = 0b1000_0000;
const FLAG_N: u8 = 0b0100_0000;
const FLAG_H: u8 = 0b0010_0000;
const FLAG_C: u8 = 0b0001_0000;

/// Sharp LR35902 CPU register file and control state.
pub struct Cpu {
    pub a: u8,
    f: u8,
    pub b: u8,
    c: u8,
    pub d: u8,
    e: u8,
    pub h: u8,
    l: u8,
    pub sp: u16,
    pub pc: u16,
    /// Interrupt Master Enable flag.
    pub ime: bool,
    /// Set by EI; IME is enabled after the next instruction completes.
    pub ei_scheduled: bool,
    /// CPU is halted waiting for an interrupt.
    pub halted: bool,
    /// HALT bug (delayed interrupt racing with HALT) is active.
    pub halt_bug: bool,
    /// Total T-cycles executed (diagnostic only).
    pub cycle_count: u64,
}

impl Cpu {
    /// Create a CPU in the canonical post-boot (skip BIOS) DMG state.
    pub fn new_skip_boot() -> Self {
        Cpu {
            a: 0x01,
            f: 0xB0,
            b: 0x00,
            c: 0x13,
            d: 0x00,
            e: 0xD8,
            h: 0x01,
            l: 0x4D,
            sp: 0xFFFE,
            pc: 0x0100,
            ime: false,
            ei_scheduled: false,
            halted: false,
            halt_bug: false,
            cycle_count: 0,
        }
    }

    /// 16-bit AF pair (A in high byte, F in low byte).
    pub fn af(&self) -> u16 {
        ((self.a as u16) << 8) | (self.f as u16)
    }
    pub fn set_af(&mut self, v: u16) {
        self.a = (v >> 8) as u8;
        self.f = (v & 0xFF) as u8;
    }
    pub fn bc(&self) -> u16 {
        ((self.b as u16) << 8) | (self.c as u16)
    }
    pub fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = (v & 0xFF) as u8;
    }
    pub fn de(&self) -> u16 {
        ((self.d as u16) << 8) | (self.e as u16)
    }
    pub fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = (v & 0xFF) as u8;
    }
    pub fn hl(&self) -> u16 {
        ((self.h as u16) << 8) | (self.l as u16)
    }
    pub fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = (v & 0xFF) as u8;
    }

    // Flag accessors -----------------------------------------------------
    pub fn flag_z(&self) -> bool {
        self.f & FLAG_Z != 0
    }
    pub fn set_flag_z(&mut self, v: bool) {
        if v {
            self.f |= FLAG_Z;
        } else {
            self.f &= !FLAG_Z;
        }
    }
    pub fn flag_n(&self) -> bool {
        self.f & FLAG_N != 0
    }
    pub fn set_flag_n(&mut self, v: bool) {
        if v {
            self.f |= FLAG_N;
        } else {
            self.f &= !FLAG_N;
        }
    }
    pub fn flag_h(&self) -> bool {
        self.f & FLAG_H != 0
    }
    pub fn set_flag_h(&mut self, v: bool) {
        if v {
            self.f |= FLAG_H;
        } else {
            self.f &= !FLAG_H;
        }
    }
    pub fn flag_c(&self) -> bool {
        self.f & FLAG_C != 0
    }
    pub fn set_flag_c(&mut self, v: bool) {
        if v {
            self.f |= FLAG_C;
        } else {
            self.f &= !FLAG_C;
        }
    }

    /// Execute one instruction, returning the number of T-cycles consumed.
    ///
    /// Skeleton: advance PC by one and report 4 T-cycles. The CPU task
    /// replaces this with full decode + Bus interaction.
    pub fn step(&mut self, _bus: &mut crate::bus::Bus) -> u32 {
        self.pc = self.pc.wrapping_add(1);
        self.cycle_count = self.cycle_count.saturating_add(4);
        4
    }
}
