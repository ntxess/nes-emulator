pub mod cpu;
pub mod opcodes;
pub mod bus;
pub mod cartridge;
pub mod trace;
pub mod debugcodes;
pub mod ppu;

use cpu::CPU;
#[cfg(feature = "sdl")]
use cpu::Mem;
use bus::Bus;
use cartridge::Rom;
use trace::trace;
//use rand::Rng;

// The SDL2 window is behind the (default) "sdl" cargo feature so that the CPU test harness can also be
// built and run on a machine without SDL2 or a display: cargo run --no-default-features
#[cfg(feature = "sdl")]
use sdl2::event::Event;
#[cfg(feature = "sdl")]
use sdl2::EventPump;
#[cfg(feature = "sdl")]
use sdl2::keyboard::Keycode;
#[cfg(feature = "sdl")]
use sdl2::pixels::Color;
#[cfg(feature = "sdl")]
use sdl2::pixels::PixelFormatEnum;
// use std::time::Duration;

// Temporary main implementation from bugzmanov nes_ebook for bug testing opcodes
#[macro_use]
extern crate lazy_static;

#[macro_use]
extern crate bitflags;

#[cfg(feature = "sdl")]
#[allow(dead_code)]
fn color(byte: u8) -> Color {
    match byte {
        0 => sdl2::pixels::Color::BLACK,
        1 => sdl2::pixels::Color::WHITE,
        2 | 9 => sdl2::pixels::Color::GREY,
        3 | 10 => sdl2::pixels::Color::RED,
        4 | 11 => sdl2::pixels::Color::GREEN,
        5 | 12 => sdl2::pixels::Color::BLUE,
        6 | 13 => sdl2::pixels::Color::MAGENTA,
        7 | 14 => sdl2::pixels::Color::YELLOW,
        _ => sdl2::pixels::Color::CYAN,
    }
}

#[cfg(feature = "sdl")]
#[allow(dead_code)]
fn read_screen_state(cpu: &mut CPU, frame: &mut [u8; 32 * 3 * 32]) -> bool {
    let mut frame_idx = 0;
    let mut update = false;
    for i in 0x0200..0x600 {
        let color_idx = cpu.mem_read(i as u16);
        let (b1, b2, b3) = color(color_idx).rgb();
        if frame[frame_idx] != b1 || frame[frame_idx + 1] != b2 || frame[frame_idx + 2] != b3 {
            frame[frame_idx] = b1;
            frame[frame_idx + 1] = b2;
            frame[frame_idx + 2] = b3;
            update = true;
        }
        frame_idx += 3;
    }
    update
}

#[cfg(feature = "sdl")]
#[allow(dead_code)]
fn handle_user_input(cpu: &mut CPU, event_pump: &mut EventPump) {
    for event in event_pump.poll_iter() {
        match event {
            Event::Quit { .. }
            | Event::KeyDown {
                keycode: Some(Keycode::Escape),
                ..
            } => std::process::exit(0),
            Event::KeyDown {
                keycode: Some(Keycode::W),
                ..
            } => {
                cpu.mem_write(0xff, 0x77);
            }
            Event::KeyDown {
                keycode: Some(Keycode::S),
                ..
            } => {
                cpu.mem_write(0xff, 0x73);
            }
            Event::KeyDown {
                keycode: Some(Keycode::A),
                ..
            } => {
                cpu.mem_write(0xff, 0x61);
            }
            Event::KeyDown {
                keycode: Some(Keycode::D),
                ..
            } => {
                cpu.mem_write(0xff, 0x64);
            }
            _ => { /* do nothing */ }
        }
    }
}

// Address of the final RTS of nestest's automated mode, which is where the reference log ends
const NESTEST_END: u16 = 0xC66E;

fn main() {
    // init sdl2
    #[cfg(feature = "sdl")]
    let sdl_context = sdl2::init().unwrap();
    #[cfg(feature = "sdl")]
    let video_subsystem = sdl_context.video().unwrap();
    #[cfg(feature = "sdl")]
    let window = video_subsystem
        .window("Snake game", (32.0 * 10.0) as u32, (32.0 * 10.0) as u32)
        .position_centered()
        .build()
        .unwrap();

    #[cfg(feature = "sdl")]
    let mut canvas = window.into_canvas().present_vsync().build().unwrap();
    #[cfg(feature = "sdl")]
    let mut _event_pump = sdl_context.event_pump().unwrap();
    #[cfg(feature = "sdl")]
    canvas.set_scale(10.0, 10.0).unwrap();

    #[cfg(feature = "sdl")]
    let creator = canvas.texture_creator();
    #[cfg(feature = "sdl")]
    let mut _texture = creator
        .create_texture_target(PixelFormatEnum::RGB24, 32, 32)
        .unwrap();

    //load the game
    let bytes: Vec<u8> = std::fs::read("nestest.nes").unwrap();
    let rom = Rom::new(&bytes).unwrap();

    let bus = Bus::new(rom);
    let mut cpu = CPU::new(bus);
    cpu.reset();
    cpu.reg_pc = 0xC000;
    // let mut screen_state = [0 as u8; 32 * 3 * 32];
    // let mut rng = rand::thread_rng();

    // run the game cycle
    cpu.run_with_callback(move |cpu| {
        println!("{}", trace(cpu));
        // handle_user_input(cpu, &mut event_pump);

        // cpu.mem_write(0xfe, rng.gen_range(1..16));

        // if read_screen_state(cpu, &mut screen_state) {
        //     texture.update(None, &screen_state, 32 * 3).unwrap();

        //     canvas.copy(&texture, None, None).unwrap();

        //     canvas.present();
        // }

        // ::std::thread::sleep(std::time::Duration::new(0, 70_000));

        // Keep running until nestest returns from its automated test run
        cpu.reg_pc != NESTEST_END
    });
}
