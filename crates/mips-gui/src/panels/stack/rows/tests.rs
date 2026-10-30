//! Row model tests: grouping by call frames, saved slots, the access marker,
//! folding, the runaway check, a misaligned `$sp`, footers and a 31 k-frame
//! stack.

use super::*;
use mips_core::layout::{HEAP_BASE, TEXT_BASE};
use mips_core::{AsmOptions, MachineConfig};

const FACT: &str = "main:   li   $a0, 2
        jal  fact
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        slti $t0, $a0, 2
        beqz $t0, recurse
        li   $v0, 1
        addi $sp, $sp, 8
        jr   $ra
recurse:
        addi $a0, $a0, -1
        jal  fact
        lw   $a0, 0($sp)
        lw   $ra, 4($sp)
        addi $sp, $sp, 8
        mul  $v0, $a0, $v0
        jr   $ra
";

fn load(src: &str) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).unwrap_or_else(|e| panic!("{e:?}"));
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(program));
    m
}

fn step_until(m: &mut Machine, done: impl Fn(&Machine) -> bool) {
    for _ in 0..10_000 {
        if done(m) {
            return;
        }
        m.step();
    }
    panic!("never reached the state; pc = {:#x}", m.cpu.pc);
}

fn model(m: &Machine) -> StackModel {
    StackModel::build(&StackInput::of(m, false, &[]))
}

fn meanings(model: &StackModel) -> Vec<String> {
    model.rows.iter().map(|r| model.meaning(r)).collect()
}

/// fact(2) after fact(1) returned: the `lw $a0, 0($sp)` reads its saved n.
fn fact_after_return() -> Machine {
    let mut m = load(FACT);
    let lw = m.program.as_ref().unwrap().symbol("recurse").unwrap().addr + 8;
    step_until(&mut m, |m| m.cpu.pc == lw && m.call_stack().len() == 1);
    m
}

#[test]
fn rows_group_by_call_frames_and_name_the_saved_slots() {
    let m = fact_after_return();
    let model = model(&m);
    assert_eq!(model.sp, SP_INIT - 8);
    assert_eq!(model.rows.len(), 3, "{:?}", model.rows);
    assert_eq!(
        meanings(&model),
        [
            "fact(2) · saved $a0 = 2  ← lw reads this".to_string(),
            "fact(2) · saved $ra → main+8 (after jal fact)".to_string(),
            "initial $sp (main has no frame)".to_string(),
        ]
    );
    let r = &model.rows;
    assert_eq!((r[0].owner, r[1].owner, r[2].owner), (Owner::Frame(0), Owner::Frame(0), Owner::Main));
    assert_eq!((r[0].frame_top, r[1].frame_top, r[2].frame_top), (true, false, true), "a rule above each group");
    assert!(r[0].hot && !r[1].hot, "the word lw reads is hot");
    assert!(r[2].dim && !r[0].dim);
    assert_eq!(model.offset_text(&r[0]).as_deref(), Some("$sp+0"));
    assert_eq!(model.offset_text(&r[2]).as_deref(), Some("$sp+8"));
    assert_eq!(
        model.footer(false, None),
        "$sp = 7fffeff4 · $fp = 0 (not used by this program) · frames: main → fact(2)"
    );
    assert_eq!(model.footer(true, None), format!("{} · Pause (F6) to inspect", model.footer(false, None)));
    assert!(!model.folds && model.runaway.is_none());
    // The first row of a frame goes to its call site, line 2.
    assert_eq!(model.call_site(0).map(|l| l.line), Some(2));
    let details = model.frame_details(0).join("\n");
    assert!(details.contains("$a0 = 2") && details.contains("Called from line 2: jal fact."), "{details}");
}

/// PLAN R16: with delay slots on, the frame starts after the jal's delay
/// slot and the return address is the jal + 8.
#[test]
fn delay_slots_name_the_call_two_words_back() {
    let program = mips_core::assemble(FACT, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig { delay_slots: true, ..MachineConfig::default() });
    m.load(Arc::new(program));
    let fact = m.program.as_ref().unwrap().symbol("fact").unwrap().addr;
    step_until(&mut m, |m| m.cpu.pc == fact + 12);
    let model = model(&m);
    assert_eq!(model.frames().len(), 1);
    assert_eq!(meanings(&model)[1], "fact(2) · saved $ra → main+12 (after jal fact)");
}

