use crate::opcodes::InstructionSet;
use crate::bus::Bus;

bitflags! {
    pub struct StatusFlags: u8 {
        const CARRY     = 0b00000001;
        const ZERO      = 0b00000010;
        const INTERRUPT = 0b00000100;
        const DECIMAL   = 0b00001000;
        const BREAK     = 0b00010000;
        const UNUSED    = 0b00100000;
        const OVERFLOW  = 0b01000000;
        const NEGATIVE  = 0b10000000;
    }
}

const STACK: u16 = 0x0100;
const STACK_RESET: u8 = 0xfd;
pub const PROGRAM_RAM_START: u16 = 0x0600;
// CPU RAM ends at 0x07FF. Past that the address space mirrors back to the zero page and stack,
// and from 0x2000 on it is PPU registers
pub const PROGRAM_RAM_SIZE: usize = 0x0800 - PROGRAM_RAM_START as usize;

pub struct CPU {
    pub reg_pc:        u16,
    pub reg_acc:       u8,
    pub reg_x:         u8,
    pub reg_y:         u8,
    pub reg_stack_ptr: u8,
    pub reg_status:    StatusFlags,
    pub bus:           Bus,

    // Per-instruction cycle bookkeeping, filled in by the addressing modes and branch opcodes
    pub page_crossed:  bool,
    pub extra_cycles:  u8,
}

pub trait Mem {
    fn mem_read(&mut self, addr: u16) -> u8;

    fn mem_write(&mut self, addr: u16, data: u8);

    fn mem_read_u16(&mut self, pos: u16) -> u16 {
        let lo = self.mem_read(pos) as u16;
        let hi = self.mem_read(pos.wrapping_add(1)) as u16;
        (hi << 8) | (lo as u16)
    }

    fn mem_write_u16(&mut self, pos: u16, data: u16) {
        let hi = (data >> 8) as u8;
        let lo = (data & 0xff) as u8;
        self.mem_write(pos, lo);
        self.mem_write(pos.wrapping_add(1), hi);
    }
}

impl Mem for CPU {
    fn mem_read(&mut self, addr: u16) -> u8 {
        self.bus.mem_read(addr)
    }

    fn mem_write(&mut self, addr: u16, data: u8) {
        self.bus.mem_write(addr, data)
    }

    fn mem_read_u16(&mut self, pos: u16) -> u16 {
        self.bus.mem_read_u16(pos)
    }

    fn mem_write_u16(&mut self, pos: u16, data: u16) {
        self.bus.mem_write_u16(pos, data)
    }
}

impl CPU {
    pub fn new(bus: Bus) -> Self {
        CPU {
            reg_pc:        0,
            reg_acc:       0,
            reg_x:         0,
            reg_y:         0,
            reg_stack_ptr: STACK_RESET,
            reg_status:    StatusFlags::from_bits_truncate(0b100100),
            bus:           bus,
            page_crossed:  false,
            extra_cycles:  0,
        }
    }

    pub fn set_status_flags(&mut self, condition: bool, flag: StatusFlags) {
        if condition {
            self.reg_status.insert(flag);
        } else {
            self.reg_status.remove(flag);
        }
    }

    pub fn store_bitflags(&mut self, data: u8) {
        self.reg_status.bits = data;
    }

    // Auxiliary Function referenced from nes_ebook by bugzmanov
    pub fn stack_pop(&mut self) -> u8 {
        self.reg_stack_ptr = self.reg_stack_ptr.wrapping_add(1);
        self.mem_read((STACK as u16) + self.reg_stack_ptr as u16)
    }

    pub fn stack_push(&mut self, data: u8) {
        self.mem_write((STACK as u16) + self.reg_stack_ptr as u16, data);
        self.reg_stack_ptr = self.reg_stack_ptr.wrapping_sub(1);
    }

    pub fn stack_pop_u16(&mut self) -> u16 {
        let lo = self.stack_pop() as u16;
        let hi = self.stack_pop() as u16;

        hi << 8 | lo
    }

    pub fn stack_push_u16(&mut self, data: u16) {
        let hi = (data >> 8) as u8;
        let lo = (data & 0xff) as u8;
        self.stack_push(hi);
        self.stack_push(lo);
    }

    pub fn reset(&mut self) {
        self.reg_acc = 0;
        self.reg_x = 0;
        self.reg_y = 0;
        self.reg_stack_ptr = STACK_RESET;
        self.reg_status = StatusFlags::from_bits_truncate(0b100100);

        // Reset program counter to the start of program ROM
        self.reg_pc = self.mem_read_u16(0xFFFC);

        // The reset sequence takes 7 CPU cycles
        self.bus.tick(7);
    }

