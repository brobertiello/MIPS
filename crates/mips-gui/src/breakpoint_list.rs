//! Breakpoints by source line, so they survive what addresses do not:
//! reassembling after an edit (or after a failed assembly), reopening the
//! file and restarting the app. Plus the Run › Breakpoints… window that
//! lists them.
//!
//! The machine keeps breakpoints as instruction addresses. The shell keeps a
//! source-line image of them ([`SavedBreakpoint`]s) in step with the loaded
//! program, maps it back to addresses after each successful assembly, and
//! stores it per file ([`BreakpointStore`]) and in the session.

use crate::theme::palette;
use eframe::egui::{self, Id, RichText};
use mips_core::program::{Program, SourceLoc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// A breakpoint on a source line: word `word` of the statement on line
/// `line` of the main file (`file: None`) or of the `.include`d file named `file`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SavedBreakpoint {
    /// Name of the `.include`d file; `None` for the main file.
    #[serde(default)]
    pub file: Option<String>,
    pub line: u32,
    /// Which word of the statement's expansion (0 = its first instruction).
    #[serde(default)]
    pub word: u8,
}

/// The source lines of the breakpoints at `addrs` (addresses that are not an
/// assembled instruction of `program` are left out).
pub fn to_lines(program: &Program, addrs: &BTreeSet<u32>) -> Vec<SavedBreakpoint> {
    let mut lines: Vec<SavedBreakpoint> = addrs
        .iter()
        .filter_map(|&a| program.text_at(a))
        .map(|e| SavedBreakpoint {
            file: (e.loc.file != 0).then(|| file_name(program, e.loc.file)),
            line: e.loc.line,
            word: e.expansion_index,
        })
        .collect();
    lines.sort();
    lines.dedup();
    lines
}

fn file_name(program: &Program, index: u16) -> String {
    program.files.get(index as usize).map(|f| f.name.clone()).unwrap_or_default()
}

/// The addresses of `lines` in `program`: the same word of the same
/// statement, or the statement's first word if it has fewer words now.
/// Lines that no longer generate code are dropped.
pub fn to_addresses(program: &Program, lines: &[SavedBreakpoint]) -> BTreeSet<u32> {
    lines
        .iter()
        .filter_map(|b| {
            let file = match &b.file {
                None => 0,
                Some(name) => program.files.iter().skip(1).position(|f| &f.name == name)? as u16 + 1,
            };
            let loc = SourceLoc::new(file, b.line);
            program
                .text
                .iter()
                .find(|e| e.loc == loc && e.expansion_index == b.word)
                .map(|e| e.addr)
                .or_else(|| program.first_address_for_line(loc))
        })
        .collect()
}

/// Most files whose breakpoints are remembered.
pub const MAX_REMEMBERED_FILES: usize = 50;

/// Breakpoint lines remembered per source file (most recently used first).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakpointStore {
    pub files: Vec<(PathBuf, Vec<SavedBreakpoint>)>,
}

impl BreakpointStore {
    /// The breakpoints remembered for `path`.
    pub fn get(&self, path: &Path) -> Vec<SavedBreakpoint> {
        self.files.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone()).unwrap_or_default()
    }

    /// Remember `lines` for `path` (forgetting the file when there are none).
    pub fn set(&mut self, path: &Path, lines: Vec<SavedBreakpoint>) {
        self.files.retain(|(p, _)| p != path);
        if !lines.is_empty() {
            self.files.insert(0, (path.to_path_buf(), lines));
            self.files.truncate(MAX_REMEMBERED_FILES);
        }
    }
}

/// Every breakpoint of the document: the single source the shell, the
/// panels and the Breakpoints window read (WN §9, PLAN D12).
///
/// `lines` is the source-line image of `machine.breakpoints`, kept in step
/// while a program is loaded (and kept while none is, so the breakpoints come
/// back on the same lines); `addrs` is `machine.breakpoints` when `lines` was
/// last brought up to date. Disabled breakpoints (BREAKPOINTS, wave 8) are
/// listed apart. `hits` counts the stops at each address since the last load,
/// assembly or Reset; Back does not rewind it.
#[derive(Clone, Debug, Default)]
pub struct BreakpointBook {
    pub lines: Vec<SavedBreakpoint>,
    pub addrs: BTreeSet<u32>,
    pub disabled: Vec<SavedBreakpoint>,
    pub disabled_addrs: BTreeSet<u32>,
    pub hits: HashMap<u32, u32>,
}