#[test]
fn a_store_not_yet_run_is_not_a_saved_slot() {
    let mut m = load(FACT);
    let fact = m.program.as_ref().unwrap().symbol("fact").unwrap().addr;
    // At `sw $ra, 4($sp)` of fact(2): the frame is pushed, nothing saved yet.
    step_until(&mut m, |m| m.cpu.pc == fact + 4);
    let model = model(&m);
    let texts = meanings(&model);
    assert_eq!(texts[0], "fact(2)", "{texts:?}");
    assert_eq!(texts[1], "fact(2)  ← sw writes here", "{texts:?}");
}

#[test]
fn free_words_below_sp_come_first() {
    let m = fact_after_return();
    let model = StackModel::build(&StackInput::of(&m, true, &[]));
    assert_eq!(model.rows.len(), BELOW_WORDS as usize + 3);
    let first = &model.rows[0];
    assert_eq!((first.owner, model.meaning(first)), (Owner::Free, "free".to_string()));
    assert_eq!(model.offset_text(first).as_deref(), Some("$sp-32"));
    assert_eq!(model.offset_text(&model.rows[7]).as_deref(), Some("$sp-4"));
    assert!(model.rows[8].frame_top, "the rule sits at $sp");
}

#[test]
fn without_calls_main_owns_every_word() {
    let mut m =
        load("main: addiu $sp, $sp, -8\n      sw $ra, 4($sp)\n      li $t0, 1\n      li $v0, 10\n      syscall\n");
    step_until(&mut m, |m| m.cpu.pc == TEXT_BASE + 8);
    let model = model(&m);
    assert!(model.rows.iter().all(|r| r.owner == Owner::Main));
    let texts = meanings(&model);
    assert_eq!(texts[0], "main", "{texts:?}");
    assert_eq!(texts[1], "main · saved $ra = 0");
    assert_eq!(texts[2], "initial $sp · main");
    assert_eq!(model.footer(false, None), "$sp = 7fffeff4 · $fp = 0 (not used by this program) · frames: main");
}

/// Without call frames, today's `$fp` frame `[$sp, $fp)` stands in: its
/// rows form one group (a rule above it, shaded by the panel) with plain notes.
#[test]
fn without_calls_the_fp_frame_is_the_group() {
    let mut m = load(
        "main: addiu $sp, $sp, -16
      sw $fp, 12($sp)
      addiu $fp, $sp, 16
      li $t0, 1
      li $v0, 10
      syscall
",
    );
    step_until(&mut m, |m| m.cpu.pc == TEXT_BASE + 12);
    let model = model(&m);
    let owners: Vec<Owner> = model.rows.iter().map(|r| r.owner).collect();
    assert_eq!(owners, [Owner::FpFrame, Owner::FpFrame, Owner::FpFrame, Owner::FpFrame, Owner::Main]);
    let tops: Vec<bool> = model.rows.iter().map(|r| r.frame_top).collect();
    assert_eq!(tops, [true, false, false, false, true], "a rule above $sp and above main's words");
    assert!(model.rows[..4].iter().all(|r| !r.dim), "the frame's words are not dimmed");
    let texts = meanings(&model);
    assert_eq!(texts[3], "saved $fp = 0", "{texts:?}");
    assert_eq!(texts[0], "", "plain notes, no frame name: {texts:?}");
    assert_eq!(texts[4], "initial $sp · main", "main has a frame now: {texts:?}");
    assert!(model.footer(false, None).contains("$fp = 7fffeffc"), "{}", model.footer(false, None));
}

#[test]
fn the_fp_frame_needs_fp_above_sp_and_close_by() {
    assert_eq!(fp_frame(SP_INIT - 16, SP_INIT), Some((SP_INIT - 16, SP_INIT)));
    assert_eq!(fp_frame(SP_INIT, 0), None, "$fp = 0 is no frame");
    assert_eq!(fp_frame(SP_INIT, SP_INIT), None, "empty frame");
    assert_eq!(fp_frame(0x1000, 0x7000_0000), None, "too far apart");
    assert_eq!(fp_frame(SP_INIT - 7, SP_INIT - 1), Some((SP_INIT - 8, SP_INIT - 4)));
}

#[test]
fn nothing_pushed_yet_is_one_row() {
    let m = load(FACT);
    let model = model(&m);
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.meaning(&model.rows[0]), "initial $sp (main has no frame)");
}

const BAD_PUSH: &str = "main: jal fact
      li $v0, 10
      syscall
