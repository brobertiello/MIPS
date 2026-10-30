//! Pure logic of the MARS-style bitmap display: geometry derived from the
//! settings, unit addressing, colours and reading the displayed memory.

use crate::format::parse_address;
use crate::settings::BitmapSettings;
use eframe::egui::{Color32, Vec2};
use mips_core::layout::{DATA_BASE, GP_INIT, HEAP_BASE, MMIO_BASE};
use mips_core::memory::Memory;
use mips_core::program::{DataItem, DataKind};

/// Unit sizes offered in the configuration bar (pixels per unit).
pub const UNIT_SIZES: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// Display sizes offered in the configuration bar (pixels).
pub const DISPLAY_SIZES: [u32; 5] = [64, 128, 256, 512, 1024];

/// Upper bound on units per side, whatever the (possibly hand-edited) settings say.
pub const MAX_UNITS_PER_SIDE: u32 = 1024;

/// A named base-address choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasePreset {
    pub label: &'static str,
    pub addr: u32,
    pub help: &'static str,
}

/// The base addresses MARS offers.
pub const BASE_PRESETS: [BasePreset; 4] = [
    BasePreset {
        label: "0x10010000 (static data)",
        addr: DATA_BASE,
        help: "Start of .data: a .space array declared first in .data lands here.",
    },
    BasePreset {
        label: "0x10008000 ($gp)",
        addr: GP_INIT,
        help: "The initial value of $gp: store with sw $t0, offset($gp).",
    },
    BasePreset {
        label: "0x10040000 (heap)",
        addr: HEAP_BASE,
        help: "Start of the heap: the first block returned by sbrk (syscall 9).",
    },
    BasePreset {
        label: "0xffff0000 (MMIO)",
        addr: MMIO_BASE,
        help: "The memory-mapped I/O area (the first 4 words are the keyboard & display registers).",
    },
];

/// The preset matching `addr`, if any.
pub fn preset_for(addr: u32) -> Option<&'static BasePreset> {
    BASE_PRESETS.iter().find(|p| p.addr == addr)
}

/// Display layout in units, derived defensively from [`BitmapSettings`]
/// (zero or absurd values are clamped so drawing never divides by zero).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Geometry {
    /// Units per row.
    pub cols: u32,
    /// Number of unit rows.
    pub rows: u32,
    /// Pixels per unit, horizontally / vertically.
    pub unit_w: u32,
    pub unit_h: u32,
    /// Word-aligned address of unit (0, 0).
    pub base: u32,
}

impl Geometry {
    /// Units per row/column from the pixel sizes, with every value clamped to a sane range.
    pub fn from_settings(s: &BitmapSettings) -> Self {
        let unit_w = s.unit_width.clamp(1, 1024);
        let unit_h = s.unit_height.clamp(1, 1024);
        let cols = (s.display_width.clamp(1, 1 << 16) / unit_w).clamp(1, MAX_UNITS_PER_SIDE);
        let rows = (s.display_height.clamp(1, 1 << 16) / unit_h).clamp(1, MAX_UNITS_PER_SIDE);
        Self { cols, rows, unit_w, unit_h, base: s.base_address & !3 }
    }

    /// Total number of units (= words shown).
    pub fn unit_count(&self) -> u32 {
        self.cols * self.rows
    }

    /// Bytes of memory covered by the display.
    pub fn byte_len(&self) -> u64 {
        self.unit_count() as u64 * 4
    }

    /// Address of the word shown at unit (`x`, `y`): `base + 4 * (y * cols + x)`
    /// (wrapping around the 32-bit address space).
    pub fn unit_address(&self, x: u32, y: u32) -> u32 {
        self.base.wrapping_add(y.wrapping_mul(self.cols).wrapping_add(x).wrapping_mul(4))
    }

    /// Address of the last byte covered by the display.
    pub fn last_address(&self) -> u32 {
        self.base.wrapping_add((self.byte_len() - 1) as u32)
    }

    /// Whether the byte at `addr` is part of the displayed memory (taking
    /// wrap-around at the top of the address space into account).
    pub fn covers(&self, addr: u32) -> bool {
        (addr.wrapping_sub(self.base) as u64) < self.byte_len()
    }

    /// Display size in (logical) pixels.
    pub fn pixel_size(&self) -> (u32, u32) {
        (self.cols * self.unit_w, self.rows * self.unit_h)
    }

    /// The unit under a point given as a fraction (0..1, 0..1) of the display.
    pub fn unit_at_fraction(&self, fx: f32, fy: f32) -> Option<(u32, u32)> {
        if !(0.0..1.0).contains(&fx) || !(0.0..1.0).contains(&fy) {
            return None;
        }
        let x = ((fx * self.cols as f32) as u32).min(self.cols - 1);
        let y = ((fy * self.rows as f32) as u32).min(self.rows - 1);
        Some((x, y))
    }
}

