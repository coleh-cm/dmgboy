//! DMG interrupt bit assignments and handler vector addresses.

/// IF/IE bit 0: VBlank.
pub const VBLANK: u8 = 0;
/// IF/IE bit 1: LCD (STAT).
pub const LCD: u8 = 1;
/// IF/IE bit 2: Timer.
pub const TIMER: u8 = 2;
/// IF/IE bit 3: Serial.
pub const SERIAL: u8 = 3;
/// IF/IE bit 4: Joypad.
pub const JOYPAD: u8 = 4;

/// Handler address for the VBlank interrupt.
pub const VEC_VBLANK: u16 = 0x40;
/// Handler address for the LCD/STAT interrupt.
pub const VEC_LCD: u16 = 0x48;
/// Handler address for the Timer interrupt.
pub const VEC_TIMER: u16 = 0x50;
/// Handler address for the Serial interrupt.
pub const VEC_SERIAL: u16 = 0x58;
/// Handler address for the Joypad interrupt.
pub const VEC_JOYPAD: u16 = 0x60;

/// Map an IF/IE bit index (0..=4) to its handler vector address.
pub fn vector_for(bit: u8) -> u16 {
    match bit {
        VBLANK => VEC_VBLANK,
        LCD => VEC_LCD,
        TIMER => VEC_TIMER,
        SERIAL => VEC_SERIAL,
        JOYPAD => VEC_JOYPAD,
        _ => 0x00,
    }
}

/// Inverse of [`vector_for`]: map a handler vector address back to its
/// IF/IE bit index (0..=4). Used by the CPU to clear the serviced bit in
/// `Bus::if_reg` after dispatching to the vector.
pub fn bit_for_vector(vec: u16) -> u8 {
    match vec {
        VEC_VBLANK => VBLANK,
        VEC_LCD => LCD,
        VEC_TIMER => TIMER,
        VEC_SERIAL => SERIAL,
        VEC_JOYPAD => JOYPAD,
        _ => 0,
    }
}
