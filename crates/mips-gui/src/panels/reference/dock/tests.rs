//! Tests of the Reference dock: caret targets, pinning, the list, did-you-mean
//! suggestions, foreign mnemonics, category counts, Insert template, and
//! three-theme renders with the readability audit (PLAN §0 rule 12).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::live_check::LiveChecker;
use crate::panels::reference::index::Group;
use crate::panels::testing::{self, TestCtx, audit};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{Context, Event, FontFamily, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
use mips_core::AsmOptions;

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// A program with the board's cases: `lw` on line 4, `.align` on line 2,
/// a write to `$k0` on line 6.
const SRC: &str = "\
.data
        .align 2
.text
main:   lw   $a0, 0($sp)      # restore n
        li   $v0, 1
        add  $k0, $t0, $t1
        syscall
";

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.scroll_animation = egui::style::ScrollAnimation::none();
    });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// `text` checked as you type (so `doc.problems()` has the lints).
fn checked(text: &str) -> Document {
    let mut doc = Document::new(text.to_string(), None);
    doc.set_live_checker(LiveChecker::new_inline());
    let opts = AsmOptions::default();
    for now in [0.0, 1.0, 2.0] {
        let _ = doc.tick_live_check(&opts, true, now);
    }
    doc
}

/// Put the editor's caret on the first `needle` of `text` (plus `offset` chars).
fn caret_on(ctx: &Context, text: &str, needle: &str, offset: usize) {
    let byte = text.find(needle).expect("needle") + offset;
    let index = text[..byte].chars().count();
    let mut state = TextEditState::default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(index))));
    state.store(ctx, crate::panels::editor::text_id());
}

/// One frame of `w` × `h` on a panel fill drawing the dock.
fn frame(
    ctx: &Context,
    tcx: &mut TestCtx,
    dock: &mut ReferenceDock,
    (w, h): (f32, f32),
    events: Vec<Event>,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
        time: Some(0.0),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0.0, palette_ctx(ui.ctx()).panel);
        let mut cx = tcx.cx();
        dock.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    out
}

/// Every text run painted: (shown text, rect, colour of its first section).
fn texts(out: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
    let mut found = Vec::new();
    for c in &out.shapes {
        if let Shape::Text(t) = &c.shape {
            let color = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
            let shown: String = t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect();
            found.push((shown, t.visual_bounding_rect(), color));
        }
    }
    found
}

