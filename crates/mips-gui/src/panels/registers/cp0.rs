//! The CP0 registers tab (RB §5, boards DockRunBottomCp0, EdgeRunBottomCp0).
//!
//! An optional banner tinted by the state ([`cp0_notes`]), then four cards —
//! Status ($12), Cause ($13), EPC ($14) and BadVAddr ($8) — each with its
//! name (a link to the Reference), number and hex value, the bit fields as
//! chips and a note on what the value means right now. A hot card (the
//! register that explains a stop) has a 2 px `error` border on `bad_bg` and
//! a bold value. Below the cards, whether the program has a handler.
//!
//! Values edit in the shared popover (double-click, or right-click ▸ Edit
//! value) and the IE, EXL, UM and BD chips toggle their bit; the IM chip
//! opens eight toggles. Everything writes through `Machine::edit_registers`,
//! so Back undoes it. The IP chips mirror the interrupt lines and do not
//! click ([`MIRRORED_IP_HINT`]).

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use super::cp0_notes::{self, CardNotes, ChipKey, ChipTone, Inputs};
use super::model;
#[cfg(test)]
use super::model::BitField;
use super::popover;
use super::{Editing, F6_PAUSES, PAUSE_TO_EDIT, RegKey, RegTab, View, int_tooltip, value_menu};
use crate::format::{self, NumFormat};
use crate::panels::{Action, PanelCtx, RefTarget, TabBadge};
use crate::theme::Palette;
use crate::wb::button::checkbox16;
use crate::wb::chip::{ChipKind, chip_look};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, banner, menu, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Galley, Margin, Popup, PopupCloseBehavior, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextWrapMode, Ui, vec2,
};
use mips_core::RegTarget;
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, cp0_name};

/// The CP0 tab's badge (● error / ● handler / ◐ masked interrupt, RB §2.2).
pub fn badge(cx: &PanelCtx) -> Option<TabBadge> {
    let inputs = Inputs::of(cx.machine, cx.run_view, cx.settings.reg_names);
    let mark = cp0_notes::classify(&inputs).badge_mark()?;
    Some(TabBadge { text: None, mark: Some(mark) })
}

/// Why the Cause.IP chips cannot be clicked.
pub const MIRRORED_IP_HINT: &str = "Read-only: the pending-interrupt bits mirror the interrupt lines. The simulator \
                                    sets them again before every instruction from the keyboard and display devices \
                                    and from what the program wrote with mtc0 (IP1 and IP0 only), so a click here \
                                    would be undone at once.";

/// The last line of a toggle chip's tooltip while paused.
pub const CLICK_TO_TOGGLE: &str = "Click to toggle this bit.";
/// … while running.
pub const PAUSE_TO_TOGGLE: &str = "Pause the program to toggle bits.";
/// The no-program line above the cards.
pub const NO_PROGRAM: &str = "No program loaded · these are the reset values · assemble (F3) to start";

/// Cause.IP7..IP0 are recomputed from the interrupt lines before every
/// instruction (`Machine::mirror_interrupt_lines`), so toggling them would
/// have no effect.
#[cfg(test)]
pub fn is_mirrored_bit(reg: usize, f: &BitField) -> bool {
    reg == CP0_CAUSE && f.is_flag() && (8..=15).contains(&f.lo)
}

/// The bit a toggle chip flips (and its field name), `None` for the others.
pub fn chip_bit(key: ChipKey) -> Option<(usize, u32, &'static str)> {
    use mips_core::cpu::{cause, status};
    match key {
        ChipKey::Ie => Some((CP0_STATUS, status::IE, "IE")),
        ChipKey::Exl => Some((CP0_STATUS, status::EXL, "EXL")),
        ChipKey::Um => Some((CP0_STATUS, status::UM, "UM")),
        ChipKey::Bd => Some((CP0_CAUSE, cause::BD, "BD")),
        _ => None,
    }
}

/// The log line of a bit toggle: "Status.IE set to 0 (Status = 0x0000ff10)."
pub fn toggle_message(reg: usize, field: &str, bit: bool, value: u32) -> String {
    let name = cp0_name(reg);
    format!("{name}.{field} set to {} ({name} = {}).", u8::from(bit), format::hex32(value))
}

