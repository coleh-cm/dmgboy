//! Memory Bank Controller abstraction.
//!
//! The skeleton provides the trait and a default `from_header` that returns
//! a `RomOnly` bank for every cartridge type. The MMU task will implement the
//! proper per-type dispatch (MBC1/2/3, battery RAM, RTC, etc.).

pub mod rom;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;

/// Behavior shared by every MBC implementation.
pub trait Mbc {
    fn read_rom(&self, addr: u16) -> u8;
    fn write_rom(&mut self, addr: u16, val: u8);
    fn read_ram(&self, addr: u16) -> u8;
    fn write_ram(&mut self, addr: u16, val: u8);
    fn save(&self) -> Option<Vec<u8>>;
    fn load(&mut self, data: &[u8]);
    fn has_battery(&self) -> bool;
}

/// Dispatch on the cartridge type byte at header offset 0x147.
///
/// Skeleton: returns a `RomOnly` bank for every value. The MMU task will
/// replace this with per-type construction and pass along header bytes for
/// RAM size / battery presence.
pub fn from_header(rom: Vec<u8>) -> Box<dyn Mbc> {
    Box::new(rom::RomOnly::new(rom))
}
