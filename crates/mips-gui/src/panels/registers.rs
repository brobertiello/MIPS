//! The Registers, FPU and CP0 dock tabs (RB §3–§5).
//!
//! [`RegistersPanel`] holds one view per register file — [`gpr::GprPanel`]
//! (the 32 general-purpose registers plus `pc`, `hi` and `lo` as a grid of
//! cells), [`fpu::FpuPanel`] (`$f0`–`$f31` and the condition flags) and
//! [`cp0::Cp0Panel`] (BadVAddr, Status, Cause and EPC) — and what they
//! share: the values captured once per frame ([`View`], a live snapshot
//! while the program runs at speed), the edit popover ([`Editing`],
//! committing through `Machine::edit_registers` so Back undoes an edit), the
//! "Pause the program…" notice and the right-click menu of a value.
//!
//! Values that changed during the last step / run (compared with
//! `RunInfo::prev_cpu`) are outlined; after an exception the registers the
//! faulting instruction read are outlined as bad ([`explain`]).

pub mod cp0;
pub mod cp0_notes;
pub mod edit;
pub mod explain;
pub mod fault;
pub mod fpu;
pub mod gpr;
pub mod model;
pub mod popover;
#[cfg(test)]
mod shots;
#[cfg(test)]
pub mod test_support;
#[cfg(test)]
mod ui_tests;
pub mod values;

use super::memory::model::describe_pointer;
use super::{Action, PanelCtx, RefTarget};
use crate::format::{self, NumFormat};
use crate::panels::live::LiveSnapshot;
use crate::panels::{Tab, TabBadge};
use crate::run_state::GoalKind;
use crate::theme::{self, Palette};
use crate::wb::menu::{self, MenuItem};
use crate::wb::tabs::{SegStyle, segmented};
use crate::wb::text::{self, Weight};
use crate::wb::{Role, TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Color32, Margin, Rect, RichText, Sense, Ui};
use explain::{NoteInputs, RegContext};
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{cp0_name, fpr_name, gpr_display, gpr_name};
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::{Machine, Program, RegTarget};
use model::{RegRole, Special};
use popover::{EditKind, EditPopover, PopoverOutcome};
use std::sync::Arc;

/// Which register file the switched view ([`RegistersPanel::ui`]) shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RegTab {
    /// General-purpose registers, PC, HI, LO.
    #[default]
    Integer,
    /// Coprocessor 1 (FPU).
    Float,
    /// Coprocessor 0 (exceptions).
    Cp0,
}

/// The value being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegKey {
    Gpr(usize),
    Special(Special),
    /// Raw bits of `$f{n}`.
    FprBits(usize),
    /// `$f{n}` as a single-precision float.
    FprSingle(usize),
    /// The double in `$f{n}` / `$f{n+1}` (n even).
    FprDouble(usize),
    Cp0(usize),
}

impl RegKey {
    /// The register file (view) the value belongs to.
    pub fn tab(self) -> RegTab {
        match self {
            RegKey::Gpr(_) | RegKey::Special(_) => RegTab::Integer,
            RegKey::FprBits(_) | RegKey::FprSingle(_) | RegKey::FprDouble(_) => RegTab::Float,
            RegKey::Cp0(_) => RegTab::Cp0,
        }
    }

    /// The register an edit of this value writes (the even register of a double).
    pub fn target(self) -> RegTarget {
        match self {
            RegKey::Gpr(i) => RegTarget::Gpr(i as u8 & 31),
            RegKey::Special(Special::Pc) => RegTarget::Pc,
            RegKey::Special(Special::Hi) => RegTarget::Hi,
            RegKey::Special(Special::Lo) => RegTarget::Lo,
            RegKey::FprBits(i) | RegKey::FprSingle(i) => RegTarget::Fpr(i as u8 & 31),
            RegKey::FprDouble(i) => RegTarget::Fpr(i as u8 & 30),
            RegKey::Cp0(n) => RegTarget::Cp0(n as u8 & 31),
        }
    }