fact: addi $sp, $sp, -6
      sw   $ra, 4($sp)
      jr   $ra
";

#[test]
fn a_misaligned_sp_gets_rows_at_its_exact_address() {
    let mut m = load(BAD_PUSH);
    step_until(&mut m, |m| matches!(m.status, Status::Halted(_)));
    let model = model(&m);
    assert!(model.misaligned);
    let addrs: Vec<u32> = model.rows.iter().map(|r| r.addr).collect();
    assert_eq!(addrs, [SP_INIT - 6, SP_INIT - 2, SP_INIT]);
    assert_eq!(model.rows[0].value(), None, "shown as —");
    assert!(model.rows[0].hot && model.rows[1].hot && !model.rows[2].hot);
    assert_eq!(
        meanings(&model),
        [
            "$sp is misaligned (ends in 6) — every word access here faults",
            "← sw $ra tried to write here (BadVAddr)",
            "initial $sp (main has no frame)",
        ]
    );
    let adjust = super::super::frames::last_sp_adjust(m.program.as_deref(), m.trace.iter().rev());
    assert_eq!(adjust, Some((4, -6)));
    assert_eq!(model.footer(false, adjust), "$sp = 7fffeff6 · line 4 subtracted 6 instead of 8");
    assert_eq!(model.footer(false, None), "$sp = 7fffeff6 · not a multiple of 4");
}

const MSORT: &str = "main:  li   $a0, 0
       li   $a1, 4095
       jal  msort
       li   $v0, 10
       syscall
msort: addiu $sp, $sp, -16
       sw   $ra, 12($sp)
       sw   $a0, 8($sp)
       sw   $a1, 4($sp)
       bge  $a0, $a1, done
       jal  msort
       jal  merge
done:  lw   $ra, 12($sp)
       addiu $sp, $sp, 16
       jr   $ra
merge: addiu $sp, $sp, -32
       sw   $ra, 28($sp)
       jr   $ra
";

/// A machine and a call stack made by hand (the core keeps its own).
struct Fixture {
    m: Machine,
    frames: Vec<CallFrame>,
}

impl Fixture {
    fn model(&self, expanded: &[(usize, u32)]) -> StackModel {
        let mut input = StackInput::of(&self.m, false, expanded);
        input.frames = &self.frames;
        StackModel::build(&input)
    }

    fn runaway(&self) -> Option<Runaway> {
        runaway(&self.frames, self.m.program.as_deref(), SP_INIT)
    }
}

/// A runaway msort: msort(0, 4095) from main, then `deep` calls of
/// msort(0, 0), then merge; 16-byte msort frames, the merge frame pushed.
fn runaway_machine(deep: usize) -> Fixture {
    let mut m = load(MSORT);
    let p = m.program.clone().unwrap();
    let (main, msort, merge) =
        (p.symbol("main").unwrap().addr, p.symbol("msort").unwrap().addr, p.symbol("merge").unwrap().addr);
    let call = |entry: u32, site: u32, sp: u32, a0: u32, a1: u32| CallFrame {
        entry,
        call_site: site,
        return_addr: site + 4,
        sp_at_call: sp,
        args: [a0, a1, 0, 0],
        kind: FrameKind::Call,
    };
    // `li $a1, 4095` is one word: the jal is main+8; msort's `bge` is two (slt, beq).
    let mut frames = vec![call(msort, main + 8, SP_INIT, 0, 4095)];
    for i in 1..=deep as u32 {
        frames.push(call(msort, msort + 24, SP_INIT - 16 * i, 0, 0));
    }
    let sp = SP_INIT - 16 * (deep as u32 + 1);
    frames.push(call(merge, msort + 28, sp, 0, 0));
    for f in &frames {
        // Each frame's saved $ra sits 4 below its $sp at the call.
        m.mem.poke_u32(f.sp_at_call - 4, f.return_addr);
    }
    m.cpu.set_reg(SP, sp - 32);
    m.cpu.pc = merge + 8;
    Fixture { m, frames }
}

