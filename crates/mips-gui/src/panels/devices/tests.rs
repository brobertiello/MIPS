//! Devices tab tests: the tab through `Panels::tab_ui`, both devices side by
//! side, the overlap warning and badge, the chips with the key queue cap on
//! and off, the three layouts and how to leave them, the Devices tab and the
//! standalone tabs in one frame, three themes with the readability audit,
//! and the glyphs of its strings.

use super::*;
use crate::panels::keyboard::{FOCUSED_MESSAGE, chip_labels};
use crate::panels::testing::audit;
use crate::panels::testing::paint::{Harness as PaintHarness, loaded_machine, sample_program};
use crate::panels::testing::reference::{Harness, key, text as typed};
use crate::panels::{Panels, Tab};
use crate::settings::{Settings, ThemeChoice};
use crate::wb::chip::ChipKind;
use crate::wb::{icons, text as wbtext};
use eframe::egui::{self, RawInput, pos2};
use mips_core::layout::{DATA_BASE, HEAP_BASE, RECEIVER_CONTROL, TRANSMITTER_DATA};
use mips_core::mmio::Devices;
use mips_core::{AsmOptions, Machine, MachineConfig, Status};
use std::sync::Arc;

/// Strings where the display starts, and code that draws on the display.
const STRINGS_DRAWN: &str = ".data
msg:    .asciiz \"hello, world\"
        .text
main:   li   $t0, 0x10010000
        sw   $zero, 64($t0)
        li   $v0, 10
        syscall
";

/// The same strings, in a program that never addresses the display.
const STRINGS_ONLY: &str = ".data
msg:    .asciiz \"hello, world\"
        .text
main:   li   $v0, 10
        syscall
";

/// The display reserved with `.space` (the MARS pattern).
const SPACE: &str = ".data
frame:  .space 4096
        .text
main:   li   $t0, 0x10010000
        sw   $zero, 0($t0)
        li   $v0, 10
        syscall
";

/// A machine with `src` loaded.
fn machine(src: &str) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(program));
    m
}

fn loaded() -> Harness {
    let mut h = Harness::new();
    h.machine = loaded_machine(sample_program());
    h
}

/// Draw `tab` the way the dock does, through `Panels::tab_ui`.
fn tab(h: &mut Harness, panels: &mut Panels, tab: Tab) -> String {
    h.frames(2, |ui, cx| panels.tab_ui(tab, ui, cx));
    h.painted()
}

/// The Devices tab over its own Bitmap and Keyboard panels.
#[derive(Default)]
struct Tab3 {
    devices: DevicesPanel,
    bitmap: BitmapPanel,
    keyboard: KeyboardPanel,
}

impl Tab3 {
    fn draw(&mut self) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        |ui, cx| self.devices.ui(ui, cx, &mut self.bitmap, &mut self.keyboard)
    }
}

/// A 560 × 294 paint harness (the top dock's body at 1440) with `m`.
fn dock(m: Machine) -> PaintHarness {
    PaintHarness::new(m).with_screen_size(560.0, 294.0)
}

#[test]
fn every_tab_renders_through_tab_ui() {
    let mut panels = Panels::new();
    for loaded_program in [false, true] {
        let mut h = if loaded_program { loaded() } else { Harness::new() };
        for t in Tab::ALL {
            let text = tab(&mut h, &mut panels, t);
            assert!(!text.contains("is not available yet") || !is_transitional(t), "{t:?}: {text}");
        }
    }
}

/// The tabs HOOKS gave a transitional body.
fn is_transitional(tab: Tab) -> bool {
    matches!(tab, Tab::Code | Tab::Variables | Tab::Encoding | Tab::Stack | Tab::Devices | Tab::Fpu | Tab::Cp0)
}

