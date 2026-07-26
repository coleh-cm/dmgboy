//! Terminal renderer using crossterm: raw mode, alternate screen, half-block
//! 2-pixel-per-cell vertical packing (144 rows -> 72 terminal rows), 24-bit
//! ANSI color per DMG shade.
//!
//! Skeleton: sets up the terminal and tears it down cleanly in `finish`.
//! Input decode + actual frame drawing are filled in by the renderer task.

use crossterm::{
    cursor,
    execute,
    style::{Color, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, Stdout, Write};

use super::Renderer;
use crate::joypad::Joypad;
use crate::ppu::FrameBuffer;

/// 4-shade DMG palette mapped to ANSI 24-bit colors.
const SHADES: [(u8, u8, u8); 4] = [
    (0xE0, 0xF0, 0xE0), // 0 = white
    (0x88, 0xC0, 0x70), // 1
    (0x30, 0x60, 0x50), // 2
    (0x08, 0x18, 0x1C), // 3 = black
];

pub struct TerminalRenderer {
    out: Stdout,
    initialized: bool,
}

impl TerminalRenderer {
    pub fn new() -> io::Result<Self> {
        let mut out = io::stdout();
        terminal::enable_raw_mode()?;
        execute!(
            out,
            EnterAlternateScreen,
            Clear(ClearType::All),
            cursor::Hide
        )?;
        Ok(TerminalRenderer {
            out,
            initialized: true,
        })
    }

    fn shade_to_color(shade: u8) -> Color {
        let i = (shade & 0x03) as usize;
        let (r, g, b) = SHADES[i];
        Color::Rgb { r, g, b }
    }
}

impl Renderer for TerminalRenderer {
    fn render(&mut self, fb: &FrameBuffer) {
        // Skeleton: write a blank frame using half-block rows.
        // The renderer task replaces this with full half-block packing.
        for _row in (0..crate::ppu::SCREEN_H).step_by(2) {
            let _ = SetForegroundColor(Color::Reset);
        }
        let _ = self.out.flush();
    }

    fn poll(&mut self, _joypad: &mut Joypad) -> bool {
        // Skeleton: never quit on its own. Renderer task wires keyboard input.
        true
    }

    fn finish(&mut self) {
        if self.initialized {
            let _ = execute!(self.out, cursor::Show, LeaveAlternateScreen);
            let _ = terminal::disable_raw_mode();
            self.initialized = false;
        }
    }
}

impl Drop for TerminalRenderer {
    fn drop(&mut self) {
        self.finish();
    }
}
