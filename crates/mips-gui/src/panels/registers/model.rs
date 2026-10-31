//! Pure logic behind the Registers panel: register descriptions (from
//! `mips_core::docs` with built-in fallbacks) and decoding of the CP0 Status
//! and Cause registers into named bit fields.

use mips_core::ExceptionCause;
use mips_core::cpu::cause;
use mips_core::docs::{self, RegisterDoc};
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, gpr_name};

/// What a register is used for, shown in tooltips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegRole {
    /// Conventional use in plain language.
    pub usage: String,
    /// Callee-saved across function calls (`None` when the idea does not apply).
    pub preserved: Option<bool>,
}

impl RegRole {
    fn new(usage: &str, preserved: Option<bool>) -> Self {
        Self { usage: usage.to_string(), preserved }
    }

    /// "Preserved across calls" / "Not preserved across calls" / "".
    pub fn preserved_text(&self) -> &'static str {
        match self.preserved {
            Some(true) => "Preserved across calls (callee-saved): a function must restore it before returning.",
            Some(false) => "Not preserved across calls (caller-saved): any function you call may change it.",
            None => "",
        }
    }
}

/// Lower-case alphanumeric tokens of a doc name such as `$fp ($s8)` → `["fp", "s8"]`.
fn name_tokens(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).map(|t| t.to_ascii_lowercase())
}

fn doc_for_gpr(list: &'static [RegisterDoc], i: usize) -> Option<&'static RegisterDoc> {
    let name = gpr_name(i);
    let alias = if i == 30 { Some("s8") } else { None };
    list.iter().find(|d| !d.usage.is_empty() && name_tokens(d.name).any(|t| t == name || Some(t.as_str()) == alias))
}

/// Built-in description of each GPR (used when the docs module has none).
fn gpr_fallback(i: usize) -> RegRole {
    let (usage, preserved): (&str, Option<bool>) = match i & 31 {
        0 => (
            "Constant zero: always reads 0 and ignores writes. Handy as a zero operand (move = addu $rd, $zero, $rs).",
            None,
        ),
        1 => (
            "Assembler temporary: reserved for pseudo-instruction expansions (li, la, blt, ...). Avoid using it yourself.",
            Some(false),
        ),
        2 => ("Function result (first word). Before a syscall it selects the service number.", Some(false)),
        3 => ("Function result (second word, e.g. the high half of a 64-bit result).", Some(false)),
        4 => ("Argument 1 to a function or syscall (e.g. the value or string address to print).", Some(false)),
        5 => ("Argument 2 to a function or syscall (e.g. a buffer length for read_string).", Some(false)),
        6 => ("Argument 3 to a function or syscall.", Some(false)),
        7 => ("Argument 4 to a function or syscall.", Some(false)),
        8..=15 | 24 | 25 => {
            ("Temporary: free for scratch values; any function you call may overwrite it.", Some(false))
        }
        16..=23 => (
            "Saved register: keeps its value across calls, so a function that uses it must save and restore it.",
            Some(true),
        ),
        26 | 27 => ("Reserved for the kernel: used by exception and interrupt handlers.", None),
        28 => (
            "Global pointer: points into the static data area (0x10008000) so globals can be reached with 16-bit offsets.",
            Some(true),
        ),
        29 => (
            "Stack pointer: address of the top of the stack. The stack grows toward lower addresses (subtract to push).",
            Some(true),
        ),
        30 => ("Frame pointer ($s8): marks the base of the current function's stack frame.", Some(true)),
        _ => ("Return address: jal stores the address to come back to; jr $ra returns from a function.", Some(true)),
    };
    RegRole::new(usage, preserved)
}

/// Description of general-purpose register `i`, from `docs::gpr_docs` when
/// available, otherwise built in.
pub fn gpr_role(i: usize) -> RegRole {
    let fallback = gpr_fallback(i);
    match doc_for_gpr(docs::gpr_docs(), i) {
        Some(d) => RegRole {
            usage: d.usage.to_string(),
            // $zero/$k0/$k1 have no meaningful convention: `None`.
            preserved: d.convention(),
        },
        None => fallback,
    }
}

/// The special registers shown below the GPRs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Pc,
    Hi,
    Lo,
}

impl Special {
    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Special::Pc => "pc",
            Special::Hi => "hi",
            Special::Lo => "lo",
        }
    }
}