/// Deliberately updated (R-DEVICES): Devices shows both devices side by side
/// instead of a Bitmap | Keyboard switch.
#[test]
fn transitional_tabs_show_the_panels_they_wrap() {
    let mut panels = Panels::new();
    let mut h = loaded();
    let code = tab(&mut h, &mut panels, Tab::Code);
    assert!(code.contains("sample.asm could not be read") && code.contains("$t0, 5"), "Code: {code}");
    let vars = tab(&mut h, &mut panels, Tab::Variables);
    assert!(vars.contains("msg") && vars.contains("handler"), "Variables: {vars}");
    let encoding = tab(&mut h, &mut panels, Tab::Encoding);
    assert!(encoding.contains("Click a row in the listing to see how it is encoded."), "Encoding: {encoding}");
    let stack = tab(&mut h, &mut panels, Tab::Stack);
    assert!(stack.contains("$sp = 7fffeffc") && stack.contains("$sp+0"), "Stack: {stack}");
    let devices = tab(&mut h, &mut panels, Tab::Devices);
    assert!(devices.contains(BITMAP_TITLE) && devices.contains(KEYBOARD_TITLE), "Devices: {devices}");
}

/// Replaces `the_switch_shows_the_bitmap_or_the_keyboard`: no switch any
/// more, both devices are drawn side by side.
#[test]
fn both_devices_are_shown_side_by_side() {
    let mut h = dock(machine(SPACE));
    let mut t = Tab3::default();
    let shown = h.frames(2, t.draw());
    for needle in [
        BITMAP_TITLE,
        "base 0x10010000",
        "unit 8×8 · display 256×256",
        HOVER_HINT,
        KEYBOARD_TITLE,
        "Type keys for the program",
        "keys go to 0xffff0004 one at a time",
        "RX empty",
        "RX IE off",
        "TX ready",
        "0 keys queued",
        "Clear display",
    ] {
        assert!(shown.contains(needle), "{needle:?} in {shown}");
    }
    let bitmap = h.exact_text_rect(BITMAP_TITLE).expect("bitmap title");
    let keyboard = h.exact_text_rect(KEYBOARD_TITLE).expect("keyboard title");
    assert!(bitmap.right() < keyboard.left() && (bitmap.top() - keyboard.top()).abs() < 1.0, "side by side");
    assert_eq!(t.devices.mode(), Mode::Normal);
    // Nothing of the full tabs' help or register table.
    assert!(!shown.contains("How the bitmap display works") && !shown.contains("Receiver control"), "{shown}");
}

#[test]
fn hovering_the_display_shows_the_pixel_line() {
    let mut m = machine(SPACE);
    m.mem.poke_u32(DATA_BASE + 4 * (3 * 32 + 5), 0x00f5_9e0b);
    let mut h = dock(m);
    let mut t = Tab3::default();
    h.frames(2, t.draw());
    let display = t.devices.display_rect.expect("drawn");
    // 32 × 32 units: unit (5, 3).
    let unit = display.width() / 32.0;
    let pos = display.min + egui::vec2(5.5 * unit, 3.5 * unit);
    h.click_at(pos, false, t.draw());
    let shown = h.frames(1, t.draw());
    assert!(shown.contains("hover a pixel: (5,3) · 0x10010194 · #F59E0B"), "{shown}");
}

#[test]
fn initialised_data_under_the_display_warns_and_space_does_not() {
    // `.asciiz` where the display starts: error note with the heap link.
    let mut h = dock(machine(STRINGS_ONLY));
    let mut t = Tab3::default();
    let shown = h.frames(2, t.draw());
    for needle in [
        "base 0x10010000 is also where",
        "your .data lives — the noise on top",
        "is your strings drawn as pixels.",
        "Move it to 0x10040000 (heap)",
    ] {
        assert!(shown.contains(needle), "{needle:?} in {shown}");
    }
    assert!(!shown.contains("unit 8×8"), "the warning replaces the notes: {shown}");
    let red = h.colored.iter().find(|(t, _)| t.contains("is also where")).map(|(_, c)| *c);
    assert_eq!(red, Some(crate::theme::palette_ctx(&h.ctx).error));
    // The link moves the display to the heap, and the warning goes.
    h.click_text("Move it to", false, t.draw());
    assert_eq!(h.settings.bitmap.base_address, HEAP_BASE);
    let shown = h.frames(1, t.draw());
    assert!(!shown.contains("is also where") && shown.contains("base 0x10040000"), "{shown}");

    // A `.space` buffer at the base is the intended pattern.
    let mut h = dock(machine(SPACE));
    let shown = h.frames(2, t.draw());
    assert!(!shown.contains("is also where"), "{shown}");
}