    // Non-maskable interrupt, raised by the PPU at the start of vertical blank.
    // Unlike BRK the status register is pushed with the Break flag clear
    fn interrupt_nmi(&mut self) {
        self.stack_push_u16(self.reg_pc);

        let mut flags = self.reg_status.clone();
        flags.remove(StatusFlags::BREAK);
        flags.insert(StatusFlags::UNUSED);
        self.stack_push(flags.bits());

        self.reg_status.insert(StatusFlags::INTERRUPT);

        self.bus.tick(7);
        self.reg_pc = self.mem_read_u16(0xFFFA);
    }
    
    pub fn load_and_run(&mut self, program: Vec<u8>) {
        self.load(program);
        self.reset();
        self.reg_pc = PROGRAM_RAM_START;
        self.run();
    }

    // The cartridge ROM (and with it the reset vector) is read-only, so standalone test programs are
    // copied into CPU RAM instead and the caller points the program counter at PROGRAM_RAM_START
    // The program has to fit in the RAM between PROGRAM_RAM_START and 0x07FF. A longer one would not
    // overflow the address (that takes 64KB) but would overwrite the zero page and stack through the
    // RAM mirrors, so it is rejected instead of wrapped
    pub fn load(&mut self, program: Vec<u8>) {
        assert!(
            program.len() <= PROGRAM_RAM_SIZE,
            "Program is {} bytes, but only {} bytes of RAM are available at {:#06x}",
            program.len(), PROGRAM_RAM_SIZE, PROGRAM_RAM_START
        );

        for (i, byte) in program.iter().enumerate() {
            self.mem_write(PROGRAM_RAM_START + i as u16, *byte);
        }
    }

    // Runs a standalone program until it reaches a BRK, which is how such programs end
    pub fn run(&mut self) {
        self.run_with_callback(|cpu| cpu.bus.peek(cpu.reg_pc) != 0x00);
    }

    // Runs until the callback, which is invoked before every instruction, returns false
    pub fn run_with_callback<F>(&mut self, mut callback: F)
    where
    F: FnMut(&mut CPU) -> bool,
    {
        let matrix = InstructionSet::new();

        while callback(self) {
            self.step(&matrix);
        }
    }

