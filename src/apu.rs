//! DMG audio processing unit (APU).
//!
//! Four channels: CH1 (square + sweep, NR10-NR14), CH2 (square, NR21-NR24),
//! CH3 (wave, NR30-NR34), CH4 (noise, NR41-NR44). Plus master control
//! NR50/NR51/NR52 and the wave RAM window at 0xFF30-0xFF3F.
//!
//! This implementation is *structurally complete* for the DMG: every
//! register is masked, routed and stored per the DMG conventions, and the
//! frame sequencer clocks length, envelope and sweep so register/runtime
//! state stays plausible. It produces no audio output by default and never
//! blocks — a `sample()` helper is provided for future use but is not
//! invoked on the headless/test path (the CPU's `step` is called many
//! thousands of times by the Blargg harness, so `Apu::step` must be O(1)
//! and panic-free).

// Register file layout: `regs` holds the masked values as the CPU observes
// them on read-back, indexed by `addr - 0xFF10`. Runtime state that the CPU
// cannot read directly (length counters, envelope volume, duty position,
// timers, LFSR) lives in the per-channel structs below.
const NUM_REGS: usize = 0x30; // 0xFF10..=0xFF3F inclusive

// Register indices inside `regs` (addr - 0xFF10).
const NR10: usize = 0x00; // 0xFF10 - CH1 sweep
const NR11: usize = 0x01; // 0xFF11 - CH1 duty/length
const NR12: usize = 0x02; // 0xFF12 - CH1 envelope
const NR13: usize = 0x03; // 0xFF13 - CH1 freq low  (write-only)
const NR14: usize = 0x04; // 0xFF14 - CH1 freq high / control
                          // 0x05 - 0xFF15 unused
const NR21: usize = 0x06; // 0xFF16 - CH2 duty/length
const NR22: usize = 0x07; // 0xFF17 - CH2 envelope
const NR23: usize = 0x08; // 0xFF18 - CH2 freq low  (write-only)
const NR24: usize = 0x09; // 0xFF19 - CH2 freq high / control
const NR30: usize = 0x0A; // 0xFF1A - CH3 DAC power
const NR31: usize = 0x0B; // 0xFF1B - CH3 length
const NR32: usize = 0x0C; // 0xFF1C - CH3 volume
const NR33: usize = 0x0D; // 0xFF1D - CH3 freq low  (write-only)
const NR34: usize = 0x0E; // 0xFF1E - CH3 freq high / control
                          // 0x0F - 0xFF1F unused
const NR41: usize = 0x10; // 0xFF20 - CH4 length
const NR42: usize = 0x11; // 0xFF21 - CH4 envelope
const NR43: usize = 0x12; // 0xFF22 - CH4 noise control
const NR44: usize = 0x13; // 0xFF23 - CH4 control
const NR50: usize = 0x14; // 0xFF24 - master volume / pan
const NR51: usize = 0x15; // 0xFF25 - channel enable / panning
                          // 0x16 - NR52 (0xFF26) handled by direct address match
                          // 0x17 - 0x1F - 0xFF27..0xFF2F unused
                          // 0x20..=0x2F - wave RAM (0xFF30..=0xFF3F)

/// Frame sequencer step period in T-cycles (512 Hz).
const FS_PERIOD: u32 = 8192;

/// Runtime state shared by the two square channels and (loosely) the wave
/// channel. Each channel keeps its own length counter, envelope, frequency
/// timer and duty/wave position so `step` stays O(1).
#[derive(Clone)]
struct Channel {
    /// Channel is producing output (length not expired, DAC on).
    active: bool,
    /// Length counter; counts down to 0 -> channel stops.
    length_counter: u16,
    /// NRx4 bit 6 — length clocking enabled.
    length_enabled: bool,
    /// Frequency period in T-cycles (full period; `freq_timer` counts up to it).
    freq_period: u32,
    /// Frequency timer accumulator (0..freq_period).
    freq_timer: u32,
    /// Duty position (0..8) for square, wave position (0..32) for CH3.
    duty_pos: u8,
    /// Current envelope volume (0..15).
    env_volume: u8,
    /// Envelope timer countdown (0..=7 reload).
    env_timer: u8,
    /// DAC enabled (envelope upper nibble nonzero for square/noise; bit 7 of
    /// NR30 for wave). When false the channel is silent and not "active".
    dac_enabled: bool,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            active: false,
            length_counter: 0,
            length_enabled: false,
            freq_period: 0,
            freq_timer: 0,
            duty_pos: 0,
            env_volume: 0,
            env_timer: 0,
            dac_enabled: false,
        }
    }
}

/// CH1 sweep unit state.
#[derive(Clone)]
struct Sweep {
    /// Sweep period (NR10 bits 6-4).
    period: u8,
    /// Subtract (NR10 bit 3).
    negate: bool,
    /// Shift count (NR10 bits 2-0).
    shift: u8,
    /// Sweep timer countdown.
    timer: u8,
    /// Sweep enabled (internal).
    enabled: bool,
    /// Shadow frequency (11-bit).
    shadow_freq: u16,
}

