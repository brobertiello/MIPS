//! The stack view: one word per row from `$sp` upward, labelled with its
//! offset from `$sp` (`$sp+0`, `$sp+4`, ...), with `$fp`, the current frame
//! and likely saved return addresses / frame pointers marked.

use super::MemoryPanel;
use super::grid::{FrameData, draw_word_cell, paint_cell_text, paint_runs, virtual_table};
use super::model::{StackLayout, describe_pointer, offset_label, right_aligned, stack_layout, word_cell_chars};
use crate::format;
use crate::panels::PanelCtx;
use crate::panels::registers::edit::show_inline_editor;
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, pos2, vec2};
use mips_core::isa::registers::{FP, SP};
use mips_core::layout::{SP_INIT, Segment};

/// Free words listed below `$sp` when "show free space" is on.
const BELOW_WORDS: u32 = 8;

/// A `$fp` further than this above `$sp` is not treated as the current frame.
const MAX_FRAME_BYTES: u32 = 64 * 1024;

/// Column positions (x offsets) of the stack view.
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

/// Draw the stack view.
pub(super) fn show(panel: &mut MemoryPanel, ui: &mut egui::Ui, cx: &mut PanelCtx) {
    let fd = FrameData::new(ui, cx);
    let sp = fd.cpu.reg(SP);
    let fp = fd.cpu.reg(FP);
    let sp_color = fd.pointers[0].2;
    let fp_color = fd.pointers[1].2;
    let layout = stack_layout(sp, fp, if panel.stack_below { BELOW_WORDS } else { 0 });
    let frame = frame_range(sp, fp);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("$sp = {}", format::hex32(sp))).monospace().color(sp_color))
            .on_hover_text("Stack pointer: the lowest address in use. Pushing = subtract from $sp, then store.");
        ui.label(RichText::new(format!("$fp = {}", format::hex32(fp))).monospace().color(fp_color))
            .on_hover_text("Frame pointer: functions that use one set it to the base of their stack frame.");
        if sp <= SP_INIT && Segment::of(sp) == Segment::Stack {
            let used = SP_INIT - sp;
            ui.label(RichText::new(format!("in use: {used} bytes ({} words)", used / 4)).weak()).on_hover_text(
                format!("Distance from the initial stack pointer {} down to $sp.", format::hex32(SP_INIT)),
            );
        }
        if let Some((lo, hi)) = frame {
            ui.label(RichText::new(format!("frame: {} bytes", hi - lo)).weak())
                .on_hover_text("Size of the current frame, from $sp up to $fp (shaded rows).");
        }
        let toggle = ui
            .checkbox(&mut panel.stack_below, "Free space below $sp")
            .on_hover_text(format!("Also list the {BELOW_WORDS} words just below $sp - where the next push will go."));
        if toggle.changed() {
            panel.scroll_to_row = Some(0);
        }
    });

    let cols = stack_cols(fd.fmt, fd.m.cw);
    let scroll = panel.scroll_to_row.take();
    let header_font = fd.m.font.clone();
    let muted = fd.pal.muted;
    let fmt = fd.fmt;
    let header_bg = fd.header_bg;
    let out = virtual_table(
        ui,
        "memory_stack",
        layout.rows,
        &fd.m,
        cols.width,
        header_bg,
        scroll,
        |ui, r, rect| draw_stack_row(panel, ui, cx, &fd, &cols, &layout, frame, r, rect),
        |painter, rect| {
            paint_cell_text(painter, sub(rect, cols.offset), "Offset", &header_font, muted, true);
            paint_cell_text(painter, sub(rect, cols.addr), "Address", &header_font, muted, false);
            paint_cell_text(painter, sub(rect, cols.value), fmt.label(), &header_font, muted, right_aligned(fmt));
            paint_cell_text(painter, sub(rect, cols.ascii), "ASCII", &header_font, muted, false);
            let notes = (cols.notes, rect.width() - cols.notes);
            paint_cell_text(painter, sub(rect, notes), "Notes", &header_font, muted, false);
        },
    );
    panel.stack_top_row = out.top_row;
    panel.visible_rows = out.visible_rows;
    panel.hovered = out.hovered;
    let shown = out.visible_rows.min(layout.rows.saturating_sub(out.top_row));
    cx.nav.memory_view = Some(super::view_range(layout.addr(out.top_row), shown as u64 * 4));
}

