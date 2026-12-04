//! The 6502 core's own tests, written from the published documentation
//! (each test names its source). The core was also checked against an
//! external per-instruction test set, run outside this repository.

use super::*;
use std::boxed::Box;
use std::vec::Vec;

/// 64 KiB of RAM with scripted IRQ/NMI lines and DMC DMA requests, and a
/// log of every bus access with its cycle.
struct TestBus {
    mem: Box<[u8; 0x10000]>,
    /// (addr, value, is_write, cycle)
    log: Vec<(u16, u8, bool, u64)>,
    irq_from: u64,
    nmi_from: u64,
    /// DMC DMA wanted from this cycle on, from this address, until filled.
    dma_at: u64,
    dma_src: u16,
    dma_got: Option<(u8, u64)>,
}

impl TestBus {
    fn new() -> Self {
        Self {
            mem: Box::new([0; 0x10000]),
            log: Vec::new(),
            irq_from: u64::MAX,
            nmi_from: u64::MAX,
            dma_at: u64::MAX,
            dma_src: 0,
            dma_got: None,
        }
    }
    fn load(&mut self, at: u16, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem[at as usize + i] = *b;
        }
    }
    fn vectors(&mut self, nmi: u16, reset: u16, irq: u16) {
        self.load(0xFFFA, &[nmi as u8, (nmi >> 8) as u8]);
        self.load(0xFFFC, &[reset as u8, (reset >> 8) as u8]);
        self.load(0xFFFE, &[irq as u8, (irq >> 8) as u8]);
    }
    fn writes(&self) -> Vec<(u16, u8, u64)> {
        self.log
            .iter()
            .filter(|e| e.2)
            .map(|e| (e.0, e.1, e.3))
            .collect()
    }
}

impl Bus for TestBus {
    fn read(&mut self, addr: u16, cycle: u64) -> u8 {
        let v = self.mem[addr as usize];
        self.log.push((addr, v, false, cycle));
        v
    }
    fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        self.mem[addr as usize] = v;
        self.log.push((addr, v, true, cycle));
    }
    fn irq(&mut self, cycle: u64) -> bool {
        cycle >= self.irq_from
    }
    fn nmi(&mut self, cycle: u64) -> bool {
        cycle >= self.nmi_from
    }
    fn dmc_dma(&mut self, cycle: u64) -> Option<u16> {
        (cycle >= self.dma_at && self.dma_got.is_none()).then_some(self.dma_src)
    }
    fn dmc_dma_fill(&mut self, v: u8, cycle: u64) {
        self.dma_got = Some((v, cycle));
    }
}

fn cpu_at(pc: u16) -> Cpu {
    let mut c = Cpu::new();
    c.pc = pc;
    c.s = 0xFD;
    c
}

/// Base cycle counts of the official opcodes, '.' for unofficial. From the
/// MOS MCS6500 programming manual's instruction timing (also NESdev
/// "6502 instructions"): row = high nibble, column = low nibble. Branches
/// are 2 when not taken; indexed reads before any page-cross penalty.
const TIMING: [&[u8; 16]; 16] = [
    b"76...35.322..46.",
    b"25...46.24...47.",
    b"66..335.422.446.",
    b"25...46.24...47.",
    b"66...35.322.346.",
    b"25...46.24...47.",
    b"66...35.422.546.",
    b"25...46.24...47.",
    b".6..333.2.2.444.",
    b"26..444.252..5..",
    b"262.333.222.444.",
    b"25..444.242.444.",
    b"26..335.222.446.",
    b"25...46.24...47.",
    b"26..335.222.446.",
    b"25...46.24...47.",
];

fn base_cycles(op: u8) -> Option<u32> {
    let c = TIMING[op as usize >> 4][op as usize & 15];
    (c != b'.').then(|| (c - b'0') as u32)
}