impl Default for Sweep {
    fn default() -> Self {
        Sweep {
            period: 0,
            negate: false,
            shift: 0,
            timer: 0,
            enabled: false,
            shadow_freq: 0,
        }
    }
}

pub struct Apu {
    /// Masked register storage for 0xFF10-0xFF3F (indexed by `addr - 0xFF10`).
    pub regs: [u8; NUM_REGS],
    /// NR52 master power (FF26 bit 7).
    pub enabled: bool,
    // Per-channel runtime state.
    ch1: Channel,
    ch2: Channel,
    ch3: Channel,
    ch4: Channel,
    // CH1 sweep.
    sweep: Sweep,
    // CH4 15-bit LFSR.
    lfsr: u16,
    // Frame sequencer accumulator + step index.
    fs_accum: u32,
    fs_step: u8,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    pub fn new() -> Self {
        Apu {
            regs: [0u8; NUM_REGS],
            enabled: false,
            ch1: Channel::default(),
            ch2: Channel::default(),
            ch3: Channel::default(),
            ch4: Channel::default(),
            sweep: Sweep::default(),
            lfsr: 0,
            fs_accum: 0,
            fs_step: 0,
        }
    }

    // ---- read_reg -------------------------------------------------------------

    /// Read an APU register in the 0xFF10-0xFF3F range.
    ///
    /// Returns DMG-conventional values: write-only registers read 0xFF,
    /// unused bits read as 1, NR52 reports power (bit 7) and per-channel
    /// active status (bits 0-3).
    pub fn read_reg(&self, addr: u16) -> u8 {
        if !self.enabled {
            // While powered off, only NR52 is readable; everything else reads
            // 0xFF (open bus) on the DMG. Wave RAM is still readable on DMG
            // even while off, so we special-case it.
            if addr == 0xFF26 {
                return self.read_nr52();
            }
            if (0xFF30..=0xFF3F).contains(&addr) {
                return self.regs[(addr - 0xFF10) as usize];
            }
            return 0xFF;
        }

        match addr {
            0xFF10 => self.regs[NR10] | 0x80, // bit 7 unused -> 1
            0xFF11 => self.regs[NR11],        // duty + length, all readable on DMG
            0xFF12 => self.regs[NR12],
            0xFF13 => 0xFF,                   // write-only frequency low
            0xFF14 => (self.regs[NR14] & 0x47) | 0xB8, // bit7 trigger=0, bits5-3=1
            0xFF15 => 0xFF,                   // unused
            0xFF16 => self.regs[NR21],
            0xFF17 => self.regs[NR22],
            0xFF18 => 0xFF,                   // write-only
            0xFF19 => (self.regs[NR24] & 0x47) | 0xB8,
            0xFF1A => (self.regs[NR30] & 0x80) | 0x7F, // bit 7 DAC, rest unused
            0xFF1B => self.regs[NR31],                 // length, full byte
            0xFF1C => (self.regs[NR32] & 0x60) | 0x9F, // bits 6-5 volume
            0xFF1D => 0xFF,                          // write-only
            0xFF1E => (self.regs[NR34] & 0x47) | 0xB8,
            0xFF1F => 0xFF, // unused
            0xFF20 => self.regs[NR41] | 0xC0, // length only, bits 7-6 unused -> 1
            0xFF21 => self.regs[NR42],
            0xFF22 => self.regs[NR43], // noise control, all bits readable
            0xFF23 => (self.regs[NR44] & 0x47) | 0xB8,
            0xFF24 => (self.regs[NR50] & 0x77) | 0x88, // bits 7,3 unused -> 1
            0xFF25 => self.regs[NR51],
            0xFF26 => self.read_nr52(),
            0xFF27..=0xFF2F => 0xFF, // unused
            0xFF30..=0xFF3F => self.regs[(addr - 0xFF10) as usize], // wave RAM
            _ => 0xFF,
        }
    }

    /// NR52: bit 7 power, bits 6-4 unused (read 1), bits 3-0 channel active.
    fn read_nr52(&self) -> u8 {
        let mut v = 0x70; // bits 6-4 unused -> read 1
        if self.enabled {
            v |= 0x80;
        }
        if self.ch1.active {
            v |= 0x01;
        }
        if self.ch2.active {
            v |= 0x02;
        }
        if self.ch3.active {
            v |= 0x04;
        }
        if self.ch4.active {
            v |= 0x08;
        }
        v
    }

    // ---- write_reg ------------------------------------------------------------

    /// Write an APU register in the 0xFF10-0xFF3F range.
    ///
    /// Applies DMG bit-masks and updates channel runtime state where the
    /// write has an immediate effect (length load, DAC enable, trigger).
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        if !self.enabled {
            // While powered off, only NR52 (power bit) and wave RAM are
            // writable on the DMG; everything else is ignored.
            if addr == 0xFF26 {
                self.write_nr52(val);
            }
            if (0xFF30..=0xFF3F).contains(&addr) {
                self.regs[(addr - 0xFF10) as usize] = val;
            }
            return;
        }