#[allow(clippy::too_many_arguments)]
fn draw_stack_row(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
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

    if in_frame {
        painter.rect_filled(rect, 0.0, fd.pointers[1].2.gamma_multiply(0.14));
    } else if r % 2 == 1 {
        painter.rect_filled(rect, 0.0, fd.stripe);
    }

    // Offset from $sp.
    let offset_text = offset_label("$sp", addr, layout.sp);
    let offset_color = if addr == layout.sp {
        fd.pointers[0].2
    } else if free {
        fd.pal.muted
    } else {
        fd.text
    };
    paint_cell_text(&painter, sub(rect, cols.offset), &offset_text, &fd.m.font, offset_color, true);

    // Address.
    paint_cell_text(&painter, sub(rect, cols.addr), &format::hex32(addr), &fd.m.font, fd.pal.muted, false);

    // Value (shared word cell: highlighting, tooltip, editing, context menu).
    let mut extra = vec![format!("Offset from $sp: {offset_text}.")];
    if fp_near {
        extra.push(format!("Offset from $fp: {}.", offset_label("$fp", addr, fp & !3)));
    }
    if free {
        extra.push("Below $sp: free space - not part of any frame yet.".to_string());
    }
    let editor = draw_word_cell(panel, ui, cx, fd, &painter, sub(rect, cols.value), addr, value, written, &extra);

    // The word as four characters.
    let ascii_rect = sub(rect, cols.ascii);
    for (k, b) in value.to_le_bytes().into_iter().enumerate() {
        let x = ascii_rect.left() + k as f32 * fd.m.cw;
        let color = fd.value_color(written, !(0x20..0x7f).contains(&b));
        painter.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, format::printable(b), fd.m.font.clone(), color);
    }

    // Notes.
    let mut runs: Vec<(String, Color32)> = Vec::new();
    for &(name, v, color) in &fd.pointers {
        if v.wrapping_sub(addr) < 4 {
            runs.push((format!("◀{name}"), color));
        }
    }
    if fp_near && addr != fp & !3 {
        runs.push((offset_label("$fp", addr, fp & !3), fd.pal.muted));
    }
    let program = fd.program.as_deref();
    let pointer = if free { None } else { describe_pointer(program, value, fd.heap_ptr) };
    let mut hint = None;
    if let Some(desc) = &pointer {
        let note = if desc.starts_with("code") {
            hint = Some("Points into code: probably a saved return address ($ra) pushed by a function.");
            format!("→ {desc} (saved $ra?)")
        } else if desc == "stack" {
            hint = Some("Points into the stack: probably a saved frame pointer ($fp) or a stack variable's address.");
            "→ stack (saved $fp?)".to_string()
        } else {
            format!("→ {desc}")
        };
        runs.push((note, fd.pal.info));
    }
    if free && runs.is_empty() {
        runs.push(("free".to_string(), fd.pal.muted));
    }
    if !runs.is_empty() {
        let notes_rect = Rect::from_min_max(pos2(rect.left() + cols.notes, rect.top()), rect.right_bottom());
        paint_runs(&painter, notes_rect, pos2(notes_rect.left(), rect.center().y), &runs, &fd.m.font, fd.m.cw);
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

    if let Some((edit_rect, width)) = editor
        && let Some(edit) = panel.edit.as_mut()
    {
        let event = show_inline_editor(ui, Some(edit_rect), width, edit);
        panel.edit_drawn = true;
        panel.handle_edit_event(ui, cx, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