/// Runs `op` once at $0200 with operand bytes $10 $03 (zero page $10, or
/// absolute $0310; the pointer at $10 also points to $0310), X and Y as
/// given, and branch flags set so no branch is taken.
fn cycles_of(op: u8, xy: u8) -> u32 {
    let mut bus = TestBus::new();
    bus.load(0x0200, &[op, 0x10, 0x03]);
    bus.load(0x0010, &[0x10, 0x03]);
    bus.vectors(0x9000, 0x9000, 0x9000);
    let mut cpu = cpu_at(0x0200);
    cpu.x = xy;
    cpu.y = xy;
    if op & 0x1F == 0x10 {
        let flag = [FLAG_N, FLAG_V, FLAG_C, FLAG_Z][op as usize >> 6];
        cpu.p = if op & 0x20 == 0 { flag } else { 0 } | FLAG_U;
    }
    let n = cpu.step(&mut bus).unwrap();
    assert_eq!(n as usize, bus.log.len(), "one bus access per cycle");
    n
}

#[test]
fn the_timing_table_names_exactly_the_official_opcodes() {
    let mut n = 0;
    for op in 0..=255u8 {
        assert_eq!(base_cycles(op).is_some(), Cpu::is_official(op), "{op:02x}");
        n += Cpu::is_official(op) as u32;
    }
    assert_eq!(n, 151);
}

#[test]
fn every_official_opcode_takes_its_documented_cycles() {
    for op in 0..=255u8 {
        if let Some(c) = base_cycles(op) {
            assert_eq!(cycles_of(op, 0), c, "opcode {op:02x}");
        }
    }
}

/// Indexed reads crossing a page take one more cycle; stores and
/// read-modify-writes always take the fix-up cycle, so never more.
#[test]
fn page_crossing_adds_a_cycle_to_indexed_reads_only() {
    const READS: [u8; 23] = [
        0x11, 0x19, 0x1D, 0x31, 0x39, 0x3D, 0x51, 0x59, 0x5D, 0x71, 0x79, 0x7D, 0xB1, 0xB9, 0xBD,
        0xBC, 0xBE, 0xD1, 0xD9, 0xDD, 0xF1, 0xF9, 0xFD,
    ];
    for op in 0..=255u8 {
        let Some(c) = base_cycles(op) else { continue };
        if op & 0x1F == 0x10 {
            continue; // branches: below
        }
        let extra = READS.contains(&op) as u32;
        // X = Y = $FF: $0310 + $FF crosses into $04; zero-page indexing wraps.
        assert_eq!(cycles_of(op, 0xFF), c + extra, "opcode {op:02x}");
    }
}

#[test]
fn branches_take_two_three_or_four_cycles() {
    // BNE with Z clear: taken.
    let run = |at: u16, off: u8| {
        let mut bus = TestBus::new();
        bus.load(at, &[0xD0, off]);
        let mut cpu = cpu_at(at);
        cpu.p = FLAG_U;
        let n = cpu.step(&mut bus).unwrap();
        (n, cpu.pc)
    };
    assert_eq!(run(0x0200, 0x10), (3, 0x0212));
    assert_eq!(run(0x02F0, 0x10), (4, 0x0302)); // forward across a page
    assert_eq!(run(0x0300, 0xF0), (4, 0x02F2)); // backward across a page
    assert_eq!(cycles_of(0xD0, 0), 2); // not taken (Z set)
}

/// The point of cycle exactness for "editor = export" (spec §7): APU
/// register writes land on the documented cycle of each instruction, and a
/// read-modify-write writes twice (old value, then new).
#[test]
fn apu_register_writes_land_on_their_documented_cycles() {
    let mut bus = TestBus::new();
    #[rustfmt::skip]
    bus.load(0x8000, &[
        0xA9, 0x3F,       // LDA #$3F       cycles 0-1
        0x8D, 0x00, 0x40, // STA $4000      2-5, write on 5
        0xA2, 0x00,       // LDX #0         6-7
        0x9D, 0x02, 0x40, // STA $4002,X    8-12, write on 12
        0xEE, 0x03, 0x40, // INC $4003      13-18, writes on 17 and 18
        0xA0, 0x01,       // LDY #1         19-20
        0x91, 0x20,       // STA ($20),Y    21-26, write on 26
    ]);
    bus.load(0x0020, &[0x14, 0x40]); // ($20) = $4014, + Y = $4015
    bus.mem[0x4003] = 0x07;
    let mut cpu = cpu_at(0x8000);
    for _ in 0..7 {
        cpu.step(&mut bus).unwrap();
    }
    assert_eq!(cpu.cycle, 27);
    assert_eq!(
        bus.writes(),
        [
            (0x4000, 0x3F, 5),
            (0x4002, 0x3F, 12),
            (0x4003, 0x07, 17),
            (0x4003, 0x08, 18),
            (0x4015, 0x3F, 26),
        ]
    );
}

