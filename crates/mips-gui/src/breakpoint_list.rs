//! Breakpoints by source line, so they survive what addresses do not:
//! reassembling after an edit (or after a failed assembly), reopening the
//! file and restarting the app. Plus the Run › Breakpoints… window that
//! lists them ([`window`]).
//!
//! The machine keeps breakpoints as instruction addresses. The shell keeps a
//! source-line image of them ([`SavedBreakpoint`]s) in step with the loaded
//! program, maps it back to addresses after each successful assembly, and
//! stores it per file ([`BreakpointStore`]) and in the session. Disabled
//! breakpoints (WN §9) are kept apart in the [`BreakpointBook`]: the machine
//! never sees them, so execution does not stop there.

use eframe::egui;
use mips_core::program::{Program, SourceLoc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub mod window;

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

/// Breakpoint lines remembered per source file (most recently used first),
/// with the disabled ones apart. `disabled` is additive (WN §15): a store
/// written before it existed loads with nothing disabled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakpointStore {
    pub files: Vec<(PathBuf, Vec<SavedBreakpoint>)>,
    /// The disabled breakpoints of each file (most recently used first).
    pub disabled: Vec<(PathBuf, Vec<SavedBreakpoint>)>,
}

/// The lines remembered for `path` in one of the store's lists.
fn get_in(list: &[(PathBuf, Vec<SavedBreakpoint>)], path: &Path) -> Vec<SavedBreakpoint> {
    list.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone()).unwrap_or_default()
}

/// Remember `lines` for `path` in one of the store's lists (forgetting the
/// file when there are none).
fn set_in(list: &mut Vec<(PathBuf, Vec<SavedBreakpoint>)>, path: &Path, lines: Vec<SavedBreakpoint>) {
    list.retain(|(p, _)| p != path);
    if !lines.is_empty() {
        list.insert(0, (path.to_path_buf(), lines));
        list.truncate(MAX_REMEMBERED_FILES);
    }
}

impl BreakpointStore {
    /// The breakpoints remembered for `path`.
    pub fn get(&self, path: &Path) -> Vec<SavedBreakpoint> {
        get_in(&self.files, path)
    }

    /// Remember `lines` for `path` (forgetting the file when there are none).
    pub fn set(&mut self, path: &Path, lines: Vec<SavedBreakpoint>) {
        set_in(&mut self.files, path, lines);
    }

    /// The disabled breakpoints remembered for `path`.
    pub fn get_disabled(&self, path: &Path) -> Vec<SavedBreakpoint> {
        get_in(&self.disabled, path)
    }

    /// Remember the disabled breakpoints of `path` (forgetting the file when there are none).
    pub fn set_disabled(&mut self, path: &Path, lines: Vec<SavedBreakpoint>) {
        set_in(&mut self.disabled, path, lines);
    }
}

/// Every breakpoint of the document: the single source the shell, the
/// panels and the Breakpoints window read (WN §9, PLAN D12).
///
/// `lines` is the source-line image of `machine.breakpoints` (the enabled
/// breakpoints), kept in step while a program is loaded (and kept while none
/// is, so the breakpoints come back on the same lines); `addrs` is
/// `machine.breakpoints` when `lines` was last brought up to date.
/// `disabled` are the breakpoints turned off without being removed, by line,
/// and `disabled_addrs` their addresses in the loaded program, resolved again
/// whenever a new program is loaded ([`BreakpointBook::resolve_disabled`]).
/// `hits` counts the stops at each address since the last load, assembly or
/// Reset; Back does not rewind it.
#[derive(Clone, Debug, Default)]
pub struct BreakpointBook {
    pub lines: Vec<SavedBreakpoint>,
    pub addrs: BTreeSet<u32>,
    pub disabled: Vec<SavedBreakpoint>,
    pub disabled_addrs: BTreeSet<u32>,
    pub hits: HashMap<u32, u32>,
    /// `Document::id` of the document these breakpoints belong to.
    doc: Option<u64>,
    /// The program `disabled_addrs` was resolved in (a `Weak`, so that its
    /// allocation is not reused by another program while it is held).
    resolved: Option<Weak<Program>>,
}