/// The colour of a unit: the word's low 24 bits as `0x00RRGGBB`.
pub fn word_to_color(word: u32) -> Color32 {
    let [b, g, r, _] = word.to_le_bytes();
    Color32::from_rgb(r, g, b)
}

/// Parse a typed base address (`0x10010000`, `10010000`, `268500992`). It
/// must be word-aligned because every unit is one word.
pub fn parse_base_address(text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Type an address such as 0x10010000.".into());
    }
    let addr = parse_address(t).ok_or_else(|| format!("\"{t}\" is not an address. Use hex such as 0x10010000."))?;
    if addr % 4 != 0 {
        return Err(format!("0x{addr:08x} is not word-aligned: the base address must be a multiple of 4."));
    }
    Ok(addr)
}

/// Largest size with the aspect ratio `w:h` that fits in `available`. When
/// at least one pixel per pixel fits, the scale is rounded down to a whole
/// number so units stay crisp and equally sized.
pub fn fit_size(available: Vec2, w: u32, h: u32) -> Vec2 {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let scale = (available.x / w).min(available.y / h).max(0.0);
    let scale = if scale >= 1.0 { scale.floor() } else { scale };
    Vec2::new(w * scale, h * scale)
}

/// The preset the overlap warning suggests: the heap, where nothing the
/// assembler placed can be drawn over.
pub const HEAP_PRESET: &BasePreset = &BASE_PRESETS[2];

impl Geometry {
    /// Whether the display shows any byte of `[start, start + len)` (both
    /// ranges may wrap at the top of the address space).
    pub fn overlaps(&self, start: u32, len: u64) -> bool {
        if len == 0 {
            return false;
        }
        // Two circular ranges meet when one holds the other's first byte.
        self.covers(start) || u64::from(self.base.wrapping_sub(start)) < len
    }
}

/// Whether a declaration fills memory with values the program wrote in its
/// source (`.space` and `.extern` only reserve zeros).
pub fn is_initialised(item: &DataItem) -> bool {
    !matches!(item.kind, DataKind::Space | DataKind::Extern) && item.size > 0
}

/// The first initialised data declaration (not `.space`) the display covers:
/// the display then shows that data as noise (RC §7.3 overlap edge).
pub fn overlapping_data<'a>(items: &'a [DataItem], geo: &Geometry) -> Option<&'a DataItem> {
    items.iter().find(|d| is_initialised(d) && geo.overlaps(d.addr, u64::from(d.size)))
}

