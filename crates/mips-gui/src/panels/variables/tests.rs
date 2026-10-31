//! Tests of the Run Variables tab: rows and values, filter, clicks,
//! expansion, Watch and Show as, the live snapshot, three themes, a narrow
//! dock and the glyphs it uses.

use super::*;
use crate::panels::symbols::tests::{THEMES, assert_frame_readable, use_theme};
use crate::panels::testing::paint::Harness;
use mips_core::MachineConfig;
use mips_core::assembler::{AsmOptions, assemble_report};
use mips_core::layout::DATA_BASE;

/// The board's variables (DockRunBottomVariables): strings, an array, a float, a buffer.
pub const BOARD_DATA: &str = "\
.data
s_title: .asciiz \"Recursive factorial\\n\"
s_bang:  .asciiz \"! = \"
results: .word 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
pi:      .float 3.1415927
buffer:  .space 64
.text
main:
    la   $t0, results
    li   $t1, 2
    sw   $t1, 8($t0)
    li   $v0, 10
    syscall
";

/// A machine with `src` assembled and loaded.
fn machine_for(src: &str) -> Machine {
    let report = assemble_report(src, &AsmOptions::default());
    let program = report.program.unwrap_or_else(|| panic!("{src} assembles: {:?}", report.diagnostics));
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::new(program));
    machine
}

fn harness(src: &str) -> Harness {
    Harness::new(machine_for(src)).with_screen_size(560.0, 402.0)
}

/// Draw the panel `n` frames and return the painted text.
fn frames(h: &mut Harness, panel: &mut VariablesPanel, n: usize) -> String {
    h.frames(n, |ui, cx| panel.ui(ui, cx))
}

/// An array of `n` words: 7, 8, 9, …
fn long_array(n: usize) -> String {
    let words: Vec<String> = (0..n).map(|i| (7 + i).to_string()).collect();
    format!(".data\nscores: .word {}\nafter: .word 5\n.text\nmain: li $v0, 10\n syscall\n", words.join(", "))
}

#[test]
fn empty_states() {
    let mut panel = VariablesPanel::new();
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    assert!(frames(&mut h, &mut panel, 2).contains(EMPTY));
    let mut h = harness(".text\nmain: li $v0, 10\n syscall\n");
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains(NO_LABELS), "{text}");
    let mut h = harness(BOARD_DATA);
    panel.query = "nothing_like_this".into();
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("No labels match \u{201c}nothing_like_this\u{201d}."), "{text}");
    assert!(text.contains("5 labels \u{b7} showing 0"), "{text}");
}

#[test]
fn rows_show_the_board_columns_and_live_values() {
    let mut h = harness(BOARD_DATA);
    let mut panel = VariablesPanel::new();
    let text = frames(&mut h, &mut panel, 3);
    for expected in [
        NOTE,
        "click a row to open it in Memory · arrays expand",
        "name",
        "type",
        "value",
        "address",
        "s_title",
        ".asciiz",
        "\"Recursive factorial\\n\"",
        "\"! = \"",
        ".word \u{d7}13",
        "[1, 1, 0, 0,",
        ".float",
        "3.1415927",
        ".space 64",
        "64 zero bytes",
        "10010000",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    // Names are in `label`, semi-bold Mono; addresses muted.
    let p = palette_of(&h);
    assert!(h.colored.iter().any(|(t, c)| t.contains("s_title") && *c == p.label), "{:?}", h.colored);
    assert!(h.colored.iter().any(|(t, c)| t.contains("10010000") && *c == p.muted));
    // The program stores 2 into results[2]: the value follows memory, and the
    // cell is filled while the store is the last one.
    for _ in 0..4 {
        h.machine.step();
    }
    h.run.recent_writes = h.machine.last_writes.iter().copied().collect();
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("[1, 1, 2, 0,"), "{text}");
    assert_eq!(
        panel.snapshot.get_or_update(h.run_view.snapshot_gen, Snapshot::default).changed,
        [false, false, true, false, false]
    );
    // A debugger edit while paused shows at once.
    h.machine.mem.poke_u32(DATA_BASE + 0x1c, 0xffff_ffff);
    let text = frames(&mut h, &mut panel, 1);
    assert!(text.contains("[-1, 1, 2, 0,"), "{text}");
}

fn palette_of(h: &Harness) -> Palette {
    crate::theme::palette_ctx(&h.ctx)
}