/// The cycle an NMI handler's first write lands on, from the cycle the
/// NMI line falls (NESdev "CPU interrupts": one-cycle detector lag, poll
/// at the end of the second-to-last cycle, a 7-cycle sequence).
#[test]
fn nmi_to_first_write_latency_is_deterministic() {
    let write_cycle = |nmi_at: u64| {
        let mut bus = TestBus::new();
        bus.load(0x8000, &[0x4C, 0x00, 0x80]); // JMP $8000 (3 cycles)
        bus.load(0x9000, &[0x8D, 0x00, 0x40]); // STA $4000
        bus.vectors(0x9000, 0x8000, 0x8000);
        bus.nmi_from = nmi_at;
        let mut cpu = cpu_at(0x8000);
        cpu.run_until(&mut bus, nmi_at + 40).unwrap();
        bus.writes().iter().find(|w| w.0 == 0x4000).unwrap().2
    };
    // JMPs start on multiples of 3 and poll on their middle cycle; a poll
    // sees an edge from the cycle after it is detected.
    assert_eq!(write_cycle(1000), 1015);
    assert_eq!(write_cycle(1001), 1015);
    assert_eq!(write_cycle(1002), 1015);
    assert_eq!(write_cycle(1003), 1018);
}

#[test]
fn nmi_is_edge_triggered() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x4C, 0x00, 0x80]);
    bus.load(0x9000, &[0x40]); // RTI
    bus.vectors(0x9000, 0x8000, 0x8000);
    bus.nmi_from = 10; // held low for good
    let mut cpu = cpu_at(0x8000);
    cpu.run_until(&mut bus, 500).unwrap();
    let nmis = bus.log.iter().filter(|e| e.0 == NMI_VECTOR && !e.2).count();
    assert_eq!(nmis, 1);
}

#[test]
fn irq_is_level_triggered_and_masked_by_i() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x4C, 0x00, 0x80]);
    bus.load(0x9000, &[0x40]); // RTI: I comes back clear, the line is still low
    bus.vectors(0x8000, 0x8000, 0x9000);
    bus.irq_from = 0;
    let mut cpu = cpu_at(0x8000);
    cpu.p = FLAG_U | FLAG_I;
    cpu.run_until(&mut bus, 300).unwrap();
    assert!(!bus.log.iter().any(|e| e.0 == IRQ_VECTOR), "masked");
    cpu.p &= !FLAG_I;
    cpu.run_until(&mut bus, 600).unwrap();
    let irqs = bus.log.iter().filter(|e| e.0 == IRQ_VECTOR).count();
    assert!(irqs > 10, "taken again after each RTI: {irqs}");
}

/// What ran, as (pc before the step, cycles) per step.
fn trace(cpu: &mut Cpu, bus: &mut TestBus, steps: usize) -> Vec<(u16, u32)> {
    (0..steps)
        .map(|_| {
            let pc = cpu.pc;
            (pc, cpu.step(bus).unwrap())
        })
        .collect()
}

/// NESdev "CPU interrupts": CLI changes I after the poll, so one more
/// instruction runs before a pending IRQ.
#[test]
fn cli_lets_one_more_instruction_run_before_the_irq() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x58, 0xEA, 0xEA, 0xEA]); // CLI NOP NOP NOP
    bus.vectors(0x8000, 0x8000, 0x9000);
    bus.irq_from = 0;
    let mut cpu = cpu_at(0x8000);
    cpu.p = FLAG_U | FLAG_I;
    let t = trace(&mut cpu, &mut bus, 3);
    assert_eq!(t, [(0x8000, 2), (0x8001, 2), (0x8002, 7)]);
    assert_eq!(cpu.pc, 0x9000);
}

