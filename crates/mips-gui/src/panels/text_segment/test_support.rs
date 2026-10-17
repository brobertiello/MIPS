//! Test helpers shared by the Text Segment, Inspector and Labels panel tests:
//! a small hand-assembled program, a machine with it loaded, and a headless
//! egui harness that draws a panel for a few frames.

use crate::document::Document;
use crate::panels::{Action, MessageLog, Nav, PanelCtx, RunInfo};
use crate::settings::Settings;
use eframe::egui::{self, pos2, vec2};
use mips_core::isa::{Fields, Op, encode};
use mips_core::layout::{DATA_BASE, EXCEPTION_HANDLER, TEXT_BASE};
use mips_core::program::{DataChunk, DataItem, DataKind, Program, SourceFile, SourceLoc, Symbol, TextEntry};
use mips_core::{CpuState, Machine, MachineConfig, Status};
use std::sync::Arc;

fn entry(addr: u32, word: u32, line: u32, source: &str, index: u8, len: u8) -> TextEntry {
    TextEntry {
        addr,
        word,
        loc: SourceLoc::new(0, line),
        source: source.to_string(),
        expansion_index: index,
        expansion_len: len,
    }
}

fn sym(name: &str, addr: u32, global: bool, line: u32) -> Symbol {
    Symbol { name: name.to_string(), addr, global, loc: SourceLoc::new(0, line) }
}

/// A program exercising every kind of row: real and pseudo instructions, a
/// multi-word expansion, loads/stores, branches, jumps, FP, a syscall, an
/// invalid `.word`, and a kernel handler.
pub(crate) fn sample_program() -> Program {
    let t = |i: u32| TEXT_BASE + 4 * i;
    let f = Fields::default;
    let words: Vec<TextEntry> = vec![
        entry(t(0), encode(Op::Addiu, &Fields { rt: 8, rs: 0, imm: 5, ..f() }), 5, "li $t0, 5", 0, 1),
        entry(t(1), encode(Op::Lui, &Fields { rt: 1, imm: 0x1001, ..f() }), 6, "la $a0, msg", 0, 2),
        entry(t(2), encode(Op::Ori, &Fields { rt: 4, rs: 1, imm: 0, ..f() }), 6, "la $a0, msg", 1, 2),
        entry(t(3), encode(Op::Lw, &Fields { rt: 9, rs: 4, imm: 0, ..f() }), 7, "lw $t1, 0($a0)", 0, 1),
        entry(t(4), encode(Op::Sb, &Fields { rt: 9, rs: 4, imm: 3, ..f() }), 8, "sb $t1, 3($a0)", 0, 1),
        entry(t(5), encode(Op::Addi, &Fields { rt: 8, rs: 8, imm: 0xffff, ..f() }), 9, "addi $t0, $t0, -1", 0, 1),
        entry(t(6), encode(Op::Bne, &Fields { rs: 8, rt: 0, imm: 0xfffe, ..f() }), 10, "bne $t0, $zero, loop", 0, 1),
        entry(t(7), encode(Op::Jal, &Fields { target: t(11) >> 2, ..f() }), 11, "jal func", 0, 1),
        entry(t(8), encode(Op::AddD, &Fields { fd: 0, fs: 2, ft: 4, ..f() }), 12, "add.d $f0, $f2, $f4", 0, 1),
        entry(t(9), encode(Op::Syscall, &f()), 13, "syscall", 0, 1),
        entry(t(10), 0xffff_ffff, 14, ".word 0xffffffff", 0, 1),
        entry(t(11), encode(Op::Jr, &Fields { rs: 31, ..f() }), 16, "jr $ra", 0, 1),
        entry(EXCEPTION_HANDLER, encode(Op::Mfc0, &Fields { rt: 26, rd: 13, ..f() }), 20, "mfc0 $k0, $13", 0, 1),
        entry(EXCEPTION_HANDLER + 4, encode(Op::Eret, &f()), 21, "eret", 0, 1),
    ];
    Program {
        files: vec![SourceFile { name: "sample.asm".to_string(), path: None }],
        text: words,
        data: vec![DataChunk { addr: DATA_BASE, bytes: b"Hi!\n\0".to_vec() }],
        symbols: vec![
            sym("main", t(0), true, 5),
            sym("loop", t(5), false, 9),
            sym("func", t(11), false, 16),
            sym("msg", DATA_BASE, false, 2),
            sym("handler", EXCEPTION_HANDLER, false, 20),
        ],
        data_items: vec![DataItem {
            addr: DATA_BASE,
            kind: DataKind::Asciiz,
            size: 5,
            labels: vec!["msg".to_string()],
            loc: SourceLoc::new(0, 2),
        }],
        diagnostics: vec![],
    }
}