/// Read every displayed word and convert it to a colour, row by row.
/// `Memory::peek_words` looks each 4 KiB page up once (pages never written
/// read as black) and reads the MMIO device registers without side effects.
pub fn render_pixels(mem: &Memory, geo: &Geometry) -> Vec<Color32> {
    let mut words = vec![0u32; geo.unit_count() as usize];
    mem.peek_words(geo.base, &mut words);
    words.into_iter().map(word_to_color).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(unit: u32, size: u32, base: u32) -> BitmapSettings {
        BitmapSettings {
            unit_width: unit,
            unit_height: unit,
            display_width: size,
            display_height: size,
            base_address: base,
        }
    }

    #[test]
    fn default_geometry() {
        let g = Geometry::from_settings(&BitmapSettings::default());
        assert_eq!((g.cols, g.rows), (32, 32));
        assert_eq!(g.unit_count(), 1024);
        assert_eq!(g.base, DATA_BASE);
        assert_eq!(g.pixel_size(), (256, 256));
        assert_eq!(g.last_address(), DATA_BASE + 4 * 1024 - 1);
    }

    #[test]
    fn unit_addressing_is_row_major_words() {
        let g = Geometry::from_settings(&settings(8, 256, DATA_BASE));
        assert_eq!(g.unit_address(0, 0), 0x1001_0000);
        assert_eq!(g.unit_address(1, 0), 0x1001_0004);
        assert_eq!(g.unit_address(31, 0), 0x1001_007c);
        assert_eq!(g.unit_address(0, 1), 0x1001_0080);
        assert_eq!(g.unit_address(5, 2), 0x1001_0000 + 4 * (2 * 32 + 5));
        // Non-square: 512x256 display of 4x4 units = 128 x 64 units.
        let s = BitmapSettings {
            unit_width: 4,
            unit_height: 4,
            display_width: 512,
            display_height: 256,
            base_address: HEAP_BASE,
        };
        let g = Geometry::from_settings(&s);
        assert_eq!((g.cols, g.rows), (128, 64));
        assert_eq!(g.unit_address(0, 1), HEAP_BASE + 512);
    }

    #[test]
    fn addresses_wrap_at_the_top_of_memory() {
        let g = Geometry::from_settings(&settings(1, 1024, MMIO_BASE));
        // 0x10000 bytes above 0xffff0000 wraps to address 0: row 16 of 1024-word rows.
        assert_eq!(g.unit_address(0, 16), 0x0000_0000);
        assert_eq!(g.unit_address(1, 16), 0x0000_0004);
        assert_eq!(g.last_address(), MMIO_BASE.wrapping_add(4 * 1024 * 1024 - 1));
    }

    #[test]
    fn coverage_of_addresses() {
        let g = Geometry::from_settings(&BitmapSettings::default()); // 4 KiB from .data
        assert!(g.covers(DATA_BASE));
        assert!(g.covers(DATA_BASE + 4095));
        assert!(!g.covers(DATA_BASE + 4096));
        assert!(!g.covers(DATA_BASE - 1));
        let mmio = Geometry::from_settings(&settings(1, 1024, MMIO_BASE));
        assert!(mmio.covers(mips_core::layout::TRANSMITTER_DATA));
        assert!(mmio.covers(0)); // wrapped around
        assert!(!g.covers(mips_core::layout::RECEIVER_CONTROL));
    }

    #[test]
    fn bad_settings_are_clamped() {
        let g = Geometry::from_settings(&BitmapSettings {
            unit_width: 0,
            unit_height: 64,
            display_width: 0,
            display_height: 16,
            base_address: 0x1001_0003,
        });
        assert_eq!((g.cols, g.rows), (1, 1));
        assert_eq!(g.base, 0x1001_0000);
        let huge = Geometry::from_settings(&settings(1, 100_000, DATA_BASE));
        assert_eq!((huge.cols, huge.rows), (MAX_UNITS_PER_SIDE, MAX_UNITS_PER_SIDE));
    }

    fn item(addr: u32, size: u32, kind: DataKind) -> DataItem {
        DataItem { addr, kind, size, labels: Vec::new(), loc: Default::default() }
    }

    #[test]
    fn overlap_is_initialised_data_inside_the_display() {
        let g = Geometry::from_settings(&settings(16, 256, DATA_BASE)); // 256 words = 1 KiB
        let text = item(DATA_BASE + 8, 12, DataKind::Asciiz);
        let buffer = item(DATA_BASE, 1024, DataKind::Space);
        assert_eq!(overlapping_data(std::slice::from_ref(&text), &g), Some(&text));
        assert_eq!(overlapping_data(std::slice::from_ref(&buffer), &g), None, ".space is the MARS pattern");
        // A string after the display, and one that starts before it and reaches in.
        let after = item(DATA_BASE + 1024, 4, DataKind::Asciiz);
        let reaching = item(DATA_BASE - 4, 8, DataKind::Word);
        assert_eq!(overlapping_data(std::slice::from_ref(&after), &g), None);
        assert_eq!(overlapping_data(std::slice::from_ref(&reaching), &g), Some(&reaching));
        assert_eq!(overlapping_data(&[item(DATA_BASE, 0, DataKind::Byte)], &g), None, "empty");
        assert_eq!(overlapping_data(&[item(DATA_BASE, 4, DataKind::Extern)], &g), None);
        // Moved to the heap: nothing overlaps any more.
        let heap = Geometry::from_settings(&settings(16, 256, HEAP_PRESET.addr));
        assert_eq!(overlapping_data(&[text, reaching], &heap), None);
    }

    #[test]
    fn overlap_wraps_at_the_top_of_memory() {
        let g = Geometry::from_settings(&settings(1, 1024, MMIO_BASE)); // wraps to address 0
        assert!(g.overlaps(0x10, 4));
        assert!(g.overlaps(MMIO_BASE - 4, 8));
        assert!(!g.overlaps(MMIO_BASE - 8, 4));
        assert!(!g.overlaps(DATA_BASE, 0));
    }

    #[test]
    fn hover_fraction_to_unit() {
        let g = Geometry::from_settings(&settings(8, 256, DATA_BASE));
        assert_eq!(g.unit_at_fraction(0.0, 0.0), Some((0, 0)));
        assert_eq!(g.unit_at_fraction(0.999, 0.5), Some((31, 16)));
        assert_eq!(g.unit_at_fraction(1.0, 0.5), None);
        assert_eq!(g.unit_at_fraction(-0.1, 0.5), None);
    }

    #[test]
    fn colours_are_00rrggbb() {
        assert_eq!(word_to_color(0x00ff_0000), Color32::from_rgb(255, 0, 0));
        assert_eq!(word_to_color(0x0000_ff00), Color32::from_rgb(0, 255, 0));
        assert_eq!(word_to_color(0x0000_00ff), Color32::from_rgb(0, 0, 255));
        // The top byte is ignored.
        assert_eq!(word_to_color(0xab12_3456), Color32::from_rgb(0x12, 0x34, 0x56));
    }

    #[test]
    fn base_address_parsing() {
        assert_eq!(parse_base_address("0x10010000"), Ok(0x1001_0000));
        assert_eq!(parse_base_address(" 10040000 "), Ok(0x1004_0000));
        assert!(parse_base_address("0x10010002").unwrap_err().contains("multiple of 4"));
        assert!(parse_base_address("").is_err());
        assert!(parse_base_address("hello").unwrap_err().contains("not an address"));
    }

    #[test]
    fn fitting_keeps_aspect_and_crisp_scale() {
        assert_eq!(fit_size(Vec2::new(600.0, 300.0), 256, 256), Vec2::new(256.0, 256.0));
        assert_eq!(fit_size(Vec2::new(1100.0, 900.0), 256, 256), Vec2::new(768.0, 768.0));
        assert_eq!(fit_size(Vec2::new(100.0, 200.0), 512, 256), Vec2::new(100.0, 50.0));
        assert_eq!(fit_size(Vec2::new(0.0, 0.0), 0, 0), Vec2::new(0.0, 0.0));
    }

    #[test]
    fn rendering_reads_words_from_memory() {
        let mut mem = Memory::new();
        let g = Geometry::from_settings(&settings(8, 256, DATA_BASE));
        mem.poke_u32(g.unit_address(0, 0), 0x00ff_0000);
        mem.poke_u32(g.unit_address(31, 31), 0x0000_00ff);
        mem.poke_u32(g.unit_address(3, 1), 0x0012_3456);
        let px = render_pixels(&mem, &g);
        assert_eq!(px.len(), 1024);
        assert_eq!(px[0], Color32::from_rgb(255, 0, 0));
        assert_eq!(px[1023], Color32::from_rgb(0, 0, 255));
        assert_eq!(px[32 + 3], Color32::from_rgb(0x12, 0x34, 0x56));
        assert_eq!(px[1], Color32::BLACK);
    }

    #[test]
    fn rendering_spans_pages_and_unaligned_starts() {
        let mut mem = Memory::new();
        // Base in the middle of a page; the display covers several pages and
        // a page that was never written.
        let base = DATA_BASE + 0xff0;
        let g = Geometry::from_settings(&settings(1, 64, base)); // 4096 units = 16 KiB
        mem.poke_u32(base, 0x0000_0001);
        mem.poke_u32(base + 0x10, 0x0000_0002); // first word of the next page
        mem.poke_u32(g.unit_address(63, 63), 0x0000_0003);
        let px = render_pixels(&mem, &g);
        assert_eq!(px.len(), 4096);
        assert_eq!(px[0], Color32::from_rgb(0, 0, 1));
        assert_eq!(px[4], Color32::from_rgb(0, 0, 2));
        assert_eq!(px[4095], Color32::from_rgb(0, 0, 3));
        assert_eq!(px.iter().filter(|c| **c != Color32::BLACK).count(), 3);
    }

    /// The block read (`Memory::peek_words`) shows exactly what reading each
    /// unit's word on its own would: across pages, over the MMIO device
    /// registers and wrapping past the top of memory.
    #[test]
    fn rendering_matches_word_by_word_reads() {
        let mut mem = Memory::new();
        mem.poke_u32(MMIO_BASE + 0x20, 0x00ab_cdef);
        mem.poke_u32(0x0000_0010, 0x0000_7f00); // after wrapping around
        mem.devices.push_key(b'k');
        mem.devices.tick();
        for (unit, size, base) in [(1, 256, MMIO_BASE), (4, 256, DATA_BASE + 0xff0), (8, 512, GP_INIT)] {
            let g = Geometry::from_settings(&settings(unit, size, base));
            let px = render_pixels(&mem, &g);
            assert_eq!(px.len(), g.unit_count() as usize);
            for (i, color) in px.iter().enumerate() {
                let addr = g.base.wrapping_add(4 * i as u32);
                assert_eq!(*color, word_to_color(mem.peek_u32(addr)), "unit {i} at {addr:#010x}");
            }
        }
        let mmio = render_pixels(&mem, &Geometry::from_settings(&settings(1, 256, MMIO_BASE)));
        assert_eq!(mmio[0x20 / 4], Color32::from_rgb(0xab, 0xcd, 0xef));
        assert_eq!(mmio[(0x1_0000 + 0x10) / 4], Color32::from_rgb(0, 0x7f, 0));
    }
}