/// The CP0 tab's view.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cp0Panel;

impl Cp0Panel {
    pub fn new() -> Self {
        Self
    }

    /// Banner, the four cards and the handler sentence.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, bounds: Rect) {
        editing.notice_ui(ui);
        let inputs = Inputs {
            machine: cx.machine,
            cpu: &view.cpu,
            last_exception: cx.run_view.last_exception,
            rewound: cx.machine.stats.instructions < cx.run_view.newest_step,
            names: view.names,
        };
        let notes = cp0_notes::notes(&inputs);
        let no_program = cx.machine.program.is_none();
        let s = metrics(ui).s;
        egui::ScrollArea::vertical().id_salt("mips-cp0-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0 * s;
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            if no_program {
                text::label_with_glyphs(ui, TypeRole::Caption, NO_PROGRAM, view.pal.muted);
            }
            if let Some(b) = &notes.banner {
                banner::notice(ui, b.role, None, &b.text);
            }
            for card in &notes.cards {
                self.card(ui, cx, view, editing, card);
            }
            if let Some(footer) = notes.footer {
                text::label_with_glyphs(ui, TypeRole::Caption, footer, view.pal.muted);
            }
        });
        editing.popover_ui(ui, cx, RegTab::Cp0, bounds);
    }

    /// One register card: header, chips, note.
    fn card(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, card: &CardNotes) {
        let p = &view.pal;
        let s = metrics(ui).s;
        let (stroke, fill) =
            if card.hot { (Stroke::new(2.0, p.error), p.bad_bg) } else { (Stroke::new(1.0, p.border), p.panel) };
        let margin = Margin::symmetric((10.0 * s).round() as i8, (5.0 * s).round() as i8);
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(p.radius))
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                header(ui, cx, view, editing, card);
                if !card.chips.is_empty() {
                    ui.add_space(3.0 * s);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0 * s, 4.0 * s);
                        for c in &card.chips {
                            let response = bit_chip(ui, &c.label, c.tone);
                            chip_actions(ui, cx, view, editing, c.key, response);
                        }
                    });
                }
                if !card.note.is_empty() {
                    ui.add_space(2.0 * s);
                    text::label_with_glyphs(ui, TypeRole::Caption, &card.note, p.body);
                }
            });
    }
}

/// The baseline of a galley's first row (from its top).
fn baseline(g: &Galley) -> f32 {
    g.rows.first().and_then(|r| r.row.glyphs.first().map(|gl| r.pos.y + gl.pos.y)).unwrap_or(g.size().y)
}

