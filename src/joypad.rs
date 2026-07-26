//! Joypad (FF00) input handling.
//!
//! FF00 layout:
//!   bit 7,6 : read as 1
//!   bit 5   : 0 = action button group selected
//!   bit 4   : 0 = direction button group selected
//!   bits 3-0: state of the selected group (0 = pressed, 1 = unpressed)
//!
//! Action group:    bit3=Start, bit2=Select, bit1=B, bit0=A
//! Direction group: bit3=Down,  bit2=Up,    bit1=Left, bit0=Right
//!
//! A joypad interrupt (IF bit 4) is requested on a high-to-low
//! (unpressed -> pressed) transition of any button in a currently-selected
//! group.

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
    /// Selecting the action button group (bit 5 low).
    pub select_action: bool,
    /// Selecting the direction button group (bit 4 low).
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
        // bit 7,6 read as 1.
        let mut v: u8 = 0xC0;
        // bit 5 = 0 when action group selected, 1 otherwise.
        if !self.select_action {
            v |= 0x20;
        }
        // bit 4 = 0 when direction group selected, 1 otherwise.
        if !self.select_direction {
            v |= 0x10;
        }

        // Build the selected input bits. 0 = pressed, 1 = unpressed.
        // If a group is selected, its pressed buttons clear the
        // corresponding bit. If both groups are selected, real hardware ANDs
        // them together, which the `&=` below reproduces.
        let mut low: u8 = 0x0F;
        if self.select_action {
            let mut action: u8 = 0x0F;
            if self.state.start {
                action &= !0x08;
            }
            if self.state.select {
                action &= !0x04;
            }
            if self.state.b {
                action &= !0x02;
            }
            if self.state.a {
                action &= !0x01;
            }
            low &= action;
        }
        if self.select_direction {
            let mut dir: u8 = 0x0F;
            if self.state.down {
                dir &= !0x08;
            }
            if self.state.up {
                dir &= !0x04;
            }
            if self.state.left {
                dir &= !0x02;
            }
            if self.state.right {
                dir &= !0x01;
            }
            low &= dir;
        }
        v |= low;
        v
    }

    /// Write the joypad register (FF00) select bits.
    pub fn write_reg(&mut self, val: u8) {
        self.select_action = (val & 0x20) == 0;
        self.select_direction = (val & 0x10) == 0;
    }

    /// Update button state. Returns true if a joypad interrupt should fire
    /// (a high-to-low transition of a button in a currently-selected group).
    pub fn set_state(&mut self, state: JoypadState) -> bool {
        let old = self.state;
        self.state = state;

        let action_edge = (state.start && !old.start)
            || (state.select && !old.select)
            || (state.b && !old.b)
            || (state.a && !old.a);
        let direction_edge = (state.down && !old.down)
            || (state.up && !old.up)
            || (state.left && !old.left)
            || (state.right && !old.right);

        (self.select_action && action_edge) || (self.select_direction && direction_edge)
    }
}

impl Default for Joypad {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_directions_press_down() {
        let mut j = Joypad::new();
        // Select direction group only: bit5=1, bit4=0 => 0x20.
        j.write_reg(0x20);
        assert!(j.select_direction);
        assert!(!j.select_action);

        let mut s = JoypadState::default();
        s.down = true;
        // Edge: unpressed -> pressed on a selected button => interrupt fires.
        assert!(j.set_state(s));
        // Read: bit3 (Down) should be 0 (pressed), bits 0-2 = 1, bit4=0
        // (direction selected), bit5=1 (action not selected), bits 6-7=1.
        let r = j.read_reg();
        assert_eq!(r & 0x08, 0, "Down pressed => bit3 low");
        assert_eq!(r & 0x07, 0x07);
        assert_eq!(r & 0x10, 0, "direction selected => bit4 low");
        assert_eq!(r & 0x20, 0x20, "action not selected => bit5 high");
        assert_eq!(r & 0xC0, 0xC0);
    }

    #[test]
    fn no_interrupt_when_group_not_selected() {
        let mut j = Joypad::new();
        // Select action group only: bit5=0, bit4=1 => 0x10.
        j.write_reg(0x10);
        assert!(j.select_action);
        assert!(!j.select_direction);

        let mut s = JoypadState::default();
        s.down = true;
        // Down is in the direction group, which is not selected => no interrupt.
        assert!(!j.set_state(s));
    }

    #[test]
    fn no_interrupt_on_release_or_hold() {
        let mut j = Joypad::new();
        j.write_reg(0x20); // directions
        let mut s = JoypadState::default();
        s.down = true;
        assert!(j.set_state(s)); // press edge fires
        // Pressing again (holding) must not fire.
        assert!(!j.set_state(s));
        // Releasing must not fire.
        s.down = false;
        assert!(!j.set_state(s));
    }

    #[test]
    fn action_group_read_mapping() {
        let mut j = Joypad::new();
        j.write_reg(0x10); // action group selected (bit5=0)
        let mut s = JoypadState::default();
        s.a = true;
        s.start = true;
        j.set_state(s);
        let r = j.read_reg();
        // bit0 (A) and bit3 (Start) low; bits 1,2 high.
        assert_eq!(r & 0x0F, 0b0110);
    }

    #[test]
    fn neither_selected_reads_high() {
        let j = Joypad::new();
        // No group selected (default select_action=false, select_direction=false
        // means bits 4 and 5 read 1).
        let r = j.read_reg();
        assert_eq!(r & 0x0F, 0x0F);
        assert_eq!(r & 0x30, 0x30);
    }
}
