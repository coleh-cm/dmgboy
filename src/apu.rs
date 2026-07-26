//! DMG audio processing unit (APU).
//!
//! Skeleton: stores the channel registers in a fixed-size buffer and no-ops
//! step. The APU task fills in the four channels + frame sequencer; for
//! headless/test runs sound is unimplemented and that is acceptable.

const NUM_REGS: usize = 0x30; // FF10..FF3F inclusive (0x40 would be 0..0x40; here 0x10..0x40 = 0x30)

pub struct Apu {
    /// Raw register storage for FF10-FF3F (indexed by `addr - 0xFF10`).
    pub regs: [u8; NUM_REGS],
    /// NR52 master enable (FF26 bit 7).
    pub enabled: bool,
}

impl Apu {
    pub fn new() -> Self {
        Apu {
            regs: [0u8; NUM_REGS],
            enabled: false,
        }
    }

    /// Read an APU register in the 0xFF10-0xFF3F range.
    pub fn read_reg(&self, addr: u16) -> u8 {
        if addr == 0xFF26 {
            // NR52: report master-enable bit, no channels active in skeleton.
            return if self.enabled { 0x80 } else { 0x00 } | 0x70;
        }
        if (0xFF10..=0xFF3F).contains(&addr) {
            return self.reg_usize(addr);
        }
        0xFF
    }

    /// Write an APU register in the 0xFF10-0xFF3F range.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        if addr == 0xFF26 {
            self.enabled = (val & 0x80) != 0;
            return;
        }
        if (0xFF10..=0xFF3F).contains(&addr) {
            let i = (addr - 0xFF10) as usize;
            self.regs[i] = val;
        }
    }

    fn reg_usize(&self, addr: u16) -> u8 {
        let i = (addr - 0xFF10) as usize;
        self.regs[i]
    }

    /// Advance the APU by `cycles` T-cycles. Headless-safe no-op.
    pub fn step(&mut self, _cycles: u32) {}
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}