fn find<'a>(texts: &'a [(String, Rect, Color32)], needle: &str) -> &'a (String, Rect, Color32) {
    texts.iter().find(|(t, ..)| t.contains(needle)).unwrap_or_else(|| {
        panic!("{needle:?} not painted; painted: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

fn painted(texts: &[(String, Rect, Color32)], needle: &str) -> bool {
    texts.iter().any(|(t, ..)| t.contains(needle))
}

fn click(at: Pos2) -> [Vec<Event>; 3] {
    let button =
        |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
}

/// Nothing painted past the right edge.
fn fits(out: &egui::FullOutput, width: f32, what: &str) {
    for (text, rect, _) in texts(out).into_iter().filter(|(t, ..)| !t.trim().is_empty()) {
        assert!(rect.right() <= width + 0.5, "{what}: {text:?} ends at {} past {width}", rect.right());
    }
}

// ------------------------------------------------------------------ caret and pinning

#[test]
fn the_card_follows_the_caret() {
    let ctx = themed(ThemeChoice::Light);
    let doc = Document::new(SRC.to_string(), None);
    let mut dock = ReferenceDock::new();
    let at = |needle: &str, offset: usize, dock: &mut ReferenceDock| {
        caret_on(&ctx, SRC, needle, offset);
        dock.shown(&ctx, &doc)
    };
    assert_eq!(at("lw", 1, &mut dock), Some(Shown { page: Page::Instruction(Op::Lw), line: Some(4) }));
    assert_eq!(at(".align", 2, &mut dock), Some(Shown { page: Page::Directive(".align".into()), line: Some(2) }));
    let k0 = at("$k0", 1, &mut dock).expect("a register card");
    assert_eq!(k0.line, Some(6));
    let Page::Register(i) = k0.page else { panic!("{k0:?}") };
    assert_eq!(dock.index().registers[i].name, "$k0");
    assert_eq!(at("li   $v0", 1, &mut dock).map(|s| s.page), Some(Page::Pseudo("li".into())));
    assert_eq!(at("syscall", 1, &mut dock).map(|s| s.page), Some(Page::Instruction(Op::Syscall)));
    assert_eq!(at("# restore", 3, &mut dock), None, "a comment has no card");
    assert_eq!(at("main", 1, &mut dock), None, "a label has no card");
    // Pinned cards ignore the caret until back to cursor.
    dock.pinned = Some(Page::Instruction(Op::Sw));
    assert_eq!(at("lw", 1, &mut dock), Some(Shown { page: Page::Instruction(Op::Sw), line: None }));
    dock.back_to_cursor();
    assert_eq!(at("lw", 1, &mut dock).map(|s| s.page), Some(Page::Instruction(Op::Lw)));
}

#[test]
fn caret_pages_of_targets() {
    let index = RefIndex::build();
    assert_eq!(caret_page(&index, &HelpTarget::Instruction(Op::Add)), Some(Page::Instruction(Op::Add)));
    assert_eq!(caret_page(&index, &HelpTarget::Pseudo("blt".into())), Some(Page::Pseudo("blt".into())));
    assert_eq!(caret_page(&index, &HelpTarget::Directive(".word".into())), Some(Page::Directive(".word".into())));
    assert!(matches!(caret_page(&index, &HelpTarget::Gpr(29)), Some(Page::Register(_))));
    assert!(matches!(caret_page(&index, &HelpTarget::Fpr(12)), Some(Page::Register(_))));
    assert_eq!(caret_page(&index, &HelpTarget::Label { name: "x".into(), line: 1 }), None);
    assert_eq!(caret_page(&index, &HelpTarget::Macro { name: "m".into(), line: 1 }), None);
    assert_eq!(caret_page(&index, &HelpTarget::MacroParam("%x".into())), None);
}

#[test]
fn f1_pins_its_target_and_back_to_cursor_resumes() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(SRC.to_string(), None), ..TestCtx::new() };
    caret_on(&ctx, SRC, "lw", 1);
    let mut dock = ReferenceDock::new();
    tcx.nav.reference = Some(RefTarget::Instruction(Op::Sw));
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    assert_eq!(tcx.nav.reference, None, "consumed");
    assert_eq!(dock.pinned, Some(Page::Instruction(Op::Sw)));
    let t = texts(&out);
    find(&t, "REFERENCE");
    let back = find(&t, "back to cursor").1;
    assert!(painted(&t, "Store word"));
    for events in click(back.center()) {
        frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), events);
    }
    assert_eq!(dock.pinned, None);
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let t = texts(&out);
    find(&t, "UNDER CURSOR \u{b7} LINE 4");
    find(&t, "Load word \u{b7} I-type \u{b7} opcode 0x23");
}

#[test]
fn f1_searches_free_text() {
    let mut dock = ReferenceDock::new();
    dock.open_target(&RefTarget::Search("frobnicate".into()));
    assert_eq!(dock.query, "frobnicate");
    assert_eq!(dock.pinned, None);
    dock.open_target(&RefTarget::Search("addiu".into()));
    assert_eq!(dock.pinned, Some(Page::Instruction(Op::Addiu)), "a name pins its card");
    dock.open_target(&RefTarget::Topic("getting-started".into()));
    assert!(matches!(dock.pinned, Some(Page::Topic(_))));
}

