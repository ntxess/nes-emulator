// From bugzmanov nes_ebook
use crate::cpu::Mem;
use crate::cartridge::Rom;
use crate::ppu::PPU;
use crate::joypad::Joypad;

const RAM: u16 = 0x0000;
const RAM_MIRRORS_END: u16 = 0x1FFF;
const PPU_REGISTERS: u16 = 0x2000;
const PPU_REGISTERS_MIRRORS_END: u16 = 0x3FFF;
const PRG_RAM: u16 = 0x6000;
const PRG_RAM_END: u16 = 0x7FFF;

pub struct Bus {
    cpu_vram: [u8; 2048],
    prg_ram: [u8; 0x2000],
    prg_rom: Vec<u8>,
    ppu: PPU,
    joypad1: Joypad,
    cycles: usize,
    frames: usize,
    //gameloop_callback: Box<dyn FnMut(&NesPPU, &mut Joypad) + 'call>,
}

impl Bus {
    pub fn new(rom: Rom) -> Self {
        let mut ppu = PPU::new(rom.chr_rom, rom.screen_mirroring);
        ppu.chr_is_ram = rom.chr_is_ram;

        Bus {
            cpu_vram: [0; 2048],
            prg_ram: [0; 0x2000],
            prg_rom: rom.prg_rom,
            ppu: ppu,
            joypad1: Joypad::new(),
            cycles: 0,
            frames: 0,
            //gameloop_callback: Box::from(gameloop_callback),
        }
    }

    fn read_prg_rom(&self, mut addr: u16) -> u8 {
        addr -= 0x8000;
        if self.prg_rom.len() == 0x4000 && addr >= 0x4000 {
            addr = addr % 0x4000;
        }
        self.prg_rom[addr as usize]
    }

    // Advance the rest of the system by a number of CPU cycles. The PPU runs 3 dots per CPU cycle
    pub fn tick(&mut self, cycles: u8) {
        self.cycles += cycles as usize;
        if self.ppu.tick(cycles * 3) {
            self.frames += 1;
        }
    }

    /// Number of complete frames the PPU has produced since power on
    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn ppu(&self) -> &PPU {
        &self.ppu
    }

    /// Controller plugged into port 1
    pub fn joypad1(&mut self) -> &mut Joypad {
        &mut self.joypad1
    }

    /// Total CPU cycles elapsed since power on
    pub fn cycles(&self) -> usize {
        self.cycles
    }

    pub fn poll_nmi_status(&mut self) -> Option<u8> {
        self.ppu.poll_nmi_interrupt()
    }

    // Read memory without triggering any side effects. Used by the tracer/debugger: a real read of a PPU
    // register changes PPU state (reading 0x2002 clears vblank, reading 0x2007 moves the VRAM address)
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            RAM..=RAM_MIRRORS_END => self.cpu_vram[(addr & 0b00000111_11111111) as usize],
            PRG_RAM..=PRG_RAM_END => self.prg_ram[(addr - PRG_RAM) as usize],
            0x8000..=0xFFFF => self.read_prg_rom(addr),
            _ => 0,
        }
    }

    // OAM DMA (0x4014): copy a whole 256 byte page of CPU memory into the PPU's sprite memory.
    // The CPU is suspended for 513 cycles, or 514 when started on an odd cycle
    fn oam_dma(&mut self, page: u8) {
        let base = (page as u16) << 8;
        let mut buffer = [0u8; 256];
        for i in 0..256u16 {
            buffer[i as usize] = self.mem_read(base + i);
        }
        self.ppu.write_oam_dma(&buffer);

        let stall = if self.cycles % 2 == 1 { 514 } else { 513 };
        for _ in 0..stall {
            self.tick(1);
        }
    }
}

impl Mem for Bus {
    fn mem_read(&mut self, addr: u16) -> u8 {
        match addr {
            RAM..=RAM_MIRRORS_END => {
                let mirror_down_addr = addr & 0b00000111_11111111;
                self.cpu_vram[mirror_down_addr as usize]
            }

            // Write-only registers
            0x2000 | 0x2001 | 0x2003 | 0x2005 | 0x2006 | 0x4014 => 0,
            0x2002 => self.ppu.read_status(),
            0x2004 => self.ppu.read_oam_data(),
            0x2007 => self.ppu.read_data(),

            0x2008..=PPU_REGISTERS_MIRRORS_END => {
                let mirror_down_addr = addr & 0b00100000_00000111;
                self.mem_read(mirror_down_addr)
            }

            // Controller port 1. The upper bits are open bus, which reads back as 0x40 here
            0x4016 => 0x40 | self.joypad1.read(),

            // Controller port 2: nothing plugged in
            0x4017 => 0x40,

            PRG_RAM..=PRG_RAM_END => self.prg_ram[(addr - PRG_RAM) as usize],

            0x8000..=0xFFFF => self.read_prg_rom(addr),

            // APU registers are not implemented yet
            _ => 0,
        }
    }

    fn mem_write(&mut self, addr: u16, data: u8) {
        match addr {
            RAM..=RAM_MIRRORS_END => {
                let mirror_down_addr = addr & 0b11111111111;
                self.cpu_vram[mirror_down_addr as usize] = data;
            }

            PPU_REGISTERS => {
                self.ppu.write_ctrl(data);
            }

            0x2001 => {
                self.ppu.write_mask(data);
            }

            // The status register is read-only, the hardware ignores writes to it
            0x2002 => {}

            0x2003 => {
                self.ppu.write_oam_addr(data);
            }

            0x2004 => {
                self.ppu.write_oam_data(data);
            }

            0x2005 => {
                self.ppu.write_scroll(data);
            }

            0x2006 => {
                self.ppu.write_ppu_addr(data);
            }

            0x2007 => {
                self.ppu.write_data(data);
            }

            0x2008..=PPU_REGISTERS_MIRRORS_END => {
                let mirror_down_addr = addr & 0b00100000_00000111;
                self.mem_write(mirror_down_addr, data);
            }

            0x4014 => {
                self.oam_dma(data);
            }

            // Controller strobe
            0x4016 => {
                self.joypad1.write(data);
            }

            PRG_RAM..=PRG_RAM_END => {
                self.prg_ram[(addr - PRG_RAM) as usize] = data;
            }

            // NROM has no mapper registers: the hardware ignores writes to cartridge ROM
            0x8000..=0xFFFF => {}

            // APU and expansion area writes are ignored until those are implemented
            _ => {}
        }
    }
}
