//! GPR, FPU and CP0 register views with formats, change highlighting and editing.
//!
//! Three tabs:
//! * **Integer** - the 32 general-purpose registers plus PC, HI and LO, in
//!   `settings.reg_format` (and optionally a second, "readable" format);
//! * **Floating point** - `$f0..$f31` as raw bits, single and (for even/odd
//!   pairs) double values, plus the eight FPU condition flags;
//! * **Coprocessor 0** - BadVAddr, Status, Cause and EPC with their bit
//!   fields decoded (and clickable to toggle while paused).
//!
//! Values that changed during the last step / run (compared with
//! `RunInfo::prev_cpu`) are highlighted. Double-click a value to edit it while
//! the program is not running; hover anything for an explanation.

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
pub mod test_support;
pub mod values;

use super::memory::model::describe_pointer;
use super::{Action, LogKind, PanelCtx, RefTarget};
use crate::format::{self, NumFormat};
use crate::panels::{Tab, TabBadge};
use crate::theme::{self, Palette};
use edit::{EditEvent, InlineEdit, show_inline_editor};
use eframe::egui::{self, Color32, RichText, Sense};
use mips_core::Program;
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{
    CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, CP0_VISIBLE, cp0_name, fpr_name, gpr_name,
};
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::TEXT_BASE;
use model::{BitField, RegRole, Special};
use std::sync::Arc;

/// Which register file is shown.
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

/// Which value column of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    /// In `settings.reg_format`.
    Primary,
    /// In the complementary format (see [`secondary_format`]).
    Secondary,
}

/// The value being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegKey {
    Gpr(usize, Col),
    Special(Special, Col),
    /// Raw bits of `$f{n}`.
    FprBits(usize),
    /// `$f{n}` as a single-precision float.
    FprSingle(usize),
    /// The double in `$f{n}` / `$f{n+1}` (n even).
    FprDouble(usize),
    Cp0(usize, Col),
}

/// How long a status message stays visible, in seconds.
const NOTICE_SECS: f64 = 8.0;

/// The format of the optional second value column: decimal next to hex or
/// binary, hex next to everything else.
pub fn secondary_format(primary: NumFormat) -> NumFormat {
    match primary {
        NumFormat::Hex | NumFormat::Binary => NumFormat::Signed,
        _ => NumFormat::Hex,
    }
}

/// The Registers tab.
pub struct RegistersPanel {
    tab: RegTab,
    /// Show a second value column in a complementary format.
    show_secondary: bool,
    edit: Option<InlineEdit<RegKey>>,
    /// Status message: text, is-error, visible until (seconds).
    notice: Option<(String, bool, f64)>,
}

impl Default for RegistersPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Values captured once per frame for drawing.
struct View {
    pal: Palette,
    text: Color32,
    cw: f32,
    cpu: CpuState,
    prev: CpuState,
    highlight: bool,
    editable: bool,
    fmt: NumFormat,
    fmt2: NumFormat,
    program: Option<Arc<Program>>,
    heap_ptr: u32,
    /// Disassembly of the instruction at PC.
    pc_instr: Option<String>,
    /// Source statement and line of the instruction at PC.
    pc_source: Option<String>,
    handler: bool,
}

impl View {
    fn fmt_of(&self, col: Col) -> NumFormat {
        match col {
            Col::Primary => self.fmt,
            Col::Secondary => self.fmt2,
        }
    }

    /// Text and background colours for a value.
    fn colors(&self, changed: bool, muted: bool) -> (Color32, Color32) {
        if changed {
            (self.pal.changed, self.pal.changed_bg)
        } else if muted {
            (self.pal.muted, Color32::TRANSPARENT)
        } else {
            (self.text, Color32::TRANSPARENT)
        }
    }

    fn edit_hint(&self) -> &'static str {
        if self.editable {
            "Double-click to edit; right-click for more."
        } else {
            "Pause the program to edit registers."
        }
    }
}

impl RegistersPanel {
    /// A panel showing the integer registers, with a second (decimal) column.
    pub fn new() -> Self {
        Self { tab: RegTab::Integer, show_secondary: true, edit: None, notice: None }
    }