    /// Current raw value (32 bits; doubles give the low word).
    pub fn value(self, cpu: &CpuState) -> u32 {
        match self {
            RegKey::Gpr(i) => cpu.reg(i),
            RegKey::Special(Special::Pc) => cpu.pc,
            RegKey::Special(Special::Hi) => cpu.hi,
            RegKey::Special(Special::Lo) => cpu.lo,
            RegKey::FprBits(i) | RegKey::FprSingle(i) => cpu.fpr[i & 31],
            RegKey::FprDouble(i) => cpu.fpr[i & 30],
            RegKey::Cp0(n) => cpu.cp0[n & 31],
        }
    }
}

/// How long the "Pause the program…" notice stays, in seconds (RB §3.5).
pub const NOTICE_SECS: f64 = 6.0;
/// Double-clicking a value while the program runs.
pub const PAUSE_TO_EDIT: &str = "Pause the program to edit registers.";
/// The tail of [`PAUSE_TO_EDIT`].
pub const F6_PAUSES: &str = "F6 pauses";
/// Editing `$zero`.
pub const ZERO_IS_FIXED: &str = "$zero is hard-wired to 0 and cannot be changed.";
/// The tab-bar badge while values are a live snapshot (RB §2.3).
pub const LIVE_SNAPSHOT: &str = "● live snapshot";
/// Its tooltip.
pub const LIVE_SNAPSHOT_TIP: &str = "Values refresh 4× a second while running at max speed. Pause (F6) to edit.";

/// What the views draw from the machine; a live snapshot while the program
/// runs at speed (RB §2.4).
#[derive(Clone, Debug)]
pub struct Snap {
    pub cpu: CpuState,
    pub heap_ptr: u32,
    /// Disassembly of the instruction at PC.
    pub pc_instr: Option<String>,
    /// Source statement and line of the instruction at PC.
    pub pc_source: Option<String>,
}

impl Snap {
    /// The machine's registers now.
    pub fn of(machine: &Machine, names: bool) -> Self {
        let cpu = machine.cpu;
        let program = machine.program.clone();
        // Only describe PC's instruction where the assembler (or self-modifying
        // code) put one; elsewhere memory is zero, which would read as `nop`.
        let pc_instr = program.as_deref().filter(|p| p.text_at(cpu.pc).is_some()).and_then(|p| {
            let instr = decode(machine.mem.peek_u32(cpu.pc))?;
            let lookup = |a: u32| p.label_at(a).map(str::to_string);
            let opts = DisasmOptions { reg_names: names, hex_imm: false, symbols: Some(&lookup) };
            Some(disassemble(&instr, cpu.pc, &opts))
        });
        let pc_source =
            program.as_deref().and_then(|p| p.text_at(cpu.pc)).map(|e| format!("line {}: {}", e.loc.line, e.source));
        Self { cpu, heap_ptr: machine.sys.heap_ptr, pc_instr, pc_source }
    }
}

/// Values captured once per frame for drawing.
pub struct View {
    pub pal: Palette,
    pub cpu: CpuState,
    pub prev: CpuState,
    pub highlight: bool,
    pub editable: bool,
    /// `settings.reg_format`.
    pub fmt: NumFormat,
    /// `settings.reg_names`: `$t0` (true) or `$8`.
    pub names: bool,
    pub program: Option<Arc<Program>>,
    pub heap_ptr: u32,
    pub pc_instr: Option<String>,
    pub pc_source: Option<String>,
    pub handler: bool,
    /// Bad / warn outlines and their note.
    pub context: RegContext,
    /// The Registers tab's header note (RB §3.3).
    pub note: String,
}

impl View {
    /// Text and background colours for a value of the CP0 view.
    pub fn colors(&self, changed: bool, muted: bool) -> (Color32, Color32) {
        if changed {
            (self.pal.changed, self.pal.changed_bg)
        } else if muted {
            (self.pal.muted, Color32::TRANSPARENT)
        } else {
            (self.pal.ink, Color32::TRANSPARENT)
        }
    }

    /// The last line of a value's tooltip.
    pub fn edit_hint(&self) -> &'static str {
        if self.editable { "Double-click to edit; right-click for more." } else { PAUSE_TO_EDIT }
    }
}

