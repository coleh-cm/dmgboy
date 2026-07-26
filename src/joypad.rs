//! Joypad (FF00) input handling.
//!
//! Skeleton: stores button state and the action/direction select bits.
//! Returns 0xFF (no buttons pressed) from the input read until the joypad
//! task implements the real decode.

#[derive(Clone, Copy, Default, Debug)]
pub struct JoypadState {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub a: bool,
    pub b: bool,
    pub start: bool,
    pub select: bool,
}

pub struct Joypad {
    pub state: JoypadState,
    /// Selecting the action button group (bit 4 low).
    pub select_action: bool,
    /// Selecting the direction button group (bit 5 low).
    pub select_direction: bool,
}

impl Joypad {
    pub fn new() -> Self {
        Joypad {
            state: JoypadState::default(),
            select_action: false,
            select_direction: false,
        }
    }

    /// Read the joypad register (FF00).
    pub fn read_reg(&self) -> u8 {
        // Skeleton: report no buttons pressed.
        let mut v: u8 = 0xCF;
        if !self.select_action {
            v |= 0x00;
        }
        if !self.select_direction {
            v |= 0x00;
        }
        // Buttons released (bits 0-3 high).
        v |= 0x0F;
        v
    }

    /// Write the joypad register (FF00) select bits.
    pub fn write_reg(&mut self, val: u8) {
        self.select_action = (val & 0x20) == 0;
        self.select_direction = (val & 0x10) == 0;
    }

    /// Update button state. Returns true if a joypad interrupt should fire.
    pub fn set_state(&mut self, state: JoypadState) -> bool {
        let pressed_now = (state.a || state.b || state.start || state.select)
            || (state.up || state.down || state.left || state.right);
        let pressed_before = (self.state.a || self.state.b || self.state.start || self.state.select)
            || (self.state.up || self.state.down || self.state.left || self.state.right);
        self.state = state;
        pressed_now && !pressed_before
    }
}

impl Default for Joypad {
    fn default() -> Self {
        Self::new()
    }
}