impl BreakpointBook {
    /// Every breakpoint, enabled and disabled.
    pub fn total(&self) -> usize {
        self.lines.len().max(self.addrs.len()) + self.disabled_count()
    }

    pub fn is_disabled(&self, addr: u32) -> bool {
        self.disabled_addrs.contains(&addr)
    }

    /// How often execution stopped at `addr` since the last load, assembly or Reset.
    pub fn hits(&self, addr: u32) -> u32 {
        self.hits.get(&addr).copied().unwrap_or(0)
    }

    /// The disabled breakpoints: by line, or by address for one that is not
    /// on an instruction (it has no line).
    pub fn disabled_count(&self) -> usize {
        self.disabled.len().max(self.disabled_addrs.len())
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

    /// `Document::id` of the document these breakpoints belong to (`None`
    /// until the shell first files them under one).
    pub fn document(&self) -> Option<u64> {
        self.doc
    }

    /// File the breakpoints under the document `doc`, with `disabled` as its
    /// disabled breakpoints (by line; their addresses are resolved once a
    /// program is loaded).
    pub fn adopt(&mut self, doc: u64, disabled: Vec<SavedBreakpoint>) {
        self.doc = Some(doc);
        self.disabled = disabled;
        self.disabled_addrs.clear();
        self.resolved = None;
    }

    /// Resolve the disabled lines in `program` when it is not the program
    /// they were last resolved in: the same word of the same statement (as
    /// [`to_addresses`]), never an address that has an enabled breakpoint
    /// (`enabled`). Lines that no longer generate code are dropped, as enabled
    /// ones are after an assembly.
    pub fn resolve_disabled(&mut self, program: &Arc<Program>, enabled: &BTreeSet<u32>) {
        if self.resolved.as_ref().is_some_and(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(program))) {
            return;
        }
        self.resolved = Some(Arc::downgrade(program));
        if self.disabled.is_empty() && self.disabled_addrs.is_empty() {
            return;
        }
        let addrs: BTreeSet<u32> = to_addresses(program, &self.disabled).difference(enabled).copied().collect();
        self.disabled = to_lines(program, &addrs);
        self.disabled_addrs = addrs;
    }

    /// Forget which program the disabled lines were resolved in, so that the
    /// next [`BreakpointBook::resolve_disabled`] resolves them again.
    pub fn unresolve(&mut self) {
        self.resolved = None;
    }

    /// Turn the breakpoint at `addr` off (`on == false`: out of `enabled`,
    /// which is `machine.breakpoints`, into the disabled set) or back on.
    /// Returns whether anything changed; `lines` and `addrs` follow `enabled`.
    pub fn set_enabled(&mut self, enabled: &mut BTreeSet<u32>, program: &Program, addr: u32, on: bool) -> bool {
        let one: BTreeSet<u32> = [addr].into();
        let changed = if on {
            let found = self.disabled_addrs.remove(&addr);
            if found {
                let line = to_lines(program, &one);
                self.disabled.retain(|b| !line.contains(b));
                enabled.insert(addr);
            }
            found
        } else {
            let found = enabled.remove(&addr);
            if found {
                self.disabled_addrs.insert(addr);
                self.disabled.extend(to_lines(program, &one));
                self.disabled.sort();
                self.disabled.dedup();
            }
            found
        };
        if changed {
            self.addrs = enabled.clone();
            self.lines = to_lines(program, enabled);
        }
        changed
    }