/// A machine with `program` copied into memory and ready to run at its first word.
pub(crate) fn loaded_machine(program: Program) -> Machine {
    let mut machine = Machine::new(MachineConfig::default());
    for e in &program.text {
        machine.mem.load_image(e.addr, &e.word.to_le_bytes());
    }
    for d in &program.data {
        machine.mem.load_image(d.addr, &d.bytes);
    }
    machine.cpu = CpuState::reset(program.entry_point(true));
    machine.status = Status::Ready;
    machine.breakpoints.insert(TEXT_BASE + 4 * 5);
    machine.program = Some(Arc::new(program));
    machine
}

/// Everything a panel needs, plus a headless egui context to draw it in.
pub(crate) struct Harness {
    pub(crate) ctx: egui::Context,
    pub(crate) machine: Machine,
    pub(crate) doc: Document,
    pub(crate) settings: Settings,
    pub(crate) log: MessageLog,
    pub(crate) run: RunInfo,
    pub(crate) nav: Nav,
    pub(crate) actions: Vec<Action>,
    /// Size of the simulated window, in points.
    screen: egui::Vec2,
    /// Simulated time, advanced one 60 Hz frame per drawn frame.
    time: f64,
    /// Every text painted in the last frame with its screen rectangle.
    texts: Vec<(String, egui::Rect)>,
    /// Every run of text painted in the last frame with the colour it was painted in.
    pub(crate) colored: Vec<(String, egui::Color32)>,
}

impl Harness {
    pub(crate) fn new(machine: Machine) -> Self {
        Self {
            ctx: egui::Context::default(),
            machine,
            doc: Document::default(),
            settings: Settings::default(),
            log: MessageLog::default(),
            run: RunInfo::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            screen: vec2(1000.0, 700.0),
            time: 0.0,
            texts: Vec::new(),
            colored: Vec::new(),
        }
    }

    /// Use a `width` × `height` window instead of the default 1000×700
    /// (only text inside the window is painted, so long views need a tall one).
    pub(crate) fn with_screen_size(mut self, width: f32, height: f32) -> Self {
        self.screen = vec2(width, height);
        self
    }

    /// Draw `frames` frames of the window, calling `draw` in each.
    /// Returns all text painted in the last frame, one galley per line.
    pub(crate) fn frames(&mut self, frames: usize, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) -> String {
        for _ in 0..frames {
            self.frame(Vec::new(), &mut draw);
        }
        self.texts.iter().map(|(t, _)| format!("{t}\n")).collect()
    }