/// SEI also changes I after the poll: an IRQ seen while it runs is still
/// taken after it, and the pushed status has I set.
#[test]
fn an_irq_pending_at_sei_is_still_taken() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0xEA, 0x78, 0xEA]); // NOP SEI NOP
    bus.vectors(0x8000, 0x8000, 0x9000);
    bus.irq_from = 0;
    let mut cpu = cpu_at(0x8000);
    cpu.p = FLAG_U;
    let t = trace(&mut cpu, &mut bus, 3);
    assert_eq!(t, [(0x8000, 2), (0x8001, 2), (0x8002, 7)]);
    assert_eq!(bus.mem[0x01FB] & (FLAG_I | FLAG_B), FLAG_I);
}

/// RTI restores I before the poll: an IRQ pending when RTI clears I is
/// taken right after it.
#[test]
fn rti_unmasks_immediately() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x40]); // RTI
    bus.load(0x01FD, &[FLAG_U, 0x00, 0x70]); // P (I clear), return to $7000
    bus.vectors(0x8000, 0x8000, 0x9000);
    bus.irq_from = 0;
    let mut cpu = cpu_at(0x8000);
    cpu.s = 0xFC;
    cpu.p = FLAG_U | FLAG_I;
    let t = trace(&mut cpu, &mut bus, 2);
    assert_eq!(t, [(0x8000, 6), (0x7000, 7)]);
    assert_eq!(cpu.pc, 0x9000);
}

/// A taken branch that stays on its page does not poll on its last cycle,
/// so an IRQ that a 3-cycle instruction would take waits one instruction;
/// one that crosses a page polls before its fix-up cycle.
#[test]
fn branch_interrupt_polling_quirks() {
    // The line falls on cycle 0: the poll of cycle 1 is the first to see it.
    let run = |at: u16, prog: &[u8]| {
        let mut bus = TestBus::new();
        bus.load(at, prog);
        bus.load(0x0212, &[0xEA]);
        bus.load(0x0302, &[0xEA]);
        bus.vectors(0x8000, 0x8000, 0x9000);
        bus.irq_from = 0;
        let mut cpu = cpu_at(at);
        cpu.p = FLAG_U;
        trace(&mut cpu, &mut bus, 2)
    };
    // A 3-cycle instruction (LDA $00) takes the IRQ right after it.
    assert_eq!(run(0x0200, &[0xA5, 0x00]), [(0x0200, 3), (0x0202, 7)]);
    // BNE +$10, taken, same page: the NOP at the target runs first.
    assert_eq!(run(0x0200, &[0xD0, 0x10]), [(0x0200, 3), (0x0212, 2)]);
    // BNE +$10 from $02F0, taken across a page: the IRQ comes right after.
    assert_eq!(run(0x02F0, &[0xD0, 0x10]), [(0x02F0, 4), (0x0302, 7)]);
}

#[test]
fn brk_pushes_pc_plus_two_and_b() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x00, 0xFF]);
    bus.vectors(0xA000, 0x8000, 0x9000);
    let mut cpu = cpu_at(0x8000);
    cpu.p = FLAG_U | FLAG_C;
    assert_eq!(cpu.step(&mut bus), Ok(7));
    assert_eq!(cpu.pc, 0x9000);
    assert_eq!(cpu.s, 0xFA);
    assert_eq!(
        &bus.mem[0x01FB..=0x01FD],
        &[FLAG_U | FLAG_B | FLAG_C, 0x02, 0x80]
    );
    assert!(cpu.p & FLAG_I != 0);
}

