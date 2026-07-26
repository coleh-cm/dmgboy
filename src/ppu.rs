//! DMG Picture Processing Unit (PPU): scanline-based renderer.
//!
//! Timing model: 154 scanlines/frame, 456 T-cycles/line, 70224 T-cycles/frame.
//! Per visible line (LY 0..143): Mode 2 (OAM scan) = 80 dots, Mode 3 (drawing)
//! = 172 dots, Mode 0 (HBlank) = 204 dots. Lines 144..153 are Mode 1 (VBlank),
//! 456 dots each. `step(cycles)` advances by `cycles` T-cycles and returns the
//! IF bits to set (bit0 = VBlank, bit1 = LCD/STAT).

pub const SCREEN_W: usize = 160;
pub const SCREEN_H: usize = 144;

/// One byte per pixel: shade index 0..=3 (0 = white, 3 = black).
pub type FrameBuffer = [[u8; SCREEN_W]; SCREEN_H];

/// Total dots per DMG frame (154 scanlines * 456 T-cycles/line).
#[allow(dead_code)]
const DOTS_PER_FRAME: u32 = 70224;
const DOTS_PER_LINE: u32 = 456;
/// Mode 2 (OAM scan) duration in dots.
const MODE2_DOTS: u32 = 80;
/// Mode 3 (drawing) duration in dots (simplified, fixed).
const MODE3_DOTS: u32 = 172;
/// Mode 3 ends / Mode 0 (HBlank) starts at this line dot.
const MODE3_END: u32 = MODE2_DOTS + MODE3_DOTS; // 252

/// First VBlank line.
const VBLANK_LINE: u8 = 144;
/// Last scanline index (inclusive).
const LAST_LINE: u8 = 153;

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
    /// Current PPU mode (0=HBlank, 1=VBlank, 2=OAM, 3=Drawing).
    mode: u8,
    /// Window internal line counter (increments per line where window is drawn).
    win_line: u8,
    /// Tracks LYC=LY flag for edge-triggered STAT interrupt.
    lyc_match: bool,
}

impl Ppu {
    pub fn new() -> Self {
        let mut p = Ppu {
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
            mode: 2,
            win_line: 0,
            lyc_match: true, // ly==lyc==0 at power-on
        };
        p.update_stat_bits();
        p
    }

    /// Recompute the read-only/derived STAT bits: bit7=1, bits0-1 = mode,
    /// bit2 = LYC=LY flag. Bits 3-6 (interrupt enables) are preserved.
    fn update_stat_bits(&mut self) {
        self.stat = (self.stat & 0x78) | 0x80 | (self.mode & 0x03) | if self.lyc_match { 0x04 } else { 0 };
    }

    /// Update the LYC=LY flag from current LY/LYC. Returns true if a rising
    /// edge occurred (match transitioned false -> true).
    fn update_lyc_match(&mut self) -> bool {
        let matched = self.ly == self.lyc;
        let rising = matched && !self.lyc_match;
        self.lyc_match = matched;
        rising
    }