    /// Remove the disabled breakpoint at `addr` (F9 or the gutter on its
    /// line, its ✕ in the window). Returns whether there was one.
    pub fn remove_disabled(&mut self, program: Option<&Program>, addr: u32) -> bool {
        if !self.disabled_addrs.remove(&addr) {
            return false;
        }
        if let Some(program) = program {
            let line = to_lines(program, &[addr].into());
            self.disabled.retain(|b| !line.contains(b));
        }
        true
    }

    /// The disabled breakpoints on the source line `loc` of `program`.
    pub fn disabled_on_line(&self, program: &Program, loc: SourceLoc) -> Vec<u32> {
        self.disabled_addrs.iter().copied().filter(|&a| program.text_at(a).is_some_and(|e| e.loc == loc)).collect()
    }

    /// Forget every breakpoint, enabled and disabled (Clear all). The hit
    /// counts stay: they count stops at addresses, and Undo brings the
    /// breakpoints back.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.addrs.clear();
        self.disabled.clear();
        self.disabled_addrs.clear();
    }
}

/// One row of the Breakpoints window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakpointRow {
    pub addr: u32,
    /// `loop+8`: the nearest label at or before the address, plus the offset.
    pub label: String,
    /// `fact.asm : 34` (the main file by the document's name) or
    /// `lib.asm : 4`; empty when the address is not an instruction.
    pub file_line: String,
    /// The statement, e.g. `addi $t0, $t0, 1`.
    pub source: String,
    pub loc: Option<SourceLoc>,
    /// The breakpoint is on (not disabled).
    pub enabled: bool,
    /// Stops here since the last load, assembly or Reset; `None` while no
    /// program is loaded (shown as "—").
    pub hits: Option<u32>,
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

/// The rows of the Breakpoints window, in address order: the enabled
/// breakpoints (`enabled`, which is `machine.breakpoints`) and the book's
/// disabled ones. `main_name` names the main file (the document's display name).
pub fn rows(
    program: Option<&Program>,
    enabled: &BTreeSet<u32>,
    book: &BreakpointBook,
    main_name: &str,
) -> Vec<BreakpointRow> {
    let all: BTreeSet<u32> = enabled.union(&book.disabled_addrs).copied().collect();
    all.into_iter()
        .map(|addr| {
            let on = enabled.contains(&addr);
            let hits = program.map(|_| book.hits(addr));
            match program.and_then(|p| p.text_at(addr).map(|e| (p, e))) {
                Some((p, e)) => BreakpointRow {
                    addr,
                    label: label_offset(p, addr),
                    file_line: if e.loc.file == 0 {
                        format!("{main_name} : {}", e.loc.line)
                    } else {
                        format!("{} : {}", file_name(p, e.loc.file), e.loc.line)
                    },
                    source: if e.expansion_index == 0 {
                        e.source.clone()
                    } else {
                        format!("{} (word {} of {})", e.source, e.expansion_index + 1, e.expansion_len)
                    },
                    loc: Some(e.loc),
                    enabled: on,
                    hits,
                },
                None => BreakpointRow {
                    addr,
                    label: program.map(|p| label_offset(p, addr)).unwrap_or_default(),
                    file_line: String::new(),
                    source: String::new(),
                    loc: None,
                    enabled: on,
                    hits,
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
    /// Draw the window while open (WN §9); returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut crate::dialogs::WindowCtx) -> Vec<BreakpointEvent> {
        if !self.open {
            return Vec::new();
        }
        let program = wcx.machine.program.as_deref();
        let list = rows(program, &wcx.machine.breakpoints, wcx.breakpoints, wcx.file_label);
        let pending = if program.is_none() { wcx.breakpoints.total() } else { 0 };
        let view = window::View {
            rows: &list,
            total: wcx.breakpoints.total().max(list.len()),
            pending,
            hot: window::hot_addr(wcx.run_view, wcx.ui.running, wcx.machine.cpu.pc),
        };
        let anchor = window::anchor(ctx, wcx.workspace);
        window::show(ctx, &mut self.open, &view, anchor)
    }
}

#[cfg(test)]
mod tests;