/// Description of PC / HI / LO.
pub fn special_role(s: Special) -> RegRole {
    let key = s.name();
    if let Some(d) = docs::gpr_docs().iter().find(|d| !d.usage.is_empty() && name_tokens(d.name).any(|t| t == key)) {
        return RegRole::new(d.usage, None);
    }
    RegRole::new(
        match s {
            Special::Pc => "Program counter: address of the next instruction to execute.",
            Special::Hi => {
                "HI: high 32 bits of a mult/multu product, or the remainder after div/divu. Read it with mfhi."
            }
            Special::Lo => {
                "LO: low 32 bits of a mult/multu product, or the quotient after div/divu. Read it with mflo."
            }
        },
        None,
    )
}

/// Every FPU register number named by a doc entry: `$f12` → {12},
/// `$f4-$f11` / `$f4..$f11` → 4..=11, `$f12, $f14` → {12, 14}.
pub fn fpr_numbers_in(name: &str) -> Vec<usize> {
    let lower = name.to_ascii_lowercase();
    let mut nums: Vec<(usize, usize)> = Vec::new(); // (number, byte position after it)
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'f' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                if let Ok(n) = lower[start..end].parse::<usize>()
                    && n < 32
                {
                    nums.push((n, end));
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k < nums.len() {
        let (n, end) = nums[k];
        if let Some(&(m, _)) = nums.get(k + 1) {
            let between = &lower[end..];
            let sep = between.trim_start_matches(|c: char| c.is_whitespace());
            if (sep.starts_with('-') || sep.starts_with("..") || sep.starts_with('\u{2013}')) && m >= n {
                out.extend(n..=m);
                k += 2;
                continue;
            }
        }
        out.push(n);
        k += 1;
    }
    out
}

fn fpr_fallback(i: usize) -> RegRole {
    let usage = match i & 31 {
        0..=3 => {
            "Function results: a float result goes in $f0, a double in $f0/$f1. read_float/read_double syscalls put the value here."
        }
        4..=11 | 16..=19 => "Temporary: free for scratch values; any function you call may overwrite it.",
        12..=15 => {
            "Function arguments: $f12 (and $f12/$f13 for a double) is also what print_float / print_double print."
        }
        _ => "Saved register: a function that uses it must save and restore it.",
    };
    let preserved = (i & 31) >= 20;
    RegRole::new(usage, Some(preserved))
}

/// Description of FPU register `$f{i}`.
pub fn fpr_role(i: usize) -> RegRole {
    let fallback = fpr_fallback(i);
    match docs::fpr_docs().iter().find(|d| !d.usage.is_empty() && fpr_numbers_in(d.name).contains(&(i & 31))) {
        Some(d) => RegRole { usage: d.usage.to_string(), preserved: d.convention() },
        None => fallback,
    }
}

/// Description of FPU condition flag `cc` (0..=7), from the `FCC<cc>` entry
/// of `docs::fpr_docs` when available.
pub fn fcc_role(cc: usize) -> RegRole {
    let name = format!("fcc{cc}");
    if let Some(d) = docs::fpr_docs().iter().find(|d| !d.usage.is_empty() && name_tokens(d.name).any(|t| t == name)) {
        return RegRole::new(d.usage, None);
    }
    RegRole::new(
        "Floating-point condition flag: set or cleared by the comparisons c.eq / c.lt / c.le, \
         tested by bc1t / bc1f and movt / movf.",
        None,
    )
}

/// Where the Reference describes coprocessor-0 register `n`: its own page
/// when the docs cover it (e.g. `$12 (Status)`), otherwise the topic on exceptions.
pub fn cp0_reference(n: usize) -> crate::panels::RefTarget {
    match docs::cp0_doc(n) {
        Some(d) => crate::panels::RefTarget::Register(d.name.to_string()),
        None => crate::panels::RefTarget::Topic("exceptions-and-interrupts".to_string()),
    }
}

/// Description of coprocessor-0 register `n`.
pub fn cp0_role(n: usize) -> RegRole {
    if let Some(d) = docs::cp0_docs().iter().find(|d| d.number as usize == n && !d.usage.is_empty()) {
        return RegRole::new(d.usage, None);
    }
    RegRole::new(
        match n {
            CP0_BADVADDR => {
                "Bad virtual address: the memory address that caused the most recent address error (AdEL / AdES)."
            }
            CP0_STATUS => {
                "Status: interrupt mask (IM7..IM0), user mode (UM), exception level (EXL) and interrupt enable (IE)."
            }
            CP0_CAUSE => {
                "Cause: why the last exception happened (ExcCode), which interrupts are pending (IP7..IP0) and whether it hit a branch delay slot (BD)."
            }
            CP0_EPC => {
                "Exception program counter: address of the instruction that caused the exception. eret jumps back here (handlers usually add 4 to skip the faulting instruction)."
            }
            _ => "Coprocessor 0 register (not modelled by the simulator; reads as 0).",
        },
        None,
    )
}

/// One named field of a CP0 register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitField {
    /// Short name, e.g. `IE`, `IM3`, `ExcCode`.
    pub name: String,
    /// Highest bit of the field.
    pub hi: u8,
    /// Lowest bit of the field.
    pub lo: u8,
    /// Field value (shifted down).
    pub value: u32,
    /// Plain-language meaning of the current value.
    pub meaning: String,
}

