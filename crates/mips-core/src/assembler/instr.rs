//! Instructions: matching operands against the forms of real instructions,
//! their alternate forms, and pseudo-instructions, and expanding each into
//! the real instruction words it stands for (DESIGN.md §5.3 and §5.5).
//!
//! The same expansion code runs in both passes. In pass 1 label values are
//! unknown ([`Val::known`] is false); every size decision depends only on
//! whether an operand mentions a label ([`Val::label`]) and on label-free
//! constant values, so both passes always choose the same expansion.

use super::expr::Expr;
use super::operands::{K, Opnd};
use super::{AsmError, is_mnemonic};
use crate::isa::{EVEN_FD, EVEN_FS, EVEN_FT, Fields, ImmKind, Op, Syntax};
use crate::layout::Segment;

const ZERO: u32 = 0;
const AT: u32 = 1;
const RA: u32 = 31;

/// An evaluated operand value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Val {
    pub v: i64,
    /// The expression mentions a label (forces the long expansion).
    pub label: bool,
    /// The value is known (always in pass 2; only for label-free values in pass 1).
    pub known: bool,
}

impl Val {
    /// A label-free constant.
    pub fn constant(v: i64) -> Val {
        Val { v, label: false, known: true }
    }

    fn offset(self, k: i64) -> Val {
        Val { v: self.v.wrapping_add(k), ..self }
    }

    /// Fits a sign-extended 16-bit field and mentions no label.
    fn short_signed(self) -> bool {
        !self.label && fits_s16(self.v)
    }

    /// Fits a zero-extended 16-bit field and mentions no label.
    fn short_unsigned(self) -> bool {
        !self.label && fits_u16(self.v)
    }
}

fn fits_s16(v: i64) -> bool {
    (-32768..=32767).contains(&v)
}

fn fits_u16(v: i64) -> bool {
    (0..=65535).contains(&v)
}

/// One generated instruction word, possibly still needing its address.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Gen {
    /// Fully determined word.
    Word(Op, Fields),
    /// PC-relative branch to an absolute target address.
    Branch { op: Op, fields: Fields, target: Val, text: String, col: u32 },
    /// `j` / `jal` to an absolute target address.
    Jump { op: Op, target: Val, text: String, col: u32 },
}

impl Gen {
    /// Encode at address `pc` (pass 2), checking branch/jump ranges.
    pub fn encode(&self, pc: u32) -> Result<u32, AsmError> {
        match self {
            Gen::Word(op, f) => Ok(crate::isa::encode(*op, f)),
            Gen::Branch { op, fields, target, text, col } => {
                let t = target_addr(*target, text, *col, "branch")?;
                let disp = (t as i64 - (pc as i64 + 4)) / 4;
                // A label must name code; a numeric address that can be
                // encoded is taken as written (it may come from a disassembly).
                if target.label || !fits_s16(disp) {
                    not_code_target(t, text, *col, "branch")?;
                }
                if !fits_s16(disp) {
                    return Err(AsmError::new(
                        format!(
                            "branch target {} is too far away ({disp} instructions; a branch can reach -32768 to \
                             32767 instructions) - use 'j' for long jumps",
                            describe_target(text, t)
                        ),
                        *col,
                    ));
                }
                let f = Fields { imm: disp as u32 & 0xFFFF, ..*fields };
                Ok(crate::isa::encode(*op, &f))
            }
            Gen::Jump { op, target, text, col } => {
                let t = target_addr(*target, text, *col, "jump")?;
                let region = pc.wrapping_add(4) & 0xF000_0000;
                if target.label || t & 0xF000_0000 != region {
                    not_code_target(t, text, *col, "jump")?;
                }
                if t & 0xF000_0000 != region {
                    return Err(AsmError::new(
                        format!(
                            "jump target {} is outside the 256 MB region of this jump (0x{region:08x}-0x{:08x}) - \
                             load the address into a register and use 'jr'",
                            describe_target(text, t),
                            region | 0x0FFF_FFFF
                        ),
                        *col,
                    ));
                }
                let f = Fields { target: (t >> 2) & 0x03FF_FFFF, ..Default::default() };
                Ok(crate::isa::encode(*op, &f))
            }
        }
    }
}

fn describe_target(text: &str, t: u32) -> String {
    if text.starts_with(|c: char| c.is_ascii_digit()) { format!("0x{t:08x}") } else { format!("'{text}' (0x{t:08x})") }
}

/// A branch or jump to an address outside the code segments (typically a
/// data label) can never be right, and "use 'j'" would not help either.
fn not_code_target(t: u32, text: &str, col: u32, what: &str) -> Result<(), AsmError> {
    let seg = Segment::of(t);
    if seg.is_code() {
        return Ok(());
    }
    let place = match seg {
        Segment::Reserved => "in the reserved area below .text".to_string(),
        Segment::Heap => "in the heap".to_string(),
        Segment::Stack => "in the stack".to_string(),
        Segment::Mmio => "in the memory-mapped I/O area".to_string(),
        other => format!("in the {} segment", other.name()),
    };
    Err(AsmError::new(
        format!(
            "{what} target {} is {place}, not in code - branches and jumps must go to instructions in .text (or \
             .ktext)",
            describe_target(text, t)
        ),
        col,
    ))
}

fn target_addr(v: Val, text: &str, col: u32, what: &str) -> Result<u32, AsmError> {
    if !(0..=0xFFFF_FFFF).contains(&v.v) {
        return Err(AsmError::new(format!("{what} target {} is not a valid address", v.v), col));
    }
    let t = v.v as u32;
    if !t.is_multiple_of(4) {
        return Err(AsmError::new(
            format!(
                "{what} target {} is not word-aligned (instructions are at multiples of 4)",
                describe_target(text, t)
            ),
            col,
        ));
    }
    Ok(t)
}

/// Which pseudo-instruction form matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum P {
    Nop,
    Move,
    Li,
    La,
    LaMem,
    LiS,
    LiD,
    Neg,
    Not,
    Abs,
    TwoOpImm,
    SubImm,
    RegImm,
    MulImm,
    MulReg,
    MulRegImm,
    DivReg,
    DivImm,
    SetReg,
    SetImm,
    B,
    Bal,
    BranchZero,
    BranchImm,
    CmpBranch,
    CmpBranchImm,
    RotReg,
    RotImm,
    MultiAccess,
    FpAlias,
    MoveDouble,
}

/// A pseudo-instruction (or extended) operand form.
struct PForm {
    mnemonics: &'static [&'static str],
    kinds: &'static [K],
    /// Usage text; `#` stands for the mnemonic.
    syntax: &'static str,
    id: P,
}

use K::{F, G, I, M, X};

const SET_OPS: &[&str] = &["seq", "sne", "sge", "sgeu", "sgt", "sgtu", "sle", "sleu"];
const CMP_BRANCHES: &[&str] = &["blt", "bltu", "bgt", "bgtu", "ble", "bleu", "bge", "bgeu"];
const MULTI_ACCESS: &[&str] = &["ulw", "usw", "ulh", "ulhu", "ush", "ld", "sd"];
const FP_ALIASES: &[&str] = &["l.s", "s.s", "l.d", "s.d"];

