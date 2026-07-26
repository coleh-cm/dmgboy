//! Terminal renderer using crossterm: raw mode + alternate screen, half-block
//! 2-pixel-per-cell vertical packing (144 framebuffer rows -> 72 terminal
//! rows), and 24-bit ANSI color per DMG shade.
//!
//! Keymap (see README for the user-facing list):
//!   Arrow keys = D-Pad   Z = A   X = B   Enter = Start
//!   Backspace = Select   Q / Esc = quit
//!
//! `poll` updates the renderer's `pub state: JoypadState` from pressed/released
//! keys but does NOT request the joypad interrupt itself (it only has the
//! `Joypad`, not the `Bus`). The main loop is expected to call
//! `gb.bus.set_joypad(renderer.state)` after `poll` so the interrupt fires.
//! This is a deliberate, documented limitation of the terminal path.

use crossterm::{
    cursor,
    execute,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, Stdout, Write};

use super::Renderer;
use crate::joypad::{Joypad, JoypadState};
use crate::ppu::{FrameBuffer, SCREEN_H, SCREEN_W};

/// 4-shade DMG palette mapped to ANSI 24-bit RGB colors.
/// Index 0 = lightest (white), 3 = darkest (black), per DMG convention.
const SHADES: [(u8, u8, u8); 4] = [
    (0xE0, 0xF0, 0xE0), // 0 = white
    (0x88, 0xC0, 0x70), // 1
    (0x30, 0x60, 0x50), // 2
    (0x08, 0x18, 0x1C), // 3 = black
];

pub struct TerminalRenderer {
    out: Stdout,
    initialized: bool,
    /// Current button state, updated by `poll` and read by the main loop to
    /// feed `Bus::set_joypad` (which is what requests the joypad interrupt).
    pub state: JoypadState,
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
            state: JoypadState::default(),
        })
    }

    fn shutdown(&mut self) {
        if self.initialized {
            let _ = execute!(self.out, cursor::Show, LeaveAlternateScreen);
            let _ = terminal::disable_raw_mode();
            self.initialized = false;
        }
    }
}

impl Renderer for TerminalRenderer {
    fn render(&mut self, fb: &FrameBuffer) {
        let (cols, rows) = terminal::size().unwrap_or((SCREEN_W as u16, (SCREEN_H / 2) as u16));
        let cols = cols as usize;
        let half_rows = (rows as usize).min(SCREEN_H / 2);
        if half_rows == 0 || cols == 0 {
            let _ = self.out.flush();
            return;
        }

        // Map terminal column x -> framebuffer column fx.
        // 1:1 when the terminal is at least 160 cols wide; otherwise sample.
        let width = cols.min(SCREEN_W);
        let fx = |x: usize| -> usize {
            if cols >= SCREEN_W {
                x
            } else {
                x * SCREEN_W / cols
            }
        };
        // Map terminal row r -> top framebuffer row top_y (bot_y = top_y + 1).
        // When half_rows == 72 this is exactly r*2; for fewer rows it samples
        // evenly across the 144 framebuffer rows.
        let top_y = |r: usize| -> usize {
            let y = r * SCREEN_H / half_rows;
            if y >= SCREEN_H {
                SCREEN_H - 1
            } else {
                y
            }
        };

        let mut buf = String::with_capacity(width * half_rows * 32 + 16);
        // Cursor home (1,1) — cheaper than a full clear every frame.
        buf.push_str("\x1b[H");

        for r in 0..half_rows {
            let ty = top_y(r);
            let by = if ty + 1 < SCREEN_H { ty + 1 } else { ty };
            for x in 0..width {
                let top = fb[ty][fx(x)] & 0x03;
                let bot = fb[by][fx(x)] & 0x03;
                let (tr, tg, tb) = SHADES[top as usize];
                let (br, bg, bb) = SHADES[bot as usize];
                // Upper half block '▀' painted with fg=top pixel, bg=bottom pixel.
                buf.push_str(&format!(
                    "\x1b[38;2;{};{};{}m\x1b[48;2;{};{};{}m▀",
                    tr, tg, tb, br, bg, bb
                ));
            }
            // Reset attributes at the end of each row to avoid bleed.
            buf.push_str("\x1b[0m");
            if r + 1 < half_rows {
                buf.push('\n');
            }
        }

        let _ = self.out.write_all(buf.as_bytes());
        let _ = self.out.flush();
    }

    fn poll(&mut self, _joypad: &mut Joypad) -> bool {
        use crossterm::event::{poll, read, Event, KeyCode, KeyEventKind};
        use std::time::Duration;

        // Drain all pending input events without blocking.
        while let Ok(true) = poll(Duration::ZERO) {
            let ev = match read() {
                Ok(e) => e,
                Err(_) => break,
            };
            if let Event::Key(k) = ev {
                // Determine which button (if any) this key maps to.
                let button: Option<fn(&mut JoypadState) -> &mut bool> = match k.code {
                    KeyCode::Up => Some(|s| &mut s.up),
                    KeyCode::Down => Some(|s| &mut s.down),
                    KeyCode::Left => Some(|s| &mut s.left),
                    KeyCode::Right => Some(|s| &mut s.right),
                    KeyCode::Char('z') | KeyCode::Char('Z') => Some(|s| &mut s.a),
                    KeyCode::Char('x') | KeyCode::Char('X') => Some(|s| &mut s.b),
                    KeyCode::Enter => Some(|s| &mut s.start),
                    KeyCode::Backspace => Some(|s| &mut s.select),
                    KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => {
                        // Quit requested.
                        return false;
                    }
                    _ => None,
                };
                if let Some(get) = button {
                    let pressed = !matches!(k.kind, KeyEventKind::Release);
                    *get(&mut self.state) = pressed;
                }
            }
        }

        // The joypad interrupt is requested by the main loop via
        // `Bus::set_joypad(self.state)`; we deliberately do not call
        // `joypad.set_state` here so that path stays the single source of truth.
        true
    }

    fn finish(&mut self) {
        self.shutdown();
    }
}

impl Drop for TerminalRenderer {
    fn drop(&mut self) {
        self.shutdown();
    }
}