impl BitField {
    /// Mask of the field within the register.
    #[cfg(test)]
    pub fn mask(&self) -> u32 {
        let width = (self.hi - self.lo + 1) as u32;
        let ones = if width >= 32 { u32::MAX } else { (1u32 << width) - 1 };
        ones << self.lo
    }

    /// `bit 4` or `bits 6..2`.
    pub fn bits_text(&self) -> String {
        if self.hi == self.lo { format!("bit {}", self.lo) } else { format!("bits {}..{}", self.hi, self.lo) }
    }

    /// Whether this is a single-bit flag (and can be toggled).
    #[cfg(test)]
    pub fn is_flag(&self) -> bool {
        self.hi == self.lo
    }
}

fn bit(v: u32, n: u8) -> u32 {
    (v >> n) & 1
}

fn flag(name: impl Into<String>, v: u32, n: u8, on: &str, off: &str) -> BitField {
    let value = bit(v, n);
    BitField { name: name.into(), hi: n, lo: n, value, meaning: (if value == 1 { on } else { off }).to_string() }
}

/// What interrupt line `n` (IP*n* / IM*n*) is wired to in this simulator.
pub fn interrupt_line_name(n: u8) -> &'static str {
    match n {
        0 => "keyboard (MMIO receiver)",
        1 => "display (MMIO transmitter)",
        _ => "hardware line",
    }
}

/// Decode CP0 Status into IM7..IM0, UM, EXL, IE (in register order, high bits first).
pub fn decode_status(v: u32) -> Vec<BitField> {
    let mut out = Vec::with_capacity(11);
    for n in (0..8u8).rev() {
        let line = interrupt_line_name(n);
        out.push(flag(
            format!("IM{n}"),
            v,
            8 + n,
            &format!("Interrupt line {n} ({line}) is unmasked: it may interrupt."),
            &format!("Interrupt line {n} ({line}) is masked: it is ignored."),
        ));
    }
    out.push(flag("UM", v, 4, "User mode (the simulator does not enforce privilege).", "Kernel mode."));
    out.push(flag(
        "EXL",
        v,
        1,
        "Exception level: an exception is being handled, so further interrupts are blocked. eret clears it.",
        "Normal level: not currently handling an exception.",
    ));
    out.push(flag(
        "IE",
        v,
        0,
        "Interrupts enabled (they are taken when EXL = 0 and the line's IM bit is 1).",
        "Interrupts disabled.",
    ));
    out
}

/// Name and description of an ExcCode value, e.g. `"Ov"`, `"arithmetic overflow"`.
pub fn exc_code_text(code: u32) -> (String, String) {
    match ExceptionCause::from_code(code) {
        Some(c) => (c.mnemonic().to_string(), c.description().to_string()),
        None => ("?".to_string(), format!("reserved / unknown exception code {code}")),
    }
}

/// Decode CP0 Cause into BD, IP7..IP0 and ExcCode (in register order, high bits first).
pub fn decode_cause(v: u32) -> Vec<BitField> {
    let mut out = Vec::with_capacity(10);
    out.push(flag(
        "BD",
        v,
        31,
        "The exception happened in a branch delay slot: EPC points at the branch before it.",
        "Not in a branch delay slot: EPC points at the instruction that caused the exception.",
    ));
    for n in (0..8u8).rev() {
        let line = interrupt_line_name(n);
        out.push(flag(
            format!("IP{n}"),
            v,
            8 + n,
            &format!("Interrupt pending on line {n} ({line})."),
            &format!("No interrupt pending on line {n} ({line})."),
        ));
    }
    let code = (v & cause::EXC_CODE_MASK) >> cause::EXC_CODE_SHIFT;
    let (mnemonic, description) = exc_code_text(code);
    out.push(BitField {
        name: "ExcCode".to_string(),
        hi: 6,
        lo: 2,
        value: code,
        meaning: format!("{code} = {mnemonic}: {description}"),
    });
    out
}

