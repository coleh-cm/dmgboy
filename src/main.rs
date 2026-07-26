//! `dmgboy` binary: parse CLI, fetch the ROM, run the terminal renderer loop
//! or fall back to headless mode.
//!
//! Usage:
//!     dmgboy <rom file or URL> [OPTIONS]
//!
//! Options:
//!     --headless              Run without a terminal renderer; print serial output.
//!     --frames <N>            Headless: stop after N frames (default 200000).
//!     --boot-bios <path>      Use the given 256-byte DMG BIOS instead of skip-boot.
//!     --save-dir <dir>        Directory for battery-RAM save files (<dir>/<title>.sav).
//!     --scale <n>            (reserved) terminal render scaling factor.
//!     --help, -h              Show this message and exit.
//!
//! Controls (terminal mode):
//!     Arrow keys = D-Pad   Z = A   X = B   Enter = Start   Backspace = Select
//!     Q / Esc = quit

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

#[cfg(feature = "terminal")]
use dmgboy::renderer::terminal::TerminalRenderer;
#[cfg(feature = "terminal")]
use dmgboy::renderer::Renderer;
use dmgboy::{fetch_rom, run_headless, BootConfig, Gameboy};

fn print_help() {
    println!("dmgboy - a DMG emulator");
    println!();
    println!("USAGE:");
    println!("    dmgboy <rom file or URL> [OPTIONS]");
    println!();
    println!("OPTIONS:");
    println!("    --headless              Run without a terminal renderer; print serial output.");
    println!("    --frames <N>            Headless: stop after N frames (default 200000).");
    println!("    --boot-bios <path>      Use the given 256-byte DMG BIOS instead of skip-boot.");
    println!("    --save-dir <dir>        Directory for battery-RAM save files.");
    println!("    --scale <n>            (reserved) terminal render scaling factor.");
    println!("    --help, -h              Show this message and exit.");
    println!();
    println!("CONTROLS (terminal):");
    println!("    Arrow keys = D-Pad   Z = A   X = B   Enter = Start");
    println!("    Backspace = Select   Q / Esc = quit");
    println!();
    println!("RENDERER:");
    println!("    Half-block 24-bit color (crossterm). 160x144 framebuffer packed to");
    println!("    80x72 terminal cells (two framebuffer rows per terminal row).");
}

struct Args {
    rom: String,
    headless: bool,
    frames: usize,
    boot_bios: Option<String>,
    save_dir: Option<String>,
    #[allow(dead_code)]
    scale: Option<String>,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut rom: Option<String> = None;
    let mut headless = false;
    let mut frames: usize = 200_000;
    let mut boot_bios: Option<String> = None;
    let mut save_dir: Option<String> = None;
    let mut scale: Option<String> = None;

    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        match a.as_str() {
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            "--headless" => {
                headless = true;
            }
            "--frames" => {
                i += 1;
                let v = argv.get(i).ok_or("--frames requires a value")?;
                frames = v.parse().map_err(|_| "--frames value must be an integer")?;
            }
            "--boot-bios" => {
                i += 1;
                let v = argv.get(i).ok_or("--boot-bios requires a path")?;
                boot_bios = Some(v.clone());
            }
            "--save-dir" => {
                i += 1;
                let v = argv.get(i).ok_or("--save-dir requires a directory")?;
                save_dir = Some(v.clone());
            }
            "--scale" => {
                i += 1;
                let v = argv.get(i).ok_or("--scale requires a value")?;
                scale = Some(v.clone());
            }
            other if !other.starts_with('-') && rom.is_none() => {
                rom = Some(other.to_string());
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    let rom = rom.ok_or("missing ROM file or URL argument")?;
    Ok(Args {
        rom,
        headless,
        frames,
        boot_bios,
        save_dir,
        scale,
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = env::args().skip(1).collect();
    if argv.is_empty() {
        print_help();
        return ExitCode::from(2);
    }
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {}", e);
            eprintln!();
            print_help();
            return ExitCode::from(2);
        }
    };

    let rom_bytes = match fetch_rom(&args.rom) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
    };

    if args.headless {
        let out = run_headless(rom_bytes, args.frames);
        print!("{}", out);
        return ExitCode::SUCCESS;
    }

    let boot = BootConfig::from_args(args.boot_bios.as_deref());
    let save_dir = args.save_dir.as_ref().map(PathBuf::from);
    let mut gb = match Gameboy::new(rom_bytes, boot, save_dir) {
        Ok(gb) => gb,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
    };

    #[cfg(feature = "terminal")]
    {
        // TerminalRenderer::new enables raw mode + alternate screen; its Drop
        // guard restores the terminal even on panic, so we keep it scoped to
        // this block.
        let mut renderer = match TerminalRenderer::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: failed to initialize terminal: {}", e);
                return ExitCode::from(1);
            }
        };
        loop {
            gb.frame();
            renderer.render(gb.framebuffer());
            if !renderer.poll(&mut gb.bus.joypad) {
                break;
            }
            // Apply the renderer's tracked key state through the Bus so the
            // joypad interrupt is requested on newly-pressed buttons.
            gb.bus.set_joypad(renderer.state);
        }
        renderer.finish();
        return ExitCode::SUCCESS;
    }

    // Without the `terminal` feature there is no interactive renderer.
    #[cfg(not(feature = "terminal"))]
    {
        eprintln!("terminal feature disabled; build with --features terminal for the interactive renderer.");
        eprintln!("Running headless for {} frames...", args.frames);
        for _ in 0..args.frames {
            gb.frame();
        }
        let _ = gb.bus.serial.take_output();
        return ExitCode::SUCCESS;
    }
}
