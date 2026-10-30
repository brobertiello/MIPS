//! Run Stack tab: the words of the stack from `$sp` upward.
//!
//! Skeleton (B-MEMORY): the stack view that used to be a mode of the Memory
//! tab, on the shared memory table (`memory::table`) and edit card
//! (`memory::edit`): one word per row with its offset from `$sp`, the
//! current `$fp` frame shaded, saved return addresses and frame pointers
//! guessed, free words below `$sp` on request, editing, the word menu and
//! PageUp / PageDown. B-STACK builds the call frames on it (wave 5).

pub mod frames;
pub mod rows;

use super::memory::edit::PAUSE_TO_EDIT;
use super::memory::model::{StackLayout, describe_pointer, offset_label, right_aligned, stack_layout, word_cell_chars};
use super::memory::table::{
    Cells, FrameData, MenuExtras, Metrics, WordCell, draw_word_cell, paint_cell_text, paint_runs, virtual_table,
};
use super::memory::{format_label, view_range};
use super::{Action, PanelCtx, TabBadge};
use crate::format;
use crate::theme;
use crate::wb::banner::notice_tail;
use crate::wb::button::checkbox16;
use crate::wb::text;
use crate::wb::{Role, TypeRole, metrics};
use eframe::egui::{self, Align, Align2, Color32, Layout, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};
use mips_core::isa::registers::{FP, SP};
use mips_core::layout::{SP_INIT, Segment};

/// Free words listed below `$sp` when "Free space below $sp" is on.
pub const BELOW_WORDS: u32 = 8;

/// A `$fp` further than this above `$sp` is not treated as the current frame.
pub const MAX_FRAME_BYTES: u32 = 64 * 1024;

/// Column positions (x offsets, width) of the stack table.
struct StackCols {
    offset: (f32, f32),
    addr: (f32, f32),
    value: (f32, f32),
    ascii: (f32, f32),
    notes: f32,
    width: f32,
}

fn stack_cols(fmt: format::NumFormat, cw: f32) -> StackCols {
    let mut x = cw * 0.5;
    let offset = (x, 11.0 * cw);
    x += offset.1 + 1.5 * cw;
    let addr = (x, 10.0 * cw);
    x += addr.1 + 1.5 * cw;
    let value = (x, word_cell_chars(fmt).max(8) as f32 * cw);
    x += value.1 + 1.5 * cw;
    // Four characters, but wide enough for the "ASCII" header.
    let ascii = (x, 5.0 * cw);
    x += ascii.1 + 1.5 * cw;
    StackCols { offset, addr, value, ascii, notes: x, width: x + 16.0 * cw }
}

fn sub(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w, row.height()))
}

/// The current frame `[$sp, $fp)`, if `$fp` looks like it marks one.
fn frame_range(sp: u32, fp: u32) -> Option<(u32, u32)> {
    let (sp, fp) = (sp & !3, fp & !3);
    (fp > sp && fp - sp <= MAX_FRAME_BYTES).then_some((sp, fp))
}

/// The Stack tab of the Run dock.
#[derive(Default)]
pub struct StackPanel {
    /// Row to scroll to the top next frame.
    scroll_to_row: Option<usize>,
    /// First visible row last frame.
    top_row: usize,
    /// Fully visible rows last frame.
    visible_rows: usize,
    /// Also list a few free words below `$sp`.
    below: bool,
    /// The pointer was over the table last frame (for PageUp/PageDown keys).
    hovered: bool,
    /// Selection, edit and refused edit.
    cells: Cells,
    /// Height of the edit card last frame.
    card_h: f32,
}

impl std::fmt::Debug for StackPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StackPanel").finish_non_exhaustive()
    }
}