    /// Draw the panel with its Integer / Floating point / Coprocessor 0 switch.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        self.draw(ui, cx, None);
    }

    /// Draw one register file: `Some(tab)` shows that one without the switch
    /// (the Registers, FPU and CP0 dock tabs), `None` the switched one.
    fn draw(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, only: Option<RegTab>) {
        if !cx.can_edit_state() {
            self.edit = None;
        }
        self.toolbar(ui, cx, only);
        let view = self.view(ui, cx);
        self.notice_line(ui, &view);
        if cx.machine.program.is_none() {
            ui.label(
                RichText::new("No program loaded - these are the reset values. Assemble (F3) to start.").weak().small(),
            );
        }
        let tab = only.unwrap_or(self.tab);
        let area = egui::ScrollArea::both().id_salt(("registers_scroll", tab as u8)).auto_shrink([false, false]);
        area.show(ui, |ui| match tab {
            RegTab::Integer => self.integer_tab(ui, cx, &view),
            RegTab::Float => self.float_tab(ui, cx, &view),
            RegTab::Cp0 => self.cp0_tab(ui, cx, &view),
        });
    }

    fn view(&self, ui: &egui::Ui, cx: &PanelCtx) -> View {
        let machine = &*cx.machine;
        let program = machine.program.clone();
        let cpu = machine.cpu;
        // Only describe PC's instruction where the assembler (or self-modifying
        // code) put one; elsewhere memory is zero, which would read as `nop`.
        let pc_instr = machine.program.as_ref().filter(|p| p.text_at(cpu.pc).is_some()).and_then(|_| {
            let instr = decode(machine.mem.peek_u32(cpu.pc))?;
            let p = program.clone();
            let lookup = move |a: u32| p.as_deref().and_then(|p| p.label_at(a)).map(str::to_string);
            let opts = DisasmOptions { reg_names: cx.settings.reg_names, hex_imm: false, symbols: Some(&lookup) };
            Some(disassemble(&instr, cpu.pc, &opts))
        });
        let pc_source =
            program.as_deref().and_then(|p| p.text_at(cpu.pc)).map(|e| format!("line {}: {}", e.loc.line, e.source));
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        View {
            pal: theme::palette(ui),
            text: ui.visuals().text_color(),
            cw: ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0),
            cpu,
            prev: cx.run.prev_cpu,
            highlight: cx.settings.highlight_changes,
            editable: cx.can_edit_state(),
            fmt: cx.settings.reg_format,
            fmt2: secondary_format(cx.settings.reg_format),
            program,
            heap_ptr: machine.sys.heap_ptr,
            pc_instr,
            pc_source,
            handler: machine.exception_handler_present(),
        }
    }

    // ------------------------------------------------------------ toolbar & notices

    /// The switch between the register files (unless `only` fixes one), the
    /// format choices and the change highlighting.
    fn toolbar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, only: Option<RegTab>) {
        ui.horizontal_wrapped(|ui| {
            if only.is_none() {
                self.switcher(ui);
            }
            if only.unwrap_or(self.tab) != RegTab::Float {
                if only.is_none() {
                    ui.separator();
                }
                let fmt = &mut cx.settings.reg_format;
                let combo = egui::ComboBox::from_id_salt("register_format")
                    .selected_text(fmt.label())
                    .width(84.0)
                    .show_ui(ui, |ui| {
                        for f in NumFormat::ALL {
                            ui.selectable_value(fmt, f, f.label());
                        }
                    });
                combo.response.on_hover_text(
                    "How register values are shown. Hex: raw bits; Decimal: signed (two's complement); \
                     Unsigned; Binary: all 32 bits; ASCII: the 4 bytes as characters (lowest first); \
                     Float: the bits read as an IEEE-754 single.",
                );
                let second = secondary_format(cx.settings.reg_format);
                ui.checkbox(&mut self.show_secondary, second.label()).on_hover_text(format!(
                    "Show a second column with every value in {} as well.",
                    second.label().to_lowercase()
                ));
                ui.separator();
            } else if only.is_none() {
                ui.separator();
            }
            ui.checkbox(&mut cx.settings.highlight_changes, "Highlight changes")
                .on_hover_text("Mark values that changed during the last step or run.");
        });
    }

    /// The Integer / Floating point / Coprocessor 0 switch.
    fn switcher(&mut self, ui: &mut egui::Ui) {
        let tabs = [
            (RegTab::Integer, "Integer", "The 32 general-purpose registers, plus PC, HI and LO."),
            (RegTab::Float, "Floating point", "Coprocessor 1 (the FPU): $f0-$f31 and the condition flags."),
            (
                RegTab::Cp0,
                "Coprocessor 0",
                "Exception registers: BadVAddr, Status, Cause and EPC, with their bits decoded.",
            ),
        ];
        for (tab, label, tip) in tabs {
            if ui.selectable_label(self.tab == tab, label).on_hover_text(tip).clicked() && self.tab != tab {
                self.tab = tab;
                self.edit = None;
            }
        }
    }

    fn notice_line(&mut self, ui: &mut egui::Ui, view: &View) {
        let now = ui.input(|i| i.time);
        if let Some((text, error, until)) = &self.notice {
            if now < *until {
                let color = if *error { view.pal.error } else { view.pal.success };
                ui.label(RichText::new(text).color(color).small());
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.05)));
            } else {
                self.notice = None;
            }
        }
    }

    fn set_notice(&mut self, ui: &egui::Ui, text: impl Into<String>, error: bool) {
        self.notice = Some((text.into(), error, ui.input(|i| i.time) + NOTICE_SECS));
    }

    // ------------------------------------------------------------ cells & editing

    /// Draw a value (or its editor). Returns the label's response unless the
    /// editor is open.
    #[allow(clippy::too_many_arguments)]
    fn value_cell(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelCtx,
        view: &View,
        key: RegKey,
        text: String,
        changed: bool,
        muted: bool,
    ) -> Option<egui::Response> {
        if let Some(edit) = self.edit.as_mut().filter(|e| e.key == key) {
            let width = view.cw * (text.chars().count().max(edit.text.chars().count()) as f32 + 2.0).max(14.0);
            let event = show_inline_editor(ui, None, width, edit);
            match event {
                EditEvent::Pending => {}
                EditEvent::Cancel => self.edit = None,
                EditEvent::Commit { by_enter } => self.commit(ui, cx, view, by_enter),
            }
            return None;
        }
        let (fg, bg) = view.colors(changed, muted);
        let rich = RichText::new(text).monospace().color(fg).background_color(bg);
        let resp = ui.add(egui::Label::new(rich).sense(Sense::click()).selectable(false));
        if resp.double_clicked() {
            self.begin_edit(ui, view, key);
        }
        Some(resp)
    }

    /// Current raw value behind a key (32 bits; doubles return the low word).
    fn key_value(cpu: &CpuState, key: RegKey) -> u32 {
        match key {
            RegKey::Gpr(i, _) => cpu.reg(i),
            RegKey::Special(Special::Pc, _) => cpu.pc,
            RegKey::Special(Special::Hi, _) => cpu.hi,
            RegKey::Special(Special::Lo, _) => cpu.lo,
            RegKey::FprBits(i) | RegKey::FprSingle(i) | RegKey::FprDouble(i) => cpu.fpr[i & 31],
            RegKey::Cp0(n, _) => cpu.cp0[n & 31],
        }
    }

    fn begin_edit(&mut self, ui: &egui::Ui, view: &View, key: RegKey) {
        if !view.editable {
            self.set_notice(ui, "Pause the program to edit registers.", true);
            return;
        }
        if key == RegKey::Gpr(0, Col::Primary) || key == RegKey::Gpr(0, Col::Secondary) {
            self.set_notice(ui, "$zero is hard-wired to 0 and cannot be changed.", true);
            return;
        }
        let cpu = &view.cpu;
        let text = match key {
            RegKey::FprBits(i) => format::hex32(cpu.fpr[i & 31]),
            RegKey::FprSingle(i) => values::float_edit_text(cpu.fpr[i & 31]),
            RegKey::FprDouble(i) => values::double_edit_text(cpu.f64(i).to_bits()),
            RegKey::Gpr(_, col) | RegKey::Special(_, col) | RegKey::Cp0(_, col) => {
                values::edit_text(Self::key_value(cpu, key), view.fmt_of(col))
            }
        };
        self.edit = Some(InlineEdit::new(key, text));
    }

    fn commit(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, view: &View, by_enter: bool) {
        let Some(edit) = self.edit.as_mut() else { return };
        let text = edit.text.clone();
        let cpu = &mut cx.machine.cpu;
        let result: Result<String, String> = match edit.key {
            RegKey::Gpr(i, col) => values::parse_input(&text, view.fmt_of(col)).map(|v| {
                cpu.set_reg(i, v);
                format!("${} set to {} ({}).", gpr_name(i), format::hex32(v), v as i32)
            }),
            RegKey::Special(s, col) => values::parse_input(&text, view.fmt_of(col)).map(|v| match s {
                Special::Pc => {
                    cpu.set_pc(v);
                    let mut msg = format!("PC set to {}: execution continues there.", format::hex32(v));
                    if v % 4 != 0 {
                        msg.push_str(" Warning: it is not a multiple of 4, so the next step raises an address error.");
                    } else if v < TEXT_BASE {
                        msg.push_str(" Warning: that is reserved memory, so the next step raises an address error.");
                    }
                    msg
                }
                Special::Hi => {
                    cpu.hi = v;
                    format!("HI set to {}.", format::hex32(v))
                }
                Special::Lo => {
                    cpu.lo = v;
                    format!("LO set to {}.", format::hex32(v))
                }
            }),
            RegKey::FprBits(i) => values::parse_input(&text, NumFormat::Hex).map(|v| {
                cpu.fpr[i & 31] = v;
                format!("${} set to {} ({}).", fpr_name(i), format::hex32(v), format::float_text(f32::from_bits(v)))
            }),
            RegKey::FprSingle(i) => values::parse_f32_input(&text).map(|v| {
                cpu.fpr[i & 31] = v;
                format!("${} set to {} ({}).", fpr_name(i), format::float_text(f32::from_bits(v)), format::hex32(v))
            }),
            RegKey::FprDouble(i) => values::parse_f64_input(&text).map(|bits| {
                let i = i & 30;
                cpu.fpr[i] = bits as u32;
                cpu.fpr[i + 1] = (bits >> 32) as u32;
                format!(
                    "${}/${} set to the double {} (0x{bits:016x}).",
                    fpr_name(i),
                    fpr_name(i + 1),
                    format::double_text(f64::from_bits(bits))
                )
            }),
            RegKey::Cp0(n, col) => values::parse_input(&text, view.fmt_of(col)).map(|v| {
                cpu.cp0[n & 31] = v;
                format!("CP0 {} (${n}) set to {}.", cp0_name(n), format::hex32(v))
            }),
        };
        match result {
            Ok(msg) => {
                cx.log.push(LogKind::Info, msg.clone());
                self.set_notice(ui, msg, false);
                self.edit = None;
            }
            Err(e) if by_enter => edit.refocus(e),
            Err(e) => {
                self.set_notice(ui, format!("Edit cancelled: {e}"), true);
                self.edit = None;
            }
        }
    }

    // ------------------------------------------------------------ integer tab

    fn integer_tab(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View) {
        let cols = if self.show_secondary { 4 } else { 3 };
        egui::Grid::new("gpr_grid").num_columns(cols).striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
            header(ui, "Name", "Register name. Hover for its conventional use; click to open its reference page.");
            header(ui, "No.", "Register number, as used in machine code ($8 = $t0).");
            header(ui, &format!("Value ({})", view.fmt.label()), "Double-click a value to change it while paused.");
            if self.show_secondary {
                header(ui, view.fmt2.label(), "The same value in a second format.");
            }
            ui.end_row();
            for i in 0..32 {
                self.gpr_row(ui, cx, view, i);
                ui.end_row();
            }
            for s in [Special::Pc, Special::Hi, Special::Lo] {
                self.special_row(ui, cx, view, s);
                ui.end_row();
            }
        });
    }

    fn name_cell(ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, name: &str, role: &RegRole, color: Color32) {
        let resp = ui.add(
            egui::Label::new(RichText::new(name).monospace().color(color)).sense(Sense::click()).selectable(false),
        );
        let resp = resp.on_hover_ui(|ui| {
            ui.set_max_width(380.0);
            ui.label(RichText::new(name).strong().monospace());
            ui.label(&role.usage);
            if !role.preserved_text().is_empty() {
                ui.label(RichText::new(role.preserved_text()).small().color(view.pal.muted));
            }
            ui.label(RichText::new("Click to open its page in the Reference.").small().weak());
        });
        if resp.clicked() {
            cx.act(Action::ShowReference(RefTarget::Register(name.to_string())));
        }
    }

    fn gpr_row(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, i: usize) {
        let name = format!("${}", gpr_name(i));
        let role = model::gpr_role(i);
        Self::name_cell(ui, cx, view, &name, &role, view.pal.syn_register);
        ui.label(RichText::new(i.to_string()).monospace().color(view.pal.muted));
        let value = view.cpu.reg(i);
        let prev = view.prev.reg(i);
        let changed = view.highlight && value != prev;
        let columns: &[Col] = if self.show_secondary { &[Col::Primary, Col::Secondary] } else { &[Col::Primary] };
        for &col in columns {
            let text = format::fmt_word(value, view.fmt_of(col));
            let key = RegKey::Gpr(i, col);
            if let Some(resp) = self.value_cell(ui, cx, view, key, text, changed, value == 0) {
                let title = format!("{name}  (register {i})");
                let resp = resp.on_hover_ui(|ui| {
                    int_tooltip(ui, view, &title, &role, value, prev, changed, &[]);
                    let hint = if i == 0 { "Hard-wired to 0: it cannot be edited." } else { view.edit_hint() };
                    ui.label(RichText::new(hint).small().weak());
                });
                resp.context_menu(|ui| self.value_menu(ui, cx, view, key, value));
            }
        }
    }

    fn special_row(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, s: Special) {
        let role = model::special_role(s);
        let color = if s == Special::Pc { view.pal.pc_marker } else { view.pal.syn_register };
        Self::name_cell(ui, cx, view, s.name(), &role, color);
        ui.label(RichText::new("-").monospace().color(view.pal.muted))
            .on_hover_text("Not a numbered general-purpose register.");
        let (value, prev) = match s {
            Special::Pc => (view.cpu.pc, view.prev.pc),
            Special::Hi => (view.cpu.hi, view.prev.hi),
            Special::Lo => (view.cpu.lo, view.prev.lo),
        };
        let changed = view.highlight && value != prev;
        let mut extra: Vec<String> = Vec::new();
        match s {
            Special::Pc => {
                match &view.pc_instr {
                    Some(text) => extra.push(format!("Next instruction: {text}")),
                    None if view.program.is_some() => extra.push(
                        "No assembled instruction at this address: stepping from here stops the program.".to_string(),
                    ),
                    None => {}
                }
                if let Some(src) = &view.pc_source {
                    extra.push(format!("Source {src}"));
                }
                if view.cpu.in_delay_slot {
                    extra.push(format!(
                        "In a branch delay slot: afterwards execution continues at {}.",
                        format::hex32(view.cpu.npc)
                    ));
                }
            }
            Special::Hi | Special::Lo => {
                let wide = ((view.cpu.hi as u64) << 32) | view.cpu.lo as u64;
                extra.push(format!("HI:LO as one 64-bit value: {} (unsigned {}).", wide as i64, wide));
            }
        }
        let columns: &[Col] = if self.show_secondary { &[Col::Primary, Col::Secondary] } else { &[Col::Primary] };
        for &col in columns {
            let text = format::fmt_word(value, view.fmt_of(col));
            let key = RegKey::Special(s, col);
            if let Some(resp) = self.value_cell(ui, cx, view, key, text, changed, value == 0) {
                let title = s.name().to_uppercase();
                let resp = resp.on_hover_ui(|ui| {
                    int_tooltip(ui, view, &title, &role, value, prev, changed, &extra);
                    ui.label(RichText::new(view.edit_hint()).small().weak());
                });
                resp.context_menu(|ui| self.value_menu(ui, cx, view, key, value));
            }
        }
    }

    /// Right-click menu of an integer value.
    fn value_menu(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, key: RegKey, value: u32) {
        if ui.add_enabled(view.editable && !matches!(key, RegKey::Gpr(0, _)), egui::Button::new("Edit value")).clicked()
        {
            self.begin_edit(ui, view, key);
            ui.close();
        }
        ui.separator();
        if ui.button(format!("Copy {}", format::hex32(value))).clicked() {
            ui.ctx().copy_text(format::hex32(value));
            ui.close();
        }
        if ui.button(format!("Copy {}", value as i32)).clicked() {
            ui.ctx().copy_text((value as i32).to_string());
            ui.close();
        }
        let program = view.program.as_deref();
        if program.is_some() && value >= TEXT_BASE {
            ui.separator();
            if ui
                .button("Show in Memory")
                .on_hover_text("Treat the value as an address and show that memory.")
                .clicked()
            {
                cx.act(Action::ShowInMemory(value));
                ui.close();
            }
            if program.is_some_and(|p| p.text_at(value).is_some())
                && ui
                    .button("Show in Text Segment")
                    .on_hover_text("The value is the address of an instruction.")
                    .clicked()
            {
                cx.act(Action::ShowInText(value));
                ui.close();
            }
        }
    }

    // ------------------------------------------------------------ floating-point tab

    fn float_tab(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View) {
        egui::Grid::new("fpr_grid").num_columns(4).striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
            header(ui, "Name", "FPU register. Hover for its conventional use; click to open the reference.");
            header(ui, "Hex (raw bits)", "The 32 bits exactly as stored. Double-click to type new bits.");
            header(ui, "Float", "The bits read as an IEEE-754 single-precision number. Double-click to type a float.");
            header(
                ui,
                "Double (pair)",
                "Even/odd pairs hold one double: low word in the even register, high word in the odd one.",
            );
            ui.end_row();
            for i in 0..32 {
                self.fpr_row(ui, cx, view, i);
                ui.end_row();
            }
        });

        ui.add_space(8.0);
        ui.label(RichText::new("Condition flags").strong()).on_hover_text(
            "Eight true/false flags set by comparisons (c.eq.s, c.lt.d, c.le.s cc, ...) and tested by \
             bc1t / bc1f and movt / movf. Without a number, comparisons use flag 0.",
        );
        ui.horizontal_wrapped(|ui| {
            for cc in 0..8 {
                let mut on = view.cpu.fcc(cc);
                let changed = view.highlight && on != view.prev.fcc(cc);
                let (fg, bg) = view.colors(changed, false);
                let label = RichText::new(format!("cc{cc}")).monospace().color(fg).background_color(bg);
                let resp = ui
                    .add_enabled(view.editable, egui::Checkbox::new(&mut on, label))
                    .on_hover_text(format!(
                        "Flag {cc} is {}. {}\nExample: c.lt.s {cc}, $f0, $f2 sets it when $f0 < $f2; \
                         bc1t {cc}, label branches when it is 1. Click to toggle.",
                        if on { "1 (true)" } else { "0 (false)" },
                        model::fcc_role(cc).usage
                    ))
                    .on_disabled_hover_text("Pause the program to change flags.");
                if resp.changed() {
                    cx.machine.cpu.set_fcc(cc, on);
                    let msg = format!("FPU condition flag {cc} set to {}.", on as u8);
                    cx.log.push(LogKind::Info, msg.clone());
                    self.set_notice(ui, msg, false);
                }
            }
        });
    }

    fn fpr_row(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, i: usize) {
        let name = format!("${}", fpr_name(i));
        let role = model::fpr_role(i);
        Self::name_cell(ui, cx, view, &name, &role, view.pal.syn_register);
        let bits = view.cpu.fpr[i];
        let prev = view.prev.fpr[i];
        let changed = view.highlight && bits != prev;
        let f = f32::from_bits(bits);

        let tooltip = |ui: &mut egui::Ui| {
            ui.set_max_width(420.0);
            ui.label(RichText::new(format!("{name}  (FPU register {i})")).strong());
            ui.label(&role.usage);
            ui.separator();
            egui::Grid::new("fpr_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                tip_row(ui, "Hex", format::hex32(bits));
                tip_row(ui, "Binary", format::bin32(bits));
                tip_row(ui, "Float", format::float_text(f));
                tip_row(ui, "As integer", format!("{} (unsigned {bits})", bits as i32));
            });
            ui.label(values::explain_f32(bits));
            if changed {
                ui.label(RichText::new(format!("Changed from {}.", format::hex32(prev))).color(view.pal.changed));
            }
            ui.label(RichText::new(view.edit_hint()).small().weak());
        };

        if let Some(resp) = self.value_cell(ui, cx, view, RegKey::FprBits(i), format::hex32(bits), changed, bits == 0) {
            resp.on_hover_ui(tooltip);
        }
        if let Some(resp) =
            self.value_cell(ui, cx, view, RegKey::FprSingle(i), format::float_text(f), changed, bits == 0)
        {
            resp.on_hover_ui(tooltip);
        }

        if i.is_multiple_of(2) {
            let d = view.cpu.f64(i);
            let dbits = d.to_bits();
            let dchanged = view.highlight && (bits != prev || view.cpu.fpr[i + 1] != view.prev.fpr[i + 1]);
            let text = format::double_text(d);
            if let Some(resp) = self.value_cell(ui, cx, view, RegKey::FprDouble(i), text, dchanged, dbits == 0) {
                resp.on_hover_ui(|ui| {
                    ui.set_max_width(420.0);
                    ui.label(RichText::new(format!("{name}/${} as a double", fpr_name(i + 1))).strong());
                    egui::Grid::new("fpd_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
                        tip_row(ui, "Value", format::double_text(d));
                        tip_row(ui, "64-bit hex", format!("0x{dbits:016x}"));
                        tip_row(ui, &format!("Low word ({name})"), format::hex32(bits));
                        tip_row(ui, &format!("High word (${})", fpr_name(i + 1)), format::hex32(view.cpu.fpr[i + 1]));
                    });
                    ui.label(values::explain_f64(dbits));
                    ui.label(RichText::new(view.edit_hint()).small().weak());
                });
            }
        } else {
            ui.label(RichText::new(format!("(high word of ${})", fpr_name(i - 1))).small().color(view.pal.muted))
                .on_hover_text(format!(
                    "Odd registers hold the high 32 bits of the double in ${}/{name}.",
                    fpr_name(i - 1)
                ));
        }
    }

    // ------------------------------------------------------------ coprocessor 0 tab

    fn cp0_tab(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View) {
        let cols = if self.show_secondary { 4 } else { 3 };
        egui::Grid::new("cp0_grid").num_columns(cols).striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
            header(ui, "Name", "Coprocessor 0 register. Hover for what it holds.");
            header(ui, "No.", "Register number used with mfc0 / mtc0, e.g. mfc0 $k0, $13 reads Cause.");
            header(ui, &format!("Value ({})", view.fmt.label()), "Double-click a value to change it while paused.");
            if self.show_secondary {
                header(ui, view.fmt2.label(), "The same value in a second format.");
            }
            ui.end_row();
            for n in CP0_VISIBLE {
                self.cp0_row(ui, cx, view, n);
                ui.end_row();
            }
        });

        let status = view.cpu.cp0[CP0_STATUS];
        let cause = view.cpu.cp0[CP0_CAUSE];
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.label(RichText::new("Status ($12)").strong());
            let fields = model::decode_status(status);
            let prev = model::decode_status(view.prev.cp0[CP0_STATUS]);
            self.bit_chips(ui, cx, view, CP0_STATUS, &fields, &prev);
            for f in fields.iter().filter(|f| !f.name.starts_with("IM")) {
                meaning_line(ui, view, f);
            }
            ui.label(format!("Unmasked interrupt lines (IM = 1): {}.", model::line_list(status)));
        });
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.label(RichText::new("Cause ($13)").strong());
            let fields = model::decode_cause(cause);
            let prev = model::decode_cause(view.prev.cp0[CP0_CAUSE]);
            self.bit_chips(ui, cx, view, CP0_CAUSE, &fields, &prev);
            for f in fields.iter().filter(|f| !f.name.starts_with("IP")) {
                meaning_line(ui, view, f);
            }
            ui.label(format!("Pending interrupt lines (IP = 1): {}.", model::line_list(cause)));
            let exl = status & mips_core::cpu::status::EXL != 0;
            if !exl && cause & !mips_core::cpu::cause::IP_MASK == 0 && view.cpu.cp0[CP0_EPC] == 0 {
                ui.label(
                    RichText::new(
                        "No exception has been taken yet: ExcCode and BD only mean something after an \
                         exception or interrupt (when EXL becomes 1).",
                    )
                    .small()
                    .color(view.pal.muted),
                );
            }
        });
        ui.add_space(4.0);
        let handler = if view.handler {
            RichText::new(
                "This program has an exception handler at 0x80000180 (.ktext): exceptions and enabled \
                 interrupts jump there, and eret returns to EPC.",
            )
            .color(view.pal.info)
        } else {
            RichText::new(
                "No exception handler is assembled at 0x80000180 (.ktext): an exception stops the program \
                 with an error message, and interrupts are ignored.",
            )
            .color(view.pal.muted)
        };
        ui.label(handler.small());
    }

    fn cp0_row(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, view: &View, n: usize) {
        let role = model::cp0_role(n);
        let name = cp0_name(n);
        let resp = ui.add(
            egui::Label::new(RichText::new(name).monospace().color(view.pal.syn_register))
                .sense(Sense::click())
                .selectable(false),
        );
        let target = model::cp0_reference(n);
        let resp = resp.on_hover_ui(|ui| {
            ui.set_max_width(380.0);
            ui.label(RichText::new(name).strong());
            ui.label(&role.usage);
            let hint = match target {
                RefTarget::Register(_) => "Click to open its page in the Reference.",
                _ => "Click to read about exceptions and interrupts in the Reference.",
            };
            ui.label(RichText::new(hint).small().weak());
        });
        if resp.clicked() {
            cx.act(Action::ShowReference(target));
        }
        ui.label(RichText::new(format!("${n}")).monospace().color(view.pal.muted));
        let value = view.cpu.cp0[n];
        let prev = view.prev.cp0[n];
        let changed = view.highlight && value != prev;
        let mut extra = Vec::new();
        match n {
            CP0_BADVADDR => {
                extra.push("Only address errors (AdEL / AdES) set it; otherwise it keeps its old value.".into())
            }
            CP0_EPC => {
                if let Some(e) = view.program.as_deref().and_then(|p| p.text_at(value)) {
                    extra.push(format!("Instruction there: line {}: {}", e.loc.line, e.source));
                }
            }
            CP0_CAUSE => {
                let code = (value & mips_core::cpu::cause::EXC_CODE_MASK) >> mips_core::cpu::cause::EXC_CODE_SHIFT;
                let (mn, desc) = model::exc_code_text(code);
                extra.push(format!("ExcCode {code} = {mn}: {desc}."));
                extra.push(
                    "Bits 15..8 (IP7..IP0) are set from the interrupt lines before every instruction, so \
                     editing them here does not last."
                        .into(),
                );
            }
            _ => {}
        }
        let columns: &[Col] = if self.show_secondary { &[Col::Primary, Col::Secondary] } else { &[Col::Primary] };
        for &col in columns {
            let text = format::fmt_word(value, view.fmt_of(col));
            let key = RegKey::Cp0(n, col);
            if let Some(resp) = self.value_cell(ui, cx, view, key, text, changed, value == 0) {
                let title = format!("{name}  (CP0 register ${n})");
                let resp = resp.on_hover_ui(|ui| {
                    int_tooltip(ui, view, &title, &role, value, prev, changed, &extra);
                    ui.label(RichText::new(view.edit_hint()).small().weak());
                });
                resp.context_menu(|ui| self.value_menu(ui, cx, view, key, value));
            }
        }
    }

    /// A row of named bit fields; single bits toggle on click while paused.
    fn bit_chips(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut PanelCtx,
        view: &View,
        reg: usize,
        fields: &[BitField],
        prev: &[BitField],
    ) {
        egui::Grid::new(("cp0_bits", reg)).num_columns(fields.len()).spacing([8.0, 1.0]).show(ui, |ui| {
            for f in fields {
                ui.label(RichText::new(&f.name).small().color(view.pal.muted)).on_hover_text(f.bits_text());
            }
            ui.end_row();
            for (f, p) in fields.iter().zip(prev) {
                let changed = view.highlight && f.value != p.value;
                let text = if f.is_flag() {
                    f.value.to_string()
                } else {
                    format!("{} {}", f.value, model::exc_code_text(f.value).0)
                };
                let (fg, bg) = view.colors(changed, f.value == 0);
                let rich = RichText::new(text).monospace().color(fg).background_color(bg);
                let resp = ui.add(egui::Label::new(rich).sense(Sense::click()).selectable(false));
                let mirrored = is_mirrored_bit(reg, f);
                let toggle = f.is_flag() && view.editable && !mirrored;
                let resp = resp.on_hover_ui(|ui| {
                    ui.set_max_width(360.0);
                    ui.label(RichText::new(format!("{} ({}) = {}", f.name, f.bits_text(), f.value)).strong());
                    ui.label(&f.meaning);
                    if mirrored {
                        ui.label(RichText::new(MIRRORED_IP_HINT).small().weak());
                    } else if toggle {
                        ui.label(RichText::new("Click to toggle this bit.").small().weak());
                    } else if f.is_flag() {
                        ui.label(RichText::new("Pause the program to toggle bits.").small().weak());
                    }
                });
                if resp.clicked() && toggle {
                    cx.machine.cpu.cp0[reg] ^= f.mask();
                    let msg = format!(
                        "{}.{} set to {} ({} = {}).",
                        cp0_name(reg),
                        f.name,
                        f.value ^ 1,
                        cp0_name(reg),
                        format::hex32(cx.machine.cpu.cp0[reg])
                    );
                    cx.log.push(LogKind::Info, msg.clone());
                    self.set_notice(ui, msg, false);
                }
            }
            ui.end_row();
        });
    }
}