/// NESdev "CPU interrupts", hijacking: an NMI seen by the end of BRK's
/// fourth cycle takes its vector (B still pushed set); a later one runs
/// right after the BRK sequence, before the handler's first instruction.
#[test]
fn nmi_hijacks_brk_up_to_its_fourth_cycle() {
    let run = |nmi_at: u64| {
        let mut bus = TestBus::new();
        bus.load(0x8000, &[0x00, 0xFF]);
        bus.load(0x9000, &[0xEA]);
        bus.load(0xA000, &[0xEA]);
        bus.vectors(0xA000, 0x8000, 0x9000);
        bus.nmi_from = nmi_at;
        let mut cpu = cpu_at(0x8000);
        cpu.step(&mut bus).unwrap();
        let first = (cpu.pc, bus.mem[0x01FB] & FLAG_B);
        cpu.step(&mut bus).unwrap();
        (first, cpu.pc)
    };
    // Line falls on cycle 3 (the 4th): hijacked; then the NMI handler's NOP.
    assert_eq!(run(3), ((0xA000, FLAG_B), 0xA001));
    // On cycle 4: BRK goes to its own vector; the NMI sequence comes next.
    assert_eq!(run(4), ((0x9000, FLAG_B), 0xA000));
}

#[test]
fn decimal_flag_is_ignored() {
    let mut bus = TestBus::new();
    // SED; CLC; LDA #$09; ADC #$01: binary $0A, not BCD $10
    bus.load(0x8000, &[0xF8, 0x18, 0xA9, 0x09, 0x69, 0x01]);
    let mut cpu = cpu_at(0x8000);
    for _ in 0..4 {
        cpu.step(&mut bus).unwrap();
    }
    assert_eq!(cpu.a, 0x0A);
    assert!(cpu.p & FLAG_D != 0);
}

#[test]
fn unofficial_opcodes_stop_with_an_error() {
    let mut n = 0;
    for op in (0..=255u8).filter(|&op| !Cpu::is_official(op)) {
        let mut bus = TestBus::new();
        bus.load(0x8000, &[op, 0x00, 0x00]);
        bus.vectors(0x8000, 0x8000, 0x8000);
        let mut cpu = cpu_at(0x8000);
        let e = CpuError::Unofficial {
            opcode: op,
            pc: 0x8000,
        };
        assert_eq!(cpu.step(&mut bus), Err(e));
        assert_eq!(cpu.cycle, 1, "only the opcode fetch");
        assert_eq!(cpu.step(&mut bus), Err(e), "stays stopped");
        assert_eq!(cpu.stopped(), Some(e));
        cpu.reset(&mut bus);
        assert_eq!(cpu.stopped(), None);
        n += 1;
    }
    assert_eq!(n, 105);
}

/// NESdev "CPU power up state": the reset sequence takes 7 cycles, writes
/// nothing, leaves S at $FD from 0 and sets I.
#[test]
fn reset_sequence() {
    let mut bus = TestBus::new();
    bus.vectors(0, 0xC123, 0);
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);
    assert_eq!((cpu.pc, cpu.s, cpu.cycle), (0xC123, 0xFD, 7));
    assert!(cpu.p & FLAG_I != 0);
    assert!(bus.writes().is_empty());
}

#[test]
fn jmp_indirect_wraps_within_the_pointer_page() {
    let mut bus = TestBus::new();
    bus.load(0x8000, &[0x6C, 0xFF, 0x02]);
    bus.mem[0x02FF] = 0x34;
    bus.mem[0x0200] = 0x12; // read instead of $0300
    bus.mem[0x0300] = 0x99;
    let mut cpu = cpu_at(0x8000);
    cpu.step(&mut bus).unwrap();
    assert_eq!(cpu.pc, 0x1234);
}

