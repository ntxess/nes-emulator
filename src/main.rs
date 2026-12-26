pub mod cpu;
pub mod opcodes;
pub mod bus;
pub mod cartridge;
pub mod trace;
pub mod debugcodes;
pub mod ppu;
pub mod joypad;
pub mod render;

use cpu::CPU;
use bus::Bus;
use cartridge::Rom;
use joypad::JoypadButton;
use opcodes::InstructionSet;
use render::Frame;
use trace::trace;

// The SDL2 window is behind the (default) "sdl" cargo feature so that the test harness and the headless
// frame dump can also be built on a machine without SDL2 or a display: cargo run --no-default-features
#[cfg(feature = "sdl")]
use sdl2::event::Event;
#[cfg(feature = "sdl")]
use sdl2::keyboard::Keycode;
#[cfg(feature = "sdl")]
use sdl2::pixels::PixelFormatEnum;

#[macro_use]
extern crate lazy_static;

#[macro_use]
extern crate bitflags;

// Address of the final RTS of nestest's automated mode, which is where the reference log ends
const NESTEST_END: u16 = 0xC66E;

// Size of one window pixel per NES pixel
#[cfg(feature = "sdl")]
const SCALE: u32 = 3;

// NTSC frame rate is 60.0988 frames per second
#[cfg(feature = "sdl")]
const FRAME_TIME: std::time::Duration = std::time::Duration::from_nanos(16_639_267);

fn load_rom(path: &str) -> CPU {
    let bytes: Vec<u8> = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Cannot read {}: {}", path, error);
            std::process::exit(1);
        }
    };
    let rom = match Rom::new(&bytes) {
        Ok(rom) => rom,
        Err(error) => {
            eprintln!("Cannot load {}: {}", path, error);
            std::process::exit(1);
        }
    };

    let mut cpu = CPU::new(Bus::new(rom));
    cpu.reset();
    cpu
}

// Run the CPU (and with it the PPU) until the PPU has finished the current frame
fn run_frame(cpu: &mut CPU, matrix: &InstructionSet) {
    let frame = cpu.bus.frames();
    while cpu.bus.frames() == frame {
        cpu.step(matrix);
    }
}

fn button_by_name(name: &str) -> Option<JoypadButton> {
    match name.to_ascii_lowercase().as_str() {
        "a" => Some(JoypadButton::BUTTON_A),
        "b" => Some(JoypadButton::BUTTON_B),
        "select" => Some(JoypadButton::SELECT),
        "start" => Some(JoypadButton::START),
        "up" => Some(JoypadButton::UP),
        "down" => Some(JoypadButton::DOWN),
        "left" => Some(JoypadButton::LEFT),
        "right" => Some(JoypadButton::RIGHT),
        _ => None,
    }
}

// Scripted controller input for the headless mode, from the NES_INPUT environment variable:
// a comma separated list of button:first_frame-last_frame, e.g. NES_INPUT="start:60-70,a:200-260"
fn scripted_input() -> Vec<(JoypadButton, usize, usize)> {
    let script = std::env::var("NES_INPUT").unwrap_or_default();
    script
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let parsed = (|| {
                let (name, range) = entry.trim().split_once(':')?;
                let (first, last) = range.split_once('-')?;
                Some((button_by_name(name)?, first.parse().ok()?, last.parse().ok()?))
            })();
            parsed.unwrap_or_else(|| {
                eprintln!("Cannot parse NES_INPUT entry '{}', expected button:first-last", entry);
                std::process::exit(1);
            })
        })
        .collect()
}

// Headless mode: run a game for a number of frames without a window, report the state it reached and
// save the last frame as a picture (frame.ppm). Useful for testing without a display
fn run_headless(path: &str, frames: usize) {
    let mut cpu = load_rom(path);
    let matrix = InstructionSet::new();
    let input = scripted_input();
    println!("Reset vector: {:04X}", cpu.reg_pc);

    for frame in 0..frames {
        // A button is held when any of its entries covers this frame, so the same button can be
        // listed more than once (e.g. "a:10-20,a:50-60")
        for (button, _, _) in input.iter() {
            let pressed = input.iter().any(|(other, first, last)| other == button && frame >= *first && frame <= *last);
            cpu.bus.joypad1().set_button(*button, pressed);
        }
        run_frame(&mut cpu, &matrix);
    }

    let mut picture = Frame::new();
    render::render(cpu.bus.ppu(), &mut picture);

    let ppu = cpu.bus.ppu();
    println!("Frames: {}  CPU cycles: {}  PC: {:04X}", cpu.bus.frames(), cpu.bus.cycles(), cpu.reg_pc);
    println!("PPUCTRL: {:08b}  PPUMASK: {:08b}", ppu.reg_ctrl.bits(), ppu.reg_mask.bits());
    println!("Background {}, sprites {}, NMI {}",
        if ppu.mask_show_bg() { "on" } else { "off" },
        if ppu.mask_show_sprt() { "on" } else { "off" },
        if ppu.ctrl_generate_vblank_nmi() { "on" } else { "off" });
    println!("Sprites on screen (Y < 240): {}", ppu.reg_oam_data.chunks(4).filter(|s| s[0] < 0xef).count());

    std::fs::write("frame.ppm", picture.to_ppm()).unwrap();
    println!("Last frame written to frame.ppm");
}