#[test]
fn the_filter_matches_names_addresses_and_directives() {
    let mut h = harness(BOARD_DATA);
    let mut panel = VariablesPanel::new();
    for (query, shown, hidden) in [
        ("RES", "results", "s_title"),
        (".asciiz", "s_bang", "results"),
        ("0x1001001", "s_bang", "s_title"),
        (".space", "buffer", "pi"),
    ] {
        panel.query = query.into();
        let text = frames(&mut h, &mut panel, 2);
        assert!(text.contains(shown) && !text.contains(hidden), "{query}: {text}");
        assert!(text.contains("5 labels \u{b7} showing"), "{text}");
        assert!(!text.contains(NOTE));
    }
    panel.query = ".asciiz".into();
    assert!(frames(&mut h, &mut panel, 1).contains("5 labels \u{b7} showing 2"));
}

#[test]
fn a_click_opens_memory_and_a_double_click_the_definition() {
    let mut h = harness(BOARD_DATA);
    let mut panel = VariablesPanel::new();
    frames(&mut h, &mut panel, 2);
    h.click_text("results", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.selected.as_deref(), Some("results"));
    // Memory opens once no double-click can follow (egui's double-click delay).
    frames(&mut h, &mut panel, 30);
    let addr = h.machine.program.as_ref().unwrap().symbol("results").unwrap().addr;
    assert_eq!(h.actions, vec![Action::ShowInMemory(addr)]);
    h.actions.clear();
    h.click_text("s_bang", true, |ui, cx| panel.ui(ui, cx));
    frames(&mut h, &mut panel, 30);
    assert_eq!(h.actions, vec![Action::GotoSource(SourceLoc::new(0, 3))], "the definition only");
    // A click the tab could not act on (it was hidden right after) is dropped
    // instead of opening Memory when the tab shows again.
    h.actions.clear();
    h.click_text("results", false, |ui, cx| panel.ui(ui, cx));
    h.frames(120, |_, _| {});
    frames(&mut h, &mut panel, 30);
    assert!(h.actions.is_empty(), "{:?}", h.actions);
}

#[test]
fn arrays_expand_with_right_and_collapse_with_left() {
    let mut h = Harness::new(machine_for(&long_array(300))).with_screen_size(560.0, 900.0);
    let mut panel = VariablesPanel::new();
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("(300)"), "from 100 elements the count shows: {text}");
    panel.selected = Some("scores".into());
    let at = h.text_rect("scores").unwrap().center();
    h.press_key(Key::ArrowRight, at, |ui, cx| panel.ui(ui, cx));
    assert!(panel.is_expanded("scores"));
    let text = frames(&mut h, &mut panel, 2);
    for expected in ["[0]", "[1]", "[20]", "7", "27"] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    let snap = panel.snapshot_now(&h);
    let rows = rows_of(panel.model.as_ref().unwrap(), &panel.watched, "", &snap);
    assert_eq!(rows.len(), 1 + 256 + 1 + 1, "256 elements, the more row, then `after`");
    assert_eq!(rows[257], Row::More(0));
    // The "more" row opens the rest in Memory.
    let e = &snap.elements[&0];
    assert_eq!(e.next, DATA_BASE + 4 * 256);
    assert_eq!(more_text(e.count - e.rows.len() as u32), "\u{2026} 44 more \u{2014} open in Memory");
    h.press_key(Key::ArrowLeft, at, |ui, cx| panel.ui(ui, cx));
    assert!(!panel.is_expanded("scores"));
    let text = frames(&mut h, &mut panel, 2);
    assert!(!text.contains("[20]"), "{text}");
    // Right on a variable that is not an array does nothing.
    panel.selected = Some("after".into());
    h.press_key(Key::ArrowRight, at, |ui, cx| panel.ui(ui, cx));
    assert!(!panel.is_expanded("after"));
    // Up and Down move the selection.
    h.press_key(Key::ArrowUp, at, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.selected.as_deref(), Some("scores"));
}

#[test]
fn the_caret_toggles_the_elements() {
    let mut h = Harness::new(machine_for(&long_array(120))).with_screen_size(700.0, 900.0);
    let mut panel = VariablesPanel::new();
    frames(&mut h, &mut panel, 2);
    // The ▸ is painted at the end of the value; click just right of the text.
    let value = h.text_rect("(120)").unwrap();
    let caret = pos2(value.right() + 8.0, value.center().y);
    h.click_at(caret, false, |ui, cx| panel.ui(ui, cx));
    assert!(panel.is_expanded("scores"), "{:?}", panel);
    frames(&mut h, &mut panel, 30);
    assert!(h.actions.is_empty(), "the caret does not open Memory: {:?}", h.actions);
    let more = frames(&mut h, &mut panel, 1);
    assert!(!more.contains("more \u{2014}"), "120 elements are all listed: {more}");
    h.click_at(caret, false, |ui, cx| panel.ui(ui, cx));
    assert!(!panel.is_expanded("scores"));
}

