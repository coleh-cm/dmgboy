//! Game Boy timer (DIV / TIMA / TMA / TAC).
//!
//! DMG timer model:
//!   * A 16-bit DIV counter increments every T-cycle. FF04 reads the upper 8
//!     bits (`div >> 8`).
//!   * FF05 (TIMA) increments on the falling edge of a selected bit of the DIV
//!     counter while TAC bit 2 (enable) is set.
//!   * TAC bits 0-1 select the clock: 0 => bit 9 (4096 Hz), 1 => bit 3
//!     (262144 Hz), 2 => bit 5 (65536 Hz), 3 => bit 7 (16384 Hz).
//!   * On TIMA overflow (0xFF -> 0x00) TIMA is reloaded from TMA and the timer
//!     interrupt (IF bit 2) is requested.
//!   * Writing FF04 resets the DIV counter to 0.

pub struct Timer {
    /// 16-bit DIV counter, incremented every T-cycle.
    pub div: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    /// Reserved for compatibility with the skeleton; unused by this impl.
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

    /// Bit of the DIV counter selected by TAC bits 0-1.
    fn selected_bit(&self) -> u32 {
        match self.tac & 0x03 {
            0 => 9,  // 4096 Hz  -> every 1024 T-cycles
            1 => 3,  // 262144 Hz -> every 16 T-cycles
            2 => 5,  // 65536 Hz  -> every 64 T-cycles
            3 => 7,  // 16384 Hz  -> every 256 T-cycles
            _ => 9,
        }
    }

    /// Read a timer register in the 0xFF04-0xFF07 range.
    pub fn read_reg(&self, addr: u16) -> u8 {
        match addr {
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            _ => 0xFF,
        }
    }

    /// Write a timer register in the 0xFF04-0xFF07 range.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF04 => {
                // Writing DIV resets the whole 16-bit counter.
                self.div = 0;
            }
            0xFF05 => self.tima = val,
            0xFF06 => self.tma = val,
            0xFF07 => self.tac = val & 0x07,
            _ => {}
        }
    }

    /// Advance by `cycles` T-cycles; return IF bit 2 set if TIMER fired.
    ///
    /// TIMA increments on every 1->0 (falling) transition of the DIV counter
    /// bit selected by TAC, while TAC enable is set. Falling edges of bit N
    /// occur each time the DIV counter crosses a multiple of `2^(N+1)`.
    pub fn step(&mut self, cycles: u32) -> u8 {
        let mut irq: u8 = 0;
        let enable = (self.tac & 0x04) != 0;

        if enable && cycles != 0 {
            let bit = self.selected_bit();
            let period: u32 = 1u32 << (bit + 1);
            let start = self.div as u32;
            let end = start.wrapping_add(cycles);

            // Number of multiples of `period` in the half-open interval
            // (start, end] == number of falling edges of the selected bit.
            let edges = (end / period).saturating_sub(start / period);

            for _ in 0..edges {
                self.tima = self.tima.wrapping_add(1);
                if self.tima == 0 {
                    self.tima = self.tma;
                    irq |= 1 << 2;
                }
            }
        }

        self.div = self.div.wrapping_add(cycles as u16);
        irq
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div_reads_upper_byte_and_increments() {
        let mut t = Timer::new();
        // 256 T-cycles => DIV upper byte should be 1.
        t.step(256);
        assert_eq!(t.read_reg(0xFF04), 1);
        t.step(256);
        assert_eq!(t.read_reg(0xFF04), 2);
    }

    #[test]
    fn div_resets_on_ff04_write() {
        let mut t = Timer::new();
        t.step(0x1234);
        assert_ne!(t.read_reg(0xFF04), 0);
        t.write_reg(0xFF04, 0x00);
        assert_eq!(t.read_reg(0xFF04), 0);
        assert_eq!(t.div, 0);
    }

    #[test]
    fn tac_upper_bits_read_as_1() {
        let t = Timer::new();
        assert_eq!(t.read_reg(0xFF07), 0xF8);
        let mut t = Timer::new();
        t.write_reg(0xFF07, 0x05);
        assert_eq!(t.read_reg(0xFF07), 0xFD);
    }

    #[test]
    fn tima_overflows_reloads_tma_and_requests_interrupt() {
        let mut t = Timer::new();
        // TMA = 0xAB, TAC = 0x05 (enable + clock select 1 => bit 3, every 16 T).
        t.write_reg(0xFF06, 0xAB);
        t.write_reg(0xFF07, 0x05);
        // Wind TIMA up to 0xFF by writing it directly (we test reload, not the
        // full count here).
        t.write_reg(0xFF05, 0xFF);

        // One falling edge of bit 3 occurs every 16 T-cycles (at div = 16, 32, ...).
        // Step 16 cycles from div=0: the edge at div=16 increments TIMA from
        // 0xFF -> 0x00 (overflow) -> reload TMA, request interrupt.
        let mut irq = 0u8;
        // Advance in small chunks to be realistic; total 16 cycles.
        for _ in 0..4 {
            irq |= t.step(4);
        }
        assert_eq!(t.read_reg(0xFF05), 0xAB, "TIMA should be reloaded from TMA");
        assert_ne!(irq & (1 << 2), 0, "TIMER interrupt bit should be set");
    }

    #[test]
    fn tima_counts_at_selected_clock() {
        let mut t = Timer::new();
        // TAC = 0x04 (enable, clock select 0 => bit 9, every 1024 T-cycles).
        t.write_reg(0xFF07, 0x04);
        // 1023 cycles: no falling edge yet (edge at div=1024).
        t.step(1023);
        assert_eq!(t.read_reg(0xFF05), 0);
        // One more cycle hits div=1024 -> falling edge -> TIMA=1.
        t.step(1);
        assert_eq!(t.read_reg(0xFF05), 1);
        // Another 1024 cycles -> second edge -> TIMA=2.
        t.step(1024);
        assert_eq!(t.read_reg(0xFF05), 2);
    }

    #[test]
    fn timer_disabled_does_not_increment_tima() {
        let mut t = Timer::new();
        t.write_reg(0xFF05, 0x10);
        t.write_reg(0xFF07, 0x00); // disable
        t.step(4096);
        assert_eq!(t.read_reg(0xFF05), 0x10);
    }
}