/// An open edit popover and the value it edits.
#[derive(Clone, Debug)]
pub struct RegEdit {
    pub key: RegKey,
    pub kind: EditKind,
    pub pop: EditPopover,
    /// The last pass a view drew it (an edit whose view is gone closes).
    pub pass: u64,
}

/// A notice shown above a view for [`NOTICE_SECS`].
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub tail: &'static str,
    pub until: f64,
}

/// The edit state the three views share.
#[derive(Clone, Debug, Default)]
pub struct Editing {
    pub edit: Option<RegEdit>,
    pub notice: Option<Notice>,
}

impl Editing {
    /// Whether the popover is open on `key`.
    pub fn editing(&self, key: RegKey) -> bool {
        self.edit.as_ref().is_some_and(|e| e.key == key)
    }

    /// Keep the popover anchored to its cell (which may have scrolled).
    pub fn anchor(&mut self, key: RegKey, rect: Rect) {
        if let Some(e) = self.edit.as_mut().filter(|e| e.key == key) {
            e.pop.anchor = rect;
        }
    }

    /// Show `text` (and a muted `tail`) above the views for [`NOTICE_SECS`].
    pub fn notify(&mut self, ui: &Ui, text: impl Into<String>, tail: &'static str) {
        self.notice = Some(Notice { text: text.into(), tail, until: ui.input(|i| i.time) + NOTICE_SECS });
    }

    /// Draw the notice while it lasts.
    pub fn notice_ui(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        match &self.notice {
            Some(n) if now < n.until => {
                crate::wb::banner::notice_tail(ui, Role::Error, &n.text, n.tail);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((n.until - now).max(0.05)));
            }
            Some(_) => self.notice = None,
            None => {}
        }
    }

    /// Close an edit no view drew in the last pass (its tab was switched away).
    pub fn expire(&mut self, pass: u64) {
        if self.edit.as_ref().is_some_and(|e| e.pass + 1 < pass) {
            self.edit = None;
        }
    }

    /// Open the popover on `key` (anchored below `anchor`), its text in
    /// `fmt`; while running or on `$zero` show why not instead.
    pub fn begin(&mut self, ui: &Ui, view: &View, key: RegKey, anchor: Rect, fmt: NumFormat) {
        if !view.editable {
            self.notify(ui, PAUSE_TO_EDIT, F6_PAUSES);
            return;
        }
        if key == RegKey::Gpr(0) {
            self.notify(ui, ZERO_IS_FIXED, "");
            return;
        }
        let cpu = &view.cpu;
        let (name, kind, text) = match key {
            RegKey::Gpr(i) => (gpr_display(i, view.names), EditKind::Int(fmt), values::edit_text(cpu.reg(i), fmt)),
            RegKey::Special(s) => (s.name().to_string(), EditKind::Int(fmt), values::edit_text(key.value(cpu), fmt)),
            RegKey::FprBits(i) => (format!("${}", fpr_name(i)), EditKind::Bits, format::hex32(cpu.fpr[i & 31])),
            RegKey::FprSingle(i) => {
                (format!("${}", fpr_name(i)), EditKind::Single, values::float_edit_text(cpu.fpr[i & 31]))
            }
            RegKey::FprDouble(i) => {
                let i = i & 30;
                let text = values::double_edit_text(cpu.f64(i).to_bits());
                (format!("${}/${}", fpr_name(i), fpr_name(i + 1)), EditKind::Double, text)
            }
            RegKey::Cp0(n) => (cp0_name(n).to_string(), EditKind::Int(fmt), values::edit_text(cpu.cp0[n & 31], fmt)),
        };
        popover::reset(ui.ctx(), key.target());
        let mut pop = EditPopover::new(key.target(), name, key.value(cpu), anchor);
        pop.text = text;
        self.edit = Some(RegEdit { key, kind, pop, pass: ui.ctx().cumulative_pass_nr() });
    }

    /// Draw the popover when it edits a value of `tab`'s view.
    pub fn popover_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, tab: RegTab, bounds: Rect) {
        let Some(edit) = self.edit.as_mut().filter(|e| e.key.tab() == tab) else { return };
        edit.pass = ui.ctx().cumulative_pass_nr();
        match popover::show_in(ui, &mut edit.pop, cx, edit.kind, bounds) {
            PopoverOutcome::Open => {}
            PopoverOutcome::Saved(_) => self.edit = None,
            PopoverOutcome::Cancelled => {
                let error = edit.pop.error.take();
                self.edit = None;
                if let Some(e) = error {
                    self.notify(ui, format!("Edit cancelled: {e}"), "");
                }
            }
        }
    }
}