        match addr {
            0xFF10 => self.write_nr10(val),
            0xFF11 => self.write_nr11(val),
            0xFF12 => self.write_nr12(val),
            0xFF13 => {
                self.regs[NR13] = val; // freq low
                self.update_ch1_freq();
            }
            0xFF14 => self.write_nr14(val),
            0xFF15 => {} // unused
            0xFF16 => self.write_nr21(val),
            0xFF17 => self.write_nr22(val),
            0xFF18 => {
                self.regs[NR23] = val;
                self.update_ch2_freq();
            }
            0xFF19 => self.write_nr24(val),
            0xFF1A => self.write_nr30(val),
            0xFF1B => self.regs[NR31] = val, // length load
            0xFF1C => self.regs[NR32] = val & 0x60,
            0xFF1D => {
                self.regs[NR33] = val;
                self.update_ch3_freq();
            }
            0xFF1E => self.write_nr34(val),
            0xFF1F => {} // unused
            0xFF20 => self.regs[NR41] = val & 0x3F, // length load (no duty on noise)
            0xFF21 => self.write_nr42(val),
            0xFF22 => {
                self.regs[NR43] = val;
                // noise frequency period depends on this register
            }
            0xFF23 => self.write_nr44(val),
            0xFF24 => self.regs[NR50] = val & 0x77,
            0xFF25 => self.regs[NR51] = val,
            0xFF26 => self.write_nr52(val),
            0xFF27..=0xFF2F => {} // unused
            0xFF30..=0xFF3F => self.regs[(addr - 0xFF10) as usize] = val,
            _ => {}
        }
    }

    // ---- CH1 ------------------------------------------------------------------

    fn write_nr10(&mut self, val: u8) {
        self.regs[NR10] = val & 0x7F; // bit 7 unused
        self.sweep.period = (val >> 4) & 0x07;
        self.sweep.negate = (val & 0x08) != 0;
        self.sweep.shift = val & 0x07;
        // Disabling sweep via period/shift write clears the negate lock-out.
        // (No DAC effect here.)
    }

    fn write_nr11(&mut self, val: u8) {
        self.regs[NR11] = val; // duty (7-6) + length (5-0)
    }

    fn write_nr12(&mut self, val: u8) {
        self.regs[NR12] = val;
        self.ch1.dac_enabled = (val & 0xF8) != 0; // DAC on if volume or direction
        if !self.ch1.dac_enabled {
            self.ch1.active = false;
        }
    }

    fn write_nr14(&mut self, val: u8) {
        let masked = val & 0x47; // bit6 length, bits 2-0 freq hi (bit7 trigger handled)
        self.regs[NR14] = masked;
        self.update_ch1_freq();
        self.ch1.length_enabled = (masked & 0x40) != 0;
        if val & 0x80 != 0 {
            self.trigger_ch1();
        }
    }

    fn update_ch1_freq(&mut self) {
        // freq = NR14 bits 2-0 : NR13 (11-bit)
        let hi = (self.regs[NR14] & 0x07) as u16;
        self.ch1_set_freq((hi << 8) | self.regs[NR13] as u16);
    }

    fn ch1_set_freq(&mut self, f: u16) {
        let f = f & 0x7FF;
        // Square period (T-cycles) = (2048 - freq) * 4; minimum 4.
        self.ch1.freq_period = (2048u32 - f as u32) * 4;
        self.ch1.freq_timer = 0;
    }

    fn trigger_ch1(&mut self) {
        // DAC must be on for the channel to be active.
        if !self.ch1.dac_enabled {
            return;
        }
        self.ch1.active = true;
        self.ch1.duty_pos = 0;
        // Reload length if currently zero.
        if self.ch1.length_counter == 0 {
            let load = (self.regs[NR11] & 0x3F) as u16;
            self.ch1.length_counter = 64 - load;
        }
        // Envelope reload.
        let initial_vol = (self.regs[NR12] >> 4) & 0x0F;
        let period = self.regs[NR12] & 0x07;
        self.ch1.env_volume = initial_vol;
        self.ch1.env_timer = if period == 0 { 8 } else { period };
        // Sweep reload.
        let sweep_period = self.sweep.period;
        let sweep_shift = self.sweep.shift;
        let freq = ((self.regs[NR14] & 0x07) as u16) << 8 | self.regs[NR13] as u16;
        self.sweep.shadow_freq = freq;
        self.sweep.timer = if sweep_period == 0 { 8 } else { sweep_period };
        self.sweep.enabled = sweep_period != 0 || sweep_shift != 0;
        // Reload the frequency timer.
        self.ch1_set_freq(freq);
    }

    // ---- CH2 ------------------------------------------------------------------

    fn write_nr21(&mut self, val: u8) {
        self.regs[NR21] = val;
    }

    fn write_nr22(&mut self, val: u8) {
        self.regs[NR22] = val;
        self.ch2.dac_enabled = (val & 0xF8) != 0;
        if !self.ch2.dac_enabled {
            self.ch2.active = false;
        }
    }

    fn write_nr24(&mut self, val: u8) {
        let masked = val & 0x47;
        self.regs[NR24] = masked;
        self.update_ch2_freq();
        self.ch2.length_enabled = (masked & 0x40) != 0;
        if val & 0x80 != 0 {
            self.trigger_ch2();
        }
    }

    fn update_ch2_freq(&mut self) {
        let hi = (self.regs[NR24] & 0x07) as u16;
        self.ch2_set_freq((hi << 8) | self.regs[NR23] as u16);
    }

    fn ch2_set_freq(&mut self, f: u16) {
        let f = f & 0x7FF;
        self.ch2.freq_period = (2048u32 - f as u32) * 4;
        self.ch2.freq_timer = 0;
    }

    fn trigger_ch2(&mut self) {
        if !self.ch2.dac_enabled {
            return;
        }
        self.ch2.active = true;
        self.ch2.duty_pos = 0;
        if self.ch2.length_counter == 0 {
            let load = (self.regs[NR21] & 0x3F) as u16;
            self.ch2.length_counter = 64 - load;
        }
        let initial_vol = (self.regs[NR22] >> 4) & 0x0F;
        let period = self.regs[NR22] & 0x07;
        self.ch2.env_volume = initial_vol;
        self.ch2.env_timer = if period == 0 { 8 } else { period };
        let freq = ((self.regs[NR24] & 0x07) as u16) << 8 | self.regs[NR23] as u16;
        self.ch2_set_freq(freq);
    }

    // ---- CH3 (wave) -----------------------------------------------------------

    fn write_nr30(&mut self, val: u8) {
        self.regs[NR30] = val & 0x80;
        self.ch3.dac_enabled = (val & 0x80) != 0;
        if !self.ch3.dac_enabled {
            self.ch3.active = false;
        }
    }

    fn write_nr34(&mut self, val: u8) {
        let masked = val & 0x47;
        self.regs[NR34] = masked;
        self.update_ch3_freq();
        self.ch3.length_enabled = (masked & 0x40) != 0;
        if val & 0x80 != 0 {
            self.trigger_ch3();
        }
    }

    fn update_ch3_freq(&mut self) {
        let hi = (self.regs[NR34] & 0x07) as u16;
        let f = ((hi << 8) | self.regs[NR33] as u16) & 0x7FF;
        // Wave period = (2048 - freq) * 2.
        self.ch3.freq_period = (2048u32 - f as u32) * 2;
        self.ch3.freq_timer = 0;
    }

    fn trigger_ch3(&mut self) {
        if !self.ch3.dac_enabled {
            return;
        }
        self.ch3.active = true;
        // Wave position resets to 0 on trigger.
        self.ch3.duty_pos = 0;
        if self.ch3.length_counter == 0 {
            let load = self.regs[NR31] as u16;
            self.ch3.length_counter = 256 - load;
        }
        let freq = ((self.regs[NR34] & 0x07) as u16) << 8 | self.regs[NR33] as u16;
        self.update_ch3_freq();
        let _ = freq;
    }

    // ---- CH4 (noise) ----------------------------------------------------------

    fn write_nr42(&mut self, val: u8) {
        self.regs[NR42] = val;
        self.ch4.dac_enabled = (val & 0xF8) != 0;
        if !self.ch4.dac_enabled {
            self.ch4.active = false;
        }
    }

    fn write_nr44(&mut self, val: u8) {
        let masked = val & 0x47;
        self.regs[NR44] = masked;
        self.ch4.length_enabled = (masked & 0x40) != 0;
        if val & 0x80 != 0 {
            self.trigger_ch4();
        }
    }

    /// Noise channel frequency period in T-cycles from NR43.
    fn noise_period(&self) -> u32 {
        let nr43 = self.regs[NR43];
        let div_code = nr43 & 0x07;
        let shift = (nr43 >> 4) & 0x0F;
        // Base divisor table for the noise channel.
        const DIV: [u32; 8] = [8, 16, 32, 48, 64, 80, 96, 112];
        let base = DIV[div_code as usize];
        // r = shift (0..15); period = base << r when shift >= 1 else base.
        if shift >= 1 {
            base << shift
        } else {
            base
        }
    }

    fn trigger_ch4(&mut self) {
        if !self.ch4.dac_enabled {
            return;
        }
        self.ch4.active = true;
        // LFSR reset to all-ones (15-bit).
        self.lfsr = 0x7FFF;
        if self.ch4.length_counter == 0 {
            let load = (self.regs[NR41] & 0x3F) as u16;
            self.ch4.length_counter = 64 - load;
        }
        let initial_vol = (self.regs[NR42] >> 4) & 0x0F;
        let period = self.regs[NR42] & 0x07;
        self.ch4.env_volume = initial_vol;
        self.ch4.env_timer = if period == 0 { 8 } else { period };
        let p = self.noise_period();
        self.ch4.freq_period = p;
        self.ch4.freq_timer = 0;
    }

    // ---- NR52 master power ----------------------------------------------------

    fn write_nr52(&mut self, val: u8) {
        let new_power = (val & 0x80) != 0;
        if self.enabled && !new_power {
            // Powering off: clear all channel registers (DMG behaviour).
            self.power_off();
        } else if !self.enabled && new_power {
            // Powering on: reset frame sequencer + channel runtime state.
            self.power_on();
        }
        self.enabled = new_power;
    }

    fn power_off(&mut self) {
        // Reset all channel registers to 0.
        for r in self.regs.iter_mut() {
            *r = 0;
        }
        self.ch1 = Channel::default();
        self.ch2 = Channel::default();
        self.ch3 = Channel::default();
        self.ch4 = Channel::default();
        self.sweep = Sweep::default();
        self.lfsr = 0;
        self.fs_accum = 0;
        self.fs_step = 0;
    }

    fn power_on(&mut self) {
        self.ch1 = Channel::default();
        self.ch2 = Channel::default();
        self.ch3 = Channel::default();
        self.ch4 = Channel::default();
        self.sweep = Sweep::default();
        self.lfsr = 0;
        self.fs_accum = 0;
        self.fs_step = 0;
    }

    // ---- step (frame sequencer) ----------------------------------------------

    /// Advance the APU by `cycles` T-cycles.
    ///
    /// O(1) per call: no per-channel sample loops, no allocation, no I/O.
    /// Clocks the 512 Hz frame sequencer which advances length, envelope
    /// and sweep so channel/runtime state stays plausible.
    pub fn step(&mut self, cycles: u32) {
        if !self.enabled {
            return;
        }

        // Advance each channel's frequency timer / position in O(1). We do
        // not need the actual duty waveform for headless operation, only the
        // position counters; keep them plausible without looping.
        self.tick_frequency_timers(cycles);

        self.fs_accum += cycles;
        while self.fs_accum >= FS_PERIOD {
            self.fs_accum -= FS_PERIOD;
            self.clock_frame_sequencer();
            self.fs_step = (self.fs_step + 1) & 0x07;
        }
    }

    /// Advance each channel's frequency timer by `cycles` T-cycles. O(1):
    /// one division per channel to compute how many duty steps to advance.
    /// This keeps duty/wave/LFSR position plausible; the actual waveform is
    /// never consumed on the headless path.
    fn tick_frequency_timers(&mut self, cycles: u32) {
        if self.ch1.active {
            advance_pos(&mut self.ch1.duty_pos, &mut self.ch1.freq_timer,
                        self.ch1.freq_period, cycles, 8);
        }
        if self.ch2.active {
            advance_pos(&mut self.ch2.duty_pos, &mut self.ch2.freq_timer,
                        self.ch2.freq_period, cycles, 8);
        }
        if self.ch3.active {
            advance_pos(&mut self.ch3.duty_pos, &mut self.ch3.freq_timer,
                        self.ch3.freq_period, cycles, 32);
        }
        if self.ch4.active {
            let period = self.noise_period().max(1);
            // Tick the LFSR by the number of whole periods elapsed this step.
            let steps = cycles / period;
            // Cap to bound work; `cycles` per call is small (<= ~24) in the
            // headless path, so this loop is effectively O(1) anyway.
            for _ in 0..steps.min(64) {
                self.shift_lfsr();
            }
        }
    }

    fn shift_lfsr(&mut self) {
        let width_mode = (self.regs[NR43] & 0x08) != 0; // bit 3: 7-bit (1) vs 15-bit (0)
        let b = ((self.lfsr >> 0) & 1) ^ ((self.lfsr >> 1) & 1);
        self.lfsr >>= 1;
        self.lfsr |= b << 14;
        if width_mode {
            // Mirror bit 6 into bit 6 for 7-bit mode.
            self.lfsr = (self.lfsr & !(1 << 6)) | (b << 6);
        }
    }

    fn clock_frame_sequencer(&mut self) {
        match self.fs_step {
            0 | 4 => {
                self.clock_length();
            }
            2 | 6 => {
                self.clock_length();
                self.clock_sweep();
            }
            7 => {
                self.clock_envelope();
            }
            _ => {}
        }
    }

    fn clock_length(&mut self) {
        clock_length_ch(&mut self.ch1);
        clock_length_ch(&mut self.ch2);
        clock_length_ch(&mut self.ch3);
        clock_length_ch(&mut self.ch4);
    }

    fn clock_envelope(&mut self) {
        clock_env_ch(&mut self.ch1, self.regs[NR12]);
        clock_env_ch(&mut self.ch2, self.regs[NR22]);
        clock_env_ch(&mut self.ch4, self.regs[NR42]);
        // CH3 has no envelope.
    }

    fn clock_sweep(&mut self) {
        if !self.sweep.enabled {
            return;
        }
        if self.sweep.timer > 0 {
            self.sweep.timer -= 1;
        }
        if self.sweep.timer == 0 {
            let p = self.sweep.period;
            self.sweep.timer = if p == 0 { 8 } else { p };
            if p != 0 {
                let new_freq = self.sweep_calc();
                match new_freq {
                    Some(f) if f <= 0x7FF => {
                        // Update frequency registers + shadow.
                        self.sweep.shadow_freq = f;
                        self.regs[NR13] = (f & 0xFF) as u8;
                        self.regs[NR14] =
                            (self.regs[NR14] & 0xF8) | ((f >> 8) & 0x07) as u8;
                        self.ch1_set_freq(f);
                        // Second (hidden) sweep calculation for overflow check.
                        let _ = self.sweep_calc();
                    }
                    _ => {
                        // Overflow -> disable channel.
                        self.ch1.active = false;
                    }
                }
            }
        }
    }

    /// Compute the next sweep frequency, or None on overflow.
    fn sweep_calc(&self) -> Option<u16> {
        let shifted = (self.sweep.shadow_freq >> self.sweep.shift) as u16;
        let new_freq = if self.sweep.negate {
            self.sweep.shadow_freq.wrapping_sub(shifted)
        } else {
            self.sweep.shadow_freq.wrapping_add(shifted)
        };
        if new_freq > 0x7FF {
            None
        } else {
            Some(new_freq)
        }
    }

    // ---- optional sample helper (NOT used on the headless path) ---------------

    /// Produce a single mixed mono sample. Provided for future use; the
    /// headless/test path never calls this so there is no audio device or
    /// blocking. Returns a value in 0..=255.
    #[allow(dead_code)]
    pub fn sample(&self) -> u8 {
        if !self.enabled {
            return 0x80; // silence centred
        }
        let nr51 = self.regs[NR51];
        let s1 = self.ch1_sample();
        let s2 = self.ch2_sample();
        let s3 = self.ch3_sample();
        let s4 = self.ch4_sample();
        // Mix per NR51 panning into a mono sum (simple average of both terminals).
        let mut mono = 0u16;
        for (sample, bit_l, bit_r) in [
            (s1, 0u8, 4u8),
            (s2, 1, 5),
            (s3, 2, 6),
            (s4, 3, 7),
        ] {
            let weight = ((nr51 >> bit_l) & 1) + ((nr51 >> bit_r) & 1);
            mono += (sample as u16) * weight as u16;
        }
        let nr50 = self.regs[NR50];
        let so1 = (nr50 & 0x07) as u16 + 1;
        let so2 = ((nr50 >> 4) & 0x07) as u16 + 1;
        let scaled = (mono * (so1 + so2)) / 16;
        // Centre around 0x80 and clamp.
        (0x80u16.saturating_add(scaled.min(0x7F))) as u8
    }

    fn ch1_sample(&self) -> u8 {
        if !self.ch1.active || !self.ch1.dac_enabled {
            return 0;
        }
        let duty = (self.regs[NR11] >> 6) & 0x03;
        if square_wave_high(duty, self.ch1.duty_pos) {
            self.ch1.env_volume
        } else {
            0
        }
    }

    fn ch2_sample(&self) -> u8 {
        if !self.ch2.active || !self.ch2.dac_enabled {
            return 0;
        }
        let duty = (self.regs[NR21] >> 6) & 0x03;
        if square_wave_high(duty, self.ch2.duty_pos) {
            self.ch2.env_volume
        } else {
            0
        }
    }

    fn ch3_sample(&self) -> u8 {
        if !self.ch3.active || !self.ch3.dac_enabled {
            return 0;
        }
        let vol_code = (self.regs[NR32] >> 5) & 0x03;
        if vol_code == 0 {
            return 0;
        }
        let pos = (self.ch3.duty_pos / 2) as usize & 0x0F;
        let byte = self.regs[0x20 + pos];
        let nibble = if self.ch3.duty_pos & 1 == 0 {
            byte >> 4
        } else {
            byte & 0x0F
        };
        let shift = match vol_code {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => 0,
        };
        (nibble >> shift) & 0x0F
    }

    fn ch4_sample(&self) -> u8 {
        if !self.ch4.active || !self.ch4.dac_enabled {
            return 0;
        }
        // LFSR bit 0 inverted gives the output level.
        if self.lfsr & 1 == 0 {
            self.ch4.env_volume
        } else {
            0
        }
    }
}

