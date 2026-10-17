//! Helpers shared by the integration tests: assemble a source, load it into a
//! [`Machine`], run it to completion with a step cap, and read back registers
//! and memory by name.
//!
//! Each test file is its own crate and uses a different subset of these
//! helpers, hence the `dead_code` allowance.
#![allow(dead_code)]

use mips_core::isa::registers::{parse_fpr, parse_gpr};
use mips_core::{
    AsmOptions, Diagnostic, Halt, IoRequest, Machine, MachineConfig, Program, RunOutcome, RuntimeError, Status,
    assemble,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

/// Default instruction budget for one test program.
pub const DEFAULT_CAP: u64 = 2_000_000;

/// How to assemble and run a test program.
#[derive(Clone, Debug)]
pub struct Setup {
    pub asm: AsmOptions,
    pub config: MachineConfig,
    /// Console input pushed before the program starts.
    pub input: String,
    /// Maximum number of instructions before the run is declared stuck.
    pub cap: u64,
}

impl Default for Setup {
    fn default() -> Self {
        let config = MachineConfig { random_seed: Some(12345), ..MachineConfig::default() };
        Self {
            asm: AsmOptions { file_name: "test.asm".into(), ..AsmOptions::default() },
            config,
            input: String::new(),
            cap: DEFAULT_CAP,
        }
    }
}

impl Setup {
    /// Branch delay slots on, in both the assembler and the machine.
    pub fn delay_slots() -> Self {
        let mut s = Self::default();
        s.asm.delay_slots = true;
        s.config.delay_slots = true;
        s
    }

    /// Self-modifying code allowed (stores into `.text` succeed).
    pub fn self_modifying() -> Self {
        let mut s = Self::default();
        s.config.self_modifying_code = true;
        s
    }

    pub fn with_input(mut self, text: &str) -> Self {
        self.input = text.to_string();
        self
    }
}

/// Render diagnostics one per line for failure messages.
pub fn format_diagnostics(diags: &[Diagnostic]) -> String {
    let mut out = String::new();
    for d in diags {
        let col = d.column.map(|c| format!(":{c}")).unwrap_or_default();
        let _ = writeln!(out, "  line {}{col}: {:?}: {}", d.loc.line, d.severity, d.message);
    }
    out
}

/// Assemble `src`, panicking with every diagnostic if it does not assemble.
pub fn assemble_ok(src: &str, opts: &AsmOptions) -> Program {
    match assemble(src, opts) {
        Ok(p) => p,
        Err(diags) => panic!("program failed to assemble:\n{}\n--- source ---\n{src}", format_diagnostics(&diags)),
    }
}

/// Assemble, create a machine with `setup.config`, load the program and push
/// `setup.input`. Nothing has executed yet.
pub fn load_program(setup: &Setup, src: &str) -> Machine {
    let program = assemble_ok(src, &setup.asm);
    let mut m = Machine::new(setup.config.clone());
    m.load(Arc::new(program));
    if !setup.input.is_empty() {
        m.push_input(&setup.input);
    }
    m
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Halted(Halt),
    /// Blocked waiting for input that was not provided.
    Blocked(IoRequest),
    /// The instruction budget ran out (probably an infinite loop).
    StepCap,
    /// The machine refused to run (no program, or a status that cannot run).
    NotRunnable(Status),
}

/// Run until the program halts, blocks on input, or `cap` instructions have
/// executed. Sleep requests are skipped (no real waiting in tests).
pub fn run_to_end(m: &mut Machine, cap: u64) -> End {
    let mut executed = 0u64;
    loop {
        if executed >= cap {
            return End::StepCap;
        }
        let budget = (cap - executed).min(1_000_000);
        let before = m.stats.instructions;
        let outcome = m.run(budget);
        executed += (m.stats.instructions - before).max(1);
        match outcome {
            RunOutcome::Budget | RunOutcome::Sleep(_) | RunOutcome::Breakpoint(_) => continue,
            RunOutcome::Halted => {
                return match &m.status {
                    Status::Halted(h) => End::Halted(h.clone()),
                    other => End::NotRunnable(other.clone()),
                };
            }
            RunOutcome::NeedsInput => {
                return match m.pending_request() {
                    Some(r) => End::Blocked(r.clone()),
                    None => End::NotRunnable(m.status.clone()),
                };
            }
            RunOutcome::NotRunnable => {
                return match &m.status {
                    Status::Halted(h) => End::Halted(h.clone()),
                    Status::WaitingForInput(r) => End::Blocked(r.clone()),
                    other => End::NotRunnable(other.clone()),
                };
            }
        }
    }
}

/// A short description of the machine state for failure messages.
pub fn describe(m: &Machine) -> String {
    format!(
        "status: {:?}\npc: 0x{:08x}\ninstructions executed: {}\nconsole:\n{}",
        m.status,
        m.cpu.pc,
        m.stats.instructions,
        m.console.text()
    )
}

/// Assemble and run `src`; panic unless it finishes normally (exit code 0 or
/// running off the end of `.text`).
pub fn run_program(setup: &Setup, src: &str) -> Machine {
    let mut m = load_program(setup, src);
    match run_to_end(&mut m, setup.cap) {
        End::Halted(Halt::Exited { code: 0 }) | End::Halted(Halt::DroppedOff { .. }) => m,
        other => panic!("program did not finish normally: {other:?}\n{}\n--- source ---\n{src}", describe(&m)),
    }
}

/// Run with default settings.
pub fn run(src: &str) -> Machine {
    run_program(&Setup::default(), src)
}

/// Run `src` and return the runtime error that must stop it.
pub fn expect_runtime_error(setup: &Setup, src: &str) -> (Machine, RuntimeError) {
    let mut m = load_program(setup, src);
    match run_to_end(&mut m, setup.cap) {
        End::Halted(Halt::Error(e)) => (m, e),
        other => panic!("expected a runtime error, got {other:?}\n{}\n--- source ---\n{src}", describe(&m)),
    }
}

/// Value of a general-purpose register given as `$t0` or `$8`.
pub fn reg(m: &Machine, name: &str) -> u32 {
    let i = parse_gpr(name).unwrap_or_else(|| panic!("{name} is not a register"));
    m.cpu.reg(i)
}

/// Address of a label in the loaded program.
pub fn sym(m: &Machine, name: &str) -> u32 {
    let program = m.program.as_ref().expect("a program is loaded");
    program.symbol(name).unwrap_or_else(|| panic!("label {name} is not defined")).addr
}

/// Resolve `label`, `label+8` or `label-4` to an address.
pub fn sym_offset(m: &Machine, spec: &str) -> u32 {
    let (name, offset) = match spec.find(['+', '-']) {
        Some(i) => {
            let n: i64 = spec[i + 1..].trim().parse().unwrap_or_else(|_| panic!("bad offset in {spec}"));
            (spec[..i].trim(), if &spec[i..i + 1] == "-" { -n } else { n })
        }
        None => (spec.trim(), 0),
    };
    sym(m, name).wrapping_add(offset as u32)
}

/// Read a named location after a run:
/// * `$t0`, `$8` - general-purpose register
/// * `$f4` - raw bits of a floating-point register
/// * `hi`, `lo`, `pc`, `fcc` (the eight FP condition flags as a bit mask)
/// * `word:label+off`, `half:label+off`, `byte:label+off` - memory at a label
pub fn location(m: &Machine, loc: &str) -> u32 {
    match loc {
        "hi" => return m.cpu.hi,
        "lo" => return m.cpu.lo,
        "pc" => return m.cpu.pc,
        "fcc" => return m.cpu.fcc as u32,
        _ => {}
    }
    if let Some(i) = parse_gpr(loc) {
        return m.cpu.reg(i);
    }
    if let Some(i) = parse_fpr(loc) {
        return m.cpu.fpr[i];
    }
    if let Some(spec) = loc.strip_prefix("word:") {
        return m.mem.peek_u32(sym_offset(m, spec));
    }
    if let Some(spec) = loc.strip_prefix("half:") {
        return m.mem.peek_u16(sym_offset(m, spec)) as u32;
    }
    if let Some(spec) = loc.strip_prefix("byte:") {
        return m.mem.peek_u8(sym_offset(m, spec)) as u32;
    }
    panic!("unknown location {loc:?}");
}

fn show(v: u32) -> String {
    format!("0x{v:08x} ({} / {})", v as i32, v)
}

/// Run `src` with `setup` and compare locations (see [`location`]) with
/// expected values. Negative expectations are compared as two's complement.
pub fn check_with(setup: &Setup, src: &str, expected: &[(&str, i64)]) -> Machine {
    let m = run_program(setup, src);
    let mut errors = String::new();
    for &(loc, want) in expected {
        let want = want as u32;
        let got = location(&m, loc);
        if got != want {
            let _ = writeln!(errors, "  {loc:>14}: expected {}, got {}", show(want), show(got));
        }
    }
    if !errors.is_empty() {
        panic!("wrong values after the run:\n{errors}--- source ---\n{src}");
    }
    m
}

/// [`check_with`] using the default setup.
pub fn check(src: &str, expected: &[(&str, i64)]) -> Machine {
    check_with(&Setup::default(), src, expected)
}

/// Run `src` and compare single-precision FP registers by value (bit-exact,
/// so -0.0 and 0.0 differ and NaN must be NaN).
pub fn check_f32(src: &str, expected: &[(&str, f32)]) -> Machine {
    let m = run(src);
    let mut errors = String::new();
    for &(name, want) in expected {
        let i = parse_fpr(name).unwrap_or_else(|| panic!("{name} is not an FP register"));
        let got = m.cpu.f32(i);
        if got.to_bits() != want.to_bits() && !(got.is_nan() && want.is_nan()) {
            let _ = writeln!(errors, "  {name}: expected {want:?}, got {got:?} (bits 0x{:08x})", got.to_bits());
        }
    }
    if !errors.is_empty() {
        panic!("wrong float values:\n{errors}--- source ---\n{src}");
    }
    m
}

/// Like [`check_f32`] for doubles held in even/odd register pairs.
pub fn check_f64(src: &str, expected: &[(&str, f64)]) -> Machine {
    let m = run(src);
    let mut errors = String::new();
    for &(name, want) in expected {
        let i = parse_fpr(name).unwrap_or_else(|| panic!("{name} is not an FP register"));
        let got = m.cpu.f64(i);
        if got.to_bits() != want.to_bits() && !(got.is_nan() && want.is_nan()) {
            let _ = writeln!(errors, "  {name}: expected {want:?}, got {got:?} (bits 0x{:016x})", got.to_bits());
        }
    }
    if !errors.is_empty() {
        panic!("wrong double values:\n{errors}--- source ---\n{src}");
    }
    m
}

/// Every non-zero byte of memory, by address. A page holding only zeros reads
/// the same as an unmapped one, so this is what a program can observe; which
/// pages are mapped (what self-modifying code may execute) is compared
/// separately with `Memory::page_bases` (step-back removes the pages a step
/// created unless they hold non-zero bytes again).
pub fn memory_image(m: &Machine) -> BTreeMap<u32, u8> {
    let mut image = BTreeMap::new();
    for base in m.mem.page_bases() {
        for off in 0..mips_core::memory::PAGE_SIZE as u32 {
            let addr = base.wrapping_add(off);
            let b = m.mem.peek_u8(addr);
            if b != 0 {
                image.insert(addr, b);
            }
        }
    }
    image
}

/// A line-by-line diff of two texts (longest common subsequence). Lines are
/// shown with Rust string escaping so trailing spaces and tabs are visible.
pub fn line_diff(expected: &str, actual: &str) -> String {
    let a: Vec<&str> = expected.split_inclusive('\n').collect();
    let b: Vec<&str> = actual.split_inclusive('\n').collect();
    let (n, k) = (a.len(), b.len());
    let mut lcs = vec![vec![0usize; k + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..k).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut out = String::from("  (- expected, + actual)\n");
    let (mut i, mut j) = (0, 0);
    while i < n || j < k {
        if i < n && j < k && a[i] == b[j] {
            let _ = writeln!(out, "    {:?}", a[i]);
            i += 1;
            j += 1;
        } else if j < k && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
            let _ = writeln!(out, "  + {:?}", b[j]);
            j += 1;
        } else {
            let _ = writeln!(out, "  - {:?}", a[i]);
            i += 1;
        }
    }
    out
}