    /// Click (or double-click) the centre of the first painted text that
    /// contains `needle`, drawing the frames the click takes.
    pub(crate) fn click_text(
        &mut self,
        needle: &str,
        double: bool,
        mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
    ) {
        let rect = self
            .texts
            .iter()
            .find(|(t, _)| t.contains(needle))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("no painted text contains {needle:?}"));
        self.click_at(rect.center(), double, &mut draw);
    }

    /// Click (or double-click) at `pos`.
    pub(crate) fn click_at(
        &mut self,
        pos: egui::Pos2,
        double: bool,
        mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
    ) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Leave a pause after earlier clicks so egui does not count this one
        // as part of a double or triple click.
        self.time += 1.0;
        self.frame(vec![egui::Event::PointerMoved(pos)], &mut draw);
        for _ in 0..if double { 2 } else { 1 } {
            self.frame(vec![button(true)], &mut draw);
            self.frame(vec![button(false)], &mut draw);
        }
        self.frame(Vec::new(), &mut draw);
    }

    /// Press and release `key` with the pointer at `pos`.
    pub(crate) fn press_key(
        &mut self,
        key: egui::Key,
        pos: egui::Pos2,
        mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
    ) {
        let key_event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos)], &mut draw);
        self.frame(vec![key_event(true)], &mut draw);
        self.frame(vec![key_event(false)], &mut draw);
    }

    /// The screen rectangle of the first painted text containing `needle`.
    pub(crate) fn text_rect(&self, needle: &str) -> Option<egui::Rect> {
        self.texts.iter().find(|(t, _)| t.contains(needle)).map(|(_, r)| *r)
    }

    /// The screen rectangle of the first painted text that is exactly `text`.
    pub(crate) fn exact_text_rect(&self, text: &str) -> Option<egui::Rect> {
        self.texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    fn frame(&mut self, events: Vec<egui::Event>, draw: &mut impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), self.screen)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let Self { ctx, machine, doc, settings, log, run, nav, actions, .. } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = PanelCtx {
                machine: &mut *machine,
                doc: &mut *doc,
                settings: &mut *settings,
                log: &mut *log,
                run: &*run,
                nav: &mut *nav,
                actions: &mut *actions,
            };
            draw(ui, &mut cx);
        });
        output.textures_delta.clear();
        self.texts.clear();
        self.colored.clear();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut self.texts, &mut self.colored);
        }
    }
}

/// The colour a glyph or section is painted in.
fn painted_color(t: &egui::epaint::TextShape, color: egui::Color32) -> egui::Color32 {
    match t.override_text_color {
        Some(c) => c,
        None if color == egui::Color32::PLACEHOLDER => t.fallback_color,
        None => color,
    }
}

/// Runs of text with the colour their glyphs are actually painted in, read
/// from the galley's meshes. Galleys stacked from separately laid-out rows
/// (`Galley::concat`, as the editor's highlighter builds them) keep their
/// colours only there: their job has a single default-coloured section.
fn mesh_runs(t: &egui::epaint::TextShape) -> Vec<(String, egui::Color32)> {
    let mut runs = Vec::new();
    for row in &t.galley.rows {
        let vertices = &row.visuals.mesh.vertices;
        let mut current: Option<(String, egui::Color32)> = None;
        for g in &row.glyphs {
            let v = g.first_vertex as usize;
            if g.uv_rect.is_nothing() || v >= vertices.len() {
                // Spaces have no vertices; they belong to the run they are in.
                if let Some((s, _)) = &mut current {
                    s.push(g.chr);
                }
                continue;
            }
            let color = painted_color(t, vertices[v].color);
            match &mut current {
                Some((s, c)) if *c == color => s.push(g.chr),
                _ => {
                    runs.extend(current.take());
                    current = Some((g.chr.to_string(), color));
                }
            }
        }
        runs.extend(current.take());
    }
    runs.into_iter().map(|(s, c)| (s.trim().to_string(), c)).filter(|(s, _)| !s.is_empty()).collect()
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>, colored: &mut Vec<(String, egui::Color32)>) {
    match shape {
        egui::Shape::Text(t) => {
            out.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2())));
            let text = &t.galley.job.text;
            let mut from_sections = Vec::new();
            for section in &t.galley.job.sections {
                let run = text.get(section.byte_range.start.0..section.byte_range.end.0).unwrap_or_default();
                if run.trim().is_empty() {
                    continue;
                }
                from_sections.push((run.to_string(), painted_color(t, section.format.color)));
            }
            // When the meshes show colours the job's sections do not describe,
            // the meshes are what the user sees.
            let from_mesh = mesh_runs(t);
            let described = |c: &egui::Color32| from_sections.iter().any(|(_, s)| s == c);
            if from_mesh.iter().any(|(_, c)| !described(c)) {
                colored.extend(from_mesh);
            } else {
                colored.extend(from_sections);
            }
        }
        egui::Shape::Vec(shapes) => {
            for s in shapes {
                collect_text(s, out, colored);
            }
        }
        _ => {}
    }
}