#[test]
fn eyebrows_name_the_line_and_kind() {
    assert_eq!(card_eyebrow(&Page::Instruction(Op::Lw), Some(40)), "UNDER CURSOR \u{b7} LINE 40");
    assert_eq!(
        card_eyebrow(&Page::Directive(".align".into()), Some(1207)),
        "UNDER CURSOR \u{b7} LINE 1,207 \u{b7} DIRECTIVE"
    );
    assert_eq!(card_eyebrow(&Page::Register(0), Some(3)), "UNDER CURSOR \u{b7} LINE 3 \u{b7} REGISTER");
    assert_eq!(card_eyebrow(&Page::Pseudo("li".into()), Some(3)), "UNDER CURSOR \u{b7} LINE 3 \u{b7} PSEUDO");
    assert_eq!(card_eyebrow(&Page::Syscall(1), Some(3)), "UNDER CURSOR \u{b7} LINE 3 \u{b7} SYSCALL");
    assert_eq!(card_eyebrow(&Page::Instruction(Op::Lw), None), "REFERENCE");
}

// ------------------------------------------------------------------ card parts

#[test]
fn instruction_card_parts() {
    assert_eq!(opcode_text(Op::Lw).as_deref(), Some("opcode 0x23"));
    assert_eq!(opcode_text(Op::Add).as_deref(), Some("opcode 0x00 \u{b7} funct 0x20"));
    assert_eq!(instruction_meta(Op::Lw), "Load word \u{b7} I-type \u{b7} opcode 0x23");
    assert_eq!(
        strip_fields(Op::Lw),
        vec![
            ("100011".to_string(), 6, true),
            ("rs".to_string(), 5, false),
            ("rt".to_string(), 5, false),
            ("offset (signed 16)".to_string(), 16, false),
        ]
    );
    assert_eq!(strip_fields(Op::Addi)[3].0, "imm (signed 16)");
    assert_eq!(strip_fields(Op::Ori)[3].0, "imm (unsigned 16)");
    let add: Vec<u8> = strip_fields(Op::Add).iter().map(|f| f.1).collect();
    assert_eq!(add, vec![6, 5, 5, 5, 5, 6]);
    let j: Vec<u8> = strip_fields(Op::J).iter().map(|f| f.1).collect();
    assert_eq!(j, vec![6, 26]);
    for op in Op::all() {
        let total: u32 = strip_fields(op).iter().map(|f| u32::from(f.1)).sum();
        assert!(total == 32 || total == 0, "{op:?}: {total} bits");
    }
}

#[test]
fn examples_watch_outs_and_see_also() {
    assert_eq!(
        example_parts("lw   $t0, 4($sp)       # $t0 = the word 4 bytes above $sp", "lw"),
        Some(("lw $t0, 4($sp)".to_string(), "$t0 = the word 4 bytes above $sp".to_string()))
    );
    let beq = "        beq  $t0, $t1, equal   # if equal\n        addi $t2, $t2, 1\nequal:  addi $t3, $t3, 1";
    assert_eq!(example_parts(beq, "beq"), Some(("beq $t0, $t1, equal".to_string(), "if equal".to_string())));
    assert_eq!(example_parts("done: jr $ra", "jr"), Some(("jr $ra".to_string(), String::new())));
    assert_eq!(example_parts("", "x"), None);
    assert_eq!(first_sentence("One thing. Another."), "One thing.");
    assert_eq!(first_sentence("No full stop"), "No full stop");
    let also = see_also(Op::Lw);
    assert!(!also.is_empty() && also.len() <= 4 && !also.contains(&Op::Lw));
    assert!(also.iter().all(|o| o.category() == Op::Lw.category()));
    let li = see_also_pseudo("li");
    assert!(!li.is_empty() && li.len() <= 4 && !li.contains(&"li".to_string()));
    assert!(
        topic_intro("# Title\n\nSome **bold** `code` text\nwrapped.\n\n- list")
            .is_some_and(|t| t == "Some bold code text wrapped.")
    );
}

