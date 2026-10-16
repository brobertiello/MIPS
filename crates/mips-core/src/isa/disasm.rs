//! Disassembly of decoded instructions into readable assembly text.

use super::registers::{fpr_name, gpr_display};
use super::{ImmKind, Instr, Op, Syntax};

/// Options controlling disassembly output.
#[derive(Clone, Copy)]
pub struct DisasmOptions<'a> {
    /// `$t0` (true) or `$8` (false).
    pub reg_names: bool,
    /// Show every immediate in hexadecimal.
    pub hex_imm: bool,
    /// Resolve branch/jump target addresses to labels.
    pub symbols: Option<&'a dyn Fn(u32) -> Option<String>>,
}

impl Default for DisasmOptions<'_> {
    fn default() -> Self {
        Self { reg_names: true, hex_imm: false, symbols: None }
    }
}

/// Disassemble `instr`, located at address `pc`, into assembly text such as
/// `addi $t0, $zero, 5`. The all-zero word is shown as `nop`.
pub fn disassemble(instr: &Instr, pc: u32, opts: &DisasmOptions) -> String {
    if instr.word == 0 {
        return "nop".to_string();
    }
    let mn = instr.op.mnemonic();
    let g = |i: usize| gpr_display(i, opts.reg_names);
    let f = |i: usize| format!("${}", fpr_name(i));
    let signed = |v: i32| {
        if opts.hex_imm {
            if v < 0 { format!("-0x{:x}", v.unsigned_abs()) } else { format!("0x{v:x}") }
        } else {
            v.to_string()
        }
    };
    let unsigned = |v: u32| {
        if opts.hex_imm || v > 9 { format!("0x{v:04x}") } else { v.to_string() }
    };
    let imm = || match instr.op.info().imm {
        ImmKind::Unsigned => unsigned(instr.zimm()),
        _ => signed(instr.simm()),
    };
    let target = |addr: u32| {
        opts.symbols.and_then(|s| s(addr)).unwrap_or_else(|| format!("0x{addr:08x}"))
    };

    match instr.op.syntax() {
        Syntax::None => mn.to_string(),
        Syntax::Code => {
            if instr.code() != 0 {
                format!("{mn} {}", instr.code())
            } else {
                mn.to_string()
            }
        }
        Syntax::RdRsRt => format!("{mn} {}, {}, {}", g(instr.rd()), g(instr.rs()), g(instr.rt())),
        Syntax::RdRtRs => format!("{mn} {}, {}, {}", g(instr.rd()), g(instr.rt()), g(instr.rs())),
        Syntax::RdRtSa => format!("{mn} {}, {}, {}", g(instr.rd()), g(instr.rt()), instr.sa()),
        Syntax::RsRt => format!("{mn} {}, {}", g(instr.rs()), g(instr.rt())),
        Syntax::Rs => format!("{mn} {}", g(instr.rs())),
        Syntax::Rd => format!("{mn} {}", g(instr.rd())),
        Syntax::RdRs => {
            if instr.op == Op::Jalr && instr.rd() == super::registers::RA {
                format!("{mn} {}", g(instr.rs()))
            } else {
                format!("{mn} {}, {}", g(instr.rd()), g(instr.rs()))
            }
        }
        Syntax::RdRt => format!("{mn} {}, {}", g(instr.rd()), g(instr.rt())),
        Syntax::RdRsCc => format!("{mn} {}, {}, {}", g(instr.rd()), g(instr.rs()), instr.cc_hi()),
        Syntax::RtRsImm => format!("{mn} {}, {}, {}", g(instr.rt()), g(instr.rs()), imm()),
        Syntax::RtImm => format!("{mn} {}, {}", g(instr.rt()), unsigned(instr.zimm())),
        Syntax::RsImm => format!("{mn} {}, {}", g(instr.rs()), signed(instr.simm())),
        Syntax::RtMem => format!("{mn} {}, {}({})", g(instr.rt()), signed(instr.simm()), g(instr.rs())),
        Syntax::RsRtLabel => format!(
            "{mn} {}, {}, {}",
            g(instr.rs()),
            g(instr.rt()),
            target(instr.branch_target(pc))
        ),
        Syntax::RsLabel => format!("{mn} {}, {}", g(instr.rs()), target(instr.branch_target(pc))),
        Syntax::Label => format!("{mn} {}", target(instr.jump_target(pc))),
        Syntax::RtRsPosSize => format!(
            "{mn} {}, {}, {}, {}",
            g(instr.rt()),
            g(instr.rs()),
            instr.pos(),
            instr.size()
        ),
        Syntax::RtCp0 => format!("{mn} {}, ${}", g(instr.rt()), instr.rd()),
        Syntax::RtFs => format!("{mn} {}, {}", g(instr.rt()), f(instr.fs())),
        Syntax::FtMem => format!("{mn} {}, {}({})", f(instr.ft()), signed(instr.simm()), g(instr.rs())),
        Syntax::CcLabel => {
            let t = target(instr.branch_target(pc));
            if instr.cc_hi() == 0 { format!("{mn} {t}") } else { format!("{mn} {}, {t}", instr.cc_hi()) }
        }
        Syntax::FdFsFt => format!("{mn} {}, {}, {}", f(instr.fd()), f(instr.fs()), f(instr.ft())),
        Syntax::FdFs => format!("{mn} {}, {}", f(instr.fd()), f(instr.fs())),
        Syntax::FdFsCc => format!("{mn} {}, {}, {}", f(instr.fd()), f(instr.fs()), instr.cc_hi()),
        Syntax::FdFsRt => format!("{mn} {}, {}, {}", f(instr.fd()), f(instr.fs()), g(instr.rt())),
        Syntax::CcFsFt => {
            if instr.cc_lo() == 0 {
                format!("{mn} {}, {}", f(instr.fs()), f(instr.ft()))
            } else {
                format!("{mn} {}, {}, {}", instr.cc_lo(), f(instr.fs()), f(instr.ft()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::decode;

    fn dis(word: u32) -> String {
        disassemble(&decode(word).unwrap(), 0x0040_0000, &DisasmOptions::default())
    }

    #[test]
    fn basic_forms() {
        assert_eq!(dis(0x012A_4020), "add $t0, $t1, $t2");
        assert_eq!(dis(0x2008_0005), "addi $t0, $zero, 5");
        assert_eq!(dis(0x8FA8_0004), "lw $t0, 4($sp)");
        assert_eq!(dis(0x0000_000C), "syscall");
        assert_eq!(dis(0x0000_0000), "nop");
        assert_eq!(dis(0x4602_0800), "add.s $f0, $f1, $f2");
        assert_eq!(dis(0x1000_FFFF), "beq $zero, $zero, 0x00400000");
    }
}