/// Every pseudo-instruction form, in matching order.
static PFORMS: &[PForm] = &[
    PForm { mnemonics: &["nop"], kinds: &[], syntax: "nop", id: P::Nop },
    PForm { mnemonics: &["move"], kinds: &[G, G], syntax: "move $rd, $rs", id: P::Move },
    PForm { mnemonics: &["li"], kinds: &[G, I], syntax: "li $rt, imm", id: P::Li },
    PForm { mnemonics: &["la"], kinds: &[G, I], syntax: "la $rt, label", id: P::La },
    PForm { mnemonics: &["la"], kinds: &[G, M], syntax: "la $rt, offset($rs)", id: P::LaMem },
    PForm { mnemonics: &["li.s"], kinds: &[F, X], syntax: "li.s $fd, float", id: P::LiS },
    PForm { mnemonics: &["li.d"], kinds: &[F, X], syntax: "li.d $fd, double", id: P::LiD },
    PForm { mnemonics: &["neg", "negu"], kinds: &[G, G], syntax: "# $rd, $rs", id: P::Neg },
    PForm { mnemonics: &["not"], kinds: &[G, G], syntax: "not $rd, $rs", id: P::Not },
    PForm { mnemonics: &["abs"], kinds: &[G, G], syntax: "abs $rd, $rs", id: P::Abs },
    PForm {
        mnemonics: &["addi", "addiu", "andi", "ori", "xori", "subi", "subiu"],
        kinds: &[G, I],
        syntax: "# $rt, imm",
        id: P::TwoOpImm,
    },
    PForm { mnemonics: &["subi", "subiu"], kinds: &[G, G, I], syntax: "# $rt, $rs, imm", id: P::SubImm },
    PForm {
        mnemonics: &["add", "addu", "sub", "subu", "and", "or", "xor", "nor", "slt", "sltu"],
        kinds: &[G, G, I],
        syntax: "# $rd, $rs, imm",
        id: P::RegImm,
    },
    PForm { mnemonics: &["mul"], kinds: &[G, G, I], syntax: "mul $rd, $rs, imm", id: P::MulImm },
    PForm { mnemonics: &["mulu", "mulo", "mulou"], kinds: &[G, G, G], syntax: "# $rd, $rs, $rt", id: P::MulReg },
    PForm { mnemonics: &["mulu", "mulo", "mulou"], kinds: &[G, G, I], syntax: "# $rd, $rs, imm", id: P::MulRegImm },
    PForm { mnemonics: &["div", "divu", "rem", "remu"], kinds: &[G, G, G], syntax: "# $rd, $rs, $rt", id: P::DivReg },
    PForm { mnemonics: &["div", "divu", "rem", "remu"], kinds: &[G, G, I], syntax: "# $rd, $rs, imm", id: P::DivImm },
    PForm { mnemonics: SET_OPS, kinds: &[G, G, G], syntax: "# $rd, $rs, $rt", id: P::SetReg },
    PForm { mnemonics: SET_OPS, kinds: &[G, G, I], syntax: "# $rd, $rs, imm", id: P::SetImm },
    PForm { mnemonics: &["b"], kinds: &[I], syntax: "b label", id: P::B },
    PForm { mnemonics: &["bal"], kinds: &[I], syntax: "bal label", id: P::Bal },
    PForm { mnemonics: &["beqz", "bnez"], kinds: &[G, I], syntax: "# $rs, label", id: P::BranchZero },
    PForm { mnemonics: &["beq", "bne"], kinds: &[G, I, I], syntax: "# $rs, imm, label", id: P::BranchImm },
    PForm { mnemonics: CMP_BRANCHES, kinds: &[G, G, I], syntax: "# $rs, $rt, label", id: P::CmpBranch },
    PForm { mnemonics: CMP_BRANCHES, kinds: &[G, I, I], syntax: "# $rs, imm, label", id: P::CmpBranchImm },
    PForm { mnemonics: &["rol", "ror"], kinds: &[G, G, G], syntax: "# $rd, $rt, $rs", id: P::RotReg },
    PForm { mnemonics: &["rol", "ror"], kinds: &[G, G, I], syntax: "# $rd, $rt, sa", id: P::RotImm },
    PForm { mnemonics: MULTI_ACCESS, kinds: &[G, M], syntax: "# $rt, offset($rs)", id: P::MultiAccess },
    PForm { mnemonics: MULTI_ACCESS, kinds: &[G, I], syntax: "# $rt, label", id: P::MultiAccess },
    PForm { mnemonics: FP_ALIASES, kinds: &[F, M], syntax: "# $ft, offset($rs)", id: P::FpAlias },
    PForm { mnemonics: FP_ALIASES, kinds: &[F, I], syntax: "# $ft, label", id: P::FpAlias },
    PForm { mnemonics: &["mfc1.d", "mtc1.d"], kinds: &[G, F], syntax: "# $rt, $fs", id: P::MoveDouble },
];

/// Every mnemonic that appears in a pseudo-instruction form (lowercase),
/// including real mnemonics that have extra pseudo forms.
#[cfg(test)]
pub(crate) fn pseudo_form_mnemonics() -> impl Iterator<Item = &'static str> {
    PFORMS.iter().flat_map(|f| f.mnemonics.iter().copied())
}

/// One accepted operand form, for usage messages.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Form {
    pub kinds: Vec<K>,
    pub syntax: String,
}

/// Every operand form accepted for `mn` (real, alternate and pseudo).
pub(crate) fn forms_for(mn: &str) -> Vec<Form> {
    let mut out = Vec::new();
    if let Some(op) = Op::from_mnemonic(mn) {
        out.extend(real_forms(op));
    }
    for f in PFORMS.iter().filter(|f| f.mnemonics.contains(&mn)) {
        out.push(Form { kinds: f.kinds.to_vec(), syntax: f.syntax.replace('#', mn) });
    }
    out
}

fn real_forms(op: Op) -> Vec<Form> {
    use Syntax as S;
    let m = op.mnemonic();
    let f = |kinds: &[K], ops: &str| Form {
        kinds: kinds.to_vec(),
        syntax: if ops.is_empty() { m.to_string() } else { format!("{m} {ops}") },
    };
    match op.syntax() {
        S::None => vec![f(&[], "")],
        S::Code => vec![f(&[], ""), f(&[I], "code")],
        S::RdRsRt => vec![f(&[G, G, G], "$rd, $rs, $rt")],
        S::RdRtRs => vec![f(&[G, G, G], "$rd, $rt, $rs")],
        S::RdRtSa => vec![f(&[G, G, I], "$rd, $rt, shamt")],
        S::RsRt => vec![f(&[G, G], "$rs, $rt")],
        S::Rs => vec![f(&[G], "$rs")],
        S::Rd => vec![f(&[G], "$rd")],
        S::RdRs if op == Op::Jalr => vec![f(&[G, G], "$rd, $rs"), f(&[G], "$rs")],
        S::RdRs => vec![f(&[G, G], "$rd, $rs")],
        S::RdRt => vec![f(&[G, G], "$rd, $rt")],
        S::RdRsCc => vec![f(&[G, G, I], "$rd, $rs, cc"), f(&[G, G], "$rd, $rs")],
        S::RtRsImm => vec![f(&[G, G, I], "$rt, $rs, imm")],
        S::RtImm => vec![f(&[G, I], "$rt, imm")],
        S::RsImm => vec![f(&[G, I], "$rs, imm")],
        S::RtMem => vec![f(&[G, M], "$rt, offset($rs)"), f(&[G, I], "$rt, address")],
        S::RsRtLabel => vec![f(&[G, G, I], "$rs, $rt, label")],
        S::RsLabel => vec![f(&[G, I], "$rs, label")],
        S::Label => vec![f(&[I], "label")],
        S::RtRsPosSize => vec![f(&[G, G, I, I], "$rt, $rs, pos, size")],
        S::RtCp0 => vec![f(&[G, G], "$rt, $n (a coprocessor 0 register number such as $12)")],
        S::RtFs => vec![f(&[G, F], "$rt, $fs")],
        S::FtMem => vec![f(&[F, M], "$ft, offset($rs)"), f(&[F, I], "$ft, address")],
        S::CcLabel => vec![f(&[I, I], "cc, label"), f(&[I], "label")],
        S::FdFsFt => vec![f(&[F, F, F], "$fd, $fs, $ft")],
        S::FdFs => vec![f(&[F, F], "$fd, $fs")],
        S::FdFsCc => vec![f(&[F, F, I], "$fd, $fs, cc"), f(&[F, F], "$fd, $fs")],
        S::FdFsRt => vec![f(&[F, F, G], "$fd, $fs, $rt")],
        S::CcFsFt => vec![f(&[I, F, F], "cc, $fs, $ft"), f(&[F, F], "$fs, $ft")],
    }
}

/// Expands one instruction statement into real instruction words.
pub(crate) struct Expander<'a> {
    pub allow_pseudo: bool,
    pub delay_slots: bool,
    /// Evaluates an expression (pass-dependent).
    pub resolve: &'a mut dyn FnMut(&Expr) -> Result<Val, AsmError>,
    out: Vec<Gen>,
    /// The mnemonic being expanded (for messages).
    mn: String,
}

fn internal(what: &str) -> AsmError {
    AsmError::nocol(format!("internal assembler error: {what}"))
}