#[test]
fn the_badge_marks_drawn_over_data_and_lost_keys() {
    let badge = |m: Machine| {
        let mut h = Harness::new();
        h.machine = m;
        let panel = DevicesPanel::new();
        let cx = h.t.cx();
        panel.badge(&cx)
    };
    let warn = Some(TabBadge { text: None, mark: Some(BadgeMark::WarnTriangle) });
    assert_eq!(badge(machine(STRINGS_DRAWN)), warn, "the program draws over its strings");
    assert_eq!(badge(machine(STRINGS_ONLY)), None, "strings, but the display is not used");
    assert_eq!(badge(machine(SPACE)), None, ".space is no conflict");
    assert_eq!(badge(Machine::new(MachineConfig::default())), None, "no program");
    let mut capped = machine(SPACE);
    capped.mem.devices.set_key_queue_cap(Some(Devices::KEY_QUEUE_CAP));
    for b in 0..17u8 {
        capped.mem.devices.push_key(b'a' + b);
    }
    assert_eq!(capped.mem.devices.dropped_keys(), 1);
    assert_eq!(badge(capped), warn, "the key queue overran");
}

#[test]
fn chips_follow_the_devices_and_the_key_queue_cap() {
    let mut d = Devices::default();
    let labels = chip_labels(&d, None);
    let status: Vec<&str> = labels.status.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(status, ["RX empty", "RX IE off", "TX ready"]);
    assert_eq!(labels.queued, "0 keys queued");
    d.push_key(b'a');
    assert_eq!(chip_labels(&d, None).queued, "1 key queued");
    d.tick(); // `a` reaches the receiver: it no longer counts as queued (R16).
    d.push_key(b'b');
    d.push_key(b'c');
    d.write(RECEIVER_CONTROL, 2);
    d.write(TRANSMITTER_DATA, u32::from(b'x'));
    let labels = chip_labels(&d, None);
    assert_eq!(
        labels.status,
        vec![
            ("RX ready".to_owned(), ChipKind::Ok),
            ("RX IE on".to_owned(), ChipKind::Neutral),
            ("TX busy".to_owned(), ChipKind::Neutral)
        ]
    );
    assert_eq!(labels.queued, "2 keys queued");
    // The setting alone (not applied to the machine yet) shows the cap.
    assert_eq!(chip_labels(&d, Some(16)).queued, "2 / 16 queued");

    // The cap on: 16 keys fit, the rest are lost.
    let mut capped = Devices::default();
    capped.set_key_queue_cap(Some(Devices::KEY_QUEUE_CAP));
    for b in 0..19u8 {
        capped.push_key(b'a' + b);
    }
    let labels = chip_labels(&capped, None);
    assert_eq!(labels.status[0], ("RX overrun · 3 keys lost".to_owned(), ChipKind::Bad));
    assert_eq!(labels.queued, "16 / 16 queued");
    capped.clear_queued_keys();
    let labels = chip_labels(&capped, None);
    assert_eq!((labels.status[0].0.as_str(), labels.queued.as_str()), ("RX empty", "0 / 16 queued"));
}

#[test]
fn the_chips_are_drawn_with_the_cap_on_and_off() {
    let mut m = machine(SPACE);
    m.mem.devices.push_key(b'a');
    let mut h = dock(m);
    let mut t = Tab3::default();
    assert!(h.frames(2, t.draw()).contains("1 key queued"));
    h.settings.machine.key_queue_cap = Some(Devices::KEY_QUEUE_CAP);
    h.machine.mem.devices.set_key_queue_cap(Some(Devices::KEY_QUEUE_CAP));
    for b in 0..20u8 {
        h.machine.mem.devices.push_key(b'b' + b);
    }
    let shown = h.frames(1, t.draw());
    assert!(shown.contains("16 / 16 queued") && shown.contains("RX overrun · 5 keys lost"), "{shown}");
    // Clear display empties the screen.
    h.machine.mem.devices.write(TRANSMITTER_DATA, u32::from(b'Z'));
    assert!(h.frames(1, t.draw()).contains('Z'));
    h.click_text("Clear display", false, t.draw());
    assert_eq!(h.machine.mem.devices.display_text(), "");
}

