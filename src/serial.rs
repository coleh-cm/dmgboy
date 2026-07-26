//! Serial transfer unit (FF01 / FF02).
//!
//! Implements Blargg-compatible serial capture. The skeleton supports the
//! "fast" transfer mode used by test ROMs: writing SC with bit 7 set
//! immediately latches SB into the output buffer and requests the serial
//! interrupt. Timed mode is a stub until the serial task fills it in.

pub struct Serial {
    /// SB register (FF01): shift byte.
    pub sb: u8,
    /// SC register (FF02): transfer control.
    pub sc: u8,
    transfer_pending: bool,
    fast: bool,
    remaining: u32,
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
                if self.fast && (val & 0x80) != 0 {
                    // Fast path: complete immediately (Blargg test-rom mode).
                    self.complete_transfer();
                } else if (val & 0x80) != 0 {
                    self.transfer_pending = true;
                    self.remaining = 4096;
                } else {
                    self.transfer_pending = false;
                    self.remaining = 0;
                }
            }
            _ => {}
        }
    }

    fn complete_transfer(&mut self) {
        self.output.push(self.sb as char);
        self.sb = 0;
        self.sc &= 0x7F;
        self.transfer_pending = false;
        self.remaining = 0;
    }

    /// Advance by `cycles` T-cycles; return IF bit 3 set on transfer completion.
    pub fn step(&mut self, cycles: u32) -> u8 {
        if self.transfer_pending {
            if cycles >= self.remaining {
                self.complete_transfer();
                return 1 << 3;
            } else {
                self.remaining -= cycles;
            }
        }
        0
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