impl BreakpointBook {
    /// Every breakpoint, enabled and disabled.
    pub fn total(&self) -> usize {
        self.lines.len().max(self.addrs.len()) + self.disabled.len()
    }

    pub fn is_disabled(&self, addr: u32) -> bool {
        self.disabled_addrs.contains(&addr)
    }

    /// How often execution stopped at `addr` since the last load, assembly or Reset.
    pub fn hits(&self, addr: u32) -> u32 {
        self.hits.get(&addr).copied().unwrap_or(0)
    }

    pub fn disabled_count(&self) -> usize {
        self.disabled.len()
    }

    /// The first disabled breakpoint of the main file.
    pub fn first_disabled_line(&self) -> Option<SourceLoc> {
        self.disabled.iter().filter(|b| b.file.is_none()).map(|b| b.line).min().map(|line| SourceLoc::new(0, line))
    }

    /// Count a stop at the breakpoint at `addr`.
    pub fn record_hit(&mut self, addr: u32) {
        let n = self.hits.entry(addr).or_insert(0);
        *n = n.saturating_add(1);
    }

    /// Forget the hit counts (load, assembly, Reset).
    pub fn clear_hits(&mut self) {
        self.hits.clear();
    }
}

/// One row of the Breakpoints window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakpointRow {
    pub addr: u32,
    /// `loop+8`: the nearest label at or before the address, plus the offset.
    pub label: String,
    /// `line 12` or `lib.asm line 4`; empty when the address is not an instruction.
    pub line: String,
    /// The statement, e.g. `addi $t0, $t0, 1`.
    pub source: String,
    pub loc: Option<SourceLoc>,
}

/// `name+offset` for `addr`, from the nearest label at or before it in the same segment.
pub fn label_offset(program: &Program, addr: u32) -> String {
    let i = program.symbols.partition_point(|s| s.addr <= addr);
    match program.symbols[..i].last() {
        Some(s) if s.segment() == mips_core::layout::Segment::of(addr) => {
            let off = addr - s.addr;
            if off == 0 { s.name.clone() } else { format!("{}+{off}", s.name) }
        }
        _ => String::new(),
    }
}

/// The rows of the Breakpoints window, in address order.
pub fn rows(program: Option<&Program>, addrs: &BTreeSet<u32>) -> Vec<BreakpointRow> {
    addrs
        .iter()
        .map(|&addr| {
            let entry = program.and_then(|p| p.text_at(addr).map(|e| (p, e)));
            match entry {
                Some((p, e)) => BreakpointRow {
                    addr,
                    label: label_offset(p, addr),
                    line: if e.loc.file == 0 {
                        format!("line {}", e.loc.line)
                    } else {
                        format!("{} line {}", file_name(p, e.loc.file), e.loc.line)
                    },
                    source: if e.expansion_index == 0 {
                        e.source.clone()
                    } else {
                        format!("{} (word {} of {})", e.source, e.expansion_index + 1, e.expansion_len)
                    },
                    loc: Some(e.loc),
                },
                None => BreakpointRow {
                    addr,
                    label: program.map(|p| label_offset(p, addr)).unwrap_or_default(),
                    line: String::new(),
                    source: String::new(),
                    loc: None,
                },
            }
        })
        .collect()
}

/// What the user did in the Breakpoints window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BreakpointEvent {
    Remove(u32),
    ClearAll,
    /// Show the instruction in the Text Segment and its line in the source.
    Show {
        addr: u32,
        loc: Option<SourceLoc>,
    },
    /// Enable or disable one breakpoint.
    SetEnabled(u32, bool),
    /// Enable or disable every breakpoint.
    SetAllEnabled(bool),
}

/// The Run › Breakpoints… window's state.
#[derive(Clone, Debug, Default)]
pub struct BreakpointsWindow {
    /// The window is shown.
    pub open: bool,
}

impl BreakpointsWindow {
    /// Draw the window while open; returns what the user did. Stub →
    /// BREAKPOINTS: today's window over the machine's breakpoints.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut crate::dialogs::WindowCtx) -> Vec<BreakpointEvent> {
        // stub → BREAKPOINTS
        if !self.open {
            return Vec::new();
        }
        let program = wcx.machine.program.as_deref();
        let pending = if program.is_none() { wcx.breakpoints.lines.len() } else { 0 };
        breakpoints_window(ctx, &mut self.open, program, &wcx.machine.breakpoints, pending)
    }
}