/// Why the Cause.IP chips cannot be clicked.
const MIRRORED_IP_HINT: &str = "Read-only: the pending-interrupt bits mirror the interrupt lines. The simulator sets \
                                them again before every instruction from the keyboard and display devices and from \
                                what the program wrote with mtc0 (IP1 and IP0 only), so a click here would be undone \
                                at once.";

/// Cause.IP7..IP0 are recomputed from the interrupt lines before every
/// instruction (`Machine::mirror_interrupt_lines`), so toggling them would
/// have no effect.
fn is_mirrored_bit(reg: usize, f: &BitField) -> bool {
    reg == CP0_CAUSE && f.is_flag() && (8..=15).contains(&f.lo)
}

/// A bold column header with an explanation.
fn header(ui: &mut egui::Ui, text: &str, tip: &str) {
    ui.label(RichText::new(text).strong()).on_hover_text(tip);
}

/// One `label  value` row of a tooltip grid.
fn tip_row(ui: &mut egui::Ui, label: &str, value: String) {
    ui.label(RichText::new(label).weak());
    ui.label(RichText::new(value).monospace());
    ui.end_row();
}

/// `NAME: meaning` line under the bit chips.
fn meaning_line(ui: &mut egui::Ui, view: &View, f: &BitField) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{} = {}", f.name, f.value)).monospace().color(view.pal.syn_register));
        ui.label(&f.meaning);
    });
}