fn gpr(o: &Opnd) -> Result<u32, AsmError> {
    match o {
        Opnd::Gpr { num, .. } => Ok(*num as u32),
        _ => Err(internal("expected an integer register")),
    }
}

/// The operand is the register `$at`.
fn is_at(o: &Opnd) -> bool {
    matches!(o, Opnd::Gpr { num, .. } if u32::from(*num) == AT)
}

/// GPR loads/stores whose expansion would go wrong if `$rt` were `$at` and
/// `$at` had to hold the address first: stores read `$rt` (and `sc` writes
/// it back), `lwl`/`lwr` merge into it.
fn reads_rt(op: Op) -> bool {
    matches!(op, Op::Sb | Op::Sh | Op::Sw | Op::Swl | Op::Swr | Op::Sc | Op::Lwl | Op::Lwr)
}

fn imm_expr(o: &Opnd) -> Result<&Expr, AsmError> {
    match o {
        Opnd::Imm(e) => Ok(e),
        _ => Err(internal("expected an immediate")),
    }
}

impl<'a> Expander<'a> {
    pub fn new(
        allow_pseudo: bool,
        delay_slots: bool,
        resolve: &'a mut dyn FnMut(&Expr) -> Result<Val, AsmError>,
    ) -> Self {
        Self { allow_pseudo, delay_slots, resolve, out: Vec::new(), mn: String::new() }
    }

    /// Expand `mn` (lowercase mnemonic) with `ops`. Returns `Ok(None)` if the
    /// mnemonic is neither a real nor a pseudo instruction.
    pub fn expand(&mut self, mn: &str, ops: &[Opnd]) -> Result<Option<Vec<Gen>>, AsmError> {
        self.out.clear();
        self.mn.clear();
        self.mn.push_str(mn);
        let kinds: Vec<K> = ops.iter().map(Opnd::kind).collect();
        if let Some(form) = PFORMS.iter().find(|f| f.kinds == kinds.as_slice() && f.mnemonics.contains(&mn)) {
            // `nop` is a basic instruction in MARS (it is simply the word 0), so
            // it stays available when pseudo-instructions are disabled.
            if !self.allow_pseudo && form.id != P::Nop {
                return Err(AsmError::nocol(format!(
                    "pseudo-instruction '{}' not allowed (turn on pseudo-instructions)",
                    form.syntax.replace('#', mn)
                )));
            }
            self.pseudo(form.id, mn, ops)?;
            return Ok(Some(std::mem::take(&mut self.out)));
        }
        if let Some(op) = Op::from_mnemonic(mn) {
            if self.real(op, ops)? {
                return Ok(Some(std::mem::take(&mut self.out)));
            }
            return Err(usage_error(mn, ops));
        }
        if PFORMS.iter().any(|f| f.mnemonics.contains(&mn)) {
            return Err(usage_error(mn, ops));
        }
        Ok(None)
    }

    // ---- value helpers ----

    fn val(&mut self, e: &Expr) -> Result<Val, AsmError> {
        (self.resolve)(e)
    }

    /// The value of an operand that must be an integer (not an address):
    /// `li $t1, len` and `addi $t2, $zero, label` almost always mean the
    /// value stored at the label, so a label (or label + constant) is an
    /// error here, as in MARS. A difference of labels is a constant.
    /// Checked once the labels are known (pass 2), so that an undefined name
    /// is reported as such.
    fn int_val(&mut self, e: &Expr) -> Result<Val, AsmError> {
        let v = self.val(e)?;
        if v.known
            && let Some(label) = e.address_label()
        {
            let msg = if e.as_symbol().is_some() {
                format!(
                    "'{label}' is a label (an address): use la to load its address, or lw to load the word stored there"
                )
            } else {
                format!(
                    "'{}' is an address (it uses the label '{label}'): use la to load an address, or lw to load the \
                     word stored there",
                    e.text
                )
            };
            return Err(AsmError::new(msg, e.col));
        }
        Ok(v)
    }

    /// `o` is `$at`, which this expansion overwrites as its scratch register
    /// while it still needs `o`.
    fn at_clash(&self, o: &Opnd) -> AsmError {
        AsmError::new(
            format!(
                "'{}' can't use '{}' here: its expansion needs $at as a scratch register - use another register",
                self.mn,
                o.text()
            ),
            o.col(),
        )
    }

    /// Error if `o` is `$at` (see [`Expander::at_clash`]).
    fn not_at(&self, o: &Opnd) -> Result<(), AsmError> {
        if is_at(o) { Err(self.at_clash(o)) } else { Ok(()) }
    }

    /// `$at` is the base register of an address that is built in `$at`.
    fn at_base_clash(&self, col: u32) -> AsmError {
        AsmError::new(
            format!(
                "'{}' can't use '$at' as the base register here: with this offset its expansion needs $at as a \
                 scratch register - use another register",
                self.mn
            ),
            col,
        )
    }

    /// Value of an immediate operand checked against `lo..=hi`.
    fn ranged(&mut self, o: &Opnd, lo: i64, hi: i64, what: &str) -> Result<u32, AsmError> {
        let e = imm_expr(o)?;
        let v = self.int_val(e)?;
        if !v.known {
            return Ok(0);
        }
        if v.v < lo || v.v > hi {
            return Err(AsmError::new(format!("{what} {} is out of range ({lo} to {hi})", show(e, v.v)), e.col));
        }
        Ok(v.v as u32)
    }

    /// The value as a 32-bit word (signed or unsigned interpretation).
    fn word32(&self, v: Val, e: &Expr) -> Result<u32, AsmError> {
        if !v.known {
            return Ok(0);
        }
        if !(-(1i64 << 31)..=0xFFFF_FFFF).contains(&v.v) {
            return Err(AsmError::new(format!("value {} does not fit in 32 bits", show(e, v.v)), e.col));
        }
        Ok(v.v as u32)
    }

    fn fpr(&self, op: Op, o: &Opnd, role: u8) -> Result<u32, AsmError> {
        match o {
            Opnd::Fpr { num, col, text } => {
                if op.even_fpr_mask() & role != 0 && num % 2 != 0 {
                    return Err(odd_fpr(text, *col, op.mnemonic()));
                }
                Ok(*num as u32)
            }
            _ => Err(internal("expected a floating-point register")),
        }
    }

    // ---- emitters ----

    fn word(&mut self, op: Op, f: Fields) {
        self.out.push(Gen::Word(op, f));
    }

    fn nop(&mut self) {
        self.word(Op::Sll, Fields::default());
    }

    /// R-type with `rd`, `rs`, `rt` (also used for `mult`-style and `mfhi`-style ops).
    fn r(&mut self, op: Op, rd: u32, rs: u32, rt: u32) {
        self.word(op, Fields { rd, rs, rt, ..Default::default() });
    }

    fn shift(&mut self, op: Op, rd: u32, rt: u32, sa: u32) {
        self.word(op, Fields { rd, rt, sa, ..Default::default() });
    }

    fn i(&mut self, op: Op, rt: u32, rs: u32, imm: i64) {
        self.word(op, Fields { rt, rs, imm: imm as u32 & 0xFFFF, ..Default::default() });
    }

    /// Load/store: `reg` goes in `rt` (or `ft` for FP ops).
    fn mem(&mut self, op: Op, reg: u32, base: u32, off: i64) {
        self.word(op, Fields { rt: reg, ft: reg, rs: base, imm: off as u32 & 0xFFFF, ..Default::default() });
    }

    fn branch(&mut self, op: Op, fields: Fields, target: &Opnd) -> Result<(), AsmError> {
        let e = imm_expr(target)?;
        let v = self.val(e)?;
        self.out.push(Gen::Branch { op, fields, target: v, text: e.text.clone(), col: e.col });
        Ok(())
    }

    /// A branch over the next instruction (internal to an expansion); with
    /// delay slots its delay slot gets a `nop` and the offset accounts for it.
    fn skip_next(&mut self, op: Op, rs: u32, rt: u32) {
        if self.delay_slots {
            self.word(op, Fields { rs, rt, imm: 2, ..Default::default() });
            self.nop();
        } else {
            self.word(op, Fields { rs, rt, imm: 1, ..Default::default() });
        }
    }