#[cfg(feature = "sdl")]
fn button_for_key(key: Keycode) -> Option<JoypadButton> {
    match key {
        Keycode::Up => Some(JoypadButton::UP),
        Keycode::Down => Some(JoypadButton::DOWN),
        Keycode::Left => Some(JoypadButton::LEFT),
        Keycode::Right => Some(JoypadButton::RIGHT),
        Keycode::X => Some(JoypadButton::BUTTON_A),
        Keycode::Z => Some(JoypadButton::BUTTON_B),
        Keycode::Return => Some(JoypadButton::START),
        Keycode::RShift | Keycode::Space => Some(JoypadButton::SELECT),
        _ => None,
    }
}

// Play a game in a window.
// Keys: arrows = D-pad, X = A, Z = B, Enter = Start, Right Shift or Space = Select, Escape = quit
#[cfg(feature = "sdl")]
fn play(path: &str) {
    let mut cpu = load_rom(path);
    let matrix = InstructionSet::new();

    let sdl_context = sdl2::init().unwrap();
    let video_subsystem = sdl_context.video().unwrap();
    let window = video_subsystem
        .window("NES Emulator", render::WIDTH as u32 * SCALE, render::HEIGHT as u32 * SCALE)
        .position_centered()
        .build()
        .unwrap();

    let mut canvas = window.into_canvas().build().unwrap();
    let mut event_pump = sdl_context.event_pump().unwrap();

    let creator = canvas.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::RGB24, render::WIDTH as u32, render::HEIGHT as u32)
        .unwrap();

    // Optional automatic exit after a number of frames, for smoke testing
    let frame_limit: Option<usize> = std::env::var("NES_FRAME_LIMIT").ok().and_then(|n| n.parse().ok());

    let mut picture = Frame::new();
    let mut next_frame = std::time::Instant::now();

    loop {
        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => return,

                Event::KeyDown {
                    keycode: Some(key),
                    ..
                } => {
                    if let Some(button) = button_for_key(key) {
                        cpu.bus.joypad1().set_button(button, true);
                    }
                }

                Event::KeyUp {
                    keycode: Some(key),
                    ..
                } => {
                    if let Some(button) = button_for_key(key) {
                        cpu.bus.joypad1().set_button(button, false);
                    }
                }

                _ => { /* do nothing */ }
            }
        }

        run_frame(&mut cpu, &matrix);

        render::render(cpu.bus.ppu(), &mut picture);
        texture.update(None, &picture.data, render::WIDTH * 3).unwrap();
        canvas.copy(&texture, None, None).unwrap();
        canvas.present();

        if frame_limit.map_or(false, |limit| cpu.bus.frames() >= limit) {
            return;
        }

        // Wait for the rest of the frame so the game runs at the console's speed. If the emulator fell
        // far behind (e.g. the window was being dragged) do not try to catch up
        next_frame += FRAME_TIME;
        let now = std::time::Instant::now();
        if next_frame > now {
            std::thread::sleep(next_frame - now);
        } else if now - next_frame > FRAME_TIME * 4 {
            next_frame = now;
        }
    }
}

#[cfg(not(feature = "sdl"))]
fn play(_path: &str) {
    eprintln!("This build has no window support (built with --no-default-features).");
    eprintln!("Give a number of frames to run headless instead: nes-emulator <rom.nes> <frames>");
    std::process::exit(1);
}

// Run nestest in its automated mode and print a trace line for every instruction,
// to compare against nestest_no_cycle.log
fn run_nestest() {
    let mut cpu = load_rom("nestest.nes");
    cpu.reg_pc = 0xC000;

    cpu.run_with_callback(move |cpu| {
        println!("{}", trace(cpu));

        // Keep running until nestest returns from its automated test run
        cpu.reg_pc != NESTEST_END
    });
}

// nes-emulator                      run the nestest CPU test and print its trace
// nes-emulator <rom.nes>            play a game in a window
// nes-emulator <rom.nes> <frames>   run a game headless for a number of frames, save the last frame
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match (args.get(1), args.get(2)) {
        (None, _) => run_nestest(),
        (Some(path), None) => play(path),
        (Some(path), Some(frames)) => match frames.parse() {
            Ok(frames) => run_headless(path, frames),
            Err(_) => {
                eprintln!("'{}' is not a number of frames", frames);
                std::process::exit(1);
            }
        },
    }
}