#[test]
fn settings_mode_opens_from_the_notes_and_closes_with_the_title_or_esc() {
    let mut h = dock(machine(SPACE));
    let mut t = Tab3::default();
    h.frames(2, t.draw());
    for (opener, closer) in [("base 0x10010000", "esc"), ("unit 8×8", "title"), (BITMAP_TITLE, "esc")] {
        h.click_text(opener, false, t.draw());
        let shown = h.frames(1, t.draw());
        assert_eq!(t.devices.mode(), Mode::Settings, "{opener}");
        for needle in [SETTINGS_TITLE, "Unit", "Display", "Base", "0x10010000 (static data)", "Grid", "Defaults"] {
            assert!(shown.contains(needle), "{needle:?} in {shown}");
        }
        assert!(shown.contains("32 × 32 units = 1024 words (4 KiB) · 0x10010000 – 0x10010fff (.data)"), "{shown}");
        if closer == "esc" {
            h.press_key(egui::Key::Escape, pos2(400.0, 280.0), t.draw());
        } else {
            h.click_text(SETTINGS_TITLE, false, t.draw());
        }
        h.frames(1, t.draw());
        assert_eq!(t.devices.mode(), Mode::Normal, "{closer} closes the settings");
    }
}

#[test]
fn the_settings_change_the_display() {
    let mut h = dock(machine(SPACE));
    let mut t = Tab3::default();
    t.devices.settings = true;
    h.frames(2, t.draw());
    // The unit width box opens its menu; 16 makes the display 16 units wide.
    h.click_text("8", false, t.draw());
    h.frames(1, t.draw());
    h.click_text("16", false, t.draw());
    assert_eq!(h.settings.bitmap.unit_width, 16);
    // The base menu: the heap preset.
    h.click_text("0x10010000 (static data)", false, t.draw());
    h.frames(1, t.draw());
    h.click_text("0x10040000 (heap)", false, t.draw());
    assert_eq!(h.settings.bitmap.base_address, HEAP_BASE);
    // Defaults puts everything back.
    h.click_text("Defaults", false, t.draw());
    assert_eq!(h.settings.bitmap, Settings::default().bitmap);
}

#[test]
fn typing_shows_the_keys_layout_until_esc() {
    let mut h = Harness::new();
    h.machine = machine(SPACE);
    h.screen = egui::vec2(560.0, 294.0);
    let mut t = Tab3::default();
    h.frames(2, t.draw());
    h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
    h.frames(1, t.draw());
    assert_eq!(t.devices.mode(), Mode::Keys);
    h.frame(vec![typed("ab"), key(egui::Key::Enter)], t.draw());
    h.frames(1, t.draw());
    assert_eq!(h.machine.mem.devices.queued_keys(), b"ab\n");
    let shown = h.painted();
    for needle in [
        FOCUSED_MESSAGE,
        "Keyboard",
        "Pending keys: 3",
        "Copy",
        "Last key: Enter (newline) = 10 = 0x0a · “a b",
        "still waiting",
    ] {
        assert!(shown.contains(needle), "{needle:?} in {shown}");
    }
    // `a` moves into the receiver: unread, it is still waiting with the queue.
    h.machine.mem.devices.tick();
    assert!(h.machine.mem.devices.receiver_ready());
    let line = t.keyboard.last_key_line(&h.machine.mem.devices).expect("a key was typed");
    assert!(line.ends_with(" · “a b ↵” still waiting"), "{line}");
    // Esc hands the keyboard back: the normal layout returns.
    h.frame(vec![key(egui::Key::Escape)], t.draw());
    h.frames(1, t.draw());
    assert_eq!(t.devices.mode(), Mode::Normal);
    assert_eq!(h.machine.mem.devices.queued_keys(), b"b\n", "Esc is not sent to the program");
    assert_eq!(h.machine.mem.devices.receiver_data(), b'a');
}