    fn brk(&mut self) {
        self.word(Op::Break, Fields::default());
    }

    /// `li $rt, v`.
    fn li(&mut self, rt: u32, v: Val, e: &Expr) -> Result<(), AsmError> {
        if v.short_signed() {
            self.i(Op::Addiu, rt, ZERO, v.v);
        } else if v.short_unsigned() {
            self.i(Op::Ori, rt, ZERO, v.v);
        } else {
            let w = self.word32(v, e)?;
            self.i(Op::Lui, AT, 0, (w >> 16) as i64);
            self.i(Op::Ori, rt, AT, (w & 0xFFFF) as i64);
        }
        Ok(())
    }

    /// `li32 $at, w`: always `lui` + `ori`.
    fn li32_at(&mut self, w: u32) {
        self.i(Op::Lui, AT, 0, (w >> 16) as i64);
        self.i(Op::Ori, AT, AT, (w & 0xFFFF) as i64);
    }

    /// `li $at, imm` for an immediate operand; returns `$at`. `src` is the
    /// register operand the expansion reads after this, which therefore must
    /// not be `$at`.
    fn li_operand_at(&mut self, o: &Opnd, src: &Opnd) -> Result<u32, AsmError> {
        let e = imm_expr(o)?;
        let v = self.int_val(e)?;
        self.not_at(src)?;
        self.li(AT, v, e)?;
        Ok(AT)
    }

    /// `la $rt, offset($base)`.
    fn la_mem(&mut self, rt: u32, base: u32, off: Option<&Expr>) -> Result<(), AsmError> {
        let Some(e) = off else {
            self.i(Op::Addi, rt, base, 0);
            return Ok(());
        };
        let v = self.val(e)?;
        if v.short_signed() {
            self.i(Op::Addi, rt, base, v.v);
        } else {
            if base == AT {
                return Err(self.at_base_clash(e.col));
            }
            let w = self.word32(v, e)?;
            self.li32_at(w);
            self.r(Op::Add, rt, base, AT);
        }
        Ok(())
    }

    // ---- real instructions ----

