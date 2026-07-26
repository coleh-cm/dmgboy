//! Game Boy timer (DIV / TIMA / TMA / TAC).
//!
//! Skeleton: registers are stored and returned; `step` is a no-op until the
//! timer task implements DIV tick + TIMA overflow.

pub struct Timer {
    pub div: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    pub internal: u32,
}

impl Timer {
    pub fn new() -> Self {
        Timer {
            div: 0,
            tima: 0,
            tma: 0,
            tac: 0,
            internal: 0,
        }
    }

    /// Read a timer register in the 0xFF04-0xFF07 range.
    pub fn read_reg(&self, addr: u16) -> u8 {
        match addr {
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac,
            _ => 0xFF,
        }
    }

    /// Write a timer register in the 0xFF04-0xFF07 range.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF04 => self.div = 0,
            0xFF05 => self.tima = val,
            0xFF06 => self.tma = val,
            0xFF07 => self.tac = val,
            _ => {}
        }
    }

    /// Advance by `cycles` T-cycles; return IF bit 2 set if TIMER fired.
    pub fn step(&mut self, _cycles: u32) -> u8 {
        // Skeleton: no TIMA overflow behaviour.
        0
    }

    /// Reset the DIV register to 0 (also triggered by writes to 0xFF04).
    pub fn reset_div(&mut self) {
        self.div = 0;
    }
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}