#[test]
fn the_register_card_warns_about_kernel_writes() {
    let doc = checked(SRC);
    assert_eq!(kernel_write_line(&doc, 26), Some(6));
    assert_eq!(kernel_write_line(&doc, 27), None);
    assert_eq!(
        kernel_write_text("$k0", 1211),
        "Your code writes $k0 on line 1,211 \u{2014} the handler may overwrite it at any time."
    );
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc, ..TestCtx::new() };
    caret_on(&ctx, SRC, "$k0", 1);
    let mut dock = ReferenceDock::new();
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let t = texts(&out);
    let p = palette_ctx(&ctx);
    find(&t, "UNDER CURSOR \u{b7} LINE 6 \u{b7} REGISTER");
    find(&t, "register 26 \u{b7} reserved for the exception handler");
    assert_eq!(find(&t, "Your code writes $k0 on line 6").2, p.warn);
    find(&t, "MORE IN GENERAL PURPOSE REGISTERS");
}

// ------------------------------------------------------------------ lists

#[test]
fn results_for_a_query_put_names_first() {
    let mut dock = ReferenceDock::new();
    dock.query = "l".into();
    let list = dock.list_spec(Some(&Page::Instruction(Op::Lw)));
    assert_eq!(list.eyebrow, "RESULTS FOR");
    assert_eq!(list.tail.as_deref(), Some("\u{201c}l\u{201d}"));
    let index = dock.index();
    let first: Vec<&str> = list.entries.iter().take(6).map(|&i| index.entries[i].title.as_str()).collect();
    assert!(first.iter().all(|t| t.starts_with('l')), "{first:?}");
    // R50: equal-score prefix matches read alphabetically (lb, lbu, … lh, … lui, lw).
    assert_eq!(first[..2], ["lb", "lbu"], "{first:?}");
    let instructions: Vec<&str> = list
        .entries
        .iter()
        .filter(|&&i| index.entries[i].group == Group::Instructions)
        .map(|&i| index.entries[i].title.as_str())
        .take_while(|t| t.starts_with('l'))
        .collect();
    let mut sorted = instructions.clone();
    sorted.sort_unstable();
    assert_eq!(instructions, sorted, "alphabetical");
    assert!(instructions.contains(&"lw") && instructions.contains(&"lui"), "{instructions:?}");
    let kinds: Vec<String> = list.entries.iter().map(|&i| entry_kind(&index.entries[i])).collect();
    assert!(kinds.contains(&"I-type".to_string()) && kinds.contains(&"pseudo".to_string()));
    // A chip narrows the results.
    dock.filter = Filter::Pseudo;
    let pseudo = dock.list_spec(None);
    let index = dock.index();
    assert!(pseudo.entries.iter().all(|&i| index.entries[i].group == Group::Pseudo));
    assert!(!pseudo.entries.is_empty());
}

#[test]
fn lists_without_a_query() {
    let mut dock = ReferenceDock::new();
    assert_eq!(*dock.list_spec(None), ListSpec::default(), "the empty state");
    let more = dock.list_spec(Some(&Page::Instruction(Op::Lw)));
    assert_eq!(more.eyebrow, "MORE IN LOAD");
    let index = dock.index();
    assert!(more.entries.iter().all(
        |&i| matches!(index.entries[i].page, Page::Instruction(o) if o.category() == Op::Lw.category() && o != Op::Lw)
    ));
    dock.filter = Filter::Syscalls;
    let syscalls = dock.list_spec(Some(&Page::Instruction(Op::Lw)));
    assert_eq!(syscalls.eyebrow, "SYSCALLS");
    assert_eq!(syscalls.entries.len(), docs::syscall_docs().len());
    dock.filter = BrowseGroup::LoadStore.filter();
    dock.browse = Some(BrowseGroup::LoadStore);
    let loads = dock.list_spec(None);
    assert_eq!(loads.eyebrow, "LOAD & STORE");
    let index = dock.index();
    assert!(loads.entries.iter().any(|&i| index.entries[i].page == Page::Instruction(Op::Lui)));
    assert!(loads.entries.iter().all(|&i| matches!(index.entries[i].page, Page::Instruction(_))));
}

