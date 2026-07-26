# dmgboy

A DMG (original Game Boy) emulator written in Rust, with a terminal-based
renderer using [crossterm](https://crates.io/crates/crossterm) and 24-bit
half-block color. It also ships a headless runner used to execute Blargg test
ROMs and capture their serial output.

The crate is both a library (`dmgboy`) and a binary (`dmgboy`).

## Build

```sh
cargo build --release          # terminal renderer on (default feature)
cargo build --release --no-default-features   # headless only, no crossterm
cargo test --no-run            # compile the integration tests
cargo test                     # run tests (Blargg pass requires integrated CPU)
```

## Run

```sh
dmgboy path/to/rom.gb                       # terminal renderer (default)
dmgboy path/to/rom.gb --boot-bios dmg.bin   # use a 256-byte DMG BIOS
dmgboy path/to/rom.gb --save-dir ./saves    # persist battery RAM to ./saves/<title>.sav
dmgboy https://example.com/rom.gb          # fetch the ROM over HTTP(S)
dmgboy path/to/rom.gb --headless --frames 200000   # headless, print serial output
dmgboy --help
```

### CLI flags

| Flag                  | Description                                                       |
|-----------------------|-------------------------------------------------------------------|
| `<rom file or URL>`  | Positional; a local path or an `http(s)://` URL (8 MiB download cap).|
| `--headless`         | Run without the terminal renderer; print captured serial output. |
| `--frames <N>`       | Headless: stop after `N` frames (default `200000`).               |
| `--boot-bios <path>` | Use the given 256-byte DMG BIOS instead of skip-boot.             |
| `--save-dir <dir>`   | Directory for battery-RAM save files (`<dir>/<title>.sav`).        |
| `--scale <n>`        | Reserved for a future render scaling factor.                      |
| `--help`, `-h`       | Show help and exit.                                               |

### Controls (terminal mode)

| Key         | Game Boy   |
|-------------|------------|
| Arrow keys  | D-Pad      |
| `Z`         | A          |
| `X`         | B          |
| `Enter`     | Start      |
| `Backspace` | Select     |
| `Q` / `Esc` | Quit       |

## Renderer

The terminal renderer enters raw mode and the alternate screen, hides the
cursor, and draws each frame using the **upper half-block** glyph `▀` (U+2580)
so that each terminal cell displays two framebuffer rows: the foreground
color is the top pixel and the background color is the bottom pixel. The
160x144 framebuffer is therefore packed to at most 80x72 terminal cells (or
sampled down if the terminal is smaller). Colors use 24-bit ANSI escapes
mapped to a 4-shade DMG palette:

| Shade | RGB        |
|-------|------------|
| 0 (lightest) | `#E0F0E0` |
| 1     | `#88C070`  |
| 2     | `#306050`  |
| 3 (darkest)  | `#08181C` |

A `Drop` guard on the renderer restores the terminal (leaves the alternate
screen, shows the cursor, disables raw mode) even if the process panics or is
interrupted.

## Headless mode

`dmgboy::run_headless(rom: Vec<u8>, max_frames: usize) -> String` builds a
`Gameboy` with skip-boot and fast serial, runs up to `max_frames` frames,
drains the serial output every frame, and stops early if the output contains
`"Passed"` or `"Failed"`. This is what the Blargg tests use.

## Blargg tests

The integration test in `tests/integration.rs` loads
`tests/roms/cpu_instrs.gb` (from [retrio/gb-test-roms](https://github.com/retrio/gb-test-roms),
the `cpu_instrs` individual-test ROM) and asserts `run_headless` returns serial
output containing `"Passed"`. Blargg reports over the serial port (FF01/FF02).

```sh
cargo test --test integration
```

> The test only passes once the CPU, MBC, Timer, Serial, and Bus
> implementations are integrated. The renderer/UI task only guarantees that it
> **compiles** and that the headless plumbing is correct.

## Boot-ROM strategy

By default dmgboy **skips** the DMG BIOS and starts the CPU in the canonical
post-boot register state (`AF=0x01B0`, `BC=0x0013`, `DE=0x00D8`, `HL=0x014D`,
`SP=0xFFFE`, `PC=0x0100`), with the boot-ROM shadow disabled so reads of
`0x0000-0x00FF` hit the cartridge ROM. Pass `--boot-bios <path>` to load a
real 256-byte DMG BIOS; a write to `FF50` disables it at runtime as on real
hardware. Headless tests always use skip-boot.

## Known limitations

- **Joypad interrupt** is not requested from the terminal `poll` path
  directly; the main loop calls `Bus::set_joypad(renderer.state)` after each
  `poll`, which is what actually requests the interrupt. Stale or repeated
  presses may not always re-trigger the interrupt cleanly. This is a
  deliberate simplification of the terminal path.
- **APU** has no audio output in the terminal build; the channel state is
  emulated but no samples are played.
- **PPU timing** uses a simplified mode-3 width; scanline-accurate effects
  (mid-scanline writes, sprite priority edge cases) are not modeled.
- **No save state** support; battery RAM is persisted to disk for
  battery-backed cartridges only.
- URL ROM fetch is capped at 8 MiB.

## Credits

- Blargg test ROM (`tests/roms/cpu_instrs.gb`) from
  [retrio/gb-test-roms](https://github.com/retrio/gb-test-roms).
- Terminal rendering via [crossterm](https://crates.io/crates/crossterm).
- HTTP(S) ROM fetch via [ureq](https://crates.io/crates/ureq).