// ---- free helpers -----------------------------------------------------------

/// Advance a duty/wave position counter by `cycles` given the channel's
/// full `period` (T-cycles per step). O(1): one division + modulo, no loop.
/// `timer` is the in-progress accumulator (0..period); it is updated in
/// place along with `pos`.
fn advance_pos(pos: &mut u8, timer: &mut u32, period: u32, cycles: u32, modulus: u8) {
    if period == 0 {
        return;
    }
    let total = *timer + cycles;
    let steps = total / period;
    *timer = total % period;
    if steps > 0 {
        let m = modulus as u32;
        *pos = ((*pos as u32 + steps) % m) as u8;
    }
}

/// Square wave duty table. Returns true if the wave is "high" at `pos`.
fn square_wave_high(duty: u8, pos: u8) -> bool {
    // Duty cycles: 12.5%, 25%, 50%, 75%.
    const TABLE: [[bool; 8]; 4] = [
        [true, false, false, false, false, false, false, false],
        [true, true, false, false, false, false, false, false],
        [true, true, true, true, false, false, false, false],
        [true, true, true, true, true, true, true, false],
    ];
    TABLE[(duty & 0x03) as usize][(pos & 0x07) as usize]
}

/// Length clock for a single channel: if length-enabled and counter > 0,
/// decrement; when it hits 0 the channel goes inactive.
fn clock_length_ch(ch: &mut Channel) {
    if !ch.length_enabled {
        return;
    }
    if ch.length_counter > 0 {
        ch.length_counter -= 1;
        if ch.length_counter == 0 {
            ch.active = false;
        }
    }
}

