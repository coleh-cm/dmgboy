//! Headless renderer: ignores the framebuffer, never requests quit.
//!
//! Used by the lib `run_headless` runner via direct Gameboy stepping rather
//! than the renderer loop; kept here so the `Renderer` trait is always
//! constructible even without the `terminal` feature.

use super::Renderer;
use crate::joypad::Joypad;
use crate::ppu::FrameBuffer;

#[derive(Default)]
pub struct HeadlessRenderer;

impl Renderer for HeadlessRenderer {
    fn render(&mut self, _fb: &FrameBuffer) {}
    fn poll(&mut self, _joypad: &mut Joypad) -> bool {
        true
    }
    fn finish(&mut self) {}
}
