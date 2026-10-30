//! Tests of the Included file window: reading and following, footer and strip
//! texts, the Re-assemble chip, the first position, readability and glyphs,
//! and its shots (board 5-windows/WinInclude).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, Event, FullOutput, PointerButton, RawInput, Shape};
use std::collections::HashSet;

/// One pass of `ctx` with `f` (textures dropped).
fn run(ctx: &Context, input: RawInput, f: impl FnMut(&mut egui::Ui)) -> FullOutput {
    let mut out = ctx.run_ui(input, f);
    out.textures_delta.clear();
    out
}

/// A temporary folder with `main.asm` and `lib.asm` (`lib` as given).
fn project(tag: &str, lib: &str) -> (PathBuf, Vec<SourceFile>) {
    let dir = std::env::temp_dir().join(format!("mips-gui-viewer-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.asm"), lib).unwrap();
    let files = vec![
        SourceFile { name: "main.asm".into(), path: Some(dir.join("main.asm")) },
        SourceFile { name: "lib.asm".into(), path: Some(dir.join("lib.asm")) },
    ];
    (dir, files)
}

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    let _ = run(&ctx, RawInput::default(), |_| {});
    ctx
}

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 836.0) };

/// Everything a frame of the window reads besides the files.
struct World {
    machine: Machine,
    book: BreakpointBook,
    diags: Vec<Diagnostic>,
    stale: Vec<PathBuf>,
    pc: Option<SourceLoc>,
}

impl World {
    fn new() -> Self {
        Self {
            machine: Machine::new(mips_core::MachineConfig::default()),
            book: BreakpointBook::default(),
            diags: Vec::new(),
            stale: Vec::new(),
            pc: None,
        }
    }

    fn frame(
        &self,
        ctx: &Context,
        viewer: &mut IncludeViewer,
        files: &[SourceFile],
        events: Vec<Event>,
    ) -> (FullOutput, Vec<ViewerEvent>) {
        let cx = ViewerCtx {
            files,
            pc_loc: self.pc,
            machine: &self.machine,
            breakpoints: &self.book,
            diagnostics: &self.diags,
            stale: &self.stale,
            workspace: WORKSPACE,
        };
        let input = RawInput { screen_rect: Some(SCREEN), events, ..Default::default() };
        let mut out = Vec::new();
        let output = run(ctx, input, |_| out = viewer.draw(ctx, &cx));
        (output, out)
    }
}

fn texts(out: &FullOutput) -> Vec<String> {
    fn walk(shape: &Shape, into: &mut Vec<String>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, into)),
            Shape::Text(t) => into.push(t.galley.text().to_string()),
            _ => {}
        }
    }
    let mut all = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut all);
    }
    all
}

