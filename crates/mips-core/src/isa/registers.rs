//! Register names, numbers and parsing.

/// Conventional names of the 32 general-purpose registers (without `$`).
pub const GPR_NAMES: [&str; 32] = [
    "zero", "at", "v0", "v1", "a0", "a1", "a2", "a3", //
    "t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", //
    "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", //
    "t8", "t9", "k0", "k1", "gp", "sp", "fp", "ra",
];

pub const ZERO: usize = 0;
pub const AT: usize = 1;
pub const V0: usize = 2;
pub const V1: usize = 3;
pub const A0: usize = 4;
pub const A1: usize = 5;
pub const A2: usize = 6;
pub const A3: usize = 7;
pub const K0: usize = 26;
pub const K1: usize = 27;
pub const GP: usize = 28;
pub const SP: usize = 29;
pub const FP: usize = 30;
pub const RA: usize = 31;

/// Coprocessor 0 registers implemented by the simulator (MARS-compatible).
pub const CP0_BADVADDR: usize = 8;
pub const CP0_STATUS: usize = 12;
pub const CP0_CAUSE: usize = 13;
pub const CP0_EPC: usize = 14;
/// The CP0 registers shown in the GUI, in display order.
pub const CP0_VISIBLE: [usize; 4] = [CP0_BADVADDR, CP0_STATUS, CP0_CAUSE, CP0_EPC];

/// Name of a general-purpose register (without `$`), e.g. `t0`.
pub fn gpr_name(i: usize) -> &'static str {
    GPR_NAMES[i & 31]
}

/// Name of a floating-point register (without `$`), e.g. `f12`.
pub fn fpr_name(i: usize) -> &'static str {
    const NAMES: [&str; 32] = [
        "f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13", "f14", "f15",
        "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24", "f25", "f26", "f27", "f28", "f29",
        "f30", "f31",
    ];
    NAMES[i & 31]
}

/// Name of a coprocessor-0 register, or `""` if the simulator does not model it.
pub fn cp0_name(i: usize) -> &'static str {
    match i {
        CP0_BADVADDR => "BadVAddr",
        CP0_STATUS => "Status",
        CP0_CAUSE => "Cause",
        CP0_EPC => "EPC",
        _ => "",
    }
}

/// Format a GPR for display: `$t0` when `names` is true, otherwise `$8`.
pub fn gpr_display(i: usize, names: bool) -> String {
    if names {
        format!("${}", gpr_name(i))
    } else {
        format!("${}", i & 31)
    }
}

/// Parse a general-purpose register: `$t0`, `$8`, `$zero`, `$s8` (alias of
/// `$fp`). The leading `$` is required. Case-insensitive.
pub fn parse_gpr(s: &str) -> Option<usize> {
    let body = s.strip_prefix('$')?;
    if body.is_empty() {
        return None;
    }
    if body.bytes().all(|b| b.is_ascii_digit()) {
        let n: usize = body.parse().ok()?;
        return (n < 32).then_some(n);
    }
    let lower = body.to_ascii_lowercase();
    if lower == "s8" {
        return Some(FP);
    }
    GPR_NAMES.iter().position(|&n| n == lower)
}

/// Parse a floating-point register `$f0`..`$f31` (case-insensitive).
pub fn parse_fpr(s: &str) -> Option<usize> {
    let body = s.strip_prefix('$')?;
    let digits = body.strip_prefix('f').or_else(|| body.strip_prefix('F'))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: usize = digits.parse().ok()?;
    (n < 32).then_some(n)
}

/// Parse a coprocessor-0 register operand: `$12` (number form, as in MARS).
pub fn parse_cp0(s: &str) -> Option<usize> {
    let body = s.strip_prefix('$')?;
    if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
        let n: usize = body.parse().ok()?;
        return (n < 32).then_some(n);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_registers() {
        assert_eq!(parse_gpr("$t0"), Some(8));
        assert_eq!(parse_gpr("$8"), Some(8));
        assert_eq!(parse_gpr("$ZERO"), Some(0));
        assert_eq!(parse_gpr("$s8"), Some(30));
        assert_eq!(parse_gpr("$32"), None);
        assert_eq!(parse_gpr("t0"), None);
        assert_eq!(parse_fpr("$f12"), Some(12));
        assert_eq!(parse_fpr("$f32"), None);
        assert_eq!(parse_cp0("$12"), Some(12));
    }
}