/// Tooltip for an integer register: role, every format, pointer, change.
#[allow(clippy::too_many_arguments)]
fn int_tooltip(
    ui: &mut egui::Ui,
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
                .color(view.pal.changed),
        );
    }
}

/// Dock hooks (PLAN §3 C18): the Registers, FPU and CP0 tabs.
impl RegistersPanel {
    /// The badge of the Registers, FPU or CP0 tab: none yet (B-CP0 gives CP0 its marks).
    pub fn badge(&self, tab: Tab, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = (tab, cx);
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }

    /// The Registers tab: the general-purpose registers, PC, HI and LO (the
    /// FPU and CP0 have tabs of their own, so there is no switch).
    pub fn gpr_ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        self.draw(ui, cx, Some(RegTab::Integer));
    }

    /// The FPU tab: `$f0`–`$f31` and the condition flags.
    pub fn fpu_ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        self.draw(ui, cx, Some(RegTab::Float));
    }

    /// The CP0 tab: BadVAddr, Status, Cause and EPC with their bits decoded.
    pub fn cp0_ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        self.draw(ui, cx, Some(RegTab::Cp0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_format_complements_primary() {
        assert_eq!(secondary_format(NumFormat::Hex), NumFormat::Signed);
        assert_eq!(secondary_format(NumFormat::Binary), NumFormat::Signed);
        for f in [NumFormat::Signed, NumFormat::Unsigned, NumFormat::Ascii, NumFormat::Float] {
            assert_eq!(secondary_format(f), NumFormat::Hex);
        }
    }

    #[test]
    fn key_values_read_the_right_register() {
        let mut cpu = CpuState::reset(TEXT_BASE);
        cpu.set_reg(8, 42);
        cpu.hi = 7;
        cpu.lo = 9;
        cpu.fpr[3] = 0x3fc0_0000;
        cpu.cp0[CP0_EPC] = 0x0040_0010;
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::Gpr(8, Col::Primary)), 42);
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::Special(Special::Pc, Col::Primary)), TEXT_BASE);
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::Special(Special::Hi, Col::Secondary)), 7);
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::Special(Special::Lo, Col::Primary)), 9);
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::FprSingle(3)), 0x3fc0_0000);
        assert_eq!(RegistersPanel::key_value(&cpu, RegKey::Cp0(CP0_EPC, Col::Primary)), 0x0040_0010);
    }

    use super::test_support::{Harness, press, type_text};
    use egui::Key;

    #[test]
    fn every_tab_and_format_draws_and_hovers_without_panicking() {
        let mut h = Harness::new();
        let mut panel = RegistersPanel::new();
        for tab in [RegTab::Integer, RegTab::Float, RegTab::Cp0] {
            panel.tab = tab;
            for fmt in NumFormat::ALL {
                h.settings.reg_format = fmt;
                h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            }
            h.settings.reg_format = NumFormat::Hex;
            h.hover_sweep(|ui, cx| panel.ui(ui, cx));
        }
        panel.show_secondary = false;
        h.settings.highlight_changes = false;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.machine.program = None;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }

    #[test]
    fn cause_ip_bits_are_read_only() {
        for f in model::decode_cause(u32::MAX) {
            assert_eq!(is_mirrored_bit(CP0_CAUSE, &f), f.name.starts_with("IP"), "{}", f.name);
        }
        assert!(model::decode_status(u32::MAX).iter().all(|f| !is_mirrored_bit(CP0_STATUS, f)), "IM bits toggle");

        // Clicking the chips: IP0 stays as the hardware lines say, BD still toggles.
        use crate::panels::text_segment::test_support::{Harness as PaintHarness, loaded_machine, sample_program};
        let mut h = PaintHarness::new(loaded_machine(sample_program())).with_screen_size(1000.0, 1600.0);
        h.machine.cpu.cp0[CP0_CAUSE] = 0;
        let mut panel = RegistersPanel::new();
        panel.tab = RegTab::Cp0;
        h.frames(3, |ui, cx| panel.ui(ui, cx));
        let chip_below = |h: &PaintHarness, name: &str| {
            let label = h.text_rect(name).unwrap_or_else(|| panic!("{name} chip shown"));
            egui::pos2(label.center().x, label.bottom() + label.height() * 0.6)
        };
        let ip0 = chip_below(&h, "IP0");
        h.click_at(ip0, false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.machine.cpu.cp0[CP0_CAUSE], 0, "a click on IP0 has no (short-lived) effect");
        assert!(h.log.entries.is_empty());
        let bd = chip_below(&h, "BD");
        h.click_at(bd, false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.machine.cpu.cp0[CP0_CAUSE], mips_core::cpu::cause::BD, "other bits still toggle");
    }

    /// Open the editor on `key`, type `text`, press Enter.
    fn edit(h: &mut Harness, panel: &mut RegistersPanel, key: RegKey, text: &str) {
        panel.edit = Some(InlineEdit::new(key, "0".to_string()));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![type_text(text), press(Key::Enter)], |ui, cx| panel.ui(ui, cx));
    }

    #[test]
    fn editing_writes_the_cpu() {
        let mut h = Harness::new();
        let mut panel = RegistersPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));

        edit(&mut h, &mut panel, RegKey::Gpr(9, Col::Primary), "123");
        assert!(panel.edit.is_none(), "editor closes after a valid Enter");
        assert_eq!(h.machine.cpu.reg(9), 123);
        assert!(h.log.entries.last().unwrap().text.contains("$t1"));

        edit(&mut h, &mut panel, RegKey::Gpr(9, Col::Secondary), "-1");
        assert_eq!(h.machine.cpu.reg(9), u32::MAX);

        edit(&mut h, &mut panel, RegKey::Special(Special::Lo, Col::Primary), "0x10");
        assert_eq!(h.machine.cpu.lo, 16);

        edit(&mut h, &mut panel, RegKey::Special(Special::Pc, Col::Primary), "0x00400008");
        assert_eq!(h.machine.cpu.pc, TEXT_BASE + 8);
        assert_eq!(h.machine.cpu.npc, TEXT_BASE + 12);

        panel.tab = RegTab::Float;
        edit(&mut h, &mut panel, RegKey::FprSingle(5), "2.5");
        assert_eq!(h.machine.cpu.f32(5), 2.5);
        edit(&mut h, &mut panel, RegKey::FprBits(6), "0x3f800000");
        assert_eq!(h.machine.cpu.f32(6), 1.0);
        edit(&mut h, &mut panel, RegKey::FprDouble(8), "-0.125");
        assert_eq!(h.machine.cpu.f64(8), -0.125);

        panel.tab = RegTab::Cp0;
        edit(&mut h, &mut panel, RegKey::Cp0(CP0_EPC, Col::Primary), "0x00400004");
        assert_eq!(h.machine.cpu.cp0[CP0_EPC], TEXT_BASE + 4);
    }

    #[test]
    fn invalid_input_keeps_the_editor_open_until_escape() {
        let mut h = Harness::new();
        let mut panel = RegistersPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let before = h.machine.cpu.reg(10);
        edit(&mut h, &mut panel, RegKey::Gpr(10, Col::Primary), "banana");
        let open = panel.edit.as_ref().expect("editor stays open");
        assert!(open.error.as_deref().unwrap().contains("Could not understand"));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![press(Key::Escape)], |ui, cx| panel.ui(ui, cx));
        assert!(panel.edit.is_none(), "Escape cancels");
        assert_eq!(h.machine.cpu.reg(10), before);
    }

    #[test]
    fn zero_register_and_running_program_cannot_be_edited() {
        let mut h = Harness::new();
        let mut panel = RegistersPanel::new();
        h.frame(vec![], |ui, cx| {
            panel.ui(ui, cx);
            let view = panel.view(ui, cx);
            panel.begin_edit(ui, &view, RegKey::Gpr(0, Col::Primary));
        });
        assert!(panel.edit.is_none());
        assert!(panel.notice.as_ref().unwrap().0.contains("$zero"));

        panel.edit = Some(InlineEdit::new(RegKey::Gpr(8, Col::Primary), "1".to_string()));
        h.run.running = true;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(panel.edit.is_none(), "running closes the editor");
        h.frame(vec![], |ui, cx| {
            let view = panel.view(ui, cx);
            panel.begin_edit(ui, &view, RegKey::Gpr(8, Col::Primary));
        });
        assert!(panel.edit.is_none());
        assert!(panel.notice.as_ref().unwrap().0.contains("Pause"));
    }
}