/// Name (a link to the Reference), muted number and the right-aligned hex
/// value, on one baseline (gap 8).
fn header(ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, card: &CardNotes) {
    let p = &view.pal;
    let s = metrics(ui).s;
    let n = card.reg;
    let name = cp0_name(n);
    let value = view.cpu.cp0[n];
    let prev = view.prev.cp0[n];
    let changed = view.highlight && value != prev;
    // A hot card's bold value already stands out: no changed fill on `bad_bg`.
    let marked = changed && !card.hot;
    let layout = |ui: &Ui, job: egui::text::LayoutJob| ui.ctx().fonts_mut(|f| f.layout_job(job));
    let title = layout(ui, text::job(ui, TypeRole::CardTitle, name, p.ink));
    let number = layout(ui, text::job(ui, TypeRole::Micro, &format!("${n}"), p.muted));
    let weight = if card.hot { Weight::Bold } else { Weight::Regular };
    let font = text::font_weighted(ui, TypeRole::Input, weight);
    let ink = if marked { p.chg_value } else { p.ink };
    let shown = layout(
        ui,
        egui::text::LayoutJob::single_section(format::hex32(value), text::format_with(font, TypeRole::Input, ink)),
    );
    let galleys = [&title, &number, &shown];
    let asc = galleys.iter().map(|g| baseline(g)).fold(0.0, f32::max);
    let height = galleys.iter().map(|g| asc - baseline(g) + g.size().y).fold(0.0, f32::max);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let at = |g: &Galley, x: f32| Rect::from_min_size(egui::pos2(x, row.top() + asc - baseline(g)), g.size());
    let title_rect = at(&title, row.left());
    let number_rect = at(&number, title_rect.right() + 8.0 * s);
    let value_rect = at(&shown, row.right() - shown.size().x);
    if ui.is_rect_visible(row) {
        let painter = ui.painter();
        painter.galley(title_rect.min, title.clone(), p.ink);
        painter.galley(number_rect.min, number.clone(), p.muted);
        if marked {
            painter.rect_filled(value_rect.expand2(vec2(2.0, 0.0)), 0.0, p.chg_bg);
        }
        painter.galley(value_rect.min, shown.clone(), ink);
    }

    let target = model::cp0_reference(n);
    let resp = ui
        .interact(title_rect, ui.id().with(("mips-cp0-name", n)), Sense::click())
        .on_hover_ui(|ui| {
            let role = model::cp0_role(n);
            ui.set_max_width(380.0);
            ui.label(RichText::new(name).strong());
            ui.label(&role.usage);
            let hint = match target {
                RefTarget::Register(_) => "Click to open its page in the Reference.",
                _ => "Click to read about exceptions and interrupts in the Reference.",
            };
            ui.label(RichText::new(hint).small().color(p.muted));
        })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        cx.act(Action::ShowReference(target.clone()));
    }

    let resp = ui.interact(value_rect, ui.id().with(("mips-cp0-value", n)), Sense::click());
    let key = RegKey::Cp0(n);
    if editing.editing(key) {
        editing.anchor(key, value_rect);
    }
    if resp.double_clicked() {
        editing.begin(ui, view, key, value_rect, NumFormat::Hex);
    }
    let role = model::cp0_role(n);
    let extra = value_extra(view, n, value);
    let title = format!("{name}  (CP0 register ${n})");
    let resp = resp.on_hover_ui(|ui| {
        int_tooltip(ui, view, &title, &role, value, prev, changed, &extra);
        ui.label(RichText::new(view.edit_hint()).small().color(p.muted));
    });
    menu::context_menu(&resp, 260.0, |ui| value_menu(ui, cx, view, editing, (key, name, value_rect)));
}

/// The extra tooltip lines of a value (what today's view said).
fn value_extra(view: &View, n: usize, value: u32) -> Vec<String> {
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
                "Bits 15..8 (IP7..IP0) are set from the interrupt lines before every instruction, so editing them \
                 here does not last."
                    .into(),
            );
        }
        _ => {}
    }
    extra
}

/// The chip font: Mono 11 (RB §5.1).
fn chip_font(ui: &Ui) -> FontId {
    let size = 11.0 * text::scale(ui.style(), true);
    FontId::new(size, text::family(ui.ctx(), true, Weight::Regular))
}

/// The kit tone of a CP0 chip.
pub fn chip_kind(tone: ChipTone) -> ChipKind {
    match tone {
        ChipTone::On => ChipKind::On,
        ChipTone::Off => ChipKind::Off,
        ChipTone::Alert => ChipKind::Alert,
    }
}

/// Border, fill and text colour of a CP0 chip: the kit's On / Off / Alert
/// lines and fills; text `ink`, `error` on Alert (RB §1.3).
pub fn chip_colors(tone: ChipTone, p: &Palette) -> (Stroke, Color32, Color32) {
    let look = chip_look(chip_kind(tone), p, true);
    let fg = if tone == ChipTone::Alert { p.error } else { p.ink };
    (look.border, look.bg, fg)
}

/// A bit chip: Mono 11, padding 0 × 6, the tone's border and fill.
fn bit_chip(ui: &mut Ui, label: &str, tone: ChipTone) -> Response {
    let p = crate::theme::palette(ui);
    let s = metrics(ui).s;
    let (border, bg, fg) = chip_colors(tone, &p);
    let format = TextFormat { font_id: chip_font(ui), color: Color32::PLACEHOLDER, ..Default::default() };
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width());
    // Room for the widest (2 px) border, so every tone has the same size.
    let size = laid.size() + vec2(12.0 * s + 4.0, 3.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, border, StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, fg);
    }
    response
}