#[test]
fn the_window_shows_an_included_file_and_follows_the_pc() {
    let (dir, files) = project("follow", "# helpers\nhelper: jr $ra\n");
    let lib = dir.join("lib.asm");
    let mut world = World::new();
    let mut viewer = IncludeViewer::default();
    let ctx = themed(ThemeChoice::Light);
    assert!(world.frame(&ctx, &mut viewer, &files, vec![]).1.is_empty(), "closed: nothing drawn");
    viewer.open_at(SourceLoc::new(1, 2));
    world.frame(&ctx, &mut viewer, &files, vec![]);
    assert_eq!(viewer.text(&lib), Some("# helpers\nhelper: jr $ra\n"));
    assert!(viewer.open);
    // The PC moving into the file is followed.
    world.pc = Some(SourceLoc::new(1, 2));
    world.frame(&ctx, &mut viewer, &files, vec![]);
    assert_eq!(viewer.last_pc, Some(SourceLoc::new(1, 2)));
    assert_eq!(viewer.file, 1);
    // Without included files there is nothing to show.
    world.frame(&ctx, &mut viewer, &files[..1], vec![]);
    assert!(!viewer.open);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_on_disk_is_read_again() {
    let (dir, files) = project("reload", "nop\n");
    let lib = dir.join("lib.asm");
    let world = World::new();
    let mut viewer = IncludeViewer::default();
    let ctx = themed(ThemeChoice::Light);
    viewer.open_at(SourceLoc::new(1, 1));
    world.frame(&ctx, &mut viewer, &files, vec![]);
    assert_eq!(viewer.text(&lib), Some("nop\n"));
    let later = SystemTime::now() + std::time::Duration::from_secs(10);
    std::fs::write(&lib, "jr $ra\n").unwrap();
    std::fs::File::options().write(true).open(&lib).unwrap().set_modified(later).unwrap();
    viewer.loaded.get_mut(&lib).unwrap().checked_at = -10.0;
    world.frame(&ctx, &mut viewer, &files, vec![]);
    assert_eq!(viewer.text(&lib), Some("jr $ra\n"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn footer_says_where_the_pc_is() {
    let files =
        [SourceFile { name: "fact.asm".into(), path: None }, SourceFile { name: "macros.asm".into(), path: None }];
    assert_eq!(
        footer_text("macros.asm", &files, 1, Some(SourceLoc::new(0, 40))),
        "The PC is in fact.asm (line 40), not in this file · the gutter sets breakpoints here too · to edit, open \
         macros.asm in Write"
    );
    assert_eq!(
        footer_text("macros.asm", &files, 1, Some(SourceLoc::new(1, 9))),
        "The PC is on line 9 of this file · the gutter sets breakpoints here too · to edit, open macros.asm in Write"
    );
    assert_eq!(
        footer_text("macros.asm", &files, 1, None),
        "The gutter sets breakpoints here too · to edit, open macros.asm in Write"
    );
    assert_eq!(
        changed_text("macros.asm"),
        "macros.asm was edited after assembling — the code below may not match what’s running."
    );
}

/// R25: the window opens below the header, over the code panel.
#[test]
fn the_window_opens_inside_the_workspace() {
    assert_eq!(first_position(WORKSPACE, 1.0), Pos2::new(120.0, 150.0));
    let small = Rect::from_min_max(Pos2::new(0.0, 56.0), Pos2::new(960.0, 560.0));
    let pos = first_position(small, 1.6);
    assert!(small.contains(pos), "{pos:?}");
    let (dir, files) = project("pos", "nop\n");
    let world = World::new();
    let mut viewer = IncludeViewer::default();
    let ctx = themed(ThemeChoice::Light);
    viewer.open_at(SourceLoc::new(1, 1));
    for _ in 0..3 {
        world.frame(&ctx, &mut viewer, &files, vec![]);
    }
    let rect = ctx.memory(|m| m.area_rect(Id::new("mips-include-viewer"))).expect("the window is shown");
    assert!(rect.top() >= WORKSPACE.top(), "{rect:?}");
    assert!((rect.left() - 120.0).abs() < 1.0, "{rect:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The changed-on-disk strip, the chip and the footer are drawn; the
/// Re-assemble chip asks for an assembly (ViewerEvent::Assemble).
#[test]
fn the_reassemble_chip_assembles() {
    let lib: String = (1..=30).map(|i| format!("        li $v0, {i}\n")).collect();
    let (dir, files) = project("strip", &lib);
    let mut world = World::new();
    world.stale = vec![dir.join("lib.asm")];
    let mut viewer = IncludeViewer::default();
    let ctx = themed(ThemeChoice::Light);
    viewer.open_at(SourceLoc::new(1, 1));
    let mut out = None;
    for _ in 0..3 {
        out = Some(world.frame(&ctx, &mut viewer, &files, vec![]).0);
    }
    let shown = texts(&out.unwrap());
    for needle in [CHANGED_TITLE, REASSEMBLE, READ_ONLY_CHIP, "lib.asm", FOLLOW_PC] {
        assert!(shown.iter().any(|t| t == needle), "{needle} in {shown:?}");
    }
    assert!(shown.iter().any(|t| t.starts_with("lib.asm was edited after assembling")));
    assert!(shown.iter().any(|t| t.starts_with("The gutter sets breakpoints here too")));
    // Rows: 14 at first.
    assert!(shown.iter().any(|t| t == "14") && !shown.iter().any(|t| t == "16"), "{shown:?}");
    let chip = ctx
        .memory(|m| m.area_rect(Id::new("mips-include-viewer")))
        .map(|r| Pos2::new(r.right() - 60.0, r.top() + 42.0 + 20.0))
        .unwrap();
    let press = |pressed| Event::PointerButton {
        pos: chip,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    world.frame(&ctx, &mut viewer, &files, vec![Event::PointerMoved(chip)]);
    let (_, events) = world.frame(&ctx, &mut viewer, &files, vec![press(true), press(false)]);
    assert_eq!(events, [ViewerEvent::Assemble]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The Re-assemble chip stands out from the strip in every theme: on
/// Phosphor `primary_bg` is the strip's own green, so the chip inverts.
#[test]
fn the_reassemble_chip_stands_out_from_the_strip() {
    use crate::theme::{DARK, LIGHT, PHOSPHOR};
    for p in [&LIGHT, &DARK, &PHOSPHOR] {
        let strip = Role::Hi.colors(p);
        let (fill, text) = reassemble_chip_colors(p, false);
        assert_ne!(fill, strip.bg, "the chip is visible on the strip");
        assert_ne!(fill, text);
        assert!(crate::theme::contrast(text, fill) >= 4.5, "{:?} on {:?}", text, fill);
    }
    assert_eq!(reassemble_chip_colors(&LIGHT, false), (LIGHT.primary_bg, LIGHT.primary_fg));
    assert_eq!(reassemble_chip_colors(&PHOSPHOR, false), (PHOSPHOR.hi_ink, PHOSPHOR.hi_bg));
}

#[test]
fn an_unreadable_file_is_an_error_notice() {
    let (dir, mut files) = project("missing", "nop\n");
    files[1].path = Some(dir.join("gone.asm"));
    let world = World::new();
    let mut viewer = IncludeViewer::default();
    let ctx = themed(ThemeChoice::Light);
    viewer.open_at(SourceLoc::new(1, 1));
    let (out, _) = world.frame(&ctx, &mut viewer, &files, vec![]);
    let (out2, _) = world.frame(&ctx, &mut viewer, &files, vec![]);
    let shown: HashSet<String> = texts(&out).into_iter().chain(texts(&out2)).collect();
    assert!(shown.iter().any(|t| t.starts_with("Could not read")), "{shown:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every state of the window in three themes passes the readability audit.
#[test]
fn the_window_is_readable_in_three_themes() {
    let lib = "# print the integer in a register\n.macro print_int(%r)\n    move  $a0, %r\n    li    $v0, 1\n    \
               syscall\n.end_macro\n";
    let (dir, mut files) = project("themes", lib);
    files.push(SourceFile { name: "more.asm".into(), path: Some(dir.join("lib.asm")) });
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let mut world = World::new();
        world.stale = vec![dir.join("lib.asm")];
        world.pc = Some(SourceLoc::new(1, 4));
        world.diags = vec![Diagnostic::error(SourceLoc::new(1, 3), "bad")];
        let mut viewer = IncludeViewer::default();
        viewer.open_at(SourceLoc::new(1, 1));
        // Past the window's fade-in.
        let mut out = None;
        for _ in 0..30 {
            out = Some(world.frame(&ctx, &mut viewer, &files, vec![]).0);
        }
        audit::assert_readable(&ctx, &out.unwrap());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The window's own strings use only glyphs the fonts have.
#[test]
fn window_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        READ_ONLY_CHIP,
        READ_ONLY_TIP,
        CHANGED_TITLE,
        REASSEMBLE,
        FOLLOW_PC,
        &changed_text("lib.asm"),
        &footer_text("lib.asm", &[], 1, None),
    ];
    for s in strings {
        assert!(crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, s).is_empty(), "{s}");
    }
}

mod shots {
    use crate::app::MipsApp;
    use crate::panels::Action;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use eframe::egui;
    use mips_core::program::SourceLoc;
    use std::path::Path;

    /// The board's included file, plus a function (macro bodies hold no
    /// code of their own: their words belong to the line that uses them).
    const MACROS: &str = "# macros.asm: helpers for fact.asm\n#\n# Each macro wraps one syscall, so the main\n\
                          # program reads like the pseudo-code in the\n# assignment.\n\n\
                          # print the integer in a register\n.macro print_int(%r)\n    move  $a0, %r\n    li    $v0, 1\n\
                          \x20   syscall\n.end_macro\n\n# stop the program\n.macro done\n    li    $v0, 10\n    syscall\n\
                          .end_macro\n\n# print a newline (a function: it can hold breakpoints)\n\
                          newline: li    $a0, 10\n    li    $v0, 11\n    syscall\n    jr    $ra\n";

    /// fact.asm: includes macros.asm, computes 5! recursively and prints it.
    fn fact() -> String {
        let mut s = String::from("# fact.asm: recursive factorial\n        .include \"macros.asm\"\n        .text\n");
        s.push_str("main:   li $a0, 5\n        jal fact\n        print_int($v0)\n        jal newline\n        done\n");
        s.push_str("fact:   addi $sp, $sp, -8\n        sw $ra, 4($sp)\n        sw $a0, 0($sp)\n");
        s.push_str("        slti $t0, $a0, 2\n        beq $t0, $zero, recurse\n        li $v0, 1\n");
        s.push_str("        addi $sp, $sp, 8\n        jr $ra\n");
        s.push_str("recurse: addi $a0, $a0, -1\n        jal fact\n        lw $a0, 0($sp)\n");
        s.push_str("        lw $ra, 4($sp)\n        addi $sp, $sp, 8\n        mul $v0, $a0, $v0\n        jr $ra\n");
        s
    }

    /// A shot of fact.asm assembled in `theme`, at `size`.
    fn assembled(dir: &Path, theme: ThemeChoice, size: egui::Vec2) -> Shot {
        std::fs::write(dir.join("macros.asm"), MACROS).unwrap();
        let main = dir.join("fact.asm");
        std::fs::write(&main, fact()).unwrap();
        let mut shot = Shot::new(size.x, size.y);
        shot.app(|app: &mut MipsApp| {
            app.settings.set_theme_choice(theme);
            app.doc = crate::document::Document::new(fact(), Some(main.clone()));
        });
        shot.key(egui::Key::F3, egui::Modifiers::NONE);
        shot
    }

    /// Edit macros.asm "in another editor", so the program is out of date.
    fn touch(shot: &mut Shot, dir: &Path) {
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::write(dir.join("macros.asm"), format!("{MACROS}\n")).unwrap();
        std::fs::File::options().write(true).open(dir.join("macros.asm")).unwrap().set_modified(later).unwrap();
        shot.app(|app| app.shell.includes_checked_at = -10.0);
    }

    /// The y centre of the `row`-th visible code row (0 = the first) below a
    /// changed-on-disk strip of two lines, with the window at y 150 (Light,
    /// Dark and Phosphor at the default text size).
    fn row_y(row: usize) -> f32 {
        256.0 + 27.0 * row as f32
    }

    /// Board 5-windows/WinInclude: the window over the Run stage, paused in
    /// fact.asm, macros.asm changed on disk, the pointer on line 10; in Light,
    /// Dark and Phosphor. Also: the hover ghost and hint on a code line, the
    /// PC in the file, and a 1024 px window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_include_ --test-threads=1`"]
    fn shots_include_window() {
        let dir = std::env::temp_dir().join(format!("mips-gui-include-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = out_dir("include");
        for (theme, name) in
            [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
        {
            let mut shot = assembled(&dir, theme, egui::vec2(1440.0, 900.0));
            for _ in 0..6 {
                shot.key(egui::Key::F7, egui::Modifiers::NONE);
            }
            touch(&mut shot, &dir);
            shot.app(|app| app.actions.push(Action::GotoSource(SourceLoc::new(1, 10))));
            shot.frames(3);
            // Line 10 is the sixth row (the view starts at line 5).
            shot.hover(egui::pos2(500.0, row_y(5)));
            shot.save(out.join(format!("win_include_{name}.png")));
            if theme == ThemeChoice::Light {
                // A code line: the ghost dot and the hint.
                shot.app(|app| app.actions.push(Action::GotoSource(SourceLoc::new(1, 22))));
                shot.frames(3);
                shot.hover(egui::pos2(500.0, row_y(9)));
                shot.save(out.join("win_include_hover_code_light.png"));
            }
        }
        // The PC in the file (stepped into `newline`), in a 1024 px window.
        let mut shot = assembled(&dir, ThemeChoice::Light, egui::vec2(1024.0, 768.0));
        for _ in 0..200 {
            let mut inside = false;
            shot.app(|app| inside = app.machine.source_loc_at_pc().is_some_and(|l| l.file == 1));
            if inside {
                break;
            }
            shot.key(egui::Key::F7, egui::Modifiers::NONE);
        }
        shot.app(|app| {
            assert_eq!(app.machine.source_loc_at_pc().map(|l| l.file), Some(1), "stepped into macros.asm");
            app.shell.windows.include_viewer.open_at(SourceLoc::new(1, 21));
        });
        shot.frames(3);
        shot.save(out.join("win_include_pc_here_1024.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
