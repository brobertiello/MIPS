//! End-of-run reports: the register dump (`--regs`) and statistics (`--stats`).

use mips_core::CpuState;
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, gpr_name};
use mips_core::syscalls::{java_double_string, java_float_string};
use mips_core::trace::Stats;
use std::fmt::Write as _;
use std::time::Duration;

/// All general-purpose registers (hex and signed decimal), PC/HI/LO, the
/// coprocessor 0 registers, and every non-zero FP register.
pub fn registers(cpu: &CpuState) -> String {
    let mut out = String::from("Registers:\n");
    for row in 0..16 {
        let cell = |i: usize| {
            let v = cpu.gpr[i];
            format!("{:>6} = 0x{v:08x} {:>11}", format!("${}", gpr_name(i)), v as i32)
        };
        let _ = writeln!(out, "  {}    {}", cell(row), cell(row + 16));
    }
    let _ = writeln!(
        out,
        "  {:>6} = 0x{:08x}    {:>6} = 0x{:08x}    {:>6} = 0x{:08x}",
        "pc", cpu.pc, "hi", cpu.hi, "lo", cpu.lo
    );
    let _ = writeln!(
        out,
        "  Status = 0x{:08x}    Cause = 0x{:08x}    EPC = 0x{:08x}    BadVAddr = 0x{:08x}",
        cpu.cp0[CP0_STATUS], cpu.cp0[CP0_CAUSE], cpu.cp0[CP0_EPC], cpu.cp0[CP0_BADVADDR]
    );

    if cpu.fpr.iter().all(|&w| w == 0) && cpu.fcc == 0 {
        let _ = writeln!(out, "Floating point: all registers and condition flags are 0");
        return out;
    }
    let _ = writeln!(out, "Floating point (registers not listed are 0):");
    for i in 0..32 {
        // An even register also heads a double-precision pair with the next one.
        let pair_used = i % 2 == 0 && (cpu.fpr[i] | cpu.fpr[i + 1]) != 0;
        if cpu.fpr[i] == 0 && !pair_used {
            continue;
        }
        // Java notation, as print_float/print_double and MARS show values (1.0E20).
        let mut line =
            format!("  {:>5} = 0x{:08x}  float {}", format!("$f{i}"), cpu.fpr[i], java_float_string(cpu.f32(i)));
        if pair_used {
            let _ = write!(line, "   double ($f{i}/$f{}) {}", i + 1, java_double_string(cpu.f64(i)));
        }
        let _ = writeln!(out, "{line}");
    }
    let flags: Vec<String> = (0..8).filter(|&c| cpu.fcc(c)).map(|c| c.to_string()).collect();
    let _ = writeln!(
        out,
        "  condition flags set: {}",
        if flags.is_empty() { "none".to_string() } else { flags.join(", ") }
    );
    out
}

/// Instruction-mix statistics and the simulation speed.
pub fn statistics(stats: &Stats, elapsed: Duration) -> String {
    let mut out = String::from("Statistics:\n");
    let pct = |n: u64| if stats.instructions == 0 { 0.0 } else { 100.0 * n as f64 / stats.instructions as f64 };
    let _ = writeln!(out, "  instructions executed  {:>12}", stats.instructions);
    for (name, n) in [
        ("ALU", stats.alu),
        ("loads", stats.loads),
        ("stores", stats.stores),
        ("branches", stats.branches),
        ("jumps", stats.jumps),
        ("syscalls", stats.syscalls),
        ("floating point", stats.fp),
    ] {
        let _ = writeln!(out, "  {name:<22} {n:>12}  ({:.1}%)", pct(n));
    }
    let _ = writeln!(out, "  branches taken         {:>12}", stats.branches_taken);
    let _ = writeln!(out, "  exceptions             {:>12}", stats.exceptions);
    let _ = writeln!(out, "  interrupts             {:>12}", stats.interrupts);
    let secs = elapsed.as_secs_f64();
    let rate = if secs > 0.0 {
        format!("{:.1} million instructions/s", stats.instructions as f64 / secs / 1e6)
    } else {
        "-".into()
    };
    let _ = writeln!(out, "  time                   {secs:>12.3} s  ({rate})");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_dump_lists_every_register() {
        let mut cpu = CpuState::reset(0x0040_0000);
        cpu.gpr[8] = 42;
        cpu.gpr[9] = -5i32 as u32;
        let text = registers(&cpu);
        assert!(text.contains("$t0 = 0x0000002a          42"), "{text}");
        assert!(text.contains("$t1 = 0xfffffffb          -5"), "{text}");
        assert!(text.contains("$sp = 0x7fffeffc"), "{text}");
        assert!(text.contains("pc = 0x00400000"), "{text}");
        assert!(text.contains("Status = 0x0000ff11"), "{text}");
        assert!(text.contains("all registers and condition flags are 0"), "{text}");
        for name in ["$zero", "$at", "$ra", "$gp", "$k1"] {
            assert!(text.contains(name), "{name} missing:\n{text}");
        }
    }

    #[test]
    fn register_dump_shows_floating_point_values() {
        let mut cpu = CpuState::reset(0x0040_0000);
        cpu.set_f32(1, 2.5);
        cpu.set_f64(12, -0.75);
        cpu.set_fcc(3, true);
        let text = registers(&cpu);
        assert!(text.contains("$f1 = 0x40200000  float 2.5"), "{text}");
        assert!(text.contains("double ($f12/$f13) -0.75"), "{text}");
        assert!(text.contains("condition flags set: 3"), "{text}");
        assert!(!text.contains("$f2 ="), "zero registers are left out:\n{text}");
    }

    #[test]
    fn floating_point_values_use_java_notation() {
        // As print_float / print_double (and MARS) show them, not Rust's 1e20.
        let mut cpu = CpuState::reset(0x0040_0000);
        cpu.set_f32(2, 1.0e20);
        cpu.set_f32(12, 1.0e-5);
        cpu.set_f64(4, 1.0e-7);
        cpu.set_f32(7, f32::NAN);
        let text = registers(&cpu);
        assert!(text.contains("$f2 = 0x60ad78ec  float 1.0E20"), "{text}");
        assert!(text.contains("float 1.0E-5"), "{text}");
        assert!(text.contains("double ($f4/$f5) 1.0E-7"), "{text}");
        assert!(text.contains("$f7 = 0x7fc00000  float NaN"), "{text}");
        assert!(!text.contains("e20") && !text.contains("e-7"), "{text}");
    }

    #[test]
    fn statistics_report_counts_and_rates() {
        let stats =
            Stats { instructions: 200, alu: 50, loads: 20, branches: 10, branches_taken: 4, ..Stats::default() };
        let text = statistics(&stats, Duration::from_millis(2));
        assert!(text.contains("instructions executed           200"), "{text}");
        assert!(text.contains("ALU                              50  (25.0%)"), "{text}");
        assert!(text.contains("branches taken                    4"), "{text}");
        assert!(text.contains("0.1 million instructions/s"), "{text}");
        assert!(statistics(&Stats::default(), Duration::ZERO).contains("(-)"));
    }
}
