//! Headless egui harness for smoke-testing the Registers and Memory panels:
//! a small hand-built program loaded into a machine, and helpers to run
//! frames with synthetic pointer / keyboard input.

use crate::document::Document;
use crate::panels::{Action, MessageLog, Nav, PanelCtx, RunInfo};
use crate::settings::Settings;
use eframe::egui;
use mips_core::layout::{DATA_BASE, SP_INIT, TEXT_BASE};
use mips_core::program::{DataChunk, DataItem, DataKind, SourceLoc, Symbol, TextEntry};
use mips_core::{Machine, MachineConfig, Program};
use std::sync::Arc;

/// Screen size used by every test frame.
pub const SCREEN: egui::Vec2 = egui::vec2(1000.0, 720.0);

/// Everything a panel needs, owned, plus an egui context.
pub struct Harness {
    pub ctx: egui::Context,
    pub machine: Machine,
    pub doc: Document,
    pub settings: Settings,
    pub log: MessageLog,
    pub run: RunInfo,
    pub nav: Nav,
    pub actions: Vec<Action>,
    /// Every text painted in the last frame.
    pub texts: Vec<String>,
    time: f64,
}

/// A tiny program: three instructions in `.text`, a string and an array in `.data`.
pub fn sample_program() -> Program {
    let words = [0x2008_0005u32, 0x2009_0007, 0x0109_5020, 0x0000_000c]; // addi, addi, add, syscall
    let text = words
        .iter()
        .enumerate()
        .map(|(i, &word)| TextEntry {
            addr: TEXT_BASE + 4 * i as u32,
            word,
            loc: SourceLoc::new(0, i as u32 + 2),
            source: format!("statement {i}"),
            expansion_index: 0,
            expansion_len: 1,
        })
        .collect();
    let mut bytes = b"Hello\0\0\0".to_vec();
    bytes.extend([1u8, 0, 0, 0, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    let sym = |name: &str, addr: u32| Symbol { name: name.to_string(), addr, global: false, loc: SourceLoc::new(0, 1) };
    let item = |addr: u32, kind: DataKind, size: u32, label: &str| DataItem {
        addr,
        kind,
        size,
        labels: vec![label.to_string()],
        loc: SourceLoc::new(0, 1),
    };
    Program {
        files: Vec::new(),
        text,
        data: vec![DataChunk { addr: DATA_BASE, bytes }],
        symbols: vec![sym("main", TEXT_BASE), sym("msg", DATA_BASE), sym("arr", DATA_BASE + 8)],
        data_items: vec![item(DATA_BASE, DataKind::Asciiz, 6, "msg"), item(DATA_BASE + 8, DataKind::Word, 12, "arr")],
        diagnostics: Vec::new(),
    }
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

impl Harness {
    /// A machine with [`sample_program`] in memory, some registers set and
    /// some writes recorded, so that every highlight path is exercised.
    pub fn new() -> Self {
        let program = sample_program();
        let mut machine = Machine::new(MachineConfig::default());
        for e in &program.text {
            machine.mem.load_image(e.addr, &e.word.to_le_bytes());
        }
        for d in &program.data {
            machine.mem.load_image(d.addr, &d.bytes);
        }
        machine.program = Some(Arc::new(program));
        let mut run = RunInfo { prev_cpu: machine.cpu, ..Default::default() };
        let cpu = &mut machine.cpu;
        cpu.set_reg(8, 42);
        cpu.set_reg(29, SP_INIT - 16);
        cpu.set_reg(30, SP_INIT);
        cpu.set_reg(31, TEXT_BASE + 8);
        cpu.set_reg(4, DATA_BASE);
        cpu.hi = 1;
        cpu.lo = 0x8000_0000;
        cpu.fpr[0] = 1.5f32.to_bits();
        cpu.set_f64(2, -2.25);
        cpu.set_fcc(3, true);
        cpu.cp0[13] = 12 << 2;
        cpu.cp0[14] = TEXT_BASE + 4;
        machine.mem.poke_u32(SP_INIT - 8, TEXT_BASE + 8);
        machine.mem.poke_u32(SP_INIT - 4, SP_INIT);
        run.recent_writes.extend([DATA_BASE, DATA_BASE + 1, SP_INIT - 8]);
        machine.last_writes = vec![DATA_BASE + 9];
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
        Self {
            ctx,
            machine,
            doc: Document::default(),
            settings: Settings::default(),
            log: MessageLog::default(),
            run,
            nav: Nav::default(),
            actions: Vec::new(),
            texts: Vec::new(),
            time: 0.0,
        }
    }

    /// Run one frame with `events`, drawing with `draw`.
    pub fn frame(&mut self, events: Vec<egui::Event>, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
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
        self.texts.clear();
        for clipped in std::mem::take(&mut output.shapes) {
            collect_text(&clipped.shape, &mut self.texts);
        }
        output.drop_without_applying_deltas();
    }

    /// Whether some text painted in the last frame contains `needle`.
    pub fn painted(&self, needle: &str) -> bool {
        self.texts.iter().any(|t| t.contains(needle))
    }

    /// Move the pointer over a grid of points covering the screen, a couple of
    /// frames each, so every widget's hover / tooltip code runs.
    pub fn hover_sweep(&mut self, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        let mut y = 4.0;
        while y < SCREEN.y {
            let mut x = 10.0;
            while x < SCREEN.x {
                let pos = egui::pos2(x, y);
                self.frame(vec![egui::Event::PointerMoved(pos)], &mut draw);
                self.frame(Vec::new(), &mut draw);
                x += 45.0;
            }
            y += 9.0;
        }
        self.frame(vec![egui::Event::PointerGone], &mut draw);
    }
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// Typing `text` (replacing the selection).
pub fn type_text(text: &str) -> egui::Event {
    egui::Event::Text(text.to_string())
}

/// Pressing a key.
pub fn press(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}
