//! `dmgboy` binary: parse CLI, fetch the ROM, run the terminal renderer loop
//! or fall back to headless mode.
//!
//! Usage:
//!     dmgboy <rom file or URL> [--headless] [--frames N] [--boot-bios <path>] [--scale <n>]
//!
//! Controls (terminal mode):
//!     Arrow keys = D-Pad   Z = A   X = B   Enter = Start   Shift = Select
//!     Q / Esc = quit

use std::env;
use std::process::ExitCode;

#[cfg(feature = "terminal")]
use dmgboy::renderer::terminal::TerminalRenderer;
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
    println!("    --scale <n>            (reserved) terminal render scaling factor.");
    println!("    --help, -h              Show this message and exit.");
    println!();
    println!("CONTROLS (terminal):");
    println!("    Arrow keys = D-Pad   Z = A   X = B   Enter = Start");
    println!("    Shift = Select       Q / Esc = quit");
}

struct Args {
    rom: String,
    headless: bool,
    frames: usize,
    boot_bios: Option<String>,
    #[allow(dead_code)]
    scale: Option<String>,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut rom: Option<String> = None;
    let mut headless = false;
    let mut frames: usize = 200_000;
    let mut boot_bios: Option<String> = None;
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
    let mut gb = match Gameboy::new(rom_bytes, boot, None) {
        Ok(gb) => gb,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(1);
        }
    };

    #[cfg(feature = "terminal")]
    {
        let mut renderer = match TerminalRenderer::new() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: failed to initialize terminal: {}", e);
                return ExitCode::from(1);
            }
        };
        loop {
            gb.frame();
            renderer.render(&gb.bus.ppu.framebuffer);
            if !renderer.poll(&mut gb.bus.joypad) {
                break;
            }
        }
        renderer.finish();
    }

    // Without the `terminal` feature there is no interactive renderer, so just
    // run a fixed number of frames and exit.
    #[cfg(not(feature = "terminal"))]
    {
        for _ in 0..args.frames {
            gb.frame();
        }
    }

    ExitCode::SUCCESS
}
