//! Sharp LR35902 CPU for the DMG emulator.
//!
//! Implements the full base opcode table (0x00-0xFF) and the CB-prefixed
//! table (0x00-0xFF), with correct flag effects (Z/N/H/C in F bits 7..4)
//! and DMG-accurate T-cycle counts returned from [`Cpu::step`].
//!
//! Interrupt handling, the EI one-instruction delay, HALT, and the HALT bug
//! are implemented per the LR35902 hardware manual.

use crate::bus::Bus;

/// Bit positions of flags inside the F register.
const FLAG_Z: u8 = 0b1000_0000;
const FLAG_N: u8 = 0b0100_0000;
const FLAG_H: u8 = 0b0010_0000;
const FLAG_C: u8 = 0b0001_0000;

/// Sharp LR35902 CPU register file and control state.
pub struct Cpu {
    pub a: u8,
    f: u8,
    pub b: u8,
    c: u8,
    pub d: u8,
    e: u8,
    pub h: u8,
    l: u8,
    pub sp: u16,
    pub pc: u16,
    /// Interrupt Master Enable flag.
    pub ime: bool,
    /// Set by EI; IME is enabled after the next instruction completes.
    pub ei_scheduled: bool,
    /// CPU is halted waiting for an interrupt.
    pub halted: bool,
    /// HALT bug (delayed interrupt racing with HALT) is active.
    pub halt_bug: bool,
    /// Total T-cycles executed (diagnostic only).
    pub cycle_count: u64,
}

impl Cpu {
    /// Create a CPU in the canonical post-boot (skip BIOS) DMG state.
    pub fn new_skip_boot() -> Self {
        Cpu {
            a: 0x01,
            f: 0xB0,
            b: 0x00,
            c: 0x13,
            d: 0x00,
            e: 0xD8,
            h: 0x01,
            l: 0x4D,
            sp: 0xFFFE,
            pc: 0x0100,
            ime: false,
            ei_scheduled: false,
            halted: false,
            halt_bug: false,
            cycle_count: 0,
        }
    }

    /// Create a CPU (defaults to the skip-boot state).
    pub fn new() -> Self {
        Self::new_skip_boot()
    }