/// The Run › Breakpoints… window. `pending` is the number of breakpoints
/// remembered by line that come back when the program is assembled.
pub fn breakpoints_window(
    ctx: &egui::Context,
    open: &mut bool,
    program: Option<&Program>,
    addrs: &BTreeSet<u32>,
    pending: usize,
) -> Vec<BreakpointEvent> {
    let mut events = Vec::new();
    egui::Window::new("Breakpoints")
        .id(Id::new("mips-breakpoints"))
        .open(open)
        .resizable(true)
        .default_width(520.0)
        .show(ctx, |ui| {
            let p = palette(ui);
            let list = rows(program, addrs);
            if list.is_empty() {
                if pending > 0 && program.is_none() {
                    ui.label(format!(
                        "{pending} breakpoint{} from last time will be set again when you assemble the program (F3).",
                        if pending == 1 { "" } else { "s" }
                    ));
                } else {
                    ui.label(RichText::new("No breakpoints.").weak());
                }
                ui.label(
                    RichText::new(
                        "Set one by clicking next to a line number in the editor, pressing F9, or using the \
                         Text Segment's breakpoint column. Execution stops before an instruction with a \
                         breakpoint; breakpoints stay on their source lines when you edit and reassemble.",
                    )
                    .weak(),
                );
                return;
            }
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("mips-breakpoint-rows").num_columns(5).striped(true).spacing([12.0, 4.0]).show(
                    ui,
                    |ui| {
                        for title in ["Address", "Label", "Line", "Source", ""] {
                            ui.label(RichText::new(title).strong());
                        }
                        ui.end_row();
                        for row in &list {
                            let addr = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} 0x{:08x}",
                                            crate::toolbar::icons::BREAKPOINT,
                                            row.addr
                                        ))
                                        .monospace()
                                        .color(p.breakpoint),
                                    )
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(
                                    "Click to show this instruction in the Text Segment and its source line.",
                                );
                            if addr.clicked() {
                                events.push(BreakpointEvent::Show { addr: row.addr, loc: row.loc });
                            }
                            ui.label(RichText::new(&row.label).monospace());
                            if row.line.is_empty() {
                                ui.label(RichText::new("(no instruction)").weak());
                            } else {
                                ui.label(&row.line);
                            }
                            ui.label(RichText::new(&row.source).monospace());
                            if ui
                                .small_button(crate::toolbar::icons::REMOVE)
                                .on_hover_text("Remove this breakpoint.")
                                .clicked()
                            {
                                events.push(BreakpointEvent::Remove(row.addr));
                            }
                            ui.end_row();
                        }
                    },
                );
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(format!("{} breakpoint{}", list.len(), if list.len() == 1 { "" } else { "s" }));
                if ui.button("Clear all").on_hover_text("Remove every breakpoint.").clicked() {
                    events.push(BreakpointEvent::ClearAll);
                }
            });
        });
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::AsmOptions;

    const SRC: &str = "main:   li $t0, 0x12345678\n        addi $t0, $t0, 1\nloop:   nop\n        j loop\n";

    fn program(src: &str) -> Program {
        mips_core::assemble(src, &AsmOptions::default()).expect("assembles")
    }

    #[test]
    fn the_book_counts_hits_and_breakpoints() {
        let mut book = BreakpointBook::default();
        assert_eq!((book.total(), book.hits(0x0040_0000)), (0, 0));
        book.lines.push(SavedBreakpoint { file: None, line: 3, word: 0 });
        book.addrs.insert(0x0040_0008);
        book.disabled.push(SavedBreakpoint { file: None, line: 9, word: 0 });
        book.disabled.push(SavedBreakpoint { file: Some("lib.asm".into()), line: 2, word: 0 });
        book.disabled_addrs.insert(0x0040_0020);
        assert_eq!(book.total(), 3);
        assert_eq!(book.disabled_count(), 2);
        assert!(book.is_disabled(0x0040_0020) && !book.is_disabled(0x0040_0008));
        assert_eq!(book.first_disabled_line(), Some(SourceLoc::new(0, 9)));
        book.record_hit(0x0040_0008);
        book.record_hit(0x0040_0008);
        assert_eq!(book.hits(0x0040_0008), 2);
        book.clear_hits();
        assert_eq!(book.hits(0x0040_0008), 0);
    }

    #[test]
    fn lines_follow_edits_and_words_of_expansions() {
        let old = program(SRC);
        // The second word of the li expansion, and the addi.
        let li2 = old.text[1].addr;
        let addi = old.first_address_for_line(SourceLoc::new(0, 2)).unwrap();
        let lines = to_lines(&old, &[li2, addi, 0x1001_0000].into());
        assert_eq!(
            lines,
            vec![SavedBreakpoint { file: None, line: 1, word: 1 }, SavedBreakpoint { file: None, line: 2, word: 0 }]
        );
        // Two lines inserted at the top: the same statements are found again.
        let new = program(&format!("# header\n# more\n{SRC}"));
        let moved: Vec<SavedBreakpoint> =
            lines.iter().map(|b| SavedBreakpoint { line: b.line + 2, ..b.clone() }).collect();
        let addrs = to_addresses(&new, &moved);
        assert_eq!(addrs, [li2, addi].into(), "same code, same addresses");
        // A line that lost its code is dropped; a word past the expansion falls back to the first.
        let shrunk = program("main:   li $t0, 5\n        nop\n");
        let addrs = to_addresses(&shrunk, &lines);
        assert_eq!(addrs, [shrunk.text[0].addr, shrunk.text[1].addr].into());
    }

    #[test]
    fn included_files_are_found_by_name() {
        let dir = std::env::temp_dir().join(format!("mips-gui-bp-include-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.asm"), "helper: addi $v0, $zero, 7\n        jr $ra\n").unwrap();
        let opts = AsmOptions { base_dir: Some(dir.clone()), ..Default::default() };
        let p = mips_core::assemble("main: jal helper\n.include \"lib.asm\"\n", &opts).unwrap();
        let jr = p.text.iter().find(|e| e.loc.file == 1 && e.loc.line == 2).unwrap().addr;
        let lines = to_lines(&p, &[jr].into());
        assert_eq!(lines, vec![SavedBreakpoint { file: Some("lib.asm".into()), line: 2, word: 0 }]);
        assert_eq!(to_addresses(&p, &lines), [jr].into());
        let rows = rows(Some(&p), &[jr].into());
        assert_eq!(rows[0].line, "lib.asm line 2");
        assert_eq!(rows[0].label, "helper+4");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_store_remembers_files_most_recent_first() {
        let mut store = BreakpointStore::default();
        let b = |line| vec![SavedBreakpoint { file: None, line, word: 0 }];
        store.set(Path::new("a.asm"), b(1));
        store.set(Path::new("b.asm"), b(2));
        store.set(Path::new("a.asm"), b(3));
        assert_eq!(store.get(Path::new("a.asm")), b(3));
        assert_eq!(store.files[0].0, PathBuf::from("a.asm"));
        store.set(Path::new("a.asm"), Vec::new());
        assert!(store.get(Path::new("a.asm")).is_empty());
        assert_eq!(store.files.len(), 1);
        for i in 0..100 {
            store.set(Path::new(&format!("f{i}.asm")), b(i));
        }
        assert_eq!(store.files.len(), MAX_REMEMBERED_FILES);
    }

    #[test]
    fn rows_describe_each_breakpoint() {
        let p = program(SRC);
        let li2 = p.text[1].addr;
        let nop = p.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
        let rows = rows(Some(&p), &[li2, nop, 0x0040_1000].into());
        assert_eq!(rows[0].label, "main+4");
        assert_eq!(rows[0].line, "line 1");
        assert_eq!(rows[0].source, "li $t0, 0x12345678 (word 2 of 2)");
        assert_eq!(rows[1].label, "loop");
        assert_eq!(rows[1].source, "nop");
        assert_eq!(rows[2].line, "", "not an instruction");
        assert_eq!(label_offset(&p, 0x1001_0000), "", "no label in that segment");
    }

    #[test]
    fn the_window_renders_and_reports_clicks_as_events() {
        let p = program(SRC);
        let ctx = egui::Context::default();
        let addrs: BTreeSet<u32> = [p.text[0].addr].into();
        for (program, addrs, pending) in [(Some(&p), addrs.clone(), 0), (None, BTreeSet::new(), 2)] {
            let mut open = true;
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
                let events = breakpoints_window(&ctx, &mut open, program, &addrs, pending);
                assert!(events.is_empty(), "nothing clicked");
            });
            out.textures_delta.clear();
        }
    }
}