/// The Registers, FPU and CP0 tabs.
pub struct RegistersPanel {
    /// The register file of the switched view ([`RegistersPanel::ui`]).
    tab: RegTab,
    pub gpr: gpr::GprPanel,
    pub fpu: fpu::FpuPanel,
    pub cp0: cp0::Cp0Panel,
    pub editing: Editing,
    snapshot: LiveSnapshot<Snap>,
}

impl Default for RegistersPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistersPanel {
    /// The three views, nothing being edited.
    pub fn new() -> Self {
        Self {
            tab: RegTab::Integer,
            gpr: gpr::GprPanel::new(),
            fpu: fpu::FpuPanel::new(),
            cp0: cp0::Cp0Panel::new(),
            editing: Editing::default(),
            snapshot: LiveSnapshot::new(),
        }
    }

    /// The three register files behind an Integer / Floating point /
    /// Coprocessor 0 switch (the dock shows each in a tab of its own).
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let view = self.prepare(ui, cx);
        let bounds = ui.max_rect();
        body(ui, |ui| {
            let mut tab = self.tab;
            let options = [
                (RegTab::Integer, "Integer", None),
                (RegTab::Float, "Floating point", None),
                (RegTab::Cp0, "Coprocessor 0", None),
            ];
            segmented(ui, &mut tab, &options, SegStyle::Chip);
            if tab != self.tab {
                self.tab = tab;
                self.editing.edit = None;
            }
            match self.tab {
                RegTab::Integer => self.gpr.ui(ui, cx, &view, &mut self.editing, bounds),
                RegTab::Float => self.fpu.ui(ui, cx, &view, &mut self.editing, bounds),
                RegTab::Cp0 => self.cp0.ui(ui, cx, &view, &mut self.editing, bounds),
            }
        });
    }

    /// Close what cannot stay open and capture this frame's values.
    fn prepare(&mut self, ui: &Ui, cx: &PanelCtx) -> View {
        if !cx.can_edit_state() {
            self.editing.edit = None;
        }
        self.editing.expire(ui.ctx().cumulative_pass_nr());
        self.view(theme::palette(ui), cx)
    }

    /// This frame's values: a live snapshot (refreshed when `snapshot_gen`
    /// changes) while the program runs at speed, else the machine's.
    fn view(&mut self, pal: Palette, cx: &PanelCtx) -> View {
        let machine = &*cx.machine;
        let names = cx.settings.reg_names;
        let live = cx.run_view.live;
        let snap = if live {
            self.snapshot.get_or_update(cx.run_view.snapshot_gen, || Snap::of(machine, names)).clone()
        } else {
            self.snapshot.invalidate();
            Snap::of(machine, names)
        };
        let context = if live { RegContext::default() } else { explain::reg_context(machine, names) };
        let stepping_over = cx.run_view.goal.as_ref().is_some_and(|g| g.kind == GoalKind::Over);
        let inputs = NoteInputs::of(machine, cx.run.running, stepping_over, context.note.clone());
        View {
            pal,
            cpu: snap.cpu,
            prev: cx.run.prev_cpu,
            highlight: cx.settings.highlight_changes,
            editable: cx.can_edit_state(),
            fmt: cx.settings.reg_format,
            names,
            program: machine.program.clone(),
            heap_ptr: snap.heap_ptr,
            pc_instr: snap.pc_instr,
            pc_source: snap.pc_source,
            handler: machine.exception_handler_present(),
            note: explain::header_note(&inputs),
            context,
        }
    }
}

/// A view's body: padding 8 × 12 (RB §3.1, §4.1).
fn body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let s = metrics(ui).s;
    let margin = Margin::symmetric((12.0 * s).round() as i8, (8.0 * s).round() as i8);
    egui::Frame::NONE.inner_margin(margin).show(ui, add).inner
}