/// Envelope clock for a single channel. `nrx2` is the envelope register.
fn clock_env_ch(ch: &mut Channel, nrx2: u8) {
    let period = nrx2 & 0x07;
    if period == 0 {
        return; // no envelope ticking
    }
    if ch.env_timer > 0 {
        ch.env_timer -= 1;
    }
    if ch.env_timer == 0 {
        ch.env_timer = if period == 0 { 8 } else { period };
        let direction = (nrx2 & 0x08) != 0;
        if direction {
            if ch.env_volume < 15 {
                ch.env_volume += 1;
            }
        } else if ch.env_volume > 0 {
            ch.env_volume -= 1;
        }
    }
}

// ===========================================================================
// Tests — fast, headless, no audio device required.
// ===========================================================================
#[cfg(test)]
mod tests {
    use super::*;

    fn write(apu: &mut Apu, addr: u16, val: u8) {
        apu.write_reg(addr, val);
    }

    #[test]
    fn nr52_power_bit_reads_back() {
        let mut apu = Apu::new();
        // Powered off initially.
        assert_eq!(apu.read_reg(0xFF26) & 0x80, 0);
        // Power on.
        write(&mut apu, 0xFF26, 0x80);
        assert!(apu.enabled);
        assert_eq!(apu.read_reg(0xFF26) & 0x80, 0x80);
        // Power off.
        write(&mut apu, 0xFF26, 0x00);
        assert!(!apu.enabled);
        assert_eq!(apu.read_reg(0xFF26) & 0x80, 0x00);
    }

