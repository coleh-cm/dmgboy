//! Renderer abstraction: terminal (crossterm) and headless implementations.

pub mod headless;
#[cfg(feature = "terminal")]
pub mod terminal;

use crate::joypad::Joypad;
use crate::ppu::FrameBuffer;

/// Anything that can display a frame and poll input.
pub trait Renderer {
    /// Render the given framebuffer to the output device.
    fn render(&mut self, fb: &FrameBuffer);
    /// Poll input into `joypad`; return `false` to request quit.
    fn poll(&mut self, joypad: &mut Joypad) -> bool;
    /// Called once before the renderer is dropped.
    fn finish(&mut self) {}
}