/// Dock hooks (PLAN §3 C18): the Registers, FPU and CP0 tabs.
impl RegistersPanel {
    /// The badge of the Registers, FPU or CP0 tab: CP0's marks (B-CP0); none for the others.
    pub fn badge(&self, tab: Tab, cx: &PanelCtx) -> Option<TabBadge> {
        match tab {
            Tab::Cp0 => cp0::badge(cx),
            _ => None,
        }
    }

    /// Items drawn in the tab bar to the right of the tabs: "● live snapshot"
    /// while the values are a snapshot of a run at speed (RB §2.3).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if cx.run_view.live {
            live_badge(ui);
        }
    }

    /// The Registers tab: the general-purpose registers, PC, HI and LO.
    pub fn gpr_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let view = self.prepare(ui, cx);
        let bounds = ui.max_rect();
        body(ui, |ui| self.gpr.ui(ui, cx, &view, &mut self.editing, bounds));
    }

    /// The FPU tab: `$f0`–`$f31` and the condition flags.
    pub fn fpu_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let view = self.prepare(ui, cx);
        let bounds = ui.max_rect();
        body(ui, |ui| self.fpu.ui(ui, cx, &view, &mut self.editing, bounds));
    }

    /// The CP0 tab: BadVAddr, Status, Cause and EPC with their bits decoded.
    pub fn cp0_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let view = self.prepare(ui, cx);
        let bounds = ui.max_rect();
        body(ui, |ui| self.cp0.ui(ui, cx, &view, &mut self.editing, bounds));
    }
}

/// "● live snapshot": 11 px 600 in `ok`, with its tooltip.
pub fn live_badge(ui: &mut Ui) -> egui::Response {
    let p = theme::palette(ui);
    let font = text::font_weighted(ui, TypeRole::Micro, Weight::SemiBold);
    let format = text::format_with(font, TypeRole::Micro, p.ok);
    let laid = text::layout_glyphs(ui.ctx(), &[(LIVE_SNAPSHOT, format)], TextWrapping::no_max_width());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, p.ok);
    }
    response.on_hover_text(LIVE_SNAPSHOT_TIP)
}

/// One line of `Ui`-role text in `color`, cut to `width`: whole " · "
/// clauses are dropped from the end first ("changed last step are
/// outlined"), then the rest ends in "…".
pub fn note_line(ui: &mut Ui, note: &str, color: Color32, width: f32) -> egui::Response {
    let mut shown = note;
    let fits = |ui: &Ui, t: &str| {
        text::glyph_text(ui, TypeRole::Ui, t, color, TextWrapping::no_max_width()).size().x <= width + 0.5
    };
    while !fits(ui, shown) {
        match shown.rfind(" · ") {
            Some(i) => shown = &shown[..i],
            None => break,
        }
    }
    let laid = text::glyph_text(ui, TypeRole::Ui, shown, color, TextWrapping::truncate_at_width(width.max(1.0)));
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    if shown.len() < note.len() { response.on_hover_text(note) } else { response }
}

/// The tooltip of a register name: what it is for, and the Reference link.
pub fn name_tooltip(ui: &mut Ui, view: &View, name: &str, role: &RegRole, hint: &str) {
    ui.set_max_width(380.0);
    ui.label(RichText::new(name).strong().monospace());
    ui.label(&role.usage);
    if !role.preserved_text().is_empty() {
        ui.label(RichText::new(role.preserved_text()).small().color(view.pal.muted));
    }
    ui.label(RichText::new(hint).small().color(view.pal.muted));
}

/// One `label  value` row of a tooltip grid.
pub fn tip_row(ui: &mut Ui, label: &str, value: String) {
    ui.label(RichText::new(label).weak());
    ui.label(RichText::new(value).monospace());
    ui.end_row();
}