#[test]
fn category_counts() {
    let index = RefIndex::build();
    let mut instructions = 0;
    for group in BrowseGroup::ALL {
        let n = index.browse_count(group);
        assert!(n > 0, "{group:?}");
        if group.filter() == Filter::Instructions {
            instructions += n;
        }
    }
    assert_eq!(instructions, Op::all().count(), "every instruction is in one row");
    assert_eq!(index.browse_count(BrowseGroup::Pseudo), index::pseudo_groups().len());
    assert_eq!(index.browse_count(BrowseGroup::Syscalls), docs::syscall_docs().len());
    assert_eq!(index.browse_count(BrowseGroup::Directives), index.filter_count(Filter::Directives));
    assert_eq!(index.filter_count(Filter::All), index.entries.len());
    assert_eq!(index.filter_count(Filter::Instructions), Op::all().count());
    assert_eq!(index::BrowseGroup::of_op(Op::Lui), BrowseGroup::LoadStore);
    assert_eq!(index::BrowseGroup::of_op(Op::Beq), BrowseGroup::BranchesJumps);
    assert_eq!(index::BrowseGroup::of_op(Op::AddS), BrowseGroup::FloatingPoint);
}

#[test]
fn result_rows_read_like_the_board() {
    let index = RefIndex::build();
    let row = |page: Page| {
        let e = &index.entries[index.find(&page).expect("entry")];
        (row_summary(e), entry_kind(e))
    };
    assert_eq!(row(Page::Instruction(Op::Lw)), ("load word".to_string(), "I-type".to_string()));
    assert_eq!(row(Page::Instruction(Op::Add)).1, "R-type");
    assert_eq!(row(Page::Instruction(Op::J)).1, "J-type");
    assert_eq!(row(Page::Instruction(Op::Lwc1)).1, "FPU");
    assert_eq!(row(Page::Pseudo("li".into())).1, "pseudo");
    assert_eq!(row(Page::Syscall(1)).1, "syscall 1");
    assert_eq!(row(Page::Directive(".word".into())).1, "directive");
}

// ------------------------------------------------------------------ no results

#[test]
fn did_you_mean_suggestions() {
    let lwz = suggestions("lwz");
    assert!(!lwz.is_empty() && lwz.len() <= 3, "{lwz:?}");
    assert_eq!(lwz[0], "lw");
    assert!(lwz.iter().all(|s| edit_distance("lwz", s) <= 2));
    assert!(suggestions("LWZ") == lwz, "case-insensitive");
    assert!(!suggestions("add").contains(&"add".to_string()), "never the query itself");
    assert!(suggestions("print a float").is_empty(), "phrases get none");
    assert!(suggestions("qqqqqqqq").is_empty());
    assert!(suggestions(".wrod").contains(&".word".to_string()));
    assert_eq!(edit_distance("kitten", "sitting"), 3);
    assert_eq!(edit_distance("", "abc"), 3);
    assert_eq!(edit_distance("lw", "lw"), 0);
}

#[test]
fn foreign_mnemonics_name_their_architecture() {
    assert_eq!(foreign_note("lwz").as_deref(), Some("lwz is PowerPC \u{2014} a common mix-up from other courses."));
    assert_eq!(foreign_note("MOV").as_deref(), Some("mov is x86 \u{2014} a common mix-up from other courses."));
    assert_eq!(foreign_note("ldr").as_deref(), Some("ldr is ARM \u{2014} a common mix-up from other courses."));
    assert_eq!(foreign_note("b"), None, "b is a MIPS pseudo-instruction too");
    assert_eq!(foreign_note("add"), None);
    assert_eq!(foreign_note("frob"), None);
}

