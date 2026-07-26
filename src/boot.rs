//! Boot ROM configuration: skip-to-0x100 post-boot state, or load a BIOS.

use std::path::PathBuf;

/// How the DMG boot sequence should be entered.
pub enum BootMode {
    /// Skip the BIOS and start in the canonical post-boot register state.
    Skip,
    /// Load a 256-byte DMG BIOS image from `path`; Bus::write(0xFF50, _) disables it.
    Bios(PathBuf),
}

/// User-facing boot configuration.
pub struct BootConfig {
    pub mode: BootMode,
}

impl BootConfig {
    pub fn skip() -> Self {
        BootConfig {
            mode: BootMode::Skip,
        }
    }
    pub fn bios(path: PathBuf) -> Self {
        BootConfig {
            mode: BootMode::Bios(path),
        }
    }

    /// Build from an optional `--boot-bios <path>` flag value.
    pub fn from_args(flag: Option<&str>) -> Self {
        match flag {
            Some(p) => Self::bios(PathBuf::from(p)),
            None => Self::skip(),
        }
    }
}
