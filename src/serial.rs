//! Serial transfer unit (FF01 / FF02).
//!
//! Implements Blargg-compatible serial capture. Supports two modes:
//!   * `fast` (test-rom mode): writing SC with bit 7 set completes the
//!     transfer immediately, latching SB into the output buffer. The serial
//!     interrupt (IF bit 3) is reported on the next `step` call.
//!   * timed mode: a transfer started by writing SC with bit 7 set completes
//!     after 8 * 512 = 4096 T-cycles (the standard 8 machine cycles at the
//!     internal clock).
//!
//! At completion: SB is pushed to the output buffer (as a `char`), SB is
//! cleared, SC bit 7 is cleared, and the serial interrupt (bit 3) is
//! requested.

pub struct Serial {
    /// SB register (FF01): shift byte.
    pub sb: u8,
    /// SC register (FF02): transfer control.
    pub sc: u8,
    transfer_pending: bool,
    fast: bool,
    remaining: u32,
    /// A completed transfer is waiting to report the serial interrupt.
    pending_irq: bool,
    /// Captured ASCII output from completed transfers.
    pub output: String,
}

impl Serial {
    /// `fast` enables immediate completion on SC bit-7 write (test-rom mode).
    pub fn new(fast: bool) -> Self {
        Serial {
            sb: 0,
            sc: 0,
            transfer_pending: false,
            fast,
            remaining: 0,
            pending_irq: false,
            output: String::new(),
        }
    }

    /// Read a serial register in the 0xFF01-0xFF02 range.
    pub fn read_reg(&self, addr: u16) -> u8 {
        match addr {
            0xFF01 => self.sb,
            0xFF02 => self.sc,
            _ => 0xFF,
        }
    }

    /// Write a serial register in the 0xFF01-0xFF02 range.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF01 => self.sb = val,
            0xFF02 => {
                self.sc = val;
                if (val & 0x80) != 0 {
                    if self.fast {
                        // Fast path: complete immediately (Blargg test-rom mode).
                        self.complete_transfer();
                    } else {
                        self.transfer_pending = true;
                        self.remaining = 4096;
                    }
                } else {
                    self.transfer_pending = false;
                    self.remaining = 0;
                }
            }
            _ => {}
        }
    }

    fn complete_transfer(&mut self) {
        // Blargg outputs ASCII (with \n and \r); pushing the raw byte as a
        // char captures every byte exactly.
        self.output.push(self.sb as u8 as char);
        self.sb = 0;
        self.sc &= 0x7F;
        self.transfer_pending = false;
        self.remaining = 0;
        self.pending_irq = true;
    }

    /// Advance by `cycles` T-cycles; return IF bit 3 set on transfer completion.
    pub fn step(&mut self, cycles: u32) -> u8 {
        if self.transfer_pending {
            if cycles >= self.remaining {
                self.complete_transfer();
            } else {
                self.remaining -= cycles;
            }
        }
        let mut irq = 0u8;
        if self.pending_irq {
            self.pending_irq = false;
            irq |= 1 << 3;
        }
        irq
    }

    /// Drain and return the accumulated serial output.
    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.output)
    }
}

impl Default for Serial {
    fn default() -> Self {
        Self::new(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_mode_captures_byte_and_requests_interrupt() {
        let mut s = Serial::new(true);
        s.write_reg(0xFF01, b'P');
        s.write_reg(0xFF02, 0x81); // bit7 set, bit0 internal clock
        // Transfer already completed in fast mode; SC bit7 cleared.
        assert_eq!(s.read_reg(0xFF02) & 0x80, 0);
        let irq = s.step(4);
        assert_ne!(irq & (1 << 3), 0, "serial interrupt bit 3 should be set");
        assert_eq!(s.take_output(), "P");
    }

    #[test]
    fn fast_mode_multiple_bytes() {
        let mut s = Serial::new(true);
        for &b in b"Hi\n" {
            s.write_reg(0xFF01, b);
            s.write_reg(0xFF02, 0x80);
            s.step(4);
        }
        assert_eq!(s.take_output(), "Hi\n");
    }

    #[test]
    fn timed_mode_completes_after_4096_cycles() {
        let mut s = Serial::new(false);
        s.write_reg(0xFF01, b'X');
        s.write_reg(0xFF02, 0x81);
        // Not yet complete.
        let irq = s.step(4000);
        assert_eq!(irq & (1 << 3), 0);
        assert_eq!(s.take_output(), "");
        // Crossing 4096 completes it.
        let irq = s.step(100);
        assert_ne!(irq & (1 << 3), 0);
        assert_eq!(s.take_output(), "X");
        assert_eq!(s.read_reg(0xFF02) & 0x80, 0);
    }

    #[test]
    fn read_write_sb_sc() {
        let mut s = Serial::new(true);
        s.write_reg(0xFF01, 0x42);
        assert_eq!(s.read_reg(0xFF01), 0x42);
        s.write_reg(0xFF02, 0x00);
        assert_eq!(s.read_reg(0xFF02), 0x00);
    }
}