    // Execute a single instruction (servicing a pending NMI first) and advance the rest of the system
    pub fn step(&mut self, matrix: &InstructionSet) {
        if self.bus.poll_nmi_status().is_some() {
            self.interrupt_nmi();
        }

        let code = self.mem_read(self.reg_pc);
        self.page_crossed = false;
        self.extra_cycles = 0;

        matrix.call_opcode(code)(matrix, self);
        self.reg_pc = self.reg_pc.wrapping_add(1);

        let mut cycles = matrix.get_cycle(code) + self.extra_cycles;
        if self.page_crossed && InstructionSet::has_page_cross_penalty(code) {
            cycles += 1;
        }
        self.bus.tick(cycles);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::cartridge::Rom;
    use crate::cartridge::test::test_rom;
    use crate::trace::trace;

    const CARRY: u8 = 0b0000_0001;
    const ZERO: u8 = 0b0000_0010;
    const NEGATIVE: u8 = 0b1000_0000;

    /// CPU with `program` at 0x8000 and the program counter pointing at it
    fn cpu_with(program: &[u8]) -> CPU {
        let mut cpu = CPU::new(Bus::new(test_rom(program)));
        cpu.reset();
        cpu
    }

    fn run_steps(cpu: &mut CPU, steps: usize) {
        let matrix = InstructionSet::new();
        for _ in 0..steps {
            cpu.step(&matrix);
        }
    }

    fn flag(cpu: &CPU, mask: u8) -> bool {
        cpu.reg_status.bits() & mask != 0
    }

    // Run nestest in automated mode and compare every instruction against the reference log.
    // The log has no cycle column, so timing is checked against the well known totals of the
    // Nintendulator log instead: CYC:7 on the first line and CYC:26554 on the last one.
    #[test]
    fn test_nestest_matches_reference_log() {
        let rom = Rom::new(&std::fs::read("nestest.nes").unwrap()).unwrap();
        let reference = std::fs::read_to_string("nestest_no_cycle.log").unwrap();
        let reference: Vec<&str> = reference.lines().map(|line| line.trim_end()).collect();

        let mut cpu = CPU::new(Bus::new(rom));
        cpu.reset();
        cpu.reg_pc = 0xC000;
        assert_eq!(cpu.bus.cycles(), 7);

        let mut lines: Vec<(String, usize)> = vec![];
        cpu.run_with_callback(|cpu| {
            lines.push((trace(cpu), cpu.bus.cycles()));
            cpu.reg_pc != 0xC66E && lines.len() < 10000
        });

        // Optional per-instruction timing check against a full nestest.log with a CYC column
        let cycle_log = std::env::var("NESTEST_CYCLE_LOG").ok().map(|path| std::fs::read_to_string(path).unwrap());
        let cycle_log: Option<Vec<usize>> = cycle_log.map(|log| {
            log.lines()
                .map(|line| line.rsplit("CYC:").next().unwrap().trim().parse().unwrap())
                .collect()
        });

        assert_eq!(lines.len(), reference.len());
        for (i, ((actual, cycles), expected)) in lines.iter().zip(reference.iter()).enumerate() {
            // The APU is not implemented: the reference shows 0xFF for the value at an APU register
            // ("STA $4015 = FF"), so the displayed memory value is skipped on those lines
            let same = if actual != expected && actual.len() == expected.len() && &actual[20..23] == "$40" {
                actual[..28] == expected[..28] && actual[30..] == expected[30..]
            } else {
                actual == expected
            };
            assert!(same, "line {}\n  actual:   {}\n  expected: {}", i + 1, actual, expected);

            if let Some(cycle_log) = &cycle_log {
                assert_eq!(*cycles, cycle_log[i], "cycle count before line {}: {}", i + 1, actual);
            }
        }

        // Error codes nestest leaves in zero page: 0x02 official opcodes, 0x03 unofficial opcodes
        assert_eq!(cpu.bus.peek(0x02), 0);
        assert_eq!(cpu.bus.peek(0x03), 0);
        assert_eq!(lines.last().unwrap().1, 26554);
    }

    #[test]
    fn test_rol_ror_memory_set_zero_flag() {
        // LDA #$80; STA $10; CLC; ROL $10 -> 0x00 with carry out
        let mut cpu = cpu_with(&[0xa9, 0x80, 0x85, 0x10, 0x18, 0x26, 0x10]);
        run_steps(&mut cpu, 4);
        assert_eq!(cpu.bus.peek(0x10), 0x00);
        assert!(flag(&cpu, ZERO));
        assert!(flag(&cpu, CARRY));

        // LDA #$01; STA $10; CLC; ROR $10 -> 0x00 with carry out
        let mut cpu = cpu_with(&[0xa9, 0x01, 0x85, 0x10, 0x18, 0x66, 0x10]);
        run_steps(&mut cpu, 4);
        assert_eq!(cpu.bus.peek(0x10), 0x00);
        assert!(flag(&cpu, ZERO));
        assert!(flag(&cpu, CARRY));

        // LDA #$00 sets Z; then LDX #$01; STX $10; ROL $10 -> 0x02 must clear it again
        let mut cpu = cpu_with(&[0xa9, 0x00, 0xa2, 0x01, 0x86, 0x10, 0xa9, 0x00, 0x26, 0x10]);
        run_steps(&mut cpu, 5);
        assert_eq!(cpu.bus.peek(0x10), 0x02);
        assert!(!flag(&cpu, ZERO));
    }

    #[test]
    fn test_dcp_clears_carry() {
        // LDA #$50; STA $10; LDA #$10; SEC; DCP $10 -> memory 0x4f > A, so carry must be cleared
        let mut cpu = cpu_with(&[0xa9, 0x50, 0x85, 0x10, 0xa9, 0x10, 0x38, 0xc7, 0x10]);
        run_steps(&mut cpu, 5);
        assert_eq!(cpu.bus.peek(0x10), 0x4f);
        assert!(!flag(&cpu, CARRY));
        assert!(flag(&cpu, NEGATIVE));
    }

    #[test]
    fn test_axs_clears_carry() {
        // LDA #$0f; LDX #$03; SEC; AXS #$10 -> (A & X) - 0x10 = 0xf3 with a borrow
        let mut cpu = cpu_with(&[0xa9, 0x0f, 0xa2, 0x03, 0x38, 0xcb, 0x10]);
        run_steps(&mut cpu, 4);
        assert_eq!(cpu.reg_x, 0xf3);
        assert!(!flag(&cpu, CARRY));
    }

    #[test]
    fn test_brk_and_rti() {
        // 0x8000: BRK, padding, LDX #$42. The BRK handler at 0xA000 is NOPs, so jump there by hand
        let mut cpu = cpu_with(&[0x00, 0xff, 0xa2, 0x42]);
        run_steps(&mut cpu, 1);

        assert_eq!(cpu.reg_pc, 0xa000);
        assert!(cpu.reg_status.contains(StatusFlags::INTERRUPT));
        assert_eq!(cpu.reg_stack_ptr, 0xfa);
        // Pushed: return address 0x8002, then status with Break and Unused set
        assert_eq!(cpu.bus.peek(0x01fd), 0x80);
        assert_eq!(cpu.bus.peek(0x01fc), 0x02);
        assert_eq!(cpu.bus.peek(0x01fb), 0b0011_0100);
        assert_eq!(cpu.bus.cycles(), 7 + 7);

        // RTI from RAM returns to the instruction after BRK's padding byte
        cpu.mem_write(0x0000, 0x40);
        cpu.reg_pc = 0x0000;
        run_steps(&mut cpu, 2);
        assert_eq!(cpu.reg_pc, 0x8004);
        assert_eq!(cpu.reg_x, 0x42);
        assert!(!cpu.reg_status.contains(StatusFlags::BREAK));
    }

    #[test]
    fn test_unstable_store_opcodes_index_once() {
        // LDX #$ff; LDY #$05; SHX $0210,Y -> writes X & (0x02 + 1) to 0x0215
        let mut cpu = cpu_with(&[0xa2, 0xff, 0xa0, 0x05, 0x9e, 0x10, 0x02]);
        run_steps(&mut cpu, 3);
        assert_eq!(cpu.bus.peek(0x0215), 0x03);
        assert_eq!(cpu.bus.peek(0x021a), 0x00);

        // LDY #$ff; LDX #$05; SHY $0210,X
        let mut cpu = cpu_with(&[0xa0, 0xff, 0xa2, 0x05, 0x9c, 0x10, 0x02]);
        run_steps(&mut cpu, 3);
        assert_eq!(cpu.bus.peek(0x0215), 0x03);

        // LDA #$ff; LDX #$ff; LDY #$05; AHX $0210,Y
        let mut cpu = cpu_with(&[0xa9, 0xff, 0xa2, 0xff, 0xa0, 0x05, 0x9f, 0x10, 0x02]);
        run_steps(&mut cpu, 4);
        assert_eq!(cpu.bus.peek(0x0215), 0x03);

        // AHX ($20),Y with the pointer at 0x20 -> 0x0210
        let mut cpu = cpu_with(&[
            0xa9, 0x10, 0x85, 0x20, 0xa9, 0x02, 0x85, 0x21, // pointer
            0xa9, 0xff, 0xa2, 0xff, 0xa0, 0x05, 0x93, 0x20,
        ]);
        run_steps(&mut cpu, 8);
        assert_eq!(cpu.bus.peek(0x0215), 0x03);

        // TAS $0210,Y: stack pointer = A & X, memory = SP & (high + 1)
        let mut cpu = cpu_with(&[0xa9, 0x0f, 0xa2, 0xff, 0xa0, 0x05, 0x9b, 0x10, 0x02]);
        run_steps(&mut cpu, 4);
        assert_eq!(cpu.reg_stack_ptr, 0x0f);
        assert_eq!(cpu.bus.peek(0x0215), 0x03);
    }

    #[test]
    fn test_cycle_counting() {
        // LDX #$01 (2); LDA $80ff,X (4 + 1 page cross); STA $01ff,X (5, no penalty); NOP (2)
        let mut cpu = cpu_with(&[0xa2, 0x01, 0xbd, 0xff, 0x80, 0x9d, 0xff, 0x01, 0xea]);
        let start = cpu.bus.cycles();
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.bus.cycles() - start, 2);
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.bus.cycles() - start, 2 + 5);
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.bus.cycles() - start, 2 + 5 + 5);

        // CLC (2); BCS not taken (2); BCC taken, same page (3)
        let mut cpu = cpu_with(&[0x18, 0xb0, 0x10, 0x90, 0x10]);
        let start = cpu.bus.cycles();
        run_steps(&mut cpu, 3);
        assert_eq!(cpu.bus.cycles() - start, 2 + 2 + 3);
        assert_eq!(cpu.reg_pc, 0x8015);

        // BCC backwards across a page boundary (4): 0x8003 - 0x10 = 0x7ff3
        let mut cpu = cpu_with(&[0x18, 0x90, 0xf0]);
        let start = cpu.bus.cycles();
        run_steps(&mut cpu, 2);
        assert_eq!(cpu.bus.cycles() - start, 2 + 4);
        assert_eq!(cpu.reg_pc, 0x7ff3);
    }

    #[test]
    fn test_jump_to_zero_does_not_overflow() {
        // JMP $0000 used to panic on the program counter adjustment
        let mut cpu = cpu_with(&[0x4c, 0x00, 0x00]);
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.reg_pc, 0x0000);

        // JSR $0000
        let mut cpu = cpu_with(&[0x20, 0x00, 0x00]);
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.reg_pc, 0x0000);
    }

    #[test]
    fn test_nmi_is_serviced_at_vblank() {
        // LDA #$80; STA $2000 (enable NMI); then spin in a JMP loop. The NMI vector points at 0x9000
        let mut cpu = cpu_with(&[0xa9, 0x80, 0x8d, 0x00, 0x20, 0x4c, 0x05, 0x80]);
        let matrix = InstructionSet::new();

        // Vblank starts at scanline 241: 241 * 341 PPU dots = 27394 CPU cycles
        let mut steps = 0;
        // step() services the NMI and then runs the first instruction of the handler (a NOP at 0x9000)
        while cpu.reg_pc != 0x9001 {
            cpu.step(&matrix);
            steps += 1;
            assert!(steps < 20000, "NMI was never serviced");
            assert!(cpu.reg_pc < 0x8008 || cpu.reg_pc == 0x9001);
        }

        assert!(cpu.bus.cycles() >= 241 * 341 / 3);
        assert!(cpu.bus.cycles() < 241 * 341 / 3 + 20);
        assert!(cpu.reg_status.contains(StatusFlags::INTERRUPT));
        // Status was pushed with the Break flag clear
        let pushed_status = cpu.bus.peek(0x0100 + cpu.reg_stack_ptr as u16 + 1);
        assert_eq!(pushed_status & 0b0001_0000, 0);
    }

    #[test]
    fn test_oam_dma_and_ignored_writes() {
        // Fill 0x0200.. via: LDA #$66; STA $0200; LDA #$02; STA $4014; STA $2002 (ignored)
        let mut cpu = cpu_with(&[0xa9, 0x66, 0x8d, 0x00, 0x02, 0xa9, 0x02, 0x8d, 0x14, 0x40, 0x8d, 0x02, 0x20]);
        run_steps(&mut cpu, 3);
        let before = cpu.bus.cycles();
        run_steps(&mut cpu, 1);
        let dma = cpu.bus.cycles() - before;
        assert!(dma == 4 + 513 || dma == 4 + 514);

        run_steps(&mut cpu, 1); // write to the read-only status register must not panic

        // Read sprite memory back through OAMADDR/OAMDATA
        cpu.mem_write(0x2003, 0x00);
        assert_eq!(cpu.mem_read(0x2004), 0x66);
    }

    #[test]
    fn test_load_and_prg_ram() {
        let mut cpu = cpu_with(&[]);
        cpu.load(vec![0xa9, 0x42]);
        cpu.reg_pc = PROGRAM_RAM_START;
        run_steps(&mut cpu, 1);
        assert_eq!(cpu.reg_acc, 0x42);

        cpu.mem_write(0x6000, 0x99);
        assert_eq!(cpu.mem_read(0x6000), 0x99);
    }

    #[test]
    fn test_load_fills_ram_up_to_its_end() {
        let mut cpu = cpu_with(&[]);
        cpu.mem_write(0x0000, 0x11);

        let mut program = vec![0xea; PROGRAM_RAM_SIZE];
        program[PROGRAM_RAM_SIZE - 1] = 0x42;
        cpu.load(program);

        assert_eq!(cpu.bus.peek(0x07ff), 0x42);
        assert_eq!(cpu.bus.peek(0x0000), 0x11); // the zero page was not touched
    }

    #[test]
    #[should_panic(expected = "bytes of RAM are available")]
    fn test_load_rejects_program_larger_than_ram() {
        let mut cpu = cpu_with(&[]);
        cpu.load(vec![0xea; PROGRAM_RAM_SIZE + 1]);
    }

    #[test]
    fn test_load_and_run_stops_at_brk() {
        // LDA #$42; BRK
        let mut cpu = cpu_with(&[]);
        cpu.load_and_run(vec![0xa9, 0x42, 0x00]);
        assert_eq!(cpu.reg_acc, 0x42);
    }
}