/// Short list of the interrupt lines whose bit is set in bits 15..8 of `v`,
/// e.g. `"0, 1"` or `"none"`.
pub fn line_list(v: u32) -> String {
    let lines: Vec<String> = (0..8).filter(|n| v & (1 << (8 + n)) != 0).map(|n| n.to_string()).collect();
    if lines.is_empty() { "none".to_string() } else { lines.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::cpu::status;

    #[test]
    fn gpr_roles_are_never_empty() {
        for i in 0..32 {
            let r = gpr_role(i);
            assert!(!r.usage.is_empty(), "register {i}");
        }
        assert_eq!(gpr_role(29).preserved, Some(true));
        assert_eq!(gpr_role(8).preserved, Some(false));
        assert_eq!(gpr_role(0).preserved, None);
        assert!(gpr_role(16).preserved_text().contains("callee-saved"));
        for s in [Special::Pc, Special::Hi, Special::Lo] {
            assert!(!special_role(s).usage.is_empty());
        }
    }

    #[test]
    fn fpr_and_cp0_roles_are_never_empty() {
        for i in 0..32 {
            assert!(!fpr_role(i).usage.is_empty());
        }
        for n in [CP0_BADVADDR, CP0_STATUS, CP0_CAUSE, CP0_EPC, 3] {
            assert!(!cp0_role(n).usage.is_empty());
        }
    }

    /// The tooltips show the real reference text, matched by register name.
    #[test]
    fn roles_use_the_register_docs() {
        for i in 0..32 {
            assert_eq!(gpr_role(i).usage, docs::gpr_doc(i).usage, "GPR {i}");
            assert_eq!(fpr_role(i).usage, docs::fpr_doc(i).usage, "$f{i}");
            assert_eq!(fpr_role(i).preserved, Some(docs::fpr_doc(i).preserved), "$f{i}");
        }
        // Conventions: callee-saved $s0, caller-saved $t0, no convention for $zero.
        assert_eq!(gpr_role(16).preserved, Some(docs::gpr_doc(16).preserved));
        assert_eq!(gpr_role(8).preserved, Some(docs::gpr_doc(8).preserved));
        assert_eq!(gpr_role(0).preserved, None);
        for outside in [0, 26, 27] {
            assert_eq!(gpr_role(outside).preserved, None, "${outside} is outside the calling convention");
            assert_eq!(gpr_role(outside).preserved_text(), "");
        }
        for s in [Special::Pc, Special::Hi, Special::Lo] {
            let doc = docs::gpr_docs().iter().find(|d| d.name == s.name()).expect("documented");
            assert_eq!(special_role(s).usage, doc.usage, "{}", s.name());
        }
        for n in CP0_VISIBLE_FOR_TESTS {
            assert_eq!(cp0_role(n).usage, docs::cp0_doc(n).expect("documented").usage, "CP0 {n}");
            assert_eq!(cp0_reference(n), crate::panels::RefTarget::Register(docs::cp0_doc(n).unwrap().name.into()));
        }
        for cc in 0..8 {
            let doc = docs::fpr_docs().iter().find(|d| d.name == format!("FCC{cc}")).expect("documented");
            assert_eq!(fcc_role(cc).usage, doc.usage, "FCC{cc}");
        }
    }

    /// Registers the docs do not describe still get a description.
    #[test]
    fn roles_fall_back_gracefully() {
        assert!(cp0_role(3).usage.contains("not modelled"));
        assert_eq!(cp0_reference(3), crate::panels::RefTarget::Topic("exceptions-and-interrupts".into()));
        assert!(fcc_role(9).usage.contains("condition flag"));
        // Name matching against other doc lists: aliases, and empty usage ignored.
        const DOCS: &[RegisterDoc] = &[
            RegisterDoc { name: "$t0", number: 8, usage: "", preserved: false },
            RegisterDoc { name: "$fp ($s8)", number: 30, usage: "frame", preserved: true },
        ];
        assert!(doc_for_gpr(DOCS, 8).is_none(), "an empty usage is not a description");
        assert_eq!(doc_for_gpr(DOCS, 30).map(|d| d.usage), Some("frame"));
        assert!(doc_for_gpr(&[], 30).is_none());
        assert!(!gpr_fallback(8).usage.is_empty());
    }

    const CP0_VISIBLE_FOR_TESTS: [usize; 4] = [CP0_BADVADDR, CP0_STATUS, CP0_CAUSE, CP0_EPC];

    #[test]
    fn doc_name_matching() {
        let tokens: Vec<String> = name_tokens("$fp ($s8)").collect();
        assert_eq!(tokens, ["fp", "s8"]);
        assert_eq!(fpr_numbers_in("$f12"), vec![12]);
        assert_eq!(fpr_numbers_in("$f4-$f11"), (4..=11).collect::<Vec<_>>());
        assert_eq!(fpr_numbers_in("$f4 .. $f6"), vec![4, 5, 6]);
        assert_eq!(fpr_numbers_in("$f12, $f14"), vec![12, 14]);
        assert_eq!(fpr_numbers_in("$f0 - $f3 (results)"), vec![0, 1, 2, 3]);
        assert!(fpr_numbers_in("condition flags").is_empty());
        assert!(fpr_numbers_in("$f40").is_empty());
    }

    #[test]
    fn decodes_status_reset_value() {
        let f = decode_status(status::RESET); // 0x0000ff11
        assert_eq!(f.len(), 11);
        let names: Vec<&str> = f.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["IM7", "IM6", "IM5", "IM4", "IM3", "IM2", "IM1", "IM0", "UM", "EXL", "IE"]);
        assert!(f[..8].iter().all(|b| b.value == 1));
        let get = |n: &str| f.iter().find(|b| b.name == n).unwrap();
        assert_eq!(get("UM").value, 1);
        assert_eq!(get("EXL").value, 0);
        assert_eq!(get("IE").value, 1);
        assert_eq!(get("IE").mask(), 1);
        assert_eq!(get("IM0").mask(), 1 << 8);
        assert_eq!(get("IM7").mask(), 1 << 15);
        assert!(get("EXL").meaning.contains("Normal"));
        assert!(get("IM0").meaning.contains("keyboard"));
    }

    #[test]
    fn decodes_status_bits_individually() {
        let f = decode_status(status::EXL | (1 << 11));
        let get = |n: &str| f.iter().find(|b| b.name == n).unwrap().value;
        assert_eq!(get("EXL"), 1);
        assert_eq!(get("IE"), 0);
        assert_eq!(get("UM"), 0);
        assert_eq!(get("IM3"), 1);
        assert_eq!(get("IM2"), 0);
    }

    #[test]
    fn decodes_cause() {
        let v = cause::BD | cause::IP_KEYBOARD | (12 << cause::EXC_CODE_SHIFT);
        let f = decode_cause(v);
        assert_eq!(f.len(), 10);
        assert_eq!(f[0].name, "BD");
        assert_eq!(f[0].value, 1);
        let get = |n: &str| f.iter().find(|b| b.name == n).unwrap();
        assert_eq!(get("IP0").value, 1);
        assert_eq!(get("IP1").value, 0);
        let exc = get("ExcCode");
        assert_eq!((exc.hi, exc.lo, exc.value), (6, 2, 12));
        assert_eq!(exc.mask(), cause::EXC_CODE_MASK);
        assert!(exc.meaning.contains("Ov"));
        assert!(exc.meaning.contains("overflow"));
        assert!(!exc.is_flag());
        assert_eq!(exc.bits_text(), "bits 6..2");
        assert_eq!(f[0].bits_text(), "bit 31");
    }

    #[test]
    fn unknown_exc_code_is_described() {
        let f = decode_cause(3 << cause::EXC_CODE_SHIFT);
        let exc = f.last().unwrap();
        assert_eq!(exc.value, 3);
        assert!(exc.meaning.contains("unknown"));
        assert_eq!(exc_code_text(4).0, "AdEL");
    }

    #[test]
    fn lists_lines() {
        assert_eq!(line_list(0), "none");
        assert_eq!(line_list(0x0300), "0, 1");
        assert_eq!(line_list(0xff00), "0, 1, 2, 3, 4, 5, 6, 7");
    }
}