/// The Registers, FPU and CP0 dock tabs (PLAN §3 C18).
#[cfg(test)]
mod hook_tests {
    use super::*;
    use crate::panels::testing::regs::Harness;

    const SWITCH: [&str; 3] = ["Integer", "Floating point", "Coprocessor 0"];

    fn shows_switch(h: &Harness) -> bool {
        SWITCH.iter().any(|label| h.texts.iter().any(|t| t == label))
    }

    #[test]
    fn each_tab_shows_its_register_file_without_the_switch() {
        let mut h = Harness::new();
        let mut panel = RegistersPanel::new();
        h.frame(Vec::new(), |ui, cx| panel.gpr_ui(ui, cx));
        h.frame(Vec::new(), |ui, cx| panel.gpr_ui(ui, cx));
        assert!(h.painted("$t0") && h.painted("Highlight changes") && !h.painted("$f0"));
        assert!(!shows_switch(&h), "{:?}", h.texts);
        h.frame(Vec::new(), |ui, cx| panel.fpu_ui(ui, cx));
        h.frame(Vec::new(), |ui, cx| panel.fpu_ui(ui, cx));
        assert!(h.painted("$f0") && !h.painted("$t0"), "{:?}", h.texts);
        assert!(!shows_switch(&h) && !h.painted("Decimal"), "no format choice for the FPU: {:?}", h.texts);
        h.frame(Vec::new(), |ui, cx| panel.cp0_ui(ui, cx));
        h.frame(Vec::new(), |ui, cx| panel.cp0_ui(ui, cx));
        assert!(h.painted("Status") && h.painted("Cause") && !h.painted("$f0"), "{:?}", h.texts);
        assert!(!shows_switch(&h), "{:?}", h.texts);
        // The tabs leave the switched view (`ui`) where it was.
        assert_eq!(panel.tab, RegTab::Integer);
        h.frame(Vec::new(), |ui, cx| panel.ui(ui, cx));
        assert!(shows_switch(&h), "{:?}", h.texts);
        for tab in [Tab::Registers, Tab::Fpu, Tab::Cp0] {
            let mut t = crate::panels::testing::TestCtx::new();
            assert_eq!(panel.badge(tab, &t.cx()), None);
        }
    }
}