/// Right-click the first painted text containing `needle`, at the harness's size.
fn right_click(h: &mut Harness, panel: &mut VariablesPanel, needle: &str, size: egui::Vec2) {
    let pos = h.text_rect(needle).unwrap_or_else(|| panic!("no painted text contains {needle:?}")).center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let ctx = h.ctx.clone();
    for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            events,
            predicted_dt: 0.0,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = h.t.cx();
            panel.ui(ui, &mut cx);
        });
        output.textures_delta.clear();
    }
}

#[test]
fn the_row_menu_watches_and_copies() {
    let size = vec2(560.0, 402.0);
    let mut h = harness(BOARD_DATA);
    let mut panel = VariablesPanel::new();
    frames(&mut h, &mut panel, 2);
    right_click(&mut h, &mut panel, "pi", size);
    let text = frames(&mut h, &mut panel, 1);
    for expected in [
        "pi  0x10010050",
        "Show in Memory",
        "Go to definition (line 5)",
        "Copy name",
        "Copy address",
        "Copy value",
        "Watch this variable",
        "Show as signed / hex / char",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    h.click_text("Watch this variable", false, |ui, cx| panel.ui(ui, cx));
    assert!(panel.is_watched("pi"));
    let text = frames(&mut h, &mut panel, 2);
    let star = h.text_rect("pi").unwrap();
    let title = h.text_rect("s_title").unwrap();
    assert!(star.top() < title.top(), "a watched variable is pinned at the top:\n{text}");
    assert!(text.contains("\u{2605} pi") || text.contains(" pi"), "{text}");
    // The item now stops watching.
    right_click(&mut h, &mut panel, "pi", size);
    let text = frames(&mut h, &mut panel, 1);
    assert!(text.contains("Stop watching") && !text.contains("Watch this variable"), "{text}");
    h.click_text("Stop watching", false, |ui, cx| panel.ui(ui, cx));
    assert!(!panel.is_watched("pi"));
    // Go to definition and Show in Memory.
    frames(&mut h, &mut panel, 2);
    right_click(&mut h, &mut panel, "buffer", size);
    frames(&mut h, &mut panel, 1);
    h.click_text("Go to definition", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::GotoSource(SourceLoc::new(0, 6))]);
}

#[test]
fn show_as_is_per_label_and_only_for_integers() {
    let size = vec2(560.0, 402.0);
    let src = ".data\nletters: .byte 'W', '\\\\'\nratio: .float 0.5\n.text\nmain: li $v0, 10\n syscall\n";
    let mut h = harness(src);
    let mut panel = VariablesPanel::new();
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("[87, 92]"), "{text}");
    right_click(&mut h, &mut panel, "letters", size);
    frames(&mut h, &mut panel, 1);
    // Open the submenu by hovering its row, then pick Hex.
    let row = h.text_rect("Show as signed").unwrap().center();
    h.click_at(row, false, |ui, cx| panel.ui(ui, cx));
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("Signed") && text.contains("Hex") && text.contains("Char"), "{text}");
    h.click_text("Hex", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.show_as("letters"), ShowAs::Hex);
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("[0x57, 0x5c]"), "{text}");
    panel.show_as.insert("letters".into(), ShowAs::Char);
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("['W', '\\\\']"), "{text}");
    assert_eq!(panel.show_as("ratio"), ShowAs::Signed, "the format is per label");
    // A float has no integer formats: the item is greyed.
    let snap = panel.snapshot_now(&h);
    assert_eq!(snap.integers, [true, false]);
}

