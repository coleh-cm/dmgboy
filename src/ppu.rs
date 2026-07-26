//! DMG Picture Processing Unit (PPU).
//!
//! Skeleton: registers, VRAM, OAM, and a 160x144 framebuffer exist. `step`
//! accumulates dots and signals a frame at 70224 dots. Rendering and the
//! STAT/LCD interrupt logic are filled in by the PPU task.

pub const SCREEN_W: usize = 160;
pub const SCREEN_H: usize = 144;

/// One byte per pixel: shade index 0..=3 (0 = white, 3 = black).
pub type FrameBuffer = [[u8; SCREEN_W]; SCREEN_H];

/// Total dots per DMG frame (154 scanlines * 456 T-cycles/line).
const DOTS_PER_FRAME: u32 = 70224;

pub struct Ppu {
    pub vram: [u8; 0x2000],
    pub oam: [u8; 0xA0],
    pub lcdc: u8,
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub dma: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wy: u8,
    pub wx: u8,
    pub framebuffer: FrameBuffer,
    pub dot: u32,
    pub frame_done: bool,
}

impl Ppu {
    pub fn new() -> Self {
        Ppu {
            vram: [0u8; 0x2000],
            oam: [0u8; 0xA0],
            lcdc: 0x91,
            stat: 0x85,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            dma: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            framebuffer: [[0u8; SCREEN_W]; SCREEN_H],
            dot: 0,
            frame_done: false,
        }
    }

    /// Read a PPU register in the 0xFF40-0xFF4B range.
    pub fn read_reg(&self, addr: u16) -> u8 {
        match addr {
            0xFF40 => self.lcdc,
            0xFF41 => self.stat,
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF46 => self.dma,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            _ => 0xFF,
        }
    }

    /// Write a PPU register in the 0xFF40-0xFF4B range.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF40 => self.lcdc = val,
            0xFF41 => self.stat = val,
            0xFF42 => self.scy = val,
            0xFF43 => self.scx = val,
            0xFF44 => self.ly = val,
            0xFF45 => self.lyc = val,
            0xFF46 => self.dma = val,
            0xFF47 => self.bgp = val,
            0xFF48 => self.obp0 = val,
            0xFF49 => self.obp1 = val,
            0xFF4A => self.wy = val,
            0xFF4B => self.wx = val,
            _ => {}
        }
    }

    /// Read VRAM in the 0x8000-0x9FFF range.
    pub fn read_vram(&self, addr: u16) -> u8 {
        let i = (addr & 0x1FFF) as usize;
        self.vram[i]
    }
    /// Write VRAM in the 0x8000-0x9FFF range.
    pub fn write_vram(&mut self, addr: u16, val: u8) {
        let i = (addr & 0x1FFF) as usize;
        self.vram[i] = val;
    }

    /// Read OAM in the 0xFE00-0xFE9F range.
    pub fn read_oam(&self, addr: u16) -> u8 {
        let i = (addr & 0xFF) as usize;
        if i < self.oam.len() {
            self.oam[i]
        } else {
            0xFF
        }
    }
    /// Write OAM in the 0xFE00-0xFE9F range.
    pub fn write_oam(&mut self, addr: u16, val: u8) {
        let i = (addr & 0xFF) as usize;
        if i < self.oam.len() {
            self.oam[i] = val;
        }
    }

    /// Advance by `cycles` T-cycles; return IF bits to set (bit0=VBlank, bit1=LCD).
    pub fn step(&mut self, cycles: u32) -> u8 {
        self.dot = self.dot.saturating_add(cycles);
        if self.dot >= DOTS_PER_FRAME {
            self.dot %= DOTS_PER_FRAME;
            self.frame_done = true;
        }
        0
    }

    /// Returns true if a frame completed since the last call, and resets the flag.
    pub fn frame_complete(&mut self) -> bool {
        let done = self.frame_done;
        self.frame_done = false;
        done
    }
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}