/// A small program: JSR/RTS, a loop and the stack, against a value worked
/// out by hand (7 * 6 by repeated addition).
#[test]
fn a_subroutine_multiplies() {
    let mut bus = TestBus::new();
    #[rustfmt::skip]
    bus.load(0x8000, &[
        0xA2, 0x07,       // LDX #7
        0xA0, 0x06,       // LDY #6
        0x20, 0x00, 0x90, // JSR mul
        0x85, 0x00,       // STA $00
        0x4C, 0x09, 0x80, // JMP * (halt)
    ]);
    #[rustfmt::skip]
    bus.load(0x9000, &[
        0xA9, 0x00, // LDA #0
        0x18,       // loop: CLC
        0x86, 0x01, // STX $01
        0x65, 0x01, // ADC $01
        0x88,       // DEY
        0xD0, 0xF8, // BNE loop
        0x60,       // RTS
    ]);
    let mut cpu = cpu_at(0x8000);
    cpu.run_until(&mut bus, 500).unwrap();
    assert_eq!(bus.mem[0], 42);
    assert_eq!(cpu.s, 0xFD);
}

// ---- DMC DMA: the cases of the NESdev "DMA" page --------------------------

type Log = Vec<(u16, u8, bool, u64)>;

/// Requests a DMC DMA at `req` and runs `prog` at $8000 for `steps`.
/// Returns the stall length and the bus log from cycle `req` on.
fn dma_case(prog: &[u8], req: u64, get_parity: u8, steps: usize) -> (u64, Log) {
    let mut bus = TestBus::new();
    bus.load(0x8000, prog);
    bus.vectors(0x8000, 0x8000, 0xA000);
    bus.mem[0xC000] = 0x5A;
    bus.dma_at = req;
    bus.dma_src = 0xC000;
    let mut cpu = cpu_at(0x8000);
    cpu.get_parity = get_parity;
    for _ in 0..steps {
        cpu.step(&mut bus).unwrap();
    }
    let got = bus.dma_got.expect("the DMA ran");
    assert_eq!(got.0, 0x5A);
    (
        cpu.dma_cycles,
        bus.log.into_iter().filter(|e| e.3 >= req).collect(),
    )
}

/// No write delay: halt, dummy, (alignment), get; the halted read is
/// repeated on every DMA cycle but the get, then done for real.
#[test]
fn dmc_dma_takes_three_or_four_cycles_by_parity() {
    let nops = [0xEA; 16];
    // Load DMA: the halt lands on a get cycle: halt, dummy, get.
    let (n, log) = dma_case(&nops, 4, 0, 4);
    assert_eq!(n, 3);
    let a = log[0].0;
    assert_eq!(
        log[..4].iter().map(|e| (e.0, e.3)).collect::<Vec<_>>(),
        [(a, 4), (a, 5), (0xC000, 6), (a, 7)]
    );
    // Reload DMA: the halt lands on a put cycle: + alignment.
    let (n, log) = dma_case(&nops, 4, 1, 4);
    assert_eq!(n, 4);
    assert_eq!(
        log[..5].iter().map(|e| (e.0, e.3)).collect::<Vec<_>>(),
        [(a, 4), (a, 5), (a, 6), (0xC000, 7), (a, 8)]
    );
}

/// The halt can't happen on a write cycle; it waits for the next read.
/// The NESdev table for a reload DMA (halt wanted on a put cycle):
/// delayed 1 -> 3 cycles, 2 -> 4, 3 -> 3.
#[test]
fn dmc_dma_waits_out_write_cycles() {
    // STA $0300 (one write, on cycle 3): request on it, a put cycle.
    let (n, log) = dma_case(&[0x8D, 0x00, 0x03, 0xEA, 0xEA], 3, 0, 2);
    assert!(log[0].2, "the write is not halted");
    assert_eq!(log[1].3, 4, "halt on the next cycle");
    assert_eq!(n, 3);
    // INC $0300 (writes on cycles 4 and 5): request on the first, a put.
    let (n, log) = dma_case(&[0xEE, 0x00, 0x03, 0xEA, 0xEA], 4, 1, 2);
    assert!(log[0].2 && log[1].2);
    assert_eq!(log[2].3, 6);
    assert_eq!(n, 4);
    // BRK (pushes on cycles 2, 3 and 4): request on the first, a put.
    let (n, log) = dma_case(&[0x00, 0x00], 2, 1, 1);
    assert!(log[0].2 && log[1].2 && log[2].2);
    assert_eq!(log[3].3, 5);
    assert_eq!(n, 3);
}