#[test]
fn identical_frames_fold_and_a_runaway_is_found() {
    let fx = runaway_machine(31_200);
    let model = fx.model(&[]);
    assert!(model.folds);
    let folds: Vec<&Row> = model.rows.iter().filter(|r| r.is_fold()).collect();
    assert_eq!(folds.len(), 1);
    assert_eq!(model.meaning(folds[0]), "▸ 31,199 more msort frames, all (a0=0, a1=0) — 499,184 bytes");
    // merge 8 rows, the newest msort(0, 0) 4, the fold, msort(0, 4095) 4, main 1.
    assert_eq!(model.rows.len(), 8 + 4 + 1 + 4 + 1, "folded row count");
    let texts = meanings(&model);
    assert!(texts[0].starts_with("merge"), "{texts:?}");
    assert_eq!(texts[11], "msort(a0=0, a1=0) · saved $ra → msort+28 (after jal msort)");
    assert_eq!(texts[13], "msort(a0=0, a1=4095)");
    assert_eq!(texts[16], "msort(a0=0, a1=4095) · saved $ra → main+12 (after jal msort)");
    assert_eq!(texts[17], "initial $sp (main has no frame)");
    assert!(model.rows[13].frame_top && !model.rows[12].frame_top);
    assert_eq!(model.offset_text(&model.rows[13]).as_deref(), Some("$sp+…"));

    let r = model.runaway.as_ref().expect("runaway");
    assert_eq!(r.depth, 31_201);
    assert_eq!(r.text(), "— 31,201 frames of msort, 0.5 MB deep, and $a0/$a1 never change.");
    assert_eq!(r.link(), "Show the base case");
    assert_eq!(r.target().map(|l| l.line), Some(10), "the bge");
    assert_eq!(model.footer(false, None), "$sp = 7ff851cc · 0.5 MB used · heap ends at 10040000 (still far away)");
    assert_eq!(model.chain(), "main → msort ×31,201 → merge");
    assert_eq!(fx.m.sys.heap_ptr, HEAP_BASE);
}

#[test]
fn an_expanded_fold_lists_its_frames() {
    let fx = runaway_machine(10);
    let folded = fx.model(&[]);
    let fold = folded.rows.iter().find_map(|r| if let RowKind::Fold(f) = r.kind { Some(f) } else { None }).unwrap();
    assert_eq!((fold.first, fold.last, fold.count()), (1, 10, 9));
    let addr_inside = fx.frames[5].sp_at_call - 4;
    assert_eq!(folded.folded_at(addr_inside), Some(fold));
    let key = [(fold.first, fx.frames[fold.first].entry)];
    let open = fx.model(&key);
    assert_eq!(open.rows.len(), folded.rows.len() + 9 * 4, "every folded word is back");
    let row = open.rows.iter().find(|r| r.is_fold()).unwrap();
    assert!(open.meaning(row).starts_with("▾ 9 more msort frames"));
    assert_eq!(open.folded_at(addr_inside), None);
    assert!(open.row_of(addr_inside).is_some_and(|i| open.rows[i].addr == addr_inside));
    assert!(open.runaway.is_none(), "too shallow for the banner");
}

#[test]
fn the_runaway_check_needs_depth_and_sameness() {
    assert!(runaway_machine(900).runaway().is_none());
    assert!(runaway_machine(1_000).runaway().is_some());
    // Different arguments in every frame: deep, but not runaway.
    let mut fx = runaway_machine(1_200);
    for (i, f) in fx.frames.iter_mut().enumerate() {
        f.args[0] = i as u32;
    }
    assert!(fx.runaway().is_none());
}

#[test]
fn the_chain_elides_the_middle() {
    let fx = runaway_machine(2);
    // main → msort(0, 4095) → msort(0, 0) ×2 (no fold below 3) → merge
    assert_eq!(fx.model(&[]).chain(), "main → msort(a0=0, a1=4095) → … → msort(a0=0, a1=0) → merge");
    let fact = fact_after_return();
    assert_eq!(model(&fact).chain(), "main → fact(2)");
}

/// The 31 k-frame build time (RB §7.2: under 5 ms in release). Run with
/// `cargo test --release -p mips-gui --lib -- --ignored stack_rows_bench --nocapture`.
#[test]
#[ignore = "timing bench; prints the build time"]
fn stack_rows_bench_31k_frames() {
    let fx = runaway_machine(31_200);
    let mut input = StackInput::of(&fx.m, false, &[]);
    input.frames = &fx.frames;
    let _ = StackModel::build(&input);
    let runs = 20;
    let start = std::time::Instant::now();
    for _ in 0..runs {
        std::hint::black_box(StackModel::build(&input));
    }
    let per = start.elapsed() / runs;
    println!("stack rows for 31,201 frames: {per:?} per build");
}