#[test]
fn a_suggestion_chip_searches_for_it() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(String::new(), None), ..TestCtx::new() };
    let mut dock = ReferenceDock::new();
    dock.query = "lwz".into();
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let t = texts(&out);
    find(&t, "No results for \u{201c}lwz\u{201d}");
    find(&t, NOT_MIPS);
    find(&t, "lwz is PowerPC");
    let lw = t.iter().find(|(s, ..)| s == "lw").expect("the lw chip").1;
    for events in click(lw.center()) {
        frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), events);
    }
    assert_eq!(dock.query, "lw");
}

#[test]
fn a_query_hidden_by_the_chip_offers_all() {
    let index = RefIndex::build();
    assert!(index.filtered("sllv", Filter::Directives, None).is_empty());
    assert!(matches_elsewhere(&index, "sllv", Filter::Directives));
    assert!(!matches_elsewhere(&index, "sllv", Filter::All));
    assert!(!matches_elsewhere(&index, "qqqqqqqq", Filter::Directives), "no results anywhere");
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(String::new(), None), ..TestCtx::new() };
    let mut dock = ReferenceDock::new();
    dock.query = "sllv".into();
    dock.filter = Filter::Directives;
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let t = texts(&out);
    find(&t, "No results for \u{201c}sllv\u{201d}");
    find(&t, OTHER_CHIP);
    assert!(!painted(&t, NOT_MIPS), "sllv is MIPS: no did-you-mean");
    // Two All chips: the chip row's and the box's (the lower one).
    let all = t.iter().filter(|(s, ..)| s == "All").map(|(_, r, _)| *r).max_by(|a, b| a.top().total_cmp(&b.top()));
    let all = all.expect("the All chip in the box");
    for events in click(all.center()) {
        frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), events);
    }
    assert_eq!(dock.filter, Filter::All);
    assert_eq!(dock.query, "sllv", "the query stays");
}

// ------------------------------------------------------------------ actions

#[test]
fn insert_template_sets_editor_insert() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(SRC.to_string(), None), ..TestCtx::new() };
    let mut dock = ReferenceDock::new();
    dock.pinned = Some(Page::Instruction(Op::Lw));
    let out = frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let insert = find(&texts(&out), INSERT).1;
    for events in click(insert.center()) {
        frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), events);
    }
    assert_eq!(tcx.nav.editor_insert.as_deref(), Some("lw $rt, offset($rs)"));
}

#[test]
fn rows_chips_and_browse_rows_click() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(String::new(), None), ..TestCtx::new() };
    let mut dock = ReferenceDock::new();
    let size = (480.0, 778.0);
    // The empty state lists the BROWSE rows.
    let out = frame(&ctx, &mut tcx, &mut dock, size, Vec::new());
    let t = texts(&out);
    find(&t, EMPTY_LINES[0]);
    find(&t, EMPTY_LINES[1]);
    find(&t, "BROWSE");
    let row = find(&t, "Load & store").1;
    for events in click(row.center()) {
        frame(&ctx, &mut tcx, &mut dock, size, events);
    }
    assert_eq!((dock.filter, dock.browse), (Filter::Instructions, Some(BrowseGroup::LoadStore)));
    let out = frame(&ctx, &mut tcx, &mut dock, size, Vec::new());
    let t = texts(&out);
    find(&t, "LOAD & STORE");
    // A result row pins its card.
    let lw = t.iter().find(|(s, ..)| s == "lw").expect("the lw row").1;
    for events in click(pos2(lw.center().x + 100.0, lw.center().y)) {
        frame(&ctx, &mut tcx, &mut dock, size, events);
    }
    assert_eq!(dock.pinned, Some(Page::Instruction(Op::Lw)));
    // A chip selects its filter and clears the BROWSE row.
    let out = frame(&ctx, &mut tcx, &mut dock, size, Vec::new());
    let chip = find(&texts(&out), "Directives").1;
    for events in click(chip.center()) {
        frame(&ctx, &mut tcx, &mut dock, size, events);
    }
    assert_eq!((dock.filter, dock.browse), (Filter::Directives, None));
}