#[test]
fn a_bad_custom_base_shows_its_error_in_the_keys_layout() {
    let mut h = dock(machine(SPACE));
    let mut t = Tab3::default();
    let bm = &mut h.t.settings.bitmap;
    t.bitmap.submit_custom_text(bm, "0x10010002");
    let shown = h.frames(2, t.draw());
    assert_eq!(t.devices.mode(), Mode::Keys);
    for needle in ["Custom 0x10010000", "0x10010002", "Set", "is not word-aligned: the base address must be a multiple"]
    {
        assert!(shown.contains(needle), "{needle:?} in {shown}");
    }
    assert_eq!(h.settings.bitmap.base_address, DATA_BASE, "the bad address is not used");
}

/// Devices and the standalone Bitmap / Keyboard tabs in one frame: no id
/// clash (egui paints a 🔥 warning), one texture upload, and the keyboard
/// capture id goes to Devices.
#[test]
fn devices_and_the_standalone_tabs_share_one_frame() {
    let mut h = PaintHarness::new(machine(SPACE)).with_screen_size(1400.0, 700.0);
    let mut panels = Panels::new();
    fn both(panels: &mut Panels) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        |ui, cx| {
            ui.columns(3, |cols| {
                panels.tab_ui(Tab::Bitmap, &mut cols[0], cx);
                panels.tab_ui(Tab::Devices, &mut cols[1], cx);
                panels.tab_ui(Tab::Keyboard, &mut cols[2], cx);
            });
        }
    }
    h.frames(3, both(&mut panels));
    h.machine.mem.poke_u32(DATA_BASE, 0x00ff_0000);
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(
        RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 700.0))), ..Default::default() },
        |ui| {
            let mut cx = h.t.cx();
            both(&mut panels)(ui, &mut cx);
        },
    );
    let uploads = out.textures_delta.set.values().flatten().filter(|d| d.image.size() == [32, 32]).count();
    assert_eq!(uploads, 1, "the bitmap texture is uploaded once");
    out.textures_delta.clear();
    let painted = h.frames(1, both(&mut panels));
    assert!(!painted.contains('🔥'), "id clash: {painted}");
    assert!(painted.contains(BITMAP_TITLE) && painted.contains("How the bitmap display works"), "{painted}");
    // Focusing the shared capture id types into the Devices tab.
    h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
    h.frames(1, both(&mut panels));
    assert!(panels.keyboard.has_capture_focus(&h.ctx, Host::Devices));
    assert!(!panels.keyboard.has_capture_focus(&h.ctx, Host::Standalone));
    let painted = h.frames(1, both(&mut panels));
    assert!(painted.contains(FOCUSED_MESSAGE), "{painted}");
}

#[test]
fn the_standalone_tabs_keep_the_shared_capture_id_alone() {
    let mut h = Harness::new();
    h.machine.status = Status::Ready;
    let mut keyboard = KeyboardPanel::new();
    h.frames(1, |ui, cx| keyboard.ui(ui, cx));
    h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
    h.frames(1, |ui, cx| keyboard.ui(ui, cx));
    assert!(keyboard.has_capture_focus(&h.ctx, Host::Standalone));
    h.frame(vec![typed("q")], |ui, cx| keyboard.ui(ui, cx));
    assert_eq!(h.machine.mem.devices.queued_keys(), b"q");
}

/// The standalone Keyboard tab holds the shared capture id while it is alone;
/// once the Devices tab is shown too (drawn after it), Devices takes it back.
#[test]
fn a_shown_devices_tab_takes_the_capture_id_back() {
    let mut h = PaintHarness::new(machine(SPACE)).with_screen_size(1000.0, 600.0);
    let mut panels = Panels::new();
    h.frames(2, |ui, cx| panels.tab_ui(Tab::Keyboard, ui, cx));
    h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
    h.frames(1, |ui, cx| panels.tab_ui(Tab::Keyboard, ui, cx));
    assert!(panels.keyboard.has_capture_focus(&h.ctx, Host::Standalone), "alone, the standalone tab owns it");
    let mut both = |ui: &mut Ui, cx: &mut PanelCtx| {
        ui.columns(2, |cols| {
            panels.tab_ui(Tab::Keyboard, &mut cols[0], cx);
            panels.tab_ui(Tab::Devices, &mut cols[1], cx);
        });
    };
    h.frames(3, &mut both);
    let painted = h.frames(1, &mut both);
    assert!(!painted.contains('🔥'), "id clash: {painted}");
    assert!(panels.keyboard.has_capture_focus(&h.ctx, Host::Devices), "Devices first");
    assert!(!panels.keyboard.has_capture_focus(&h.ctx, Host::Standalone));
}