impl StackPanel {
    pub fn new() -> Self {
        Self { scroll_to_row: Some(0), visible_rows: 16, ..Self::default() }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let target = cx.nav.stack_addr.take();
        let s = metrics(ui).s;
        let outer = ui.available_rect_before_wrap();
        let inner = outer.shrink2(vec2(12.0 * s, 8.0 * s));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
            if cx.machine.program.is_none() {
                let muted = theme::palette(ui).muted;
                text::label_with_glyphs(ui, TypeRole::Ui, "Assemble the program (F3) to see its stack.", muted);
                return;
            }
            ui.push_id("stack", |ui| self.body(ui, cx, target));
        });
        self.keyboard_paging(ui);
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx, target: Option<u32>) {
        let fd = FrameData::with_metrics(ui, cx, Metrics::of(ui, TypeRole::Values));
        let pal = fd.pal;
        let (sp, fp) = (fd.cpu.reg(SP), fd.cpu.reg(FP));
        let (sp_color, fp_color) = (pal.fields[1], pal.fields[4]);
        let layout = stack_layout(sp, fp, if self.below { BELOW_WORDS } else { 0 });
        let frame = frame_range(sp, fp);
        if let Some(addr) = target {
            // "Show in Stack": the word's row, two rows of context above it.
            let row = (addr & !3).wrapping_sub(layout.start) / 4;
            if (row as usize) < layout.rows {
                self.scroll_to_row = Some((row as usize).saturating_sub(2));
            }
            self.cells.selected = Some(addr);
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("$sp = {}", format::hex32(sp))).monospace().color(sp_color))
                .on_hover_text("Stack pointer: the lowest address in use. Pushing = subtract from $sp, then store.");
            ui.label(RichText::new(format!("$fp = {}", format::hex32(fp))).monospace().color(fp_color))
                .on_hover_text("Frame pointer: functions that use one set it to the base of their stack frame.");
            if sp <= SP_INIT && Segment::of(sp) == Segment::Stack {
                let used = SP_INIT - sp;
                ui.label(RichText::new(format!("in use: {used} bytes ({} words)", used / 4)).color(pal.muted))
                    .on_hover_text(format!(
                        "Distance from the initial stack pointer {} down to $sp.",
                        format::hex32(SP_INIT)
                    ));
            }
            if let Some((lo, hi)) = frame {
                ui.label(RichText::new(format!("frame: {} bytes", hi - lo)).color(pal.muted))
                    .on_hover_text("Size of the current frame, from $sp up to $fp (shaded rows).");
            }
            let toggle = checkbox16(ui, &mut self.below, "Free space below $sp").on_hover_text(format!(
                "Also list the {BELOW_WORDS} words just below $sp - where the next push will go."
            ));
            if toggle.changed() {
                self.scroll_to_row = Some(0);
            }
        });
        if self.cells.notice_showing(ui) {
            notice_tail(ui, Role::Error, PAUSE_TO_EDIT, "F6 pauses");
        }

        let had = self.cells.begin_table(cx);
        let gap = ui.spacing().item_spacing.y;
        let card = if self.cells.edit.is_some() { self.card_h + gap } else { 0.0 };
        let table_h = (ui.available_height() - card).max(fd.m.row_h * 4.0);
        let width = ui.available_width();
        let cols = stack_cols(fd.fmt, fd.m.cw);
        let scroll = self.scroll_to_row.take();
        let header_font = fd.m.font.clone();
        let fmt = fd.fmt;
        let out = ui
            .allocate_ui_with_layout(vec2(width, table_h), Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(vec2(width, table_h));
                virtual_table(
                    ui,
                    "memory_stack",
                    layout.rows,
                    &fd.m,
                    cols.width,
                    scroll,
                    |ui, r, rect| self.draw_row(ui, cx, &fd, &cols, &layout, frame, r, rect),
                    |painter, rect| {
                        let muted = pal.muted;
                        paint_cell_text(painter, sub(rect, cols.offset), "Offset", &header_font, muted, true);
                        paint_cell_text(painter, sub(rect, cols.addr), "Address", &header_font, muted, false);
                        let value = sub(rect, cols.value);
                        paint_cell_text(painter, value, fmt.label(), &header_font, muted, right_aligned(fmt));
                        paint_cell_text(painter, sub(rect, cols.ascii), "ASCII", &header_font, muted, false);
                        let notes = (cols.notes, rect.width() - cols.notes);
                        paint_cell_text(painter, sub(rect, notes), "Notes", &header_font, muted, false);
                    },
                )
            })
            .inner;
        self.cells.end_table(had);
        self.top_row = out.top_row;
        self.visible_rows = out.visible_rows;
        self.hovered = out.hovered;
        let shown = out.visible_rows.min(layout.rows.saturating_sub(out.top_row));
        cx.nav.memory_view = Some(view_range(layout.addr(out.top_row), shown as u64 * 4));
        if let Some(addr) = self.cells.follow.take() {
            cx.act(Action::ShowInMemory(addr));
        }

        let place = self.cells.edit.as_ref().map(|e| {
            let off = offset_label("$sp", e.key.addr(), layout.sp);
            format!("{off} · {}", format_label(ui.ctx(), cx.settings.mem_format))
        });
        if let Some(place) = place
            && let Some(h) = self.cells.card(ui, cx, &place)
            && (h - self.card_h).abs() > 0.5
        {
            self.card_h = h;
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        fd: &FrameData,
        cols: &StackCols,
        layout: &StackLayout,
        frame: Option<(u32, u32)>,
        r: usize,
        rect: Rect,
    ) {
        let addr = layout.addr(r);
        let value = cx.machine.mem.peek_u32(addr);
        let written = (0..4).any(|k| fd.written(addr.wrapping_add(k)));
        let free = addr < layout.sp;
        let in_frame = frame.is_some_and(|(lo, hi)| addr >= lo && addr < hi);
        let fp = fd.cpu.reg(FP);
        let fp_near = Segment::of(fp) == Segment::Stack && addr.abs_diff(fp & !3) <= 256;
        let painter = ui.painter().clone();
        let pal = &fd.pal;
        let colors = [pal.fields[1], pal.fields[4], pal.fields[2]];

        if in_frame {
            painter.rect_filled(rect, 0.0, pal.raised);
        }

        // Offset from $sp.
        let offset_text = offset_label("$sp", addr, layout.sp);
        let offset_color = if addr == layout.sp {
            colors[0]
        } else if free {
            pal.muted
        } else {
            pal.ink
        };
        paint_cell_text(&painter, sub(rect, cols.offset), &offset_text, &fd.m.font, offset_color, true);

        // Address.
        paint_cell_text(&painter, sub(rect, cols.addr), &format::hex32(addr), &fd.m.font, pal.muted, false);

        // Value (shared word cell: states, tooltip, editing, context menu).
        let mut extra = vec![format!("Offset from $sp: {offset_text}.")];
        if fp_near {
            extra.push(format!("Offset from $fp: {}.", offset_label("$fp", addr, fp & !3)));
        }
        if free {
            extra.push("Below $sp: free space - not part of any frame yet.".to_string());
        }
        let w = WordCell { addr, value, written, right: right_aligned(fd.fmt) };
        let extras = MenuExtras { show_in_memory: true };
        let cell = sub(rect, cols.value);
        let editor = draw_word_cell(&mut self.cells, ui, cx, fd, &painter, cell, w, &extra, extras);

        // The word as four characters.
        let ascii_rect = sub(rect, cols.ascii);
        for (k, b) in value.to_le_bytes().into_iter().enumerate() {
            let x = ascii_rect.left() + k as f32 * fd.m.cw;
            let color = if written {
                let mark = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(fd.m.cw, rect.height() - 2.0));
                painter.rect_filled(mark, 0.0, pal.hi_bg);
                pal.chg_value
            } else {
                fd.value_color(!(0x20..0x7f).contains(&b))
            };
            painter.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, format::printable(b), fd.m.font.clone(), color);
        }

        // Notes.
        let mut runs: Vec<(String, Color32)> = Vec::new();
        for (&(name, v), &color) in fd.pointers.iter().zip(&colors) {
            if v.wrapping_sub(addr) < 4 {
                runs.push((format!("◀{name}"), color));
            }
        }
        if fp_near && addr != fp & !3 {
            runs.push((offset_label("$fp", addr, fp & !3), pal.muted));
        }
        let program = fd.program.as_deref();
        let pointer = if free { None } else { describe_pointer(program, value, fd.heap_ptr) };
        let mut hint = None;
        if let Some(desc) = &pointer {
            let note = if desc.starts_with("code") {
                hint = Some("Points into code: probably a saved return address ($ra) pushed by a function.");
                format!("→ {desc} (saved $ra?)")
            } else if desc == "stack" {
                hint =
                    Some("Points into the stack: probably a saved frame pointer ($fp) or a stack variable's address.");
                "→ stack (saved $fp?)".to_string()
            } else {
                format!("→ {desc}")
            };
            runs.push((note, pal.info));
        }
        if free && runs.is_empty() {
            runs.push(("free".to_string(), pal.muted));
        }
        if !runs.is_empty() {
            let notes_rect = Rect::from_min_max(pos2(rect.left() + cols.notes, rect.top()), rect.right_bottom());
            paint_runs(ui, &painter, notes_rect, pos2(notes_rect.left(), rect.center().y), &runs, &fd.m.font, fd.m.cw);
            let tip = runs.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("  ");
            ui.interact(notes_rect, ui.id().with(("stack_notes", addr)), Sense::hover()).on_hover_ui(|ui| {
                ui.label(RichText::new(tip).monospace());
                if let Some(h) = hint {
                    ui.label(h);
                }
                if in_frame {
                    ui.label("Shaded rows are the current frame: from $sp up to (not including) $fp.");
                }
            });
        }

        if let Some(edit_rect) = editor {
            self.cells.show_field(ui, edit_rect);
        }
    }

    /// Move one screen up (`-1`) or down (`1`).
    fn page(&mut self, pages: i64) {
        let rows = self.visible_rows.max(1);
        let target = self.top_row as i64 + pages * rows as i64;
        self.scroll_to_row = Some(target.max(0) as usize);
    }

    fn keyboard_paging(&mut self, ui: &mut Ui) {
        if !self.hovered || ui.ctx().text_edit_focused() {
            return;
        }
        let (up, down) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown),
            )
        });
        if up {
            self.page(-1);
        }
        if down {
            self.page(1);
        }
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::memory::edit::{MemEdit, MemEditKey};
    use crate::panels::registers::test_support::{Harness, press, type_text};
    use crate::panels::testing::audit;
    use crate::panels::testing::paint::{Harness as PaintHarness, loaded_machine, sample_program};
    use crate::settings::{Settings, ThemeChoice};

    #[test]
    fn shows_the_stack_view_from_sp() {
        let mut h = PaintHarness::new(loaded_machine(sample_program()));
        let mut panel = StackPanel::new();
        h.nav.stack_addr = Some(SP_INIT);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("$sp = 0x7fffeffc") && text.contains("Offset") && text.contains("$sp+0"), "{text}");
        assert!(!text.contains("Words") && !text.contains("Bytes"), "no Memory view switch: {text}");
        assert_eq!(h.nav.stack_addr, None, "consumed");
        assert_eq!(panel.cells.selected, Some(SP_INIT), "Show in Stack selects the word");
    }

    #[test]
    fn says_what_to_do_without_a_program() {
        let mut h = PaintHarness::new(mips_core::Machine::new(mips_core::MachineConfig::default()));
        let mut panel = StackPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3) to see its stack."), "{text}");
    }

    #[test]
    fn frame_detection() {
        assert_eq!(frame_range(SP_INIT - 16, SP_INIT), Some((SP_INIT - 16, SP_INIT)));
        assert_eq!(frame_range(SP_INIT, 0), None, "$fp = 0 is no frame");
        assert_eq!(frame_range(SP_INIT, SP_INIT), None, "empty frame");
        assert_eq!(frame_range(0x1000, 0x7000_0000), None, "too far apart");
        assert_eq!(frame_range(SP_INIT - 7, SP_INIT - 1), Some((SP_INIT - 8, SP_INIT - 4)));
    }

    #[test]
    fn stack_columns_are_ordered() {
        for fmt in format::NumFormat::ALL {
            let c = stack_cols(fmt, 8.0);
            assert!(c.addr.0 >= c.offset.0 + c.offset.1);
            assert!(c.value.0 >= c.addr.0 + c.addr.1);
            assert!(c.ascii.0 >= c.value.0 + c.value.1);
            assert!(c.notes >= c.ascii.0 + c.ascii.1);
            assert!(c.width > c.notes);
        }
    }

    /// Moved from the Memory tab (`stack_view_edits_words`): editing goes
    /// through the shared edit card.
    #[test]
    fn stack_view_edits_words() {
        let mut h = Harness::new();
        let mut panel = StackPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let sp = h.machine.cpu.reg(SP);
        panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(sp), &h.machine, h.settings.mem_format));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![type_text("77"), press(egui::Key::Enter)], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.machine.mem.peek_u32(sp), 77);
        assert!(panel.cells.edit.is_none());
        assert!(h.chrome.state_edited);
        assert!(h.machine.step_back(), "Back undoes the edit");
        assert_ne!(h.machine.mem.peek_u32(sp), 77);
    }

    /// Moved from the Memory tab (`stack_paging_scrolls_the_list`).
    #[test]
    fn stack_paging_scrolls_the_list() {
        let mut p = StackPanel::new();
        p.visible_rows = 10;
        p.scroll_to_row = None;
        p.page(1);
        assert_eq!(p.scroll_to_row, Some(10));
        p.top_row = 10;
        p.page(-1);
        p.top_row = 0;
        p.page(-1);
        assert_eq!(p.scroll_to_row, Some(0));
    }

    /// Moved from the Memory tab: the stack view publishes the words it lists.
    #[test]
    fn the_words_shown_are_published_for_the_memory_range_export() {
        let mut h = Harness::new();
        let mut panel = StackPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let (start, end) = h.nav.memory_view.unwrap();
        let sp = h.machine.cpu.reg(SP);
        assert!(start <= sp && sp < end, "{start:#x}..{end:#x} shows $sp = {sp:#x}");
    }

    #[test]
    fn every_format_draws_hovers_and_reads_in_three_themes() {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
            let mut h = Harness::new();
            let defaults = Settings::default();
            crate::appearance::apply(
                &h.ctx,
                crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
            );
            let mut panel = StackPanel::new();
            panel.below = true;
            for fmt in format::NumFormat::ALL {
                h.settings.mem_format = fmt;
                h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            }
            h.settings.mem_format = format::NumFormat::Hex;
            if theme == ThemeChoice::Light {
                h.hover_sweep(|ui, cx| panel.ui(ui, cx));
            }
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            let ctx = h.ctx.clone();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut cx = h.t.cx();
                panel.ui(ui, &mut cx);
            });
            out.textures_delta.clear();
            audit::assert_readable(&h.ctx, &out);
        }
    }

    #[test]
    fn follow_pointer_shows_the_target_in_memory() {
        let mut h = Harness::new();
        let mut panel = StackPanel::new();
        panel.cells.follow = Some(0x1001_0000);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowInMemory(0x1001_0000)]);
    }
}