#[test]
fn enter_pins_the_best_match() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(String::new(), None), ..TestCtx::new() };
    let mut dock = ReferenceDock::new();
    dock.open_target(&RefTarget::Search("sltiu".into()));
    dock.pinned = None;
    frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), Vec::new());
    let enter =
        Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    frame(&ctx, &mut tcx, &mut dock, (480.0, 778.0), vec![enter]);
    assert_eq!(dock.pinned, Some(Page::Instruction(Op::Sltiu)));
}

// ------------------------------------------------------------------ renders

/// The four board states: the lw card with results for “l”, the empty state,
/// no results for “lwz” with the .align card, and the $k0 register card.
#[test]
fn the_dock_reads_well_in_three_themes_and_at_380_px() {
    for theme in THEMES {
        for (w, h) in [(480.0, 778.0), (380.0, 700.0)] {
            let ctx = themed(theme);
            let p = palette_ctx(&ctx);
            let states: [(&str, &str, Option<&str>); 4] = [
                ("l", "lw", Some("RESULTS FOR")),
                ("", "", Some("BROWSE")),
                ("lwz", ".align", None),
                ("", "$k0", None),
            ];
            for (query, caret, expect) in states {
                let mut tcx = TestCtx { doc: checked(SRC), ..TestCtx::new() };
                if caret.is_empty() {
                    caret_on(&ctx, SRC, "# restore", 3);
                } else {
                    caret_on(&ctx, SRC, caret, 1);
                }
                let mut dock = ReferenceDock::new();
                dock.query = query.into();
                let mut out = frame(&ctx, &mut tcx, &mut dock, (w, h), Vec::new());
                for _ in 0..2 {
                    out = frame(&ctx, &mut tcx, &mut dock, (w, h), Vec::new());
                }
                audit::assert_readable(&ctx, &out);
                fits(&out, w, &format!("{theme:?} {w} {query:?} {caret:?}"));
                let t = texts(&out);
                if let Some(e) = expect {
                    find(&t, e);
                }
                if caret == "lw" {
                    assert_eq!(find(&t, "UNDER CURSOR").2, p.label);
                    assert_eq!(find(&t, "Watch out").2, p.warn);
                    find(&t, "100011");
                    find(&t, "offset (signed 16)");
                    find(&t, "lw $t0, 4($sp)");
                    assert_eq!(find(&t, "See also").2, p.accent);
                }
                if caret == ".align" {
                    find(&t, "No results for");
                    find(&t, "Directive \u{b7} no machine code");
                }
            }
        }
    }
}

// ------------------------------------------------------------------ glyphs

/// Every non-ASCII character the dock puts on screen exists in the fonts or
/// is painted (`wb::icons`).
#[test]
fn every_glyph_the_dock_uses_renders() {
    let ctx = themed(ThemeChoice::Light);
    let mut strings = vec![
        SEARCH_HINT.to_string(),
        EMPTY_LINES.concat(),
        NOT_MIPS.to_string(),
        BACK.to_string(),
        card_eyebrow(&Page::Directive(".align".into()), Some(1207)),
        "RESULTS FOR \u{201c}l\u{201d} \u{2026} and 3 more \u{2014} type to narrow the list \u{203a}".to_string(),
        kernel_write_text("$k0", 1211),
        foreign_note("lwz").unwrap_or_default(),
        instruction_meta(Op::Add),
        "See also: lh \u{b7} lb".to_string(),
    ];
    strings.extend(BrowseGroup::ALL.iter().map(|g| format!("{} {}", g.label(), g.examples())));
    let strings = strings.concat();
    let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| crate::wb::icons::glyph_icon(c).is_some()).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
}