/// Tooltips and clicks of a chip.
fn chip_actions(ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, key: ChipKey, resp: Response) {
    let p = &view.pal;
    let status = view.cpu.cp0[CP0_STATUS];
    let cause = view.cpu.cp0[CP0_CAUSE];
    match key {
        ChipKey::Ie | ChipKey::Exl | ChipKey::Um | ChipKey::Bd => {
            let Some((reg, mask, field)) = chip_bit(key) else { return };
            let fields = if reg == CP0_STATUS { model::decode_status(status) } else { model::decode_cause(cause) };
            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                if let Some(f) = fields.iter().find(|f| f.name == field) {
                    ui.label(RichText::new(format!("{} ({}) = {}", f.name, f.bits_text(), f.value)).strong());
                    ui.label(&f.meaning);
                }
                let hint = if view.editable { CLICK_TO_TOGGLE } else { PAUSE_TO_TOGGLE };
                ui.label(RichText::new(hint).small().color(p.muted));
            });
            if resp.clicked() {
                if view.editable {
                    let value = cx.machine.cpu.cp0[reg] ^ mask;
                    let msg = toggle_message(reg, field, value & mask != 0, value);
                    popover::apply(cx, &[(RegTarget::Cp0(reg as u8), value)], msg);
                } else {
                    editing.notify(ui, PAUSE_TO_EDIT, F6_PAUSES);
                }
            }
        }
        ChipKey::Im => {
            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new("IM7..IM0 (bits 15..8)").strong());
                ui.label(format!("Unmasked interrupt lines (IM = 1): {}.", model::line_list(status)));
                ui.label(RichText::new("Click to change the mask line by line.").small().color(p.muted));
            });
            im_popup(cx, view, &resp);
        }
        ChipKey::Ip => {
            resp.on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new("IP7..IP0 (bits 15..8)").strong());
                ui.label(format!("Pending interrupt lines (IP = 1): {}.", model::line_list(cause)));
                ui.label(RichText::new(MIRRORED_IP_HINT).small().color(p.muted));
            });
        }
        ChipKey::ExcCode => {
            let code = (cause & mips_core::cpu::cause::EXC_CODE_MASK) >> mips_core::cpu::cause::EXC_CODE_SHIFT;
            let (mn, desc) = model::exc_code_text(code);
            resp.on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new(format!("ExcCode (bits 6..2) = {code}")).strong());
                ui.label(format!("{code} = {mn}: {desc}."));
            });
        }
        ChipKey::EpcWas => {
            resp.on_hover_text("EPC when the exception was taken: your handler has moved it since.");
        }
        ChipKey::EpcUnchanged => {
            resp.on_hover_text("EPC still points at the instruction that raised the exception, so eret runs it again.");
        }
    }
}

/// The IM chip's popover: eight toggles IM7…IM0, each named by its line.
fn im_popup(cx: &mut PanelCtx, view: &View, resp: &Response) {
    let p = &view.pal;
    Popup::menu(resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).frame(menu::menu_frame(p)).gap(2.0).show(
        |ui| {
            menu::title(ui, "Interrupt mask · Status bits 15..8");
            let status = cx.machine.cpu.cp0[CP0_STATUS];
            ui.add_enabled_ui(view.editable, |ui| {
                for n in (0..8u8).rev() {
                    let mask = 1u32 << (8 + n);
                    let mut on = status & mask != 0;
                    let label = format!("IM{n} · {}", model::interrupt_line_name(n));
                    if checkbox16(ui, &mut on, &label).changed() {
                        let value = status ^ mask;
                        let msg = toggle_message(CP0_STATUS, &format!("IM{n}"), on, value);
                        popover::apply(cx, &[(RegTarget::Cp0(CP0_STATUS as u8), value)], msg);
                    }
                }
            });
            if !view.editable {
                ui.label(RichText::new(PAUSE_TO_TOGGLE).small().color(p.muted));
            }
        },
    );
}