#[test]
fn values_refresh_once_per_live_snapshot() {
    let mut h = harness(BOARD_DATA);
    let mut panel = VariablesPanel::new();
    h.run_view.live = true;
    h.run_view.snapshot_gen = 1;
    assert!(frames(&mut h, &mut panel, 2).contains("[1, 1, 0,"));
    let results = DATA_BASE + 0x1c;
    h.machine.mem.poke_u32(results, 42);
    assert!(frames(&mut h, &mut panel, 2).contains("[1, 1, 0,"), "unchanged until the next snapshot");
    h.run_view.snapshot_gen = 2;
    assert!(frames(&mut h, &mut panel, 1).contains("[42, 1, 0,"));
    // The tab bar says so.
    let text = h.frames(1, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(text.contains("live snapshot"), "{text}");
    h.run_view.live = false;
    let text = h.frames(1, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(!text.contains("live snapshot"), "{text}");
}

/// A program with the edge board's odd values.
pub const EDGE_DATA: &str = "\
.data
name_buf:   .space 32
nan_marker: .float 1.5
not_terminated: .ascii \"ABCD\"
            .byte 1
tmp:        .space 16384
.text
main: li $v0, 10
      syscall
";

/// Fill in the odd bytes the assembler cannot declare.
pub fn edge_memory(machine: &mut Machine) {
    let program = machine.program.clone().expect("loaded");
    let at = |name: &str| program.symbol(name).expect(name).addr;
    for (i, b) in b"Ana\0\x07\xe9".iter().enumerate() {
        machine.mem.poke_u8(at("name_buf") + i as u32, *b);
    }
    machine.mem.poke_u32(at("nan_marker"), f32::NAN.to_bits());
    for i in 0..12 {
        machine.mem.poke_u8(at("tmp") + 1000 * i + 3, 0x5a);
    }
}

#[test]
fn odd_values_warn_and_paint_their_tokens() {
    let mut machine = machine_for(EDGE_DATA);
    edge_memory(&mut machine);
    let mut h = Harness::new(machine).with_screen_size(900.0, 402.0);
    let mut panel = VariablesPanel::new();
    let text = frames(&mut h, &mut panel, 3);
    for expected in ["\"Ana\"", "NUL", "BEL", "6 of 32 bytes used", "NaN", "no NUL", "16,384 bytes \u{b7} 12 non-zero"]
    {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    let p = palette_of(&h);
    assert!(h.colored.iter().any(|(t, c)| t.contains("NaN") && *c == p.warn), "{:?}", h.colored);
    assert!(h.colored.iter().any(|(t, c)| t.contains("NUL") && *c == p.muted), "tokens are muted: {:?}", h.colored);
    let snap = panel.snapshot_now(&h);
    assert!(snap.values[2].hot, ".ascii without its NUL is filled");
}

#[test]
fn a_narrow_dock_keeps_the_value_column() {
    let mut h = harness(BOARD_DATA).with_screen_size(380.0, 402.0);
    let mut panel = VariablesPanel::new();
    let text = frames(&mut h, &mut panel, 2);
    assert!(text.contains("s_title") && text.contains("10010000") && text.contains("64 zero"), "{text}");
    h.frames(1, |ui, _| {
        let s = metrics(ui).s;
        let rect = Rect::from_min_size(pos2(12.0, 0.0), vec2(356.0, 10.0));
        let e = columns(ui, rect);
        assert!(e[3] - e[2] >= VALUE_MIN_W * s - 0.5, "{e:?}");
        assert!(e[1] > e[0] && e[2] > e[1] && e[4] == rect.right(), "{e:?}");
        // Wide docks use the board widths.
        let wide = columns(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(536.0, 10.0)));
        assert!((wide[1] - wide[0] - text_w(ui, NAME_W, true)).abs() < 0.01, "{wide:?}");
    });
}

#[test]
fn readable_in_three_themes() {
    for theme in THEMES {
        let mut machine = machine_for(&format!("{EDGE_DATA}\n.data\nresults: .word 1, 2, 3\n"));
        edge_memory(&mut machine);
        let mut h = Harness::new(machine).with_screen_size(500.0, 900.0);
        use_theme(&h, theme);
        let mut panel = VariablesPanel::new();
        panel.watched.insert("tmp".into());
        panel.expanded.insert("results".into());
        panel.selected = Some("results".into());
        let results = h.machine.program.as_ref().unwrap().symbol("results").unwrap().addr;
        h.run.recent_writes = (results..results + 4).collect();
        frames(&mut h, &mut panel, 3);
        assert_frame_readable(&mut h, |ui, cx| panel.ui(ui, cx));
    }
}

#[test]
fn every_glyph_renders() {
    let h = Harness::new(Machine::new(MachineConfig::default()));
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
    out.textures_delta.clear();
    let strings = [
        EMPTY,
        NO_LABELS,
        NOTE,
        FOOTER,
        FILTER_HINT,
        FILTER_TIP,
        SHOW_AS_DISABLED,
        COPY_VALUE_TIP,
        vars::NO_NUL,
        &no_match("x"),
        &filtered_note(61, 7),
        &more_text(44),
        "\u{2605} \u{25be} \u{2192}msg .word \u{d7}13 \"\u{e9}\" \u{2014} [1, \u{2026}] (4,096) \u{25b8}",
    ]
    .concat();
    let painted_here = |c: char| crate::wb::icons::glyph_icon(c).is_some();
    let missing = text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| painted_here(c)).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
    let mono = text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, &strings);
    for c in mono {
        assert!(painted_here(c) || !missing.contains(&c), "{c:?} is in neither font");
    }
}

impl VariablesPanel {
    /// The current snapshot (tests).
    fn snapshot_now(&mut self, h: &Harness) -> Snapshot {
        self.snapshot.get_or_update(h.run_view.snapshot_gen, Snapshot::default).clone()
    }
}