#[test]
fn pop_out_is_the_accessory() {
    let mut h = dock(machine(SPACE));
    let mut panel = DevicesPanel::new();
    let shown = h.frames(1, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(shown.contains("Pop out"), "{shown}");
    h.click_text("Pop out", false, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(h.actions.contains(&Action::PopOut(Tab::Devices)), "{:?}", h.actions);
}

#[test]
fn narrow_short_and_tiny_docks_do_not_panic() {
    for (w, h_) in [(1000.0, 700.0), (480.0, 218.0), (300.0, 200.0), (60.0, 40.0)] {
        for setup in 0..3 {
            let mut h = PaintHarness::new(machine(STRINGS_DRAWN)).with_screen_size(w, h_);
            let mut t = Tab3::default();
            match setup {
                1 => t.devices.settings = true,
                2 => {
                    let bm = &mut h.t.settings.bitmap;
                    t.bitmap.submit_custom_text(bm, "0x3");
                }
                _ => {}
            }
            h.frames(2, t.draw());
        }
    }
}

/// Draw every layout in each theme and audit the last frame.
#[test]
fn every_layout_reads_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        for layout in 0..4 {
            let src = if layout == 1 { STRINGS_DRAWN } else { SPACE };
            let mut m = machine(src);
            m.mem.devices.write(TRANSMITTER_DATA, u32::from(b'>'));
            m.mem.devices.set_key_queue_cap(Some(Devices::KEY_QUEUE_CAP));
            for b in 0..18u8 {
                m.mem.devices.push_key(b'a' + b);
            }
            let mut h = dock(m);
            let defaults = Settings::default();
            crate::appearance::apply(
                &h.ctx,
                crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
            );
            let mut t = Tab3::default();
            match layout {
                2 => t.devices.settings = true,
                3 => {
                    let bm = &mut h.t.settings.bitmap;
                    t.bitmap.submit_custom_text(bm, "0x10010002");
                    h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
                }
                _ => {}
            }
            let mut draw = t.draw();
            h.frames(2, &mut draw);
            let ctx = h.ctx.clone();
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(560.0, 294.0))),
                    ..Default::default()
                },
                |ui| {
                    let mut cx = h.t.cx();
                    draw(ui, &mut cx);
                },
            );
            out.textures_delta.clear();
            audit::assert_readable(&h.ctx, &out);
        }
    }
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    // Every literal non-ASCII character of this package's strings, minus the
    // ones `wb::icons` paints (▾ ⚠ ⤢ ✓ and the ▴ caret).
    let typed = "· — – × … “ ”";
    for (mono, weight) in [
        (false, Weight::Regular),
        (false, Weight::Medium),
        (false, Weight::SemiBold),
        (false, Weight::Bold),
        (true, Weight::Regular),
        (true, Weight::SemiBold),
    ] {
        let family = wbtext::family(&ctx, mono, weight);
        let missing = wbtext::missing_glyphs(&ctx, &family, typed);
        assert!(missing.is_empty(), "{family:?} lacks {missing:?}");
    }
    // The key labels of `Sent:` and the last-key line fall back to egui's
    // proportional fonts where Plex Mono lacks them.
    let keys = "↵ ⇤ ⇥";
    let mono = wbtext::family(&ctx, true, Weight::Regular);
    let missing = wbtext::missing_glyphs(&ctx, &mono, keys);
    let fallback = wbtext::missing_glyphs(&ctx, &egui::FontFamily::Proportional, &missing.iter().collect::<String>());
    assert!(fallback.is_empty(), "no font has {fallback:?}");
    for c in ['▾', '⚠', '⤢', '✓'] {
        assert!(icons::glyph_icon(c).is_some(), "{c} is painted");
    }
}