/// Tooltip for an integer register: role, every format, pointer, change.
#[allow(clippy::too_many_arguments)]
pub fn int_tooltip(
    ui: &mut Ui,
    view: &View,
    title: &str,
    role: &RegRole,
    value: u32,
    prev: u32,
    changed: bool,
    extra: &[String],
) {
    ui.set_max_width(420.0);
    ui.label(RichText::new(title).strong());
    ui.label(&role.usage);
    if !role.preserved_text().is_empty() {
        ui.label(RichText::new(role.preserved_text()).small().color(view.pal.muted));
    }
    for line in extra {
        ui.label(line);
    }
    ui.separator();
    egui::Grid::new("reg_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        for (label, text) in values::value_details(value) {
            tip_row(ui, label, text);
        }
        tip_row(ui, "Bytes (sw)", values::le_bytes_text(value));
    });
    if let Some(desc) = describe_pointer(view.program.as_deref(), value, view.heap_ptr) {
        ui.label(format!("As an address it points to {desc}."));
    }
    if changed {
        ui.label(
            RichText::new(format!("Changed in the last step / run (was {} = {}).", format::hex32(prev), prev as i32))
                .color(view.pal.label),
        );
    }
}

/// The right-click menu of an integer value (WN §3 kit): Edit value, the
/// copies, and where the value points (Memory, Text Segment, Stack).
pub fn value_menu(
    ui: &mut Ui,
    cx: &mut PanelCtx,
    view: &View,
    editing: &mut Editing,
    (key, name, anchor): (RegKey, &str, Rect),
) {
    let value = key.value(&view.cpu);
    menu::title(ui, &format!("{name}  {}", format::hex32(value)));
    let editable = view.editable && key != RegKey::Gpr(0);
    let why = if key == RegKey::Gpr(0) { ZERO_IS_FIXED } else { PAUSE_TO_EDIT };
    if menu::item(ui, MenuItem::new("Edit value").enabled(editable).disabled_tooltip(why)).clicked() {
        editing.begin(ui, view, key, anchor, view.fmt);
        ui.close();
    }
    let hex = format::hex32(value);
    if menu::item(ui, MenuItem::new(&format!("Copy {hex}")).rule_above(true)).clicked() {
        ui.ctx().copy_text(hex);
        ui.close();
    }
    let signed = (value as i32).to_string();
    if menu::item(ui, MenuItem::new(&format!("Copy {signed}"))).clicked() {
        ui.ctx().copy_text(signed);
        ui.close();
    }
    let program = view.program.as_deref();
    let mut rule = true;
    if program.is_some() && value >= TEXT_BASE {
        let item = MenuItem::new("Show in Memory")
            .rule_above(rule)
            .tooltip("Treat the value as an address and show that memory.");
        rule = false;
        if menu::item(ui, item).clicked() {
            cx.act(Action::ShowInMemory(value));
            ui.close();
        }
        if program.is_some_and(|p| p.text_at(value).is_some()) {
            let item = MenuItem::new("Show in Text Segment").tooltip("The value is the address of an instruction.");
            if menu::item(ui, item).clicked() {
                cx.act(Action::ShowInText(value));
                ui.close();
            }
        }
    }
    if Segment::of(value) == Segment::Stack {
        let item = MenuItem::new("Show in Stack")
            .rule_above(rule)
            .tooltip("The value is an address in the stack: show it in the Stack tab.");
        if menu::item(ui, item).clicked() {
            cx.act(Action::ShowInStack(value));
            ui.close();
        }
    }
}

/// The name a register shows (`$t0`, `$8`, `pc`).
pub fn display_name(key: RegKey, names: bool) -> String {
    match key {
        RegKey::Gpr(i) => gpr_display(i, names),
        RegKey::Special(s) => s.name().to_string(),
        RegKey::FprBits(i) | RegKey::FprSingle(i) | RegKey::FprDouble(i) => format!("${}", fpr_name(i)),
        RegKey::Cp0(n) => cp0_name(n).to_string(),
    }
}

/// The Reference page of a general-purpose or special register.
pub fn reference_of(key: RegKey) -> RefTarget {
    match key {
        RegKey::Gpr(i) => RefTarget::Register(format!("${}", gpr_name(i))),
        RegKey::Special(s) => RefTarget::Register(s.name().to_string()),
        RegKey::FprBits(i) | RegKey::FprSingle(i) | RegKey::FprDouble(i) => {
            RefTarget::Register(format!("${}", fpr_name(i)))
        }
        RegKey::Cp0(n) => model::cp0_reference(n),
    }
}