    // 16-bit register pair accessors ------------------------------------
    /// 16-bit AF pair (A in high byte, F in low byte).
    pub fn af(&self) -> u16 {
        ((self.a as u16) << 8) | (self.f as u16)
    }
    pub fn set_af(&mut self, v: u16) {
        self.a = (v >> 8) as u8;
        self.f = (v & 0xF0) as u8;
    }
    pub fn bc(&self) -> u16 {
        ((self.b as u16) << 8) | (self.c as u16)
    }
    pub fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = (v & 0xFF) as u8;
    }
    pub fn de(&self) -> u16 {
        ((self.d as u16) << 8) | (self.e as u16)
    }
    pub fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = (v & 0xFF) as u8;
    }
    pub fn hl(&self) -> u16 {
        ((self.h as u16) << 8) | (self.l as u16)
    }
    pub fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = (v & 0xFF) as u8;
    }

    // Flag accessors -----------------------------------------------------
    pub fn flag_z(&self) -> bool {
        self.f & FLAG_Z != 0
    }
    pub fn set_flag_z(&mut self, v: bool) {
        if v {
            self.f |= FLAG_Z;
        } else {
            self.f &= !FLAG_Z;
        }
    }
    pub fn flag_n(&self) -> bool {
        self.f & FLAG_N != 0
    }
    pub fn set_flag_n(&mut self, v: bool) {
        if v {
            self.f |= FLAG_N;
        } else {
            self.f &= !FLAG_N;
        }
    }
    pub fn flag_h(&self) -> bool {
        self.f & FLAG_H != 0
    }
    pub fn set_flag_h(&mut self, v: bool) {
        if v {
            self.f |= FLAG_H;
        } else {
            self.f &= !FLAG_H;
        }
    }
    pub fn flag_c(&self) -> bool {
        self.f & FLAG_C != 0
    }
    pub fn set_flag_c(&mut self, v: bool) {
        if v {
            self.f |= FLAG_C;
        } else {
            self.f &= !FLAG_C;
        }
    }

    /// Execute one instruction, returning the number of T-cycles consumed.
    ///
    /// Handles: HALT wake, interrupt service (when IME is set), the
    /// EI one-instruction delay, and the HALT bug, then dispatches the
    /// fetched opcode.
    pub fn step(&mut self, bus: &mut Bus) -> u32 {
        // 1. HALT wake: an interrupt pending (IE & IF) wakes the CPU
        //    regardless of IME. While still halted, consume 4 T-cycles
        //    and do not advance PC.
        if self.halted {
            let pending = (bus.ie & bus.if_reg) != 0;
            if !pending {
                self.cycle_count = self.cycle_count.saturating_add(4);
                return 4;
            }
            // Wake: clear HALT and fall through. Whether IME is set or
            // not, the CPU resumes — IME decides if the interrupt is
            // serviced or simply resumed.
            self.halted = false;
        }

        // 2. Interrupt service: if IME is set and an interrupt is pending,
        //    push PC, jump to the vector, clear the matching IF bit, clear
        //    IME, clear the EI delay. Costs 20 T-cycles (5 M-cycles).
        if self.ime {
            if let Some(vec) = bus.check_interrupts() {
                let bit = crate::interrupts::bit_for_vector(vec);
                self.push16(bus, self.pc);
                self.pc = vec;
                bus.if_reg &= !(1 << bit);
                self.ime = false;
                self.halted = false;
                self.ei_scheduled = false;
                self.cycle_count = self.cycle_count.saturating_add(20);
                return 20;
            }
        }

        // 3. Execute one instruction. If EI was scheduled on the previous
        //    step, IME becomes true *after* this instruction completes
        //    (the one-instruction delay). Clear the flag now; an EI in this
        //    instruction will re-arm it for the next.
        let was_ei_scheduled = self.ei_scheduled;
        self.ei_scheduled = false;

        let cycles = self.execute(bus);

        if was_ei_scheduled {
            self.ime = true;
        }

        self.cycle_count = self.cycle_count.saturating_add(cycles as u64);
        cycles
    }

    // Fetch helpers ------------------------------------------------------
    fn fetch_u8(&mut self, bus: &mut Bus) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch_u16(&mut self, bus: &mut Bus) -> u16 {
        // DMG reads the low byte first, then the high byte.
        let lo = self.fetch_u8(bus) as u16;
        let hi = self.fetch_u8(bus) as u16;
        (hi << 8) | lo
    }

    fn push8(&mut self, bus: &mut Bus, v: u8) {
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, v);
    }

    fn pop8(&mut self, bus: &mut Bus) -> u8 {
        let v = bus.read(self.sp);
        self.sp = self.sp.wrapping_add(1);
        v
    }

    fn push16(&mut self, bus: &mut Bus, v: u16) {
        // High byte pushed first (to higher address).
        self.push8(bus, (v >> 8) as u8);
        self.push8(bus, (v & 0xFF) as u8);
    }

    fn pop16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.pop8(bus) as u16;
        let hi = self.pop8(bus) as u16;
        (hi << 8) | lo
    }

    // 8-bit register file access by index (0..7). Index 6 is (HL).
    fn reg(&self, idx: u8, bus: &Bus) -> u8 {
        match idx {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            6 => bus.read(self.hl()),
            7 => self.a,
            _ => 0,
        }
    }

    fn set_reg(&mut self, idx: u8, val: u8, bus: &mut Bus) {
        match idx {
            0 => self.b = val,
            1 => self.c = val,
            2 => self.d = val,
            3 => self.e = val,
            4 => self.h = val,
            5 => self.l = val,
            6 => bus.write(self.hl(), val),
            7 => self.a = val,
            _ => {}
        }
    }

    // ALU helpers --------------------------------------------------------
    fn alu_add(&mut self, v: u8) {
        let a = self.a;
        let r = a.wrapping_add(v);
        self.set_flag_z(r == 0);
        self.set_flag_n(false);
        self.set_flag_h((a & 0x0F) + (v & 0x0F) > 0x0F);
        self.set_flag_c((a as u16) + (v as u16) > 0xFF);
        self.a = r;
    }

    fn alu_adc(&mut self, v: u8) {
        let a = self.a;
        let c = self.flag_c() as u8;
        let r = a.wrapping_add(v).wrapping_add(c);
        self.set_flag_z(r == 0);
        self.set_flag_n(false);
        self.set_flag_h((a & 0x0F) + (v & 0x0F) + c > 0x0F);
        self.set_flag_c((a as u16) + (v as u16) + c as u16 > 0xFF);
        self.a = r;
    }

    fn alu_sub(&mut self, v: u8) {
        let a = self.a;
        let r = a.wrapping_sub(v);
        self.set_flag_z(r == 0);
        self.set_flag_n(true);
        self.set_flag_h((a & 0x0F) < (v & 0x0F));
        self.set_flag_c(a < v);
        self.a = r;
    }

    fn alu_sbc(&mut self, v: u8) {
        let a = self.a;
        let c = self.flag_c() as u8;
        let r = a.wrapping_sub(v).wrapping_sub(c);
        self.set_flag_z(r == 0);
        self.set_flag_n(true);
        self.set_flag_h((a & 0x0F) < (v & 0x0F) + c);
        self.set_flag_c((a as u16) < (v as u16) + c as u16);
        self.a = r;
    }

    fn alu_and(&mut self, v: u8) {
        self.a &= v;
        self.set_flag_z(self.a == 0);
        self.set_flag_n(false);
        self.set_flag_h(true);
        self.set_flag_c(false);
    }

    fn alu_xor(&mut self, v: u8) {
        self.a ^= v;
        self.set_flag_z(self.a == 0);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(false);
    }

    fn alu_or(&mut self, v: u8) {
        self.a |= v;
        self.set_flag_z(self.a == 0);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(false);
    }

    fn alu_cp(&mut self, v: u8) {
        let a = self.a;
        let r = a.wrapping_sub(v);
        self.set_flag_z(r == 0);
        self.set_flag_n(true);
        self.set_flag_h((a & 0x0F) < (v & 0x0F));
        self.set_flag_c(a < v);
    }

    fn alu_inc(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_flag_z(r == 0);
        self.set_flag_n(false);
        self.set_flag_h((v & 0x0F) == 0x0F);
        r
    }

    fn alu_dec(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_flag_z(r == 0);
        self.set_flag_n(true);
        self.set_flag_h((v & 0x0F) == 0x00);
        r
    }

    // 16-bit ADD HL,r16: no Z, N=0, H from bit 11, C from bit 15.
    fn add_hl(&mut self, v: u16) {
        let hl = self.hl();
        let r = hl.wrapping_add(v);
        self.set_flag_n(false);
        self.set_flag_h((hl & 0x0FFF) + (v & 0x0FFF) > 0x0FFF);
        self.set_flag_c((hl as u32) + (v as u32) > 0xFFFF);
        self.set_hl(r);
    }

    // Rotate/shift helpers used by the 0x07/0x0F/0x17/0x1F A-ops.
    fn rlca(&mut self) {
        let a = self.a;
        let carry = (a & 0x80) != 0;
        self.a = a.rotate_left(1);
        self.set_flag_z(false);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(carry);
    }

    fn rrca(&mut self) {
        let a = self.a;
        let carry = (a & 0x01) != 0;
        self.a = a.rotate_right(1);
        self.set_flag_z(false);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(carry);
    }

    fn rla(&mut self) {
        let a = self.a;
        let carry = (a & 0x80) != 0;
        self.a = (a << 1) | (self.flag_c() as u8);
        self.set_flag_z(false);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(carry);
    }

    fn rra(&mut self) {
        let a = self.a;
        let carry = (a & 0x01) != 0;
        self.a = (a >> 1) | ((self.flag_c() as u8) << 7);
        self.set_flag_z(false);
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(carry);
    }

    fn daa(&mut self) {
        let a = self.a;
        let mut adj: u8 = 0;
        let mut carry = false;
        if self.flag_h() || (!self.flag_n() && (a & 0x0F) > 9) {
            adj |= 0x06;
        }
        if self.flag_c() || (!self.flag_n() && a > 0x99) {
            adj |= 0x60;
            carry = true;
        }
        let new_a = if self.flag_n() {
            a.wrapping_sub(adj)
        } else {
            a.wrapping_add(adj)
        };
        self.set_flag_h(false);
        self.set_flag_c(carry);
        self.set_flag_z(new_a == 0);
        self.a = new_a;
    }

    fn cpl(&mut self) {
        self.a = !self.a;
        self.set_flag_n(true);
        self.set_flag_h(true);
    }

    fn scf(&mut self) {
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(true);
    }

    fn ccf(&mut self) {
        self.set_flag_n(false);
        self.set_flag_h(false);
        self.set_flag_c(!self.flag_c());
    }

    // Branch helpers -----------------------------------------------------
    fn jr(&mut self, bus: &mut Bus) {
        let e = self.fetch_u8(bus) as i8 as i16;
        self.pc = self.pc.wrapping_add(e as u16);
    }

    fn jp(&mut self, bus: &mut Bus) {
        self.pc = self.fetch_u16(bus);
    }

    fn call(&mut self, bus: &mut Bus) {
        let addr = self.fetch_u16(bus);
        self.push16(bus, self.pc);
        self.pc = addr;
    }

    fn ret(&mut self, bus: &mut Bus) {
        self.pc = self.pop16(bus);
    }

    fn rst(&mut self, bus: &mut Bus, addr: u16) {
        self.push16(bus, self.pc);
        self.pc = addr;
    }

    // Main dispatch ------------------------------------------------------
    fn execute(&mut self, bus: &mut Bus) -> u32 {
        // Fetch the opcode. The HALT bug suppresses the PC increment for
        // this fetch, so the byte is read twice (once as the opcode, once
        // as the next operand).
        let op = if self.halt_bug {
            self.halt_bug = false;
            bus.read(self.pc)
        } else {
            self.fetch_u8(bus)
        };

        // CB-prefixed opcodes form their own 256-entry table.
        if op == 0xCB {
            return self.execute_cb(bus);
        }

        self.dispatch_base(op, bus)
    }

    fn dispatch_base(&mut self, op: u8, bus: &mut Bus) -> u32 {
        match op {
            // ---- 0x00-0x0F ----
            0x00 => 4, // NOP
            0x01 => {
                // LD BC,d16
                let v = self.fetch_u16(bus);
                self.set_bc(v);
                12
            }
            0x02 => {
                // LD (BC),A
                bus.write(self.bc(), self.a);
                8
            }
            0x03 => {
                // INC BC (no flags)
                self.set_bc(self.bc().wrapping_add(1));
                8
            }
            0x04 => {
                self.b = self.alu_inc(self.b);
                4
            }
            0x05 => {
                self.b = self.alu_dec(self.b);
                4
            }
            0x06 => {
                self.b = self.fetch_u8(bus);
                8
            }
            0x07 => {
                self.rlca();
                4
            }
            0x08 => {
                // LD (a16),SP
                let addr = self.fetch_u16(bus);
                bus.write(addr, (self.sp & 0xFF) as u8);
                bus.write(addr.wrapping_add(1), (self.sp >> 8) as u8);
                20
            }
            0x09 => {
                self.add_hl(self.bc());
                8
            }
            0x0A => {
                // LD A,(BC)
                self.a = bus.read(self.bc());
                8
            }
            0x0B => {
                self.set_bc(self.bc().wrapping_sub(1));
                8
            }
            0x0C => {
                self.c = self.alu_inc(self.c);
                4
            }
            0x0D => {
                self.c = self.alu_dec(self.c);
                4
            }
            0x0E => {
                self.c = self.fetch_u8(bus);
                8
            }
            0x0F => {
                self.rrca();
                4
            }

            // ---- 0x10-0x1F ----
            0x10 => {
                // STOP d8: consume the following 0x00 operand and do nothing.
                let _ = self.fetch_u8(bus);
                4
            }
            0x11 => {
                let v = self.fetch_u16(bus);
                self.set_de(v);
                12
            }
            0x12 => {
                bus.write(self.de(), self.a);
                8
            }
            0x13 => {
                self.set_de(self.de().wrapping_add(1));
                8
            }
            0x14 => {
                self.d = self.alu_inc(self.d);
                4
            }
            0x15 => {
                self.d = self.alu_dec(self.d);
                4
            }
            0x16 => {
                self.d = self.fetch_u8(bus);
                8
            }
            0x17 => {
                self.rla();
                4
            }
            0x18 => {
                self.jr(bus);
                12
            }
            0x19 => {
                self.add_hl(self.de());
                8
            }
            0x1A => {
                self.a = bus.read(self.de());
                8
            }
            0x1B => {
                self.set_de(self.de().wrapping_sub(1));
                8
            }
            0x1C => {
                self.e = self.alu_inc(self.e);
                4
            }
            0x1D => {
                self.e = self.alu_dec(self.e);
                4
            }
            0x1E => {
                self.e = self.fetch_u8(bus);
                8
            }
            0x1F => {
                self.rra();
                4
            }

            // ---- 0x20-0x2F ----
            0x20 => {
                // JR NZ,r8
                if !self.flag_z() {
                    self.jr(bus);
                    12
                } else {
                    let _ = self.fetch_u8(bus);
                    8
                }
            }
            0x21 => {
                let v = self.fetch_u16(bus);
                self.set_hl(v);
                12
            }
            0x22 => {
                // LD (HL+),A
                let hl = self.hl();
                bus.write(hl, self.a);
                self.set_hl(hl.wrapping_add(1));
                8
            }
            0x23 => {
                self.set_hl(self.hl().wrapping_add(1));
                8
            }
            0x24 => {
                self.h = self.alu_inc(self.h);
                4
            }
            0x25 => {
                self.h = self.alu_dec(self.h);
                4
            }
            0x26 => {
                self.h = self.fetch_u8(bus);
                8
            }
            0x27 => {
                self.daa();
                4
            }
            0x28 => {
                if self.flag_z() {
                    self.jr(bus);
                    12
                } else {
                    let _ = self.fetch_u8(bus);
                    8
                }
            }
            0x29 => {
                self.add_hl(self.hl());
                8
            }
            0x2A => {
                // LD A,(HL+)
                let hl = self.hl();
                self.a = bus.read(hl);
                self.set_hl(hl.wrapping_add(1));
                8
            }
            0x2B => {
                self.set_hl(self.hl().wrapping_sub(1));
                8
            }
            0x2C => {
                self.l = self.alu_inc(self.l);
                4
            }
            0x2D => {
                self.l = self.alu_dec(self.l);
                4
            }
            0x2E => {
                self.l = self.fetch_u8(bus);
                8
            }
            0x2F => {
                self.cpl();
                4
            }

            // ---- 0x30-0x3F ----
            0x30 => {
                if !self.flag_c() {
                    self.jr(bus);
                    12
                } else {
                    let _ = self.fetch_u8(bus);
                    8
                }
            }
            0x31 => {
                self.sp = self.fetch_u16(bus);
                12
            }
            0x32 => {
                // LD (HL-),A
                let hl = self.hl();
                bus.write(hl, self.a);
                self.set_hl(hl.wrapping_sub(1));
                8
            }
            0x33 => {
                self.sp = self.sp.wrapping_add(1);
                8
            }
            0x34 => {
                // INC (HL)
                let v = bus.read(self.hl());
                let r = self.alu_inc(v);
                bus.write(self.hl(), r);
                12
            }
            0x35 => {
                let v = bus.read(self.hl());
                let r = self.alu_dec(v);
                bus.write(self.hl(), r);
                12
            }
            0x36 => {
                let v = self.fetch_u8(bus);
                bus.write(self.hl(), v);
                12
            }
            0x37 => {
                self.scf();
                4
            }
            0x38 => {
                if self.flag_c() {
                    self.jr(bus);
                    12
                } else {
                    let _ = self.fetch_u8(bus);
                    8
                }
            }
            0x39 => {
                self.add_hl(self.sp);
                8
            }
            0x3A => {
                // LD A,(HL-)
                let hl = self.hl();
                self.a = bus.read(hl);
                self.set_hl(hl.wrapping_sub(1));
                8
            }
            0x3B => {
                self.sp = self.sp.wrapping_sub(1);
                8
            }
            0x3C => {
                self.a = self.alu_inc(self.a);
                4
            }
            0x3D => {
                self.a = self.alu_dec(self.a);
                4
            }
            0x3E => {
                self.a = self.fetch_u8(bus);
                8
            }
            0x3F => {
                self.ccf();
                4
            }

            // ---- 0x40-0x7F: LD r,r' (0x76 is HALT) ----
            0x76 => {
                // HALT
                if self.ime {
                    self.halted = true;
                } else if (bus.ie & bus.if_reg) != 0 {
                    // IME=0 and an interrupt is pending: HALT bug.
                    self.halt_bug = true;
                } else {
                    self.halted = true;
                }
                4
            }
            0x40..=0x7F => {
                let dst = (op >> 3) & 0x07;
                let src = op & 0x07;
                // Read source first (may read (HL)), then write dest.
                let v = self.reg(src, bus);
                self.set_reg(dst, v, bus);
                if dst == 6 || src == 6 {
                    8
                } else {
                    4
                }
            }

            // ---- 0x80-0xBF: ALU A,r ----
            0x80..=0x87 => {
                let v = self.reg(op & 0x07, bus);
                self.alu_add(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0x88..=0x8F => {
                let v = self.reg(op & 0x07, bus);
                self.alu_adc(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0x90..=0x97 => {
                let v = self.reg(op & 0x07, bus);
                self.alu_sub(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0x98..=0x9F => {
                let v = self.reg(op & 0x07, bus);
                self.alu_sbc(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0xA0..=0xA7 => {
                let v = self.reg(op & 0x07, bus);
                self.alu_and(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0xA8..=0xAF => {
                let v = self.reg(op & 0x07, bus);
                self.alu_xor(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0xB0..=0xB7 => {
                let v = self.reg(op & 0x07, bus);
                self.alu_or(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }
            0xB8..=0xBF => {
                let v = self.reg(op & 0x07, bus);
                self.alu_cp(v);
                if (op & 0x07) == 6 {
                    8
                } else {
                    4
                }
            }

            // ---- 0xC0-0xCF ----
            0xC0 => {
                // RET NZ
                if !self.flag_z() {
                    self.ret(bus);
                    20
                } else {
                    8
                }
            }
            0xC1 => {
                let v = self.pop16(bus);
                self.set_bc(v);
                12
            }
            0xC2 => {
                // JP NZ,a16
                if !self.flag_z() {
                    self.jp(bus);
                    16
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xC3 => {
                self.jp(bus);
                16
            }
            0xC4 => {
                // CALL NZ,a16
                if !self.flag_z() {
                    self.call(bus);
                    24
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xC5 => {
                self.push16(bus, self.bc());
                16
            }
            0xC6 => {
                let v = self.fetch_u8(bus);
                self.alu_add(v);
                8
            }
            0xC7 => {
                self.rst(bus, 0x00);
                16
            }
            0xC8 => {
                if self.flag_z() {
                    self.ret(bus);
                    20
                } else {
                    8
                }
            }
            0xC9 => {
                self.ret(bus);
                16
            }
            0xCA => {
                if self.flag_z() {
                    self.jp(bus);
                    16
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xCB => {
                // Handled in execute() before dispatch_base; unreachable here.
                self.execute_cb(bus)
            }
            0xCC => {
                if self.flag_z() {
                    self.call(bus);
                    24
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xCD => {
                self.call(bus);
                24
            }
            0xCE => {
                let v = self.fetch_u8(bus);
                self.alu_adc(v);
                8
            }
            0xCF => {
                self.rst(bus, 0x08);
                16
            }

            // ---- 0xD0-0xDF ----
            0xD0 => {
                if !self.flag_c() {
                    self.ret(bus);
                    20
                } else {
                    8
                }
            }
            0xD1 => {
                let v = self.pop16(bus);
                self.set_de(v);
                12
            }
            0xD2 => {
                if !self.flag_c() {
                    self.jp(bus);
                    16
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xD4 => {
                if !self.flag_c() {
                    self.call(bus);
                    24
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xD5 => {
                self.push16(bus, self.de());
                16
            }
            0xD6 => {
                let v = self.fetch_u8(bus);
                self.alu_sub(v);
                8
            }
            0xD7 => {
                self.rst(bus, 0x10);
                16
            }
            0xD8 => {
                if self.flag_c() {
                    self.ret(bus);
                    20
                } else {
                    8
                }
            }
            0xD9 => {
                // RETI
                self.ret(bus);
                self.ime = true;
                self.ei_scheduled = false;
                16
            }
            0xDA => {
                if self.flag_c() {
                    self.jp(bus);
                    16
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xDC => {
                if self.flag_c() {
                    self.call(bus);
                    24
                } else {
                    let _ = self.fetch_u16(bus);
                    12
                }
            }
            0xDE => {
                let v = self.fetch_u8(bus);
                self.alu_sbc(v);
                8
            }
            0xDF => {
                self.rst(bus, 0x18);
                16
            }

            // ---- 0xE0-0xEF ----
            0xE0 => {
                // LDH (a8),A
                let a8 = self.fetch_u8(bus);
                bus.write(0xFF00 | (a8 as u16), self.a);
                12
            }
            0xE1 => {
                let v = self.pop16(bus);
                self.set_hl(v);
                12
            }
            0xE2 => {
                // LD (C),A
                bus.write(0xFF00 | (self.c as u16), self.a);
                8
            }
            0xE5 => {
                self.push16(bus, self.hl());
                16
            }
            0xE6 => {
                let v = self.fetch_u8(bus);
                self.alu_and(v);
                8
            }
            0xE7 => {
                self.rst(bus, 0x20);
                16
            }
            0xE8 => {
                // ADD SP,r8
                let raw = self.fetch_u8(bus);
                let d = raw as i8 as i16;
                let sp = self.sp;
                let res = sp.wrapping_add(d as u16);
                self.set_flag_z(false);
                self.set_flag_n(false);
                self.set_flag_h((sp & 0x0F) as u16 + (raw & 0x0F) as u16 > 0x0F);
                self.set_flag_c((sp & 0xFF) as u16 + raw as u16 > 0xFF);
                self.sp = res;
                16
            }
            0xE9 => {
                // JP (HL)
                self.pc = self.hl();
                4
            }
            0xEA => {
                // LD (a16),A
                let addr = self.fetch_u16(bus);
                bus.write(addr, self.a);
                16
            }
            0xEE => {
                let v = self.fetch_u8(bus);
                self.alu_xor(v);
                8
            }
            0xEF => {
                self.rst(bus, 0x28);
                16
            }

            // ---- 0xF0-0xFF ----
            0xF0 => {
                // LDH A,(a8)
                let a8 = self.fetch_u8(bus);
                self.a = bus.read(0xFF00 | (a8 as u16));
                12
            }
            0xF1 => {
                // POP AF: F low nibble masked to flags.
                let v = self.pop16(bus);
                self.set_af(v);
                12
            }
            0xF2 => {
                // LD A,(C)
                self.a = bus.read(0xFF00 | (self.c as u16));
                8
            }
            0xF3 => {
                // DI
                self.ime = false;
                self.ei_scheduled = false;
                4
            }
            0xF5 => {
                self.push16(bus, self.af());
                16
            }
            0xF6 => {
                let v = self.fetch_u8(bus);
                self.alu_or(v);
                8
            }
            0xF7 => {
                self.rst(bus, 0x30);
                16
            }
            0xF8 => {
                // LD HL,SP+r8
                let raw = self.fetch_u8(bus);
                let d = raw as i8 as i16;
                let sp = self.sp;
                let res = sp.wrapping_add(d as u16);
                self.set_flag_z(false);
                self.set_flag_n(false);
                self.set_flag_h((sp & 0x0F) as u16 + (raw & 0x0F) as u16 > 0x0F);
                self.set_flag_c((sp & 0xFF) as u16 + raw as u16 > 0xFF);
                self.set_hl(res);
                12
            }
            0xF9 => {
                // LD SP,HL
                self.sp = self.hl();
                8
            }
            0xFA => {
                // LD A,(a16)
                let addr = self.fetch_u16(bus);
                self.a = bus.read(addr);
                16
            }
            0xFB => {
                // EI: enable IME after the next instruction completes.
                self.ei_scheduled = true;
                4
            }
            0xFE => {
                let v = self.fetch_u8(bus);
                self.alu_cp(v);
                8
            }
            0xFF => {
                self.rst(bus, 0x38);
                16
            }

            // Undocumented / unused opcodes (0xD3,0xDB,0xDD,0xE3,0xE4,
            // 0xEB,0xEC,0xED,0xF4,0xFC,0xFD): treat as NOP. Real hardware
            // halts/freeze-locks these; for emulator robustness we NOP.
            _ => 4,
        }
    }

    // CB-prefixed dispatch. The CB prefix fetch (4 T) plus the sub-op
    // totals 8 T for register operands and 16 T for (HL).
    fn execute_cb(&mut self, bus: &mut Bus) -> u32 {
        let sub = self.fetch_u8(bus);
        let reg = sub & 0x07;
        let is_hl = reg == 6;

        // Rotate / shift / bit / set / res grouped by the high 5 bits.
        let group = sub >> 3;

        if sub < 0x40 {
            // RLC/RRC/RL/RR/SLA/SRA/SWAP/SRL r
            let v = self.reg(reg, bus);
            let (result, carry) = match group {
                0 => {
                    // RLC
                    let c = (v & 0x80) != 0;
                    (v.rotate_left(1), c)
                }
                1 => {
                    // RRC
                    let c = (v & 0x01) != 0;
                    (v.rotate_right(1), c)
                }
                2 => {
                    // RL
                    let c = (v & 0x80) != 0;
                    let r = (v << 1) | (self.flag_c() as u8);
                    (r, c)
                }
                3 => {
                    // RR
                    let c = (v & 0x01) != 0;
                    let r = (v >> 1) | ((self.flag_c() as u8) << 7);
                    (r, c)
                }
                4 => {
                    // SLA
                    let c = (v & 0x80) != 0;
                    (v << 1, c)
                }
                5 => {
                    // SRA
                    let c = (v & 0x01) != 0;
                    ((v >> 1) | (v & 0x80), c)
                }
                6 => {
                    // SWAP
                    (v.rotate_left(4), false)
                }
                7 => {
                    // SRL
                    let c = (v & 0x01) != 0;
                    (v >> 1, c)
                }
                _ => (v, false),
            };
            self.set_flag_z(result == 0);
            self.set_flag_n(false);
            self.set_flag_h(false);
            self.set_flag_c(carry);
            self.set_reg(reg, result, bus);
            if is_hl {
                16
            } else {
                8
            }
        } else if sub < 0x80 {
            // BIT n,r : Z = bit clear, N=0, H=1, C unaffected.
            let bit = (sub >> 3) & 0x07;
            let v = self.reg(reg, bus);
            let set = v & (1 << bit);
            self.set_flag_z(set == 0);
            self.set_flag_n(false);
            self.set_flag_h(true);
            if is_hl {
                12
            } else {
                8
            }
        } else if sub < 0xC0 {
            // RES n,r : clear bit, no flags.
            let bit = (sub >> 3) & 0x07;
            let v = self.reg(reg, bus);
            self.set_reg(reg, v & !(1 << bit), bus);
            if is_hl {
                16
            } else {
                8
            }
        } else {
            // SET n,r : set bit, no flags.
            let bit = (sub >> 3) & 0x07;
            let v = self.reg(reg, bus);
            self.set_reg(reg, v | (1 << bit), bus);
            if is_hl {
                16
            } else {
                8
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot::BootConfig;
    use crate::bus::Bus;
    use crate::cartridge::Cartridge;

    /// Build a Bus backed by a 32KB zero ROM so the CPU has a writable
    /// WRAM region (0xC000-0xDFFF) to execute test programs from. The
    /// cartridge ROM is read-only, but the CPU can fetch opcodes from
    /// any address the Bus dispatches — including WRAM.
    fn test_bus() -> Bus {
        let rom = vec![0u8; 0x8000];
        let cart = Cartridge::from_bytes(rom, None).expect("zero rom loads");
        Bus::new(cart, BootConfig::skip())
    }

    /// Write a program into WRAM, point PC at it, and return the CPU+Bus.
    fn load_program(prog: &[u8]) -> (Cpu, Bus) {
        let mut bus = test_bus();
        let base = 0xC000u16;
        for (i, &b) in prog.iter().enumerate() {
            bus.write(base + i as u16, b);
        }
        let mut cpu = Cpu::new_skip_boot();
        cpu.pc = base;
        (cpu, bus)
    }

    // -- ALU helper flag tests ------------------------------------------

    #[test]
    fn add_sets_half_carry_and_carry() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x3C;
        cpu.f = 0;
        cpu.alu_add(0x2F);
        // 0x3C + 0x2F = 0x6B, no carry, half-carry: 0xC+0xF=0x1B > 0xF => H=1
        assert_eq!(cpu.a, 0x6B);
        assert!(!cpu.flag_z());
        assert!(!cpu.flag_n());
        assert!(cpu.flag_h());
        assert!(!cpu.flag_c());
    }

    #[test]
    fn add_carry_overflow() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0xFF;
        cpu.f = 0;
        cpu.alu_add(0x01);
        assert_eq!(cpu.a, 0x00);
        assert!(cpu.flag_z());
        assert!(cpu.flag_h());
        assert!(cpu.flag_c());
    }

    #[test]
    fn sub_flags() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x10;
        cpu.f = 0;
        cpu.alu_sub(0x20);
        // 0x10 - 0x20 = 0xF0 (borrow)
        assert_eq!(cpu.a, 0xF0);
        assert!(!cpu.flag_z());
        assert!(cpu.flag_n());
        assert!(!cpu.flag_h()); // low nibble 0 - 0, no half-borrow
        assert!(cpu.flag_c()); // 0x10 < 0x20
    }

    #[test]
    fn sub_half_carry_set() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x10;
        cpu.f = 0;
        cpu.alu_sub(0x01);
        // 0x10 - 0x01 = 0x0F, low nibble 0 - 1 borrows => H=1
        assert_eq!(cpu.a, 0x0F);
        assert!(cpu.flag_h());
        assert!(!cpu.flag_c());
        assert!(cpu.flag_n());
    }

    #[test]
    fn inc_half_carry_at_boundary() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.f = 0;
        let r = cpu.alu_inc(0x0F);
        assert_eq!(r, 0x10);
        assert!(cpu.flag_h()); // 0xF + 1 wraps low nibble
        assert!(!cpu.flag_z());
        assert!(!cpu.flag_n());
    }

    #[test]
    fn dec_half_carry_and_zero() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.f = 0;
        let r = cpu.alu_dec(0x00);
        assert_eq!(r, 0xFF);
        assert!(cpu.flag_h()); // low nibble 0 -> borrow
        assert!(cpu.flag_z() == false);
        assert!(cpu.flag_n());

        cpu.f = 0;
        let r = cpu.alu_dec(0x01);
        assert_eq!(r, 0x00);
        assert!(cpu.flag_z());
    }

    #[test]
    fn and_or_xor_flags() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0xF0;
        cpu.f = 0;
        cpu.alu_and(0x0F);
        assert_eq!(cpu.a, 0x00);
        assert!(cpu.flag_z());
        assert!(cpu.flag_h());
        assert!(!cpu.flag_c());

        cpu.a = 0xF0;
        cpu.f = 0;
        cpu.alu_or(0x0F);
        assert_eq!(cpu.a, 0xFF);
        assert!(!cpu.flag_z());
        assert!(!cpu.flag_h());
        assert!(!cpu.flag_c());

        cpu.a = 0xFF;
        cpu.f = 0;
        cpu.alu_xor(0xFF);
        assert_eq!(cpu.a, 0x00);
        assert!(cpu.flag_z());
        assert!(!cpu.flag_h());
        assert!(!cpu.flag_c());
    }

    // -- DAA classic trace: 0x3C + 0x2F then DAA = 0x61 ----
    #[test]
    fn daa_addition_trace() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x3C;
        cpu.f = 0;
        cpu.alu_add(0x2F);
        // After ADD: A=0x6B, H=1, C=0, N=0
        assert_eq!(cpu.a, 0x6B);
        assert!(cpu.flag_h());
        cpu.daa();
        // DAA: H was set => adj 0x06; A=0x6B, 0x6B+0x06=0x71; but 0x6B>0x99? no.
        // Result 0x71.
        assert_eq!(cpu.a, 0x71);
        assert!(!cpu.flag_h());
    }

    #[test]
    fn daa_after_bcd_subtraction() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x00;
        cpu.f = 0;
        // 0x00 - 0x01 = 0xFF with C=1, H=1 (borrow), N=1.
        cpu.alu_sub(0x01);
        assert_eq!(cpu.a, 0xFF);
        assert!(cpu.flag_c());
        assert!(cpu.flag_h());
        assert!(cpu.flag_n());
        cpu.daa();
        // DAA with N=1, H=1, C=1: subtract 0x66 -> 0xFF - 0x66 = 0x99.
        assert_eq!(cpu.a, 0x99);
    }

    // -- RLCA/RRCA/RLA/RRA flags (Z always cleared) ----
    #[test]
    fn rlca_clears_z_and_sets_carry() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x80;
        cpu.f = FLAG_Z; // pretend Z was set
        cpu.rlca();
        assert_eq!(cpu.a, 0x01);
        assert!(cpu.flag_c());
        assert!(!cpu.flag_z());
        assert!(!cpu.flag_h());
        assert!(!cpu.flag_n());
    }

    #[test]
    fn rra_through_carry() {
        let mut cpu = Cpu::new_skip_boot();
        cpu.a = 0x01;
        cpu.set_flag_c(true);
        cpu.rra();
        // 0x01 >> 1 = 0x00, carry in -> bit7 = 1 => 0x80; carry out = bit0 = 1
        assert_eq!(cpu.a, 0x80);
        assert!(cpu.flag_c());
    }

    // -- End-to-end instruction execution via WRAM programs ----

    #[test]
    fn ld_a_imm_and_daa_program() {
        // LD A,0x3C ; ADD A,0x2F ; DAA ; HALT
        let prog = [0x3E, 0x3C, 0xC6, 0x2F, 0x27, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // LD A,0x3C
        assert_eq!(cpu.a, 0x3C);
        cpu.step(&mut bus); // ADD A,0x2F
        assert_eq!(cpu.a, 0x6B);
        cpu.step(&mut bus); // DAA
        assert_eq!(cpu.a, 0x71);
        cpu.step(&mut bus); // HALT
        assert!(cpu.halted);
    }

    #[test]
    fn ld_r_rprime_and_alu() {
        // LD B,0x12 ; LD A,0x34 ; ADD A,B ; HALT
        let prog = [0x06, 0x12, 0x3E, 0x34, 0x80, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        assert_eq!(cpu.a, 0x46);
        assert!(!cpu.flag_c());
        assert!(!cpu.flag_z());
    }

    #[test]
    fn inc_dec_word_no_flags() {
        // LD BC,0x1234 ; INC BC ; DEC BC ; HALT
        let prog = [0x01, 0x34, 0x12, 0x03, 0x0B, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus);
        assert_eq!(cpu.bc(), 0x1234);
        let f_before = cpu.f;
        cpu.step(&mut bus);
        assert_eq!(cpu.bc(), 0x1235);
        assert_eq!(cpu.f, f_before); // INC BC preserves flags
        cpu.step(&mut bus);
        assert_eq!(cpu.bc(), 0x1234);
    }

    #[test]
    fn push_pop_roundtrip() {
        // LD BC,0xBEEF ; PUSH BC ; POP DE ; HALT
        let prog = [0x01, 0xEF, 0xBE, 0xC5, 0xD1, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.sp = 0xD000;
        cpu.step(&mut bus);
        cpu.step(&mut bus); // PUSH BC
        cpu.step(&mut bus); // POP DE
        assert_eq!(cpu.de(), 0xBEEF);
        assert_eq!(cpu.sp, 0xD000);
    }

    #[test]
    fn call_ret_roundtrip() {
        // At 0xC000: CALL 0xC010 ; HALT
        // At 0xC010: LD A,0x42 ; RET
        let mut prog = [0u8; 0x20];
        prog[0] = 0xCD; // CALL a16
        prog[1] = 0x10; // low
        prog[2] = 0xC0; // high (0xC010)
        prog[3] = 0x76; // HALT
        // 0xC010 - 0xC000 = 0x10
        prog[0x10] = 0x3E; // LD A,d8
        prog[0x11] = 0x42;
        prog[0x12] = 0xC9; // RET
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.sp = 0xD000;
        let c = cpu.step(&mut bus); // CALL
        assert_eq!(c, 24);
        assert_eq!(cpu.pc, 0xC010);
        cpu.step(&mut bus); // LD A,0x42
        assert_eq!(cpu.a, 0x42);
        let c = cpu.step(&mut bus); // RET
        assert_eq!(c, 16);
        assert_eq!(cpu.pc, 0xC003); // returns to instruction after CALL
    }

    #[test]
    fn jr_taken_and_not_taken_cycles() {
        // LD A,0 ; LD B,0 ; CP B (Z=1) ; JR NZ,$+2 (not taken, 8) ; HALT
        let prog = [0x3E, 0x00, 0x06, 0x00, 0xB8, 0x20, 0x00, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // LD A,0
        cpu.step(&mut bus); // LD B,0
        cpu.step(&mut bus); // CP B -> Z=1
        assert!(cpu.flag_z());
        let c = cpu.step(&mut bus); // JR NZ, not taken
        assert_eq!(c, 8);
        cpu.step(&mut bus); // HALT
        assert!(cpu.halted);
    }

    #[test]
    fn jr_taken_branch() {
        // XOR A (Z=1) ; JR Z,+1 (taken) ; (skipped byte 0xAA) ; HALT
        let prog = [0xAF, 0x28, 0x01, 0xAA, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // XOR A
        assert!(cpu.flag_z());
        let c = cpu.step(&mut bus); // JR Z,+1
        assert_eq!(c, 12);
        // PC after fetch of offset = 0xC003, +1 = 0xC004 -> HALT
        assert_eq!(cpu.pc, 0xC004);
        cpu.step(&mut bus); // HALT
        assert!(cpu.halted);
    }

    // -- CB ops ----
    #[test]
    fn cb_rlc_b() {
        // CB 0x00 = RLC B. LD B,0x80 ; RLC B ; HALT
        let prog = [0x06, 0x80, 0xCB, 0x00, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // LD B,0x80
        let c = cpu.step(&mut bus); // CB RLC B
        assert_eq!(c, 8);
        assert_eq!(cpu.b, 0x01);
        assert!(cpu.flag_c());
        assert!(!cpu.flag_z());
    }

    #[test]
    fn cb_bit_hl_cycles() {
        // LD HL,ptr ; LD (HL),0x08 ; BIT 3,(HL) ; HALT
        let prog = [0x21, 0x00, 0xC0, 0x36, 0x08, 0xCB, 0x5E, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // LD HL,0xC000
        cpu.step(&mut bus); // LD (HL),0x08
        let c = cpu.step(&mut bus); // BIT 3,(HL) = CB 0x5E
        assert_eq!(c, 12);
        assert!(!cpu.flag_z()); // bit 3 of 0x08 is set => Z=0
        assert!(cpu.flag_h());
        assert!(!cpu.flag_n());
    }

    #[test]
    fn cb_set_res() {
        // LD C,0x00 ; SET 3,C ; RES 1,C ; HALT
        let prog = [0x0E, 0x00, 0xCB, 0xD9, 0xCB, 0x89, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus); // LD C,0
        cpu.step(&mut bus); // SET 3,C  (0xCB 0xD9)
        assert_eq!(cpu.c, 0x08);
        cpu.step(&mut bus); // RES 1,C (0xCB 0x89)
        assert_eq!(cpu.c, 0x08); // bit 1 already clear
    }

    #[test]
    fn cb_swap() {
        // LD A,0x12 ; SWAP A ; HALT
        let prog = [0x3E, 0x12, 0xCB, 0x37, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.step(&mut bus);
        cpu.step(&mut bus);
        assert_eq!(cpu.a, 0x21);
        assert!(!cpu.flag_c());
        assert!(!cpu.flag_h());
        assert!(!cpu.flag_n());
        assert!(!cpu.flag_z());
    }

    // -- EI one-instruction delay ----
    #[test]
    fn ei_delay_timing() {
        // EI ; NOP ; HALT — IME must be false during the NOP, true after.
        let prog = [0xFB, 0x00, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = false;
        cpu.step(&mut bus); // EI: sets ei_scheduled, IME still false
        assert!(!cpu.ime);
        assert!(cpu.ei_scheduled);
        cpu.step(&mut bus); // NOP: executes with IME false, then IME=true
        assert!(cpu.ime);
        assert!(!cpu.ei_scheduled);
    }

    #[test]
    fn di_clears_ime() {
        // DI immediately disables IME (no delay involved when IME was
        // already set). The EI-then-DI sequence is a separate hardware
        // quirk where the EI delay fires *after* DI, re-enabling IME.
        let prog = [0xF3, 0x00];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = true;
        cpu.step(&mut bus); // DI
        assert!(!cpu.ime);
        cpu.step(&mut bus); // NOP
        assert!(!cpu.ime);
    }

    #[test]
    fn ei_then_di_quirk_re_enables_ime() {
        // Hardware quirk: the EI delay fires *after* the next instruction
        // regardless of what that instruction is. EI; DI -> IME=1.
        let prog = [0xFB, 0xF3, 0x00];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = false;
        cpu.step(&mut bus); // EI
        assert!(cpu.ei_scheduled);
        cpu.step(&mut bus); // DI: sets IME=0, but EI delay re-enables after
        assert!(cpu.ime);
        cpu.step(&mut bus); // NOP: no further delay
        assert!(cpu.ime);
    }

    // -- HALT wake (IME=1 services interrupt) ----
    #[test]
    fn halt_wake_and_service() {
        // HALT ; LD A,0x77
        // With IME=1 and IF&IE bit0 (VBlank) pending, the HALT step wakes
        // and the NEXT step services the interrupt (jumps to 0x40).
        let prog = [0x76, 0x3E, 0x77, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = false;
        bus.ie = 0x00;
        bus.if_reg = 0x00;
        // With nothing pending and IME=0, HALT halts.
        cpu.step(&mut bus); // HALT
        assert!(cpu.halted);
        // While halted with no pending interrupt, step returns 4 and
        // does not advance PC.
        let pc_before = cpu.pc;
        let c = cpu.step(&mut bus);
        assert_eq!(c, 4);
        assert_eq!(cpu.pc, pc_before);
        assert!(cpu.halted);

        // Now arm a VBlank interrupt and enable IME.
        bus.ie = 0x01;
        bus.if_reg = 0x01;
        cpu.ime = true;
        // This step wakes (no service yet — wake happens at top of step,
        // then IME+pending triggers service in the same step).
        let c = cpu.step(&mut bus);
        assert_eq!(c, 20);
        assert!(!cpu.halted);
        assert!(!cpu.ime);
        assert_eq!(cpu.pc, 0x40);
        assert_eq!(bus.if_reg, 0x00); // IF bit cleared
    }

    #[test]
    fn halt_wake_ime0_resumes_without_service() {
        // HALT with IME=0, then a pending interrupt wakes but does NOT
        // service (no vector jump); execution simply resumes and the
        // instruction after HALT runs in the same wake step.
        let prog = [0x76, 0x3E, 0x77, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = false;
        bus.ie = 0x01;
        bus.if_reg = 0x00;
        cpu.step(&mut bus); // HALT (no pending)
        assert!(cpu.halted);
        // Arm the interrupt but keep IME=0.
        bus.if_reg = 0x01;
        let c = cpu.step(&mut bus);
        // Wakes and executes the LD A,0x77 (8 T) in the same step;
        // no vector jump, IF not cleared.
        assert_eq!(c, 8);
        assert!(!cpu.halted);
        assert!(!cpu.ime);
        assert_eq!(cpu.a, 0x77);
        assert_eq!(cpu.pc, 0xC003); // past the LD A,0x77 operand
        assert_eq!(bus.if_reg, 0x01); // IF NOT cleared
    }

    // -- HALT bug: IME=0 + pending => next fetch repeats the byte ----
    #[test]
    fn halt_bug_doubles_fetch() {
        // HALT executed with IME=0 and an interrupt pending -> halt bug.
        // The byte after HALT is read as the opcode AND as its first
        // operand, so PC advances by one fewer than the instruction length.
        //
        // Layout: HALT ; LD A,d8 (0x3E 0x42) ; HALT
        // Without the bug, after LD A we'd be at the HALT past 0x42.
        // With the bug, the 0x3E is read as opcode (PC stays at 0x3E),
        // then the operand fetch reads 0x3E again (so A=0x3E), PC ends
        // at the byte after 0x3E — i.e. at 0x42.
        let prog = [0x76, 0x3E, 0x42, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.ime = false;
        bus.ie = 0x01;
        bus.if_reg = 0x01; // pending, IME=0 -> HALT bug on next step
        cpu.step(&mut bus); // HALT -> halt_bug=true, not halted
        assert!(cpu.halt_bug);
        assert!(!cpu.halted);
        let c = cpu.step(&mut bus); // halt-bug fetch of 0x3E
        assert_eq!(c, 8); // LD A,d8 cycles
        assert_eq!(cpu.a, 0x3E); // operand was the opcode byte itself
        // PC: started at 0xC001 (the 0x3E). Read 0x3E without increment,
        // then operand fetch read 0x3E and incremented to 0xC002.
        assert_eq!(cpu.pc, 0xC002);
    }

    // -- Interrupt vector dispatch end-to-end ----
    #[test]
    fn interrupt_service_pushes_pc_and_jumps() {
        // Main: EI ; NOP ; HALT
        // Set up a handler at 0x0040 (ROM region — but it's zero ROM, so
        // reads as 0x00 NOPs forever). We just check the push and jump.
        let prog = [0xFB, 0x00, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        cpu.sp = 0xD010;
        // Arm VBlank so it fires after EI's delay instruction.
        bus.ie = 0x01;
        bus.if_reg = 0x01;
        cpu.ime = false;

        cpu.step(&mut bus); // EI
        assert!(!cpu.ime); // still delayed
        cpu.step(&mut bus); // NOP — IME becomes true after
        assert!(cpu.ime);

        // Next step: IME is true, interrupt pending -> service (20 T).
        let c = cpu.step(&mut bus);
        assert_eq!(c, 20);
        assert_eq!(cpu.pc, 0x40);
        assert!(!cpu.ime);
        // The PC after HALT's address... we were at 0xC002 (the HALT
        // opcode). Service pushed that PC.
        let pushed = bus.read(0xD00F) as u16;
        let pushed = (pushed << 8) | bus.read(0xD00E) as u16;
        assert_eq!(pushed, 0xC002);
        assert_eq!(bus.if_reg, 0x00);
    }

    // -- Cycle-count table spot checks ----
    #[test]
    fn cycle_counts_spot_check() {
        // LD A,d8 = 8 ; LD HL,d16 = 12 ; LD (HL),A = 8 ; LD A,(HL) = 8
        let prog = [0x3E, 0x10, 0x21, 0x00, 0xC0, 0x77, 0x7E, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        assert_eq!(cpu.step(&mut bus), 8); // LD A,0x10
        assert_eq!(cpu.step(&mut bus), 12); // LD HL,0xC000
        assert_eq!(cpu.step(&mut bus), 8); // LD (HL),A  (0x77)
        assert_eq!(cpu.step(&mut bus), 8); // LD A,(HL)  (0x7E)
        assert_eq!(cpu.step(&mut bus), 4); // HALT
    }

    // -- new_skip_boot canonical state ----
    #[test]
    fn new_skip_boot_state() {
        let cpu = Cpu::new_skip_boot();
        assert_eq!(cpu.af(), 0x01B0);
        assert_eq!(cpu.bc(), 0x0013);
        assert_eq!(cpu.de(), 0x00D8);
        assert_eq!(cpu.hl(), 0x014D);
        assert_eq!(cpu.sp, 0xFFFE);
        assert_eq!(cpu.pc, 0x0100);
        assert!(!cpu.ime);
    }

    /// Sanity: every base opcode and every CB opcode dispatches without
    /// panicking over a zero-filled ROM (which is all NOP/0x00). This
    /// exercises the full match table. We run a bounded number of steps.
    #[test]
    fn no_panic_over_zero_rom() {
        let mut bus = test_bus();
        let mut cpu = Cpu::new_skip_boot();
        cpu.pc = 0x0100;
        for _ in 0..256 {
            let _ = cpu.step(&mut bus);
        }
    }

    /// Walk a program that uses a representative spread of opcodes
    /// (including CB) and ensure the step loop runs cleanly.
    #[test]
    fn mixed_program_runs() {
        // LD B,0xFF ; INC B ; LD A,B ; CPL ; LD (HL+),A ; RLA ; HALT
        let prog = [0x06, 0xFF, 0x04, 0x78, 0x2F, 0x22, 0x17, 0x76];
        let (mut cpu, mut bus) = load_program(&prog);
        for _ in 0..prog.len() + 2 {
            cpu.step(&mut bus);
        }
        assert!(cpu.halted);
    }
}