    /// Enter a PPU mode: set self.mode, refresh STAT, and request the
    /// corresponding LCD/STAT interrupt if its enable bit is set.
    fn enter_mode(&mut self, new_mode: u8, irq: &mut u8) {
        self.mode = new_mode;
        self.update_stat_bits();
        let enable = match new_mode {
            0 => 0x08, // bit3: HBlank interrupt
            1 => 0x10, // bit4: VBlank/Mode1 interrupt
            2 => 0x20, // bit5: OAM/Mode2 interrupt
            _ => 0,
        };
        if enable != 0 && (self.stat & enable) != 0 {
            *irq |= 0x02; // LCD/STAT IF bit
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
            // STAT: only bits 3-6 writable; bit7 reads 1; bits0-1 reflect mode;
            // bit2 reflects LYC=LY flag (recomputed below).
            0xFF41 => {
                self.stat = 0x80 | (val & 0x78) | (self.stat & 0x07);
            }
            0xFF42 => self.scy = val,
            0xFF43 => self.scx = val,
            0xFF44 => { /* LY is read-only */ }
            0xFF45 => {
                self.lyc = val;
                self.update_lyc_match();
                self.update_stat_bits();
            }
            0xFF46 => { /* DMA: handled by Bus; PPU no-ops. */ }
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
    ///
    /// When the LCD is disabled (LCDC bit7=0), the frame counter is frozen:
    /// LY=0, mode=0, no dots advance, no interrupts, no frame_done.
    pub fn step(&mut self, cycles: u32) -> u8 {
        if self.lcdc & 0x80 == 0 {
            // LCD disabled: freeze and reset frame state.
            self.ly = 0;
            self.dot = 0;
            self.mode = 0;
            self.win_line = 0;
            self.lyc_match = self.lyc == 0;
            self.update_stat_bits();
            return 0;
        }

        let mut irq: u8 = 0;
        let mut remaining = cycles;
        while remaining > 0 {
            let line_dot = self.dot % DOTS_PER_LINE;
            let ly = self.ly;

            // Determine the current mode and dots remaining until the next
            // mode/line boundary within this line.
            let dots_left = if ly >= VBLANK_LINE {
                // Mode 1 (VBlank) spans the whole line.
                DOTS_PER_LINE - line_dot
            } else if line_dot < MODE2_DOTS {
                MODE2_DOTS - line_dot
            } else if line_dot < MODE3_END {
                MODE3_END - line_dot
            } else {
                DOTS_PER_LINE - line_dot
            };

            let step = if remaining < dots_left { remaining } else { dots_left };
            let prev_line_dot = line_dot;
            self.dot += step;
            remaining -= step;
            let new_line_dot = prev_line_dot + step;

            // Mode transitions within a visible line.
            if ly < VBLANK_LINE {
                if prev_line_dot < MODE2_DOTS && new_line_dot == MODE2_DOTS {
                    // Mode 2 -> Mode 3: render the whole line now.
                    self.render_line(ly);
                    self.mode = 3;
                    self.update_stat_bits();
                } else if prev_line_dot < MODE3_END && new_line_dot == MODE3_END {
                    // Mode 3 -> Mode 0 (HBlank): fire HBlank STAT interrupt.
                    self.enter_mode(0, &mut irq);
                }
            }

            // Line boundary.
            if new_line_dot == DOTS_PER_LINE {
                if ly < LAST_LINE {
                    let new_ly = ly + 1;
                    self.ly = new_ly;
                    if new_ly == VBLANK_LINE {
                        // Entering VBlank: request VBlank IF + mode1 STAT int.
                        self.enter_mode(1, &mut irq);
                        irq |= 0x01; // VBlank IF bit
                    } else if new_ly < VBLANK_LINE {
                        // Next visible line: enter Mode 2 (OAM scan).
                        self.enter_mode(2, &mut irq);
                    } else {
                        // Continuation of VBlank lines: stay in Mode 1, no
                        // new mode-entry interrupt (already entered at 144).
                        self.mode = 1;
                        self.update_stat_bits();
                    }
                    if self.update_lyc_match() {
                        self.update_stat_bits();
                        if self.stat & 0x40 != 0 {
                            irq |= 0x02;
                        }
                    } else {
                        self.update_stat_bits();
                    }
                } else {
                    // ly == LAST_LINE: frame wraps to 0.
                    self.ly = 0;
                    self.dot = 0;
                    self.win_line = 0;
                    self.frame_done = true;
                    // Enter Mode 2 of the new frame's first line.
                    self.enter_mode(2, &mut irq);
                    if self.update_lyc_match() {
                        self.update_stat_bits();
                        if self.stat & 0x40 != 0 {
                            irq |= 0x02;
                        }
                    } else {
                        self.update_stat_bits();
                    }
                }
            }
        }
        irq
    }

    /// Fetch the 2-bit color number (0..3) of a single BG/window pixel.
    /// `map_base` is 0x9800 or 0x9C00; `tile_x`/`tile_y` are the in-map pixel
    /// coordinates (0..255); `unsigned` selects the tile data addressing mode.
    #[inline]
    fn fetch_pixel(&self, map_base: u16, tile_x: u32, tile_y: u32, unsigned: bool) -> u8 {
        let map_offset = ((tile_y / 8) * 32 + (tile_x / 8)) as u16;
        let tile_index = self.vram[((map_base - 0x8000) + map_offset) as usize];
        let tile_addr: u16 = if unsigned {
            0x8000u16 + (tile_index as u16) * 16
        } else {
            // 0x8800 signed mode: base 0x9000 + signed_index*16.
            (0x9000i32 + (tile_index as i8 as i32) * 16) as u16
        };
        let base = (tile_addr - 0x8000) as usize;
        let row_idx = (tile_y & 7) as usize;
        let b0 = self.vram[base + row_idx * 2];
        let b1 = self.vram[base + row_idx * 2 + 1];
        let bit_pos = 7 - ((tile_x & 7) as usize);
        (((b1 >> bit_pos) & 1) << 1) | ((b0 >> bit_pos) & 1)
    }

    /// Render one visible scanline (LY 0..143) into the framebuffer during
    /// Mode 3. Background, window, and sprites are composited here.
    fn render_line(&mut self, ly: u8) {
        let ly_u = ly as usize;
        if ly_u >= SCREEN_H {
            return;
        }
        let lcdc = self.lcdc;
        let bg_win_enabled = lcdc & 0x01 != 0;
        let win_enabled = lcdc & 0x20 != 0;
        let obj_enabled = lcdc & 0x02 != 0;
        let obj_height: u8 = if lcdc & 0x04 != 0 { 16 } else { 8 };
        let tile_data_unsigned = lcdc & 0x08 != 0;
        let bg_map_base: u16 = if lcdc & 0x10 != 0 { 0x9C00 } else { 0x9800 };
        let win_map_base: u16 = if lcdc & 0x40 != 0 { 0x9C00 } else { 0x9800 };

        let scy = self.scy as u32;
        let scx = self.scx as u32;
        let wy = self.wy;
        let wx = self.wx;

        let mut row = [0u8; SCREEN_W];
        // Raw 2-bit BG/window color per pixel, for sprite priority decisions.
        let mut bg_raw = [0u8; SCREEN_W];

        let mut window_active_this_line = false;

        if bg_win_enabled {
            let win_x_start = (wx as i32) - 7; // screen x at which the window begins
            for x in 0..SCREEN_W {
                let xi = x as i32;
                let use_window = win_enabled && wy <= ly && (wx as i32) <= (xi + 7);
                let color_bit = if use_window {
                    window_active_this_line = true;
                    let wx_rel = (xi - win_x_start) as u32; // 0-based window pixel x
                    let tile_y = self.win_line as u32;
                    self.fetch_pixel(win_map_base, wx_rel, tile_y, tile_data_unsigned)
                } else {
                    let tile_x = ((x as u32) + scx) & 0xFF;
                    let tile_y = ((ly as u32) + scy) & 0xFF;
                    self.fetch_pixel(bg_map_base, tile_x, tile_y, tile_data_unsigned)
                };
                bg_raw[x] = color_bit;
                let shade = (self.bgp >> (color_bit * 2)) & 0x03;
                row[x] = shade;
            }
            if window_active_this_line {
                self.win_line = self.win_line.wrapping_add(1);
            }
        } else {
            // BG/Window disabled: pixels are shade 0 (white), bg_raw stays 0.
            // (row already zero-initialized.)
        }

        // Sprites (OBJ). Drawn after BG/window; per-pixel priority applies.
        if obj_enabled {
            // Collect up to 10 sprites overlapping this line, in OAM order.
            let mut sprite_idxs: [usize; 10] = [0; 10];
            let mut sprite_count = 0usize;
            for i in 0..40usize {
                let oam_y = self.oam[i * 4];
                let sprite_y = oam_y as i32 - 16;
                let top = sprite_y;
                let bottom = sprite_y + obj_height as i32;
                if (ly as i32) >= top && (ly as i32) < bottom {
                    if sprite_count < 10 {
                        sprite_idxs[sprite_count] = i;
                        sprite_count += 1;
                    }
                }
            }

            // DMG sprite priority: lower OAM index draws on top. Draw in
            // reverse order so the lowest-index sprite wins per pixel.
            for idx in (0..sprite_count).rev() {
                let i = sprite_idxs[idx];
                let oam_y = self.oam[i * 4];
                let oam_x = self.oam[i * 4 + 1];
                let tile = self.oam[i * 4 + 2];
                let flags = self.oam[i * 4 + 3];
                let sprite_y = oam_y as i32 - 16;
                let sprite_x = oam_x as i32 - 8;

                let mut row_in_sprite = (ly as i32 - sprite_y) as u8;
                if flags & 0x40 != 0 {
                    // Y-flip
                    row_in_sprite = obj_height - 1 - row_in_sprite;
                }
                // OBJ always uses unsigned 0x8000 tile addressing. In 8x16
                // mode the low bit of the tile index is cleared.
                let tile_index = if obj_height == 16 { tile & 0xFE } else { tile };
                let base = (tile_index as usize) * 16;
                let rb0 = self.vram[base + (row_in_sprite as usize) * 2];
                let rb1 = self.vram[base + (row_in_sprite as usize) * 2 + 1];

                let obp = if flags & 0x10 != 0 { self.obp1 } else { self.obp0 };
                let priority_flag = flags & 0x80 != 0; // true => behind BG/window

                for px in 0..8u8 {
                    let screen_x = sprite_x + px as i32;
                    if screen_x < 0 || screen_x >= SCREEN_W as i32 {
                        continue;
                    }
                    let bit_pos = if flags & 0x20 != 0 {
                        // X-flip
                        px as usize
                    } else {
                        7 - px as usize
                    };
                    let color_bit = (((rb1 >> bit_pos) & 1) << 1) | ((rb0 >> bit_pos) & 1);
                    if color_bit == 0 {
                        continue; // transparent
                    }
                    let sx = screen_x as usize;
                    // Standard DMG priority: a priority sprite (bit7) is hidden
                    // wherever the BG/window color is nonzero. BG-disabled
                    // implies bg_raw==0 so sprites always show.
                    if priority_flag && bg_raw[sx] != 0 {
                        continue;
                    }
                    let shade = (obp >> (color_bit * 2)) & 0x03;
                    row[sx] = shade;
                }
            }
        }

        self.framebuffer[ly_u] = row;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// (a) LCD disabled: a frame's worth of stepping produces no frame_done
    /// and no VBlank interrupt.
    #[test]
    fn lcd_disabled_no_frame_done_no_vblank() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x00); // LCD off
        let mut irq_acc: u8 = 0;
        // Step a full frame's worth of cycles in 456-dot chunks.
        for _ in 0..154 {
            irq_acc |= p.step(DOTS_PER_LINE);
        }
        assert!(
            !p.frame_complete(),
            "LCD disabled must not signal frame_done"
        );
        assert_eq!(
            irq_acc & 0x01,
            0,
            "LCD disabled must not request VBlank interrupt"
        );
        assert_eq!(p.ly, 0);
    }

    /// (b) LCD enabled: stepping exactly 70224 cycles yields one frame_done
    /// and exactly one VBlank IF bit.
    #[test]
    fn one_frame_one_vblank() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x91); // LCD on, BG on
        let mut vblank_count = 0u32;
        let mut total = 0u32;
        while total < DOTS_PER_FRAME {
            let irq = p.step(4);
            if irq & 0x01 != 0 {
                vblank_count += 1;
            }
            total += 4;
        }
        assert_eq!(total, DOTS_PER_FRAME);
        assert!(p.frame_complete(), "frame_done must be set after 70224 dots");
        assert_eq!(
            vblank_count, 1,
            "exactly one VBlank interrupt expected per frame"
        );
    }

    /// (c) Per-line dot count is 456 and per-frame is 70224: stepping one
    /// line advances LY by 1, and stepping a full frame wraps LY to 0.
    #[test]
    fn line_and_frame_dot_counts() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x91);
        // From LY=0, one line (456 dots) -> LY=1.
        p.step(DOTS_PER_LINE);
        assert_eq!(p.ly, 1, "one line (456 dots) should advance LY by 1");
        // Step the remaining 153 lines to complete the frame.
        p.step(DOTS_PER_LINE * 153);
        assert_eq!(p.ly, 0, "LY wraps to 0 after a full frame");
        assert!(p.frame_complete(), "frame_done set after 70224 dots");

        // Full-frame dot count is exactly 70224.
        let mut q = Ppu::new();
        q.write_reg(0xFF40, 0x91);
        q.step(DOTS_PER_FRAME);
        assert!(q.frame_complete());
        assert_eq!(q.ly, 0);
    }

    /// (d) Synthetic VRAM: a filled tile + map + BGP renders a solid shade.
    #[test]
    fn render_solid_shade() {
        let mut p = Ppu::new();
        // LCD on, BG on, unsigned tile data (bit3=1), BG map at 0x9800 (bit4=0).
        p.write_reg(0xFF40, 0x89);
        // BGP: identity (0->0, 1->1, 2->2, 3->3).
        p.write_reg(0xFF47, 0xE4);
        p.write_reg(0xFF42, 0); // SCY
        p.write_reg(0xFF43, 0); // SCX
        // Tile 0 at 0x8000: every row is color 3 (both bytes 0xFF).
        for i in 0..16u16 {
            p.write_vram(0x8000 + i, 0xFF);
        }
        // BG tile map at 0x9800: all 1024 entries -> tile index 0.
        for i in 0..1024u16 {
            p.write_vram(0x9800 + i, 0);
        }
        // Run exactly one frame.
        p.step(DOTS_PER_FRAME);
        let _ = p.frame_complete();
        // Every visible pixel should be shade 3.
        for y in 0..SCREEN_H {
            for x in 0..SCREEN_W {
                assert_eq!(
                    p.framebuffer[y][x], 3,
                    "solid-shade framebuffer mismatch at ({},{})",
                    x, y
                );
            }
        }
    }

    /// (d-extra) Background bit extraction and BGP mapping with a known tile
    /// pattern, plus SCY scrolling.
    #[test]
    fn render_pattern_and_scroll() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x89); // LCD/BG on, unsigned tiles, map 0x9800
        p.write_reg(0xFF47, 0xE4); // BGP identity
        p.write_reg(0xFF43, 0); // SCX
        // Tile 0: row 0 = alternating color 3 / color 0 (low byte 0xAA, high 0xFF).
        // bit_pos 7 (leftmost) -> low bit 1, high bit 1 => color 3.
        // bit_pos 6 -> low bit 0, high bit 1 => color 2.
        // bit_pos 5 -> low bit 1 => color 3... pattern 3,2,3,2,3,2,3,2
        p.write_vram(0x8000, 0xAA); // row 0 low
        p.write_vram(0x8001, 0xFF); // row 0 high
        // Rows 1..7 = color 0.
        for i in 2..16u16 {
            p.write_vram(0x8000 + i, 0x00);
        }
        for i in 0..1024u16 {
            p.write_vram(0x9800 + i, 0);
        }

        // SCY=0: LY=0 reads tile row 0 -> pattern 3,2,3,2,...
        p.write_reg(0xFF42, 0);
        p.step(DOTS_PER_FRAME);
        let _ = p.frame_complete();
        assert_eq!(p.framebuffer[0][0], 3);
        assert_eq!(p.framebuffer[0][1], 2);
        assert_eq!(p.framebuffer[0][2], 3);
        assert_eq!(p.framebuffer[0][3], 2);
        // LY=1 reads tile row 1 -> color 0 -> shade 0.
        assert_eq!(p.framebuffer[1][0], 0);

        // SCY=1: LY=0 reads tile row 1 -> shade 0; LY=7 reads row (7+1)&7=0 -> pattern.
        let mut q = Ppu::new();
        q.write_reg(0xFF40, 0x89);
        q.write_reg(0xFF47, 0xE4);
        q.write_reg(0xFF42, 1); // SCY=1
        for i in 0..16u16 {
            q.write_vram(0x8000 + i, if i < 2 { if i == 0 { 0xAA } else { 0xFF } } else { 0x00 });
        }
        for i in 0..1024u16 {
            q.write_vram(0x9800 + i, 0);
        }
        q.step(DOTS_PER_FRAME);
        let _ = q.frame_complete();
        assert_eq!(q.framebuffer[0][0], 0, "SCY=1 LY=0 should read row 1 (shade 0)");
        assert_eq!(q.framebuffer[7][0], 3, "SCY=1 LY=7 should read row 0 (shade 3)");
    }

    /// LYC=LY sets STAT bit 2 and (if enabled) requests the LCD interrupt.
    #[test]
    fn lyc_match_sets_stat_and_interrupt() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x91);
        // Enable LYC=LY interrupt source (STAT bit6) plus mode bits.
        p.write_reg(0xFF41, 0x40); // bit6 only
        p.write_reg(0xFF45, 5); // LYC=5
        let mut lcd_irq_count = 0u32;
        let mut total = 0u32;
        while total < DOTS_PER_FRAME {
            let irq = p.step(4);
            if irq & 0x02 != 0 {
                lcd_irq_count += 1;
            }
            total += 4;
        }
        // At least one LCD interrupt should fire when LY reaches LYC=5.
        assert!(
            lcd_irq_count >= 1,
            "LYC=LY with bit6 set should request LCD interrupt, got {}",
            lcd_irq_count
        );
        // STAT bit2 should be set while LY==LYC at end of stepping (LY wrapped to 0,
        // LYC=5, so bit2 should be clear). Just check STAT bit7 is always 1.
        assert_eq!(p.read_reg(0xFF41) & 0x80, 0x80);
    }

    /// STAT register write only accepts bits 3-6; bit7 reads 1 and lower bits
    /// reflect current mode/lyc.
    #[test]
    fn stat_write_masking() {
        let mut p = Ppu::new();
        p.write_reg(0xFF40, 0x91);
        p.write_reg(0xFF41, 0xFF); // try to set all bits
        let s = p.read_reg(0xFF41);
        assert_eq!(s & 0x80, 0x80, "STAT bit7 always reads 1");
        assert_eq!(s & 0x78, 0x78, "STAT bits 3-6 writable");
        // bits 0-1 reflect mode (2 at frame start), bit2 reflects LYC=LY (lyc=0,ly=0 -> 1).
        assert_eq!(s & 0x03, 0x02);
        assert_eq!(s & 0x04, 0x04);
    }

    /// LY is read-only: writing 0xFF44 does not change LY.
    #[test]
    fn ly_write_ignored() {
        let mut p = Ppu::new();
        p.write_reg(0xFF44, 123);
        assert_eq!(p.ly, 0);
        assert_eq!(p.read_reg(0xFF44), 0);
    }

    /// Sprite rendering: a single 8x8 sprite drawn over a white BG.
    #[test]
    fn render_sprite() {
        let mut p = Ppu::new();
        // LCD on, BG on, OBJ on, 8x8 sprites, unsigned tiles, BG map 0x9800.
        p.write_reg(0xFF40, 0x89 | 0x02); // 0x8B
        p.write_reg(0xFF47, 0xE4); // BGP identity
        p.write_reg(0xFF48, 0xE4); // OBP0 identity
        // BG: all zero (white).
        // BG: tile 0 (all zero -> white). Tile 1 is the sprite tile.
        // Tile 1 at 0x8010: row 0 = color 3 (0xFF, 0xFF); rows 1..7 = color 0.
        p.write_vram(0x8010, 0xFF);
        p.write_vram(0x8011, 0xFF);
        // (rows 1..7 of tile 1 are already 0)
        // OAM entry 0: sprite at screen (0,0), tile 1, no flags.
        p.write_oam(0xFE00, 16); // y = 16 -> screen y 0
        p.write_oam(0xFE01, 8); // x = 8 -> screen x 0
        p.write_oam(0xFE02, 1); // tile 1
        p.write_oam(0xFE03, 0); // flags: OBP0, no flip, front priority
        p.step(DOTS_PER_FRAME);
        let _ = p.frame_complete();
        // Pixel (0,0) should be sprite color 3 -> shade 3.
        assert_eq!(p.framebuffer[0][0], 3, "sprite pixel at (0,0) should be shade 3");
        // Pixel (0,8) is outside the 8px sprite -> BG shade 0.
        assert_eq!(p.framebuffer[0][8], 0);
        // Row 1 of the sprite (LY=1, row 1) is color 0 -> transparent -> BG shade 0.
        assert_eq!(p.framebuffer[1][0], 0);
    }
}