    /// Assemble a real instruction (including its alternate forms and the
    /// value-dependent extended forms). Returns false if the operand kinds
    /// match no form.
    fn real(&mut self, op: Op, ops: &[Opnd]) -> Result<bool, AsmError> {
        use Syntax as S;
        let kinds: Vec<K> = ops.iter().map(Opnd::kind).collect();
        let d = Fields::default();
        match (op.syntax(), kinds.as_slice()) {
            (S::None, []) | (S::Code, []) => self.word(op, d),
            (S::Code, [I]) => {
                let code = self.ranged(&ops[0], 0, 0xF_FFFF, "code")?;
                self.word(op, Fields { code, ..d });
            }
            (S::RdRsRt, [G, G, G]) => self.r(op, gpr(&ops[0])?, gpr(&ops[1])?, gpr(&ops[2])?),
            (S::RdRtRs, [G, G, G]) => self.r(op, gpr(&ops[0])?, gpr(&ops[2])?, gpr(&ops[1])?),
            (S::RdRtSa, [G, G, I]) => {
                let sa = self.ranged(&ops[2], 0, 31, "shift amount")?;
                self.shift(op, gpr(&ops[0])?, gpr(&ops[1])?, sa);
            }
            (S::RsRt, [G, G]) => self.r(op, 0, gpr(&ops[0])?, gpr(&ops[1])?),
            (S::Rs, [G]) => self.r(op, 0, gpr(&ops[0])?, 0),
            (S::Rd, [G]) => self.r(op, gpr(&ops[0])?, 0, 0),
            (S::RdRs, [G, G]) => self.r(op, gpr(&ops[0])?, gpr(&ops[1])?, 0),
            (S::RdRs, [G]) if op == Op::Jalr => self.r(op, RA, gpr(&ops[0])?, 0),
            (S::RdRt, [G, G]) => self.r(op, gpr(&ops[0])?, 0, gpr(&ops[1])?),
            (S::RdRsCc, [G, G, rest @ ..]) if rest == [I] || rest.is_empty() => {
                let cc = if rest.is_empty() { 0 } else { self.ranged(&ops[2], 0, 7, "condition code")? };
                self.word(op, Fields { rd: gpr(&ops[0])?, rs: gpr(&ops[1])?, cc, ..d });
            }
            (S::RtRsImm, [G, G, I]) => self.imm_op(op, gpr(&ops[0])?, &ops[1], &ops[2])?,
            (S::RtImm, [G, I]) => {
                let e = imm_expr(&ops[1])?;
                let v = self.int_val(e)?;
                if v.known && !fits_u16(v.v) {
                    // `li` is a pseudo-instruction: only suggest it when it is available.
                    let hint = if self.allow_pseudo { "; use li for 32-bit values" } else { "" };
                    return Err(AsmError::new(
                        format!(
                            "immediate {} does not fit in 16 bits ('{}' takes 0 to 65535{hint})",
                            show(e, v.v),
                            op.mnemonic()
                        ),
                        e.col,
                    ));
                }
                self.i(op, gpr(&ops[0])?, 0, v.v);
            }
            (S::RsImm, [G, I]) => {
                let e = imm_expr(&ops[1])?;
                let v = self.int_val(e)?;
                if v.known && !fits_s16(v.v) {
                    return Err(AsmError::new(
                        format!(
                            "immediate {} does not fit in 16 bits ('{}' takes -32768 to 32767)",
                            show(e, v.v),
                            op.mnemonic()
                        ),
                        e.col,
                    ));
                }
                self.i(op, 0, gpr(&ops[0])?, v.v);
            }
            (S::RtMem, [G, M | I]) => self.load_store(op, gpr(&ops[0])?, Some(&ops[0]), &ops[1])?,
            (S::FtMem, [F, M | I]) => {
                let ft = self.fpr(op, &ops[0], EVEN_FT)?;
                self.load_store(op, ft, None, &ops[1])?;
            }
            (S::RsRtLabel, [G, G, I]) => {
                let f = Fields { rs: gpr(&ops[0])?, rt: gpr(&ops[1])?, ..d };
                self.branch(op, f, &ops[2])?;
            }
            (S::RsLabel, [G, I]) => {
                let f = Fields { rs: gpr(&ops[0])?, ..d };
                self.branch(op, f, &ops[1])?;
            }
            (S::Label, [I]) => {
                let e = imm_expr(&ops[0])?;
                let v = self.val(e)?;
                self.out.push(Gen::Jump { op, target: v, text: e.text.clone(), col: e.col });
            }
            (S::RtRsPosSize, [G, G, I, I]) => {
                let pos = self.ranged(&ops[2], 0, 31, "bit position")?;
                let size = self.ranged(&ops[3], 1, 32, "field size")?;
                if pos + size > 32 && size != 0 {
                    return Err(AsmError::new(
                        format!("bit position + field size must be at most 32 (got {pos} + {size})"),
                        ops[3].col(),
                    ));
                }
                self.word(op, Fields { rt: gpr(&ops[0])?, rs: gpr(&ops[1])?, pos, size, ..d });
            }
            (S::RtCp0, [G, G]) => {
                let Opnd::Gpr { num, numeric, col, text } = &ops[1] else { return Err(internal("cp0 operand")) };
                if !numeric {
                    return Err(AsmError::new(
                        format!(
                            "'{text}' is not a coprocessor 0 register: write the register number, e.g. $12 \
                             (Status), $13 (Cause), $14 (EPC) or $8 (BadVAddr)"
                        ),
                        *col,
                    ));
                }
                self.word(op, Fields { rt: gpr(&ops[0])?, rd: *num as u32, ..d });
            }
            (S::RtFs, [G, F]) => {
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                self.word(op, Fields { rt: gpr(&ops[0])?, fs, ..d });
            }
            (S::CcLabel, [I, I]) => {
                let cc = self.ranged(&ops[0], 0, 7, "condition code")?;
                self.branch(op, Fields { cc, ..d }, &ops[1])?;
            }
            (S::CcLabel, [I]) => self.branch(op, d, &ops[0])?,
            (S::FdFsFt, [F, F, F]) => {
                let fd = self.fpr(op, &ops[0], EVEN_FD)?;
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                let ft = self.fpr(op, &ops[2], EVEN_FT)?;
                self.word(op, Fields { fd, fs, ft, ..d });
            }
            (S::FdFs, [F, F]) => {
                let fd = self.fpr(op, &ops[0], EVEN_FD)?;
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                self.word(op, Fields { fd, fs, ..d });
            }
            (S::FdFsCc, [F, F, rest @ ..]) if rest == [I] || rest.is_empty() => {
                let fd = self.fpr(op, &ops[0], EVEN_FD)?;
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                let cc = if rest.is_empty() { 0 } else { self.ranged(&ops[2], 0, 7, "condition code")? };
                self.word(op, Fields { fd, fs, cc, ..d });
            }
            (S::FdFsRt, [F, F, G]) => {
                let fd = self.fpr(op, &ops[0], EVEN_FD)?;
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                self.word(op, Fields { fd, fs, rt: gpr(&ops[2])?, ..d });
            }
            (S::CcFsFt, [I, F, F]) => {
                let cc = self.ranged(&ops[0], 0, 7, "condition code")?;
                let fs = self.fpr(op, &ops[1], EVEN_FS)?;
                let ft = self.fpr(op, &ops[2], EVEN_FT)?;
                self.word(op, Fields { fs, ft, cc, ..d });
            }
            (S::CcFsFt, [F, F]) => {
                let fs = self.fpr(op, &ops[0], EVEN_FS)?;
                let ft = self.fpr(op, &ops[1], EVEN_FT)?;
                self.word(op, Fields { fs, ft, ..d });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `addi`-style instruction with a 16-bit immediate, extended to
    /// `li32 $at, imm` + the register form when the value does not fit.
    fn imm_op(&mut self, op: Op, rt: u32, rs_op: &Opnd, o: &Opnd) -> Result<(), AsmError> {
        let rs = gpr(rs_op)?;
        let e = imm_expr(o)?;
        let v = self.int_val(e)?;
        let signed = op.info().imm == ImmKind::Signed;
        let fits = if signed { v.short_signed() } else { v.short_unsigned() };
        if fits {
            self.i(op, rt, rs, v.v);
            return Ok(());
        }
        if self.allow_pseudo {
            self.not_at(rs_op)?;
            let rop = match op {
                Op::Addi => Op::Add,
                Op::Addiu => Op::Addu,
                Op::Slti => Op::Slt,
                Op::Sltiu => Op::Sltu,
                Op::Andi => Op::And,
                Op::Ori => Op::Or,
                Op::Xori => Op::Xor,
                _ => return Err(internal("imm_op on a non-immediate instruction")),
            };
            let w = self.word32(v, e)?;
            self.li32_at(w);
            self.r(rop, rt, rs, AT);
            return Ok(());
        }
        let in_range = if signed { fits_s16(v.v) } else { fits_u16(v.v) };
        if v.known && !in_range {
            let range = if signed { "-32768 to 32767, sign-extended" } else { "0 to 65535, zero-extended" };
            return Err(AsmError::new(
                format!(
                    "immediate {} is out of range for '{}' ({range}) - build the value in a register with lui and \
                     ori, or turn on pseudo-instructions",
                    show(e, v.v),
                    op.mnemonic()
                ),
                e.col,
            ));
        }
        self.i(op, rt, rs, v.v);
        Ok(())
    }

    /// Load or store with any address form (`off($rs)`, `($rs)`, `imm`,
    /// `label`, `label+k($rs)`, ...).
    /// `reg_op` is the operand naming `reg` when it is an integer register.
    fn load_store(&mut self, op: Op, reg: u32, reg_op: Option<&Opnd>, addr: &Opnd) -> Result<(), AsmError> {
        match addr {
            Opnd::Mem { off: None, base, .. } => {
                self.mem(op, reg, *base as u32, 0);
                Ok(())
            }
            Opnd::Mem { off: Some(e), base, .. } => {
                let v = self.val(e)?;
                self.mem_access(op, reg, reg_op, Some(*base as u32), v, e)
            }
            Opnd::Imm(e) => {
                let v = self.val(e)?;
                self.mem_access(op, reg, reg_op, None, v, e)
            }
            _ => Err(internal("expected an address operand")),
        }
    }

    /// One load/store of `reg` at `v(base)` (absolute when `base` is None).
    /// `reg_op` is the operand naming `reg` when it is an integer register
    /// the user wrote (checked against the `$at` the long form needs).
    fn mem_access(
        &mut self,
        op: Op,
        reg: u32,
        reg_op: Option<&Opnd>,
        base: Option<u32>,
        v: Val,
        e: &Expr,
    ) -> Result<(), AsmError> {
        if v.short_signed() {
            self.mem(op, reg, base.unwrap_or(ZERO), v.v);
            return Ok(());
        }
        if !self.allow_pseudo {
            let reg = if op.syntax() == Syntax::FtMem { "$ft" } else { "$rt" };
            let form = if base.is_some() { format!("{reg}, label($rs)") } else { format!("{reg}, label") };
            if v.label {
                return Err(AsmError::new(
                    format!("pseudo-instruction '{} {form}' not allowed (turn on pseudo-instructions)", op.mnemonic()),
                    e.col,
                ));
            }
            return Err(AsmError::new(
                format!(
                    "offset {} does not fit in 16 bits (-32768 to 32767); turn on pseudo-instructions to use 32-bit \
                     addresses",
                    show(e, v.v)
                ),
                e.col,
            ));
        }
        // The long form builds the address in $at first.
        if base == Some(AT) {
            return Err(self.at_base_clash(e.col));
        }
        if let Some(o) = reg_op
            && reads_rt(op)
            && is_at(o)
        {
            return Err(self.at_clash(o));
        }
        let a = self.word32(v, e)?;
        let hi = (a.wrapping_add(0x8000) >> 16) & 0xFFFF;
        self.i(Op::Lui, AT, 0, hi as i64);
        if let Some(b) = base {
            self.r(Op::Addu, AT, AT, b);
        }
        self.mem(op, reg, AT, (a & 0xFFFF) as i64);
        Ok(())
    }

    /// Base register and offset for pseudo-instructions that access
    /// `offset .. offset+extra` (setup instructions are emitted first).
    fn multi_access_base(&mut self, addr: &Opnd, extra: i64) -> Result<(u32, i64), AsmError> {
        match addr {
            Opnd::Mem { off: None, base, .. } => Ok((*base as u32, 0)),
            Opnd::Mem { off: Some(e), base, .. } => {
                let v = self.val(e)?;
                if v.short_signed() && fits_s16(v.v + extra) {
                    return Ok((*base as u32, v.v));
                }
                self.la_mem(AT, *base as u32, Some(e))?;
                Ok((AT, 0))
            }
            Opnd::Imm(e) => {
                let v = self.val(e)?;
                if v.short_signed() && fits_s16(v.v + extra) {
                    return Ok((ZERO, v.v));
                }
                self.li(AT, v, e)?;
                Ok((AT, 0))
            }
            _ => Err(internal("expected an address operand")),
        }
    }

    // ---- pseudo-instructions ----

    fn pseudo(&mut self, id: P, mn: &str, ops: &[Opnd]) -> Result<(), AsmError> {
        match id {
            P::Nop => self.nop(),
            P::Move => self.r(Op::Addu, gpr(&ops[0])?, ZERO, gpr(&ops[1])?),
            P::Li | P::La => {
                let e = imm_expr(&ops[1])?;
                // `la` takes addresses; `li` takes values.
                let v = if id == P::Li { self.int_val(e)? } else { self.val(e)? };
                self.li(gpr(&ops[0])?, v, e)?;
            }
            P::LaMem => {
                let Opnd::Mem { off, base, .. } = &ops[1] else { return Err(internal("la operand")) };
                self.la_mem(gpr(&ops[0])?, *base as u32, off.as_ref())?;
            }
            P::LiS | P::LiD => self.li_float(id == P::LiD, ops)?,
            P::Neg => {
                let op = if mn == "neg" { Op::Sub } else { Op::Subu };
                self.r(op, gpr(&ops[0])?, ZERO, gpr(&ops[1])?);
            }
            P::Not => self.r(Op::Nor, gpr(&ops[0])?, gpr(&ops[1])?, ZERO),
            P::Abs => {
                // $at holds the sign mask while both operands are still used.
                self.not_at(&ops[1])?;
                self.not_at(&ops[0])?;
                let (rd, rs) = (gpr(&ops[0])?, gpr(&ops[1])?);
                self.shift(Op::Sra, AT, rs, 31);
                self.r(Op::Xor, rd, AT, rs);
                self.r(Op::Subu, rd, rd, AT);
            }
            P::TwoOpImm => {
                let rt = gpr(&ops[0])?;
                if mn == "subi" || mn == "subiu" {
                    self.sub_imm(mn, rt, &ops[0], &ops[1])?;
                } else {
                    let op = Op::from_mnemonic(mn).ok_or_else(|| internal("two-operand immediate"))?;
                    self.imm_op(op, rt, &ops[0], &ops[1])?;
                }
            }
            P::SubImm => self.sub_imm(mn, gpr(&ops[0])?, &ops[1], &ops[2])?,
            P::RegImm => self.reg_imm(mn, gpr(&ops[0])?, &ops[1], &ops[2])?,
            P::MulImm => {
                let at = self.li_operand_at(&ops[2], &ops[1])?;
                self.r(Op::Mul, gpr(&ops[0])?, gpr(&ops[1])?, at);
            }
            P::MulReg | P::MulRegImm => {
                if mn == "mulo" {
                    // $at holds the high word until it is compared with $rd.
                    self.not_at(&ops[0])?;
                }
                let (rd, rs) = (gpr(&ops[0])?, gpr(&ops[1])?);
                let rt = if id == P::MulReg { gpr(&ops[2])? } else { self.li_operand_at(&ops[2], &ops[1])? };
                match mn {
                    "mulu" => {
                        self.r(Op::Multu, 0, rs, rt);
                        self.r(Op::Mflo, rd, 0, 0);
                    }
                    "mulo" => {
                        self.r(Op::Mult, 0, rs, rt);
                        self.r(Op::Mfhi, AT, 0, 0);
                        self.r(Op::Mflo, rd, 0, 0);
                        self.shift(Op::Sra, rd, rd, 31);
                        self.skip_next(Op::Beq, AT, rd);
                        self.brk();
                        self.r(Op::Mflo, rd, 0, 0);
                    }
                    _ => {
                        self.r(Op::Multu, 0, rs, rt);
                        self.r(Op::Mfhi, AT, 0, 0);
                        self.skip_next(Op::Beq, AT, ZERO);
                        self.brk();
                        self.r(Op::Mflo, rd, 0, 0);
                    }
                }
            }
            P::DivReg => {
                let (rd, rs, rt) = (gpr(&ops[0])?, gpr(&ops[1])?, gpr(&ops[2])?);
                self.skip_next(Op::Bne, rt, ZERO);
                self.brk();
                self.divide(mn, rd, rs, rt);
            }
            P::DivImm => {
                let e = imm_expr(&ops[2])?;
                let v = self.int_val(e)?;
                if v.known && v.v == 0 {
                    return Err(AsmError::new(format!("division by zero: '{mn}' by the constant 0"), e.col));
                }
                self.not_at(&ops[1])?;
                let (rd, rs) = (gpr(&ops[0])?, gpr(&ops[1])?);
                self.li(AT, v, e)?;
                self.divide(mn, rd, rs, AT);
            }
            P::SetReg => self.set(mn, gpr(&ops[0])?, gpr(&ops[1])?, gpr(&ops[2])?),
            P::SetImm => {
                let (rd, rs) = (gpr(&ops[0])?, gpr(&ops[1])?);
                let at = self.li_operand_at(&ops[2], &ops[1])?;
                self.set(mn, rd, rs, at);
            }
            P::B => self.branch(Op::Beq, Fields::default(), &ops[0])?,
            P::Bal => self.branch(Op::Bgezal, Fields::default(), &ops[0])?,
            P::BranchZero => {
                let op = if mn == "beqz" { Op::Beq } else { Op::Bne };
                self.branch(op, Fields { rs: gpr(&ops[0])?, ..Default::default() }, &ops[1])?;
            }
            P::BranchImm => {
                let rs = gpr(&ops[0])?;
                let at = self.li_operand_at(&ops[1], &ops[0])?;
                let op = if mn == "beq" { Op::Beq } else { Op::Bne };
                self.branch(op, Fields { rs, rt: at, ..Default::default() }, &ops[2])?;
            }
            P::CmpBranch | P::CmpBranchImm => {
                let rs = gpr(&ops[0])?;
                let rt = if id == P::CmpBranch { gpr(&ops[1])? } else { self.li_operand_at(&ops[1], &ops[0])? };
                self.compare_branch(mn, rs, rt, &ops[2])?;
            }
            P::RotReg => {
                let (rd, rt, rs) = (gpr(&ops[0])?, gpr(&ops[1])?, gpr(&ops[2])?);
                if mn == "rol" {
                    // $at holds the negated amount while $rt is still needed.
                    self.not_at(&ops[1])?;
                    self.r(Op::Subu, AT, ZERO, rs);
                    self.r(Op::Rotrv, rd, AT, rt);
                } else {
                    self.r(Op::Rotrv, rd, rs, rt);
                }
            }
            P::RotImm => {
                let (rd, rt) = (gpr(&ops[0])?, gpr(&ops[1])?);
                let sa = self.ranged(&ops[2], 0, 31, "rotate amount")?;
                let sa = if mn == "rol" { (32 - sa) & 31 } else { sa };
                self.shift(Op::Rotr, rd, rt, sa);
            }
            P::MultiAccess => self.multi_access(mn, &ops[0], &ops[1])?,
            P::FpAlias => {
                let op = match mn {
                    "l.s" => Op::Lwc1,
                    "s.s" => Op::Swc1,
                    "l.d" => Op::Ldc1,
                    _ => Op::Sdc1,
                };
                let ft = match &ops[0] {
                    Opnd::Fpr { num, col, text } => {
                        if op.even_fpr_mask() & EVEN_FT != 0 && num % 2 != 0 {
                            return Err(odd_fpr(text, *col, mn));
                        }
                        *num as u32
                    }
                    _ => return Err(internal("fp alias operand")),
                };
                self.load_store(op, ft, None, &ops[1])?;
            }
            P::MoveDouble => {
                let rt = gpr(&ops[0])?;
                if rt == RA {
                    return Err(AsmError::new(
                        format!("'{mn}' needs a register pair, but '{}' is the last register", ops[0].text()),
                        ops[0].col(),
                    ));
                }
                let Opnd::Fpr { num, col, text } = &ops[1] else { return Err(internal("fp operand")) };
                if num % 2 != 0 {
                    return Err(odd_fpr(text, *col, mn));
                }
                let op = if mn == "mfc1.d" { Op::Mfc1 } else { Op::Mtc1 };
                let fs = *num as u32;
                self.word(op, Fields { rt, fs, ..Default::default() });
                self.word(op, Fields { rt: rt + 1, fs: fs + 1, ..Default::default() });
            }
        }
        Ok(())
    }

    fn li_float(&mut self, double: bool, ops: &[Opnd]) -> Result<(), AsmError> {
        let Opnd::Fpr { num, col, text } = &ops[0] else { return Err(internal("li.s operand")) };
        let Opnd::Float { v, col: vcol, text: vtext } = &ops[1] else { return Err(internal("li.s value")) };
        let fd = *num as u32;
        if double {
            if !fd.is_multiple_of(2) {
                return Err(odd_fpr(text, *col, "li.d"));
            }
            let bits = to_f64(*v, vtext, *vcol)?.to_bits();
            self.li32_at(bits as u32);
            self.word(Op::Mtc1, Fields { rt: AT, fs: fd, ..Default::default() });
            self.li32_at((bits >> 32) as u32);
            self.word(Op::Mtc1, Fields { rt: AT, fs: fd + 1, ..Default::default() });
        } else {
            let bits = to_f32(*v, vtext, *vcol)?.to_bits();
            self.li32_at(bits);
            self.word(Op::Mtc1, Fields { rt: AT, fs: fd, ..Default::default() });
        }
        Ok(())
    }

    /// `subi`/`subiu $rt, $rs, imm`.
    fn sub_imm(&mut self, mn: &str, rt: u32, rs_op: &Opnd, o: &Opnd) -> Result<(), AsmError> {
        let rs = gpr(rs_op)?;
        let e = imm_expr(o)?;
        let v = self.int_val(e)?;
        let neg = Val { v: v.v.wrapping_neg(), ..v };
        let (iop, rop) = if mn == "subi" { (Op::Addi, Op::Sub) } else { (Op::Addiu, Op::Subu) };
        if neg.short_signed() {
            self.i(iop, rt, rs, neg.v);
        } else {
            self.not_at(rs_op)?;
            let w = self.word32(v, e)?;
            self.li32_at(w);
            self.r(rop, rt, rs, AT);
        }
        Ok(())
    }

    /// `add/addu/sub/subu/and/or/xor/nor/slt/sltu $rd, $rs, imm`.
    fn reg_imm(&mut self, mn: &str, rd: u32, rs_op: &Opnd, o: &Opnd) -> Result<(), AsmError> {
        let rs = gpr(rs_op)?;
        let e = imm_expr(o)?;
        let v = self.int_val(e)?;
        let neg = Val { v: v.v.wrapping_neg(), ..v };
        let short = match mn {
            "add" => v.short_signed().then_some((Op::Addi, v.v)),
            "addu" => v.short_signed().then_some((Op::Addiu, v.v)),
            "sub" => neg.short_signed().then_some((Op::Addi, neg.v)),
            "subu" => neg.short_signed().then_some((Op::Addiu, neg.v)),
            "and" => v.short_unsigned().then_some((Op::Andi, v.v)),
            "or" => v.short_unsigned().then_some((Op::Ori, v.v)),
            "xor" => v.short_unsigned().then_some((Op::Xori, v.v)),
            "slt" => v.short_signed().then_some((Op::Slti, v.v)),
            "sltu" => v.short_signed().then_some((Op::Sltiu, v.v)),
            _ => None,
        };
        if let Some((iop, imm)) = short {
            self.i(iop, rd, rs, imm);
            return Ok(());
        }
        let rop = Op::from_mnemonic(mn).ok_or_else(|| internal("register-immediate form"))?;
        self.not_at(rs_op)?;
        self.li(AT, v, e)?;
        self.r(rop, rd, rs, AT);
        Ok(())
    }

    /// The `div`/`rem` core: `div $rs, $rt` + `mflo`/`mfhi $rd`.
    fn divide(&mut self, mn: &str, rd: u32, rs: u32, rt: u32) {
        let op = if mn == "div" || mn == "rem" { Op::Div } else { Op::Divu };
        self.r(op, 0, rs, rt);
        let mv = if mn.starts_with("div") { Op::Mflo } else { Op::Mfhi };
        self.r(mv, rd, 0, 0);
    }

    /// `seq`, `sne`, `sge(u)`, `sgt(u)`, `sle(u)` register form.
    fn set(&mut self, mn: &str, rd: u32, rs: u32, rt: u32) {
        let slt = if mn.ends_with('u') { Op::Sltu } else { Op::Slt };
        match mn {
            "seq" => {
                self.r(Op::Subu, rd, rs, rt);
                self.i(Op::Sltiu, rd, rd, 1);
            }
            "sne" => {
                self.r(Op::Subu, rd, rs, rt);
                self.r(Op::Sltu, rd, ZERO, rd);
            }
            "sge" | "sgeu" => {
                self.r(slt, rd, rs, rt);
                self.i(Op::Xori, rd, rd, 1);
            }
            "sgt" | "sgtu" => self.r(slt, rd, rt, rs),
            _ => {
                self.r(slt, rd, rt, rs);
                self.i(Op::Xori, rd, rd, 1);
            }
        }
    }

    /// `blt`, `bgt`, `ble`, `bge` and their unsigned variants.
    fn compare_branch(&mut self, mn: &str, rs: u32, rt: u32, target: &Opnd) -> Result<(), AsmError> {
        let unsigned = mn.len() == 4;
        let slt = if unsigned { Op::Sltu } else { Op::Slt };
        let (a, b, bop) = match &mn[..3] {
            "blt" => (rs, rt, Op::Bne),
            "bgt" => (rt, rs, Op::Bne),
            "ble" => (rt, rs, Op::Beq),
            _ => (rs, rt, Op::Beq),
        };
        self.r(slt, AT, a, b);
        self.branch(bop, Fields { rs: AT, rt: ZERO, ..Default::default() }, target)
    }

    /// `ulw`, `usw`, `ulh`, `ulhu`, `ush`, `ld`, `sd`.
    fn multi_access(&mut self, mn: &str, rt_op: &Opnd, addr: &Opnd) -> Result<(), AsmError> {
        let rt = gpr(rt_op)?;
        // These expansions keep the address (or a byte) in $at, so $at can't
        // also be the register whose value is loaded or stored.
        match mn {
            "ulw" | "usw" => {
                let before = self.out.len();
                let (mut b, mut o) = self.multi_access_base(addr, 3)?;
                let setup = self.out.len() != before;
                if mn == "ulw" {
                    if b == rt {
                        // `lwr` would overwrite the base before `lwl` uses it:
                        // address the word through $at instead.
                        if rt == AT {
                            return Err(self.at_clash(rt_op));
                        }
                        self.i(Op::Addiu, AT, b, o);
                        (b, o) = (AT, 0);
                    }
                    self.mem(Op::Lwr, rt, b, o);
                    self.mem(Op::Lwl, rt, b, o + 3);
                } else {
                    // The address setup would overwrite the value to store.
                    if rt == AT && setup {
                        return Err(self.at_clash(rt_op));
                    }
                    self.mem(Op::Swr, rt, b, o);
                    self.mem(Op::Swl, rt, b, o + 3);
                }
            }
            "ulh" | "ulhu" => {
                if rt == AT {
                    return Err(self.at_clash(rt_op));
                }
                let (b, o) = self.multi_access_base(addr, 1)?;
                let high = if mn == "ulh" { Op::Lb } else { Op::Lbu };
                if b == AT {
                    self.mem(Op::Lbu, rt, b, o);
                    self.mem(high, AT, b, o + 1);
                } else {
                    self.mem(high, AT, b, o + 1);
                    self.mem(Op::Lbu, rt, b, o);
                }
                self.shift(Op::Sll, AT, AT, 8);
                self.r(Op::Or, rt, rt, AT);
            }
            "ush" => {
                let (b, o) = self.multi_access_base(addr, 1)?;
                if rt == AT && b == AT {
                    return Err(self.at_clash(rt_op));
                }
                self.mem(Op::Sb, rt, b, o);
                if b == rt {
                    // Rotating $rt would move the base: shift the high byte into $at.
                    self.shift(Op::Srl, AT, rt, 8);
                    self.mem(Op::Sb, AT, b, o + 1);
                } else {
                    self.shift(Op::Rotr, rt, rt, 8);
                    self.mem(Op::Sb, rt, b, o + 1);
                    self.shift(Op::Rotr, rt, rt, 24);
                }
            }
            _ => {
                // ld / sd: two word accesses, $rt at addr and $rt+1 at addr+4.
                if rt == RA {
                    return Err(AsmError::nocol(format!("'{mn}' needs a register pair, but $ra is the last register")));
                }
                let op = if mn == "ld" { Op::Lw } else { Op::Sw };
                let (base, v, e) = match addr {
                    Opnd::Mem { off: None, base, col, .. } => {
                        (Some(*base as u32), Val::constant(0), Expr::constant(0, *col))
                    }
                    Opnd::Mem { off: Some(e), base, .. } => (Some(*base as u32), self.val(e)?, e.clone()),
                    Opnd::Imm(e) => (None, self.val(e)?, e.clone()),
                    _ => return Err(internal("ld/sd address")),
                };
                let first = (rt, v);
                let second = (rt + 1, v.offset(4));
                let order = if op == Op::Lw && base == Some(rt) { [second, first] } else { [first, second] };
                // A word access with a long address overwrites $at, so $at
                // can't be stored after one, and a loaded $at can't be
                // followed by one.
                let mut at_overwritten = false;
                let mut at_loaded = false;
                for (reg, val) in order {
                    let long = !val.short_signed();
                    if op == Op::Sw && reg == AT && (long || at_overwritten) {
                        if rt == AT {
                            return Err(self.at_clash(rt_op));
                        }
                        return Err(AsmError::new(
                            format!(
                                "'sd' can't store '{}' here: it stores the register pair {}/$at, and its expansion \
                                 needs $at as a scratch register - use another register pair",
                                rt_op.text(),
                                rt_op.text()
                            ),
                            rt_op.col(),
                        ));
                    }
                    if at_loaded && long {
                        return Err(self.at_clash(rt_op));
                    }
                    self.mem_access(op, reg, None, base, val, &e)?;
                    at_overwritten |= long;
                    at_loaded |= op == Op::Lw && reg == AT;
                }
            }
        }
        Ok(())
    }
}

/// Show a value in a message: the label text with its value, or the number.
fn show(e: &Expr, v: i64) -> String {
    if e.has_label { format!("'{}' (= 0x{:08x})", e.text, v as u32) } else { v.to_string() }
}

fn odd_fpr(text: &str, col: u32, mn: &str) -> AsmError {
    AsmError::new(
        format!(
            "'{text}' is an odd-numbered register, but '{mn}' works on doubles, which need an even register \
             ($f0, $f2, ..., $f30)"
        ),
        col,
    )
}

/// The literal spells infinity itself (`inf`, `-Infinity`, ...), as opposed
/// to a number too large to represent.
fn is_infinity_literal(text: &str) -> bool {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    compact.trim_start_matches(['+', '-']).to_ascii_lowercase().starts_with("inf")
}

/// Convert to single precision, rejecting values that overflow (only an
/// explicit `inf` literal gives Infinity).
pub(crate) fn to_f32(v: f64, text: &str, col: u32) -> Result<f32, AsmError> {
    let f = v as f32;
    if f.is_infinite() && !is_infinity_literal(text) {
        return Err(AsmError::new(
            format!("{text} is too large for a single-precision float (the largest is about 3.4028235E38)"),
            col,
        ));
    }
    Ok(f)
}

/// Check a double-precision value, rejecting literals that overflowed while
/// being parsed (only an explicit `inf` literal gives Infinity).
pub(crate) fn to_f64(v: f64, text: &str, col: u32) -> Result<f64, AsmError> {
    if v.is_infinite() && !is_infinity_literal(text) {
        return Err(AsmError::new(
            format!("{text} is too large for a double (the largest is about 1.7976931348623157E308)"),
            col,
        ));
    }
    Ok(v)
}

/// Build the "wrong operands" message for `mn`.
fn usage_error(mn: &str, ops: &[Opnd]) -> AsmError {
    let forms = forms_for(mn);
    let usage = forms.iter().map(|f| format!("'{}'", f.syntax)).collect::<Vec<_>>().join(" or ");
    let n = ops.len();
    let same: Vec<&Form> = forms.iter().filter(|f| f.kinds.len() == n).collect();
    if same.is_empty() {
        let mut counts: Vec<usize> = forms.iter().map(|f| f.kinds.len()).collect();
        counts.sort_unstable();
        counts.dedup();
        let expected = match counts.as_slice() {
            [0] => "no operands".to_string(),
            [1] => "1 operand".to_string(),
            [c] => format!("{c} operands"),
            many => {
                let (last, rest) = many.split_last().unwrap_or((&0, &[]));
                let rest: Vec<String> = rest.iter().map(|c| c.to_string()).collect();
                format!("{} or {last} operands", rest.join(", "))
            }
        };
        let given = match n {
            0 => "none were given".to_string(),
            1 => "1 was given".to_string(),
            _ => format!("{n} were given"),
        };
        let col = ops.get(counts.last().copied().unwrap_or(0)).map(Opnd::col);
        return AsmError { msg: format!("'{mn}' expects {expected}, but {given} (usage: {usage})"), col };
    }
    // Find the operand position where the best-matching forms first disagree.
    let mismatch = |f: &Form| f.kinds.iter().zip(ops).position(|(k, o)| *k != o.kind()).unwrap_or(n);
    let best = same.iter().map(|f| mismatch(f)).max().unwrap_or(0);
    let Some(o) = ops.get(best) else {
        return AsmError::nocol(format!("wrong operands for '{mn}' (usage: {usage})"));
    };
    let mut expected: Vec<K> = Vec::new();
    for f in same.iter().filter(|f| mismatch(f) == best) {
        if !expected.contains(&f.kinds[best]) {
            expected.push(f.kinds[best]);
        }
    }
    let exp = expected.iter().map(|k| k.expected()).collect::<Vec<_>>().join(" or ");
    let hint = hint(mn, best, &expected, o, ops);
    AsmError::new(
        format!(
            "operand {} of '{mn}' must be {exp}, but '{}' is {}{hint} (usage: {usage})",
            best + 1,
            o.text(),
            o.describe()
        ),
        o.col(),
    )
}

/// A targeted suggestion for a common operand mistake (`o` is operand `pos`
/// of `ops`).
fn hint(mn: &str, pos: usize, expected: &[K], o: &Opnd, ops: &[Opnd]) -> String {
    let want = |k: K| expected.contains(&k);
    match o {
        Opnd::Fpr { .. } if want(G) && !want(F) => {
            match (mn, ops) {
                // `mtc1 $f0, $t0`: the integer register comes first in both directions.
                ("mtc1" | "mfc1" | "mtc1.d" | "mfc1.d", [f @ Opnd::Fpr { .. }, g @ Opnd::Gpr { .. }]) => {
                    let what = if mn.starts_with("mt") {
                        format!("'{mn} $rt, $fs' copies integer register $rt into $fs")
                    } else {
                        format!("'{mn} $rt, $fs' copies $fs into integer register $rt")
                    };
                    return format!(" - the operands look swapped: {what}, so write '{mn} {}, {}'", g.text(), f.text());
                }
                ("move", [Opnd::Fpr { .. }, Opnd::Fpr { .. }]) => {
                    return " - to copy a floating-point register use 'mov.s' (or 'mov.d' for a double)".to_string();
                }
                ("move", [Opnd::Fpr { text, .. }, Opnd::Gpr { text: g, .. }]) => {
                    return format!(" - to copy an integer register into a $f register use 'mtc1 {g}, {text}'");
                }
                ("move", [Opnd::Gpr { text: g, .. }, Opnd::Fpr { text, .. }]) => {
                    return format!(" - to copy a $f register into an integer register use 'mfc1 {g}, {text}'");
                }
                ("lw" | "sw", _) if pos == 0 => {
                    let (real, alias) = if mn == "lw" { ("lwc1", "l.s") } else { ("swc1", "s.s") };
                    return format!(" - for a $f register use '{real}' (or '{alias}')");
                }
                _ => {}
            }
            let fp = format!("{mn}.s");
            if is_mnemonic(&fp) {
                return format!(" - for floating-point values use '{fp}' or '{mn}.d'");
            }
            " - only floating-point instructions (like add.s) use $f registers".to_string()
        }
        Opnd::Gpr { .. } if want(F) && !want(G) => " - this operand needs a $f register".to_string(),
        Opnd::Gpr { text, .. } if want(I) && !want(G) => {
            let shifted = match mn {
                "sll" | "srl" | "sra" | "rotr" => Some(format!("{mn}v")),
                _ => None,
            };
            if let Some(v) = shifted {
                return format!(" - to shift by a register amount use '{v}'");
            }
            match mn {
                "j" => " - to jump to an address held in a register use 'jr'".to_string(),
                "jal" => " - to call a function whose address is in a register use 'jalr'".to_string(),
                "li" | "la" if pos == 1 => " - to copy a register use 'move'".to_string(),
                _ if want(M) => format!(" - did you mean '({text})'?"),
                _ => String::new(),
            }
        }
        Opnd::Imm(e) if want(G) && !want(I) => {
            if let Some(name) = e.as_symbol()
                && (crate::isa::registers::parse_gpr(&format!("${name}")).is_some()
                    || crate::isa::registers::parse_fpr(&format!("${name}")).is_some())
            {
                return format!(" - did you mean '${name}'? (registers start with '$')");
            }
            match mn {
                "sllv" | "srlv" | "srav" | "rotrv" => {
                    format!(" - to shift by a constant use '{}'", &mn[..mn.len() - 1])
                }
                _ => String::new(),
            }
        }
        _ => String::new(),
    }
}