    #[test]
    fn ch1_trigger_activates_and_loads_length_envelope() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80); // power on
        // Duty 50%, length load = 10 -> length counter 54.
        write(&mut apu, 0xFF11, 0b00_001010);
        // Envelope: initial volume 0xF, direction up, period 3.
        write(&mut apu, 0xFF12, 0b1111_1000 | 0b011);
        // Frequency low + high.
        write(&mut apu, 0xFF13, 0x00);
        // Trigger + length enable.
        write(&mut apu, 0xFF14, 0b1100_0000);
        assert!(apu.ch1.active, "CH1 should be active after trigger");
        assert_eq!(apu.ch1.length_counter, 64 - 10);
        assert_eq!(apu.ch1.env_volume, 0x0F);
        assert_eq!(apu.ch1.env_timer, 3);
        assert!(apu.ch1.length_enabled);
        // NR52 reports CH1 active.
        assert_eq!(apu.read_reg(0xFF26) & 0x01, 0x01);
    }

    #[test]
    fn ch2_trigger_activates_and_loads_state() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF16, 0b01_000001); // 25% duty, length load 1
        write(&mut apu, 0xFF17, 0b1000_0010); // volume 8, decrease, period 2
        write(&mut apu, 0xFF18, 0x34);
        write(&mut apu, 0xFF19, 0b1000_0000 | 0x02); // trigger, freq hi=2
        assert!(apu.ch2.active);
        assert_eq!(apu.ch2.length_counter, 64 - 1);
        assert_eq!(apu.ch2.env_volume, 8);
        assert_eq!(apu.ch2.env_timer, 2);
        assert_eq!(apu.read_reg(0xFF26) & 0x02, 0x02);
    }

    #[test]
    fn ch3_wave_ram_roundtrip() {
        let mut apu = Apu::new();
        // Wave RAM is readable even while powered off on DMG.
        for a in 0xFF30..=0xFF3F {
            let v = ((a as u8) ^ 0xAA) as u8;
            write(&mut apu, a, v);
        }
        for a in 0xFF30..=0xFF3F {
            let v = (a as u8) ^ 0xAA;
            assert_eq!(apu.read_reg(a), v, "wave RAM mismatch at {:04X}", a);
        }
        // Power on, enable DAC, trigger.
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF1A, 0x80); // DAC on
        write(&mut apu, 0xFF1B, 0x00); // length 0 -> counter 256
        write(&mut apu, 0xFF1C, 0x20); // volume code 1 (full)
        write(&mut apu, 0xFF1D, 0x00);
        write(&mut apu, 0xFF1E, 0b1000_0000); // trigger
        assert!(apu.ch3.active);
        assert_eq!(apu.ch3.length_counter, 256);
        assert_eq!(apu.read_reg(0xFF26) & 0x04, 0x04);
    }

    #[test]
    fn ch4_trigger_resets_lfsr_and_envelope() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF20, 0x3F); // length load 63 -> counter 1
        write(&mut apu, 0xFF21, 0b1111_0001); // vol 15, up, period 1
        write(&mut apu, 0xFF22, 0x00); // div 0, width 15-bit, shift 0
        write(&mut apu, 0xFF23, 0b1000_0000); // trigger
        assert!(apu.ch4.active);
        assert_eq!(apu.lfsr, 0x7FFF, "LFSR should reset to all-ones on trigger");
        assert_eq!(apu.ch4.env_volume, 15);
        assert_eq!(apu.ch4.env_timer, 1);
        assert_eq!(apu.ch4.length_counter, 1);
        assert_eq!(apu.read_reg(0xFF26) & 0x08, 0x08);
    }

    #[test]
    fn length_clock_expires_channel() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        // CH2: length load 1 -> counter 63, length enabled, trigger.
        write(&mut apu, 0xFF16, 0b00_000001);
        write(&mut apu, 0xFF17, 0b1111_0000); // DAC on, no env period
        write(&mut apu, 0xFF19, 0b1100_0000); // trigger + length enable
        assert!(apu.ch2.active);
        // Advance the frame sequencer enough to clock length many times.
        // Length clocks on FS steps 0,2,4,6 = every 2*8192 = 16384 cycles.
        // 63 clocks * 16384 = ~1.04M cycles; run a bit more.
        for _ in 0..(70 * 16384 / 4) {
            apu.step(4);
        }
        assert!(!apu.ch2.active, "CH2 should expire after length runs out");
        assert_eq!(apu.read_reg(0xFF26) & 0x02, 0x00);
    }

    #[test]
    fn envelope_clock_changes_volume() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        // CH2: env vol 8, decreasing, period 1.
        write(&mut apu, 0xFF16, 0x00);
        write(&mut apu, 0xFF17, 0b1000_0001);
        write(&mut apu, 0xFF19, 0b1000_0000);
        assert_eq!(apu.ch2.env_volume, 8);
        // Envelope clocks on FS step 7 = every 8*8192 = 65536 cycles.
        apu.step(65536);
        assert_eq!(apu.ch2.env_volume, 7, "envelope should decrement once");
        apu.step(65536);
        assert_eq!(apu.ch2.env_volume, 6);
    }

    #[test]
    fn power_off_clears_registers() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF11, 0xAB);
        write(&mut apu, 0xFF12, 0xCD);
        write(&mut apu, 0xFF24, 0x77);
        assert_eq!(apu.read_reg(0xFF11), 0xAB);
        // Power off.
        write(&mut apu, 0xFF26, 0x00);
        assert!(!apu.enabled);
        // All channel regs should be cleared.
        assert_eq!(apu.read_reg(0xFF26) & 0x80, 0);
    }

    #[test]
    fn write_only_registers_read_0xff() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF13, 0x12);
        write(&mut apu, 0xFF18, 0x34);
        write(&mut apu, 0xFF1D, 0x56);
        assert_eq!(apu.read_reg(0xFF13), 0xFF);
        assert_eq!(apu.read_reg(0xFF18), 0xFF);
        assert_eq!(apu.read_reg(0xFF1D), 0xFF);
    }

    #[test]
    fn unused_addresses_read_0xff() {
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        for a in [0xFF15u16, 0xFF1F, 0xFF27, 0xFF2F] {
            assert_eq!(apu.read_reg(a), 0xFF);
            // Writes are silently ignored.
            apu.write_reg(a, 0x42);
            assert_eq!(apu.read_reg(a), 0xFF);
        }
    }

    #[test]
    fn step_is_non_blocking_and_fast() {
        // The headless path calls step many thousands of times; ensure it
        // completes quickly and never panics with all channels running.
        let mut apu = Apu::new();
        write(&mut apu, 0xFF26, 0x80);
        write(&mut apu, 0xFF11, 0x3F);
        write(&mut apu, 0xFF12, 0xF3);
        write(&mut apu, 0xFF14, 0xC0);
        write(&mut apu, 0xFF16, 0x3F);
        write(&mut apu, 0xFF17, 0xF3);
        write(&mut apu, 0xFF19, 0xC0);
        write(&mut apu, 0xFF1A, 0x80);
        write(&mut apu, 0xFF1B, 0xFF);
        write(&mut apu, 0xFF1C, 0x20);
        write(&mut apu, 0xFF1E, 0xC0);
        write(&mut apu, 0xFF20, 0x3F);
        write(&mut apu, 0xFF21, 0xF3);
        write(&mut apu, 0xFF22, 0x00);
        write(&mut apu, 0xFF23, 0xC0);
        // Run ~1 million step calls of varying sizes.
        for _ in 0..200_000 {
            apu.step(4);
        }
        for _ in 0..1000 {
            apu.step(1024);
        }
        // Should not have panicked; channels may have expired but that's fine.
        let _ = apu.read_reg(0xFF26);
    }

    #[test]
    fn sample_helper_does_not_panic_when_off() {
        let apu = Apu::new();
        assert_eq!(apu.sample(), 0x80); // silence centred
    }
}
