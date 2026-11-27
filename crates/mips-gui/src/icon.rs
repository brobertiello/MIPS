//! The app icon, drawn procedurally (a processor chip on a blue tile).
//!
//! The window icon is drawn at run time. The Windows exe and installer use
//! `assets/icon/mips-sim.ico`, rendered from the same drawing; a test keeps
//! it current (`MIPS_WRITE_ICO=1 cargo test -p mips-gui --lib icon` rewrites it).

use eframe::egui::IconData;

/// Icon edge length in pixels.
pub const SIZE: u32 = 64;

const TILE: [u8; 4] = [38, 84, 170, 255];
const CHIP: [u8; 4] = [235, 238, 245, 255];
const CORE: [u8; 4] = [255, 196, 64, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// The colour of pixel `(x, y)`.
fn pixel(x: u32, y: u32) -> [u8; 4] {
    let (x, y) = (x as i32, y as i32);
    let size = SIZE as i32;
    // Rounded tile.
    let radius = 12;
    let cx = x.clamp(radius, size - 1 - radius);
    let cy = y.clamp(radius, size - 1 - radius);
    if (x - cx).pow(2) + (y - cy).pow(2) > radius * radius {
        return CLEAR;
    }
    // Chip body with a core.
    let (lo, hi) = (18, 45);
    let inside = |v: i32| (lo..=hi).contains(&v);
    if inside(x) && inside(y) {
        let (clo, chi) = (26, 37);
        let core = (clo..=chi).contains(&x) && (clo..=chi).contains(&y);
        return if core { CORE } else { CHIP };
    }
    // Pins: four per side, 3 px wide, 6 px long.
    let pin = |v: i32| {
        (0..4).any(|i| {
            let start = 21 + i * 6;
            (start..start + 3).contains(&v)
        })
    };
    let near = |v: i32| (lo - 7..lo).contains(&v) || (hi + 1..=hi + 7).contains(&v);
    if (pin(x) && near(y)) || (pin(y) && near(x)) {
        return CHIP;
    }
    TILE
}

/// RGBA icon data for the window.
pub fn app_icon() -> IconData {
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            rgba.extend_from_slice(&pixel(x, y));
        }
    }
    IconData { rgba, width: SIZE, height: SIZE }
}

/// The icon at `size` × `size` pixels, 4 × 4 supersampled from the 64 px drawing.
pub fn render(size: u32) -> Vec<u8> {
    const SUB: u32 = 4;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 4];
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let map = |v: u32, s: u32| ((v * SUB + s) * SIZE / (size * SUB)).min(SIZE - 1);
                    let p = pixel(map(x, sx), map(y, sy));
                    let a = u32::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u32::from(p[c]) * a;
                    }
                    sum[3] += a;
                }
            }
            let n = SUB * SUB;
            let a = sum[3];
            let px = match std::num::NonZeroU32::new(a) {
                None => [0, 0, 0, 0],
                Some(nz) => [(sum[0] / nz) as u8, (sum[1] / nz) as u8, (sum[2] / nz) as u8, (a / n) as u8],
            };
            rgba.extend_from_slice(&px);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sizes in the .ico file.
    const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

    /// A .ico with one PNG image per size in [`ICO_SIZES`].
    fn ico_bytes() -> Vec<u8> {
        let pngs: Vec<Vec<u8>> = ICO_SIZES
            .iter()
            .map(|&size| {
                let image = image::RgbaImage::from_raw(size, size, render(size)).expect("buffer size");
                let mut png = Vec::new();
                image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).expect("png");
                png
            })
            .collect();
        let count = ICO_SIZES.len() as u16;
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 1, 0]);
        out.extend_from_slice(&count.to_le_bytes());
        let mut offset = 6 + 16 * u32::from(count);
        for (&size, png) in ICO_SIZES.iter().zip(&pngs) {
            let edge = if size >= 256 { 0 } else { size as u8 };
            out.extend_from_slice(&[edge, edge, 0, 0, 1, 0, 32, 0]);
            out.extend_from_slice(&(png.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += png.len() as u32;
        }
        for png in &pngs {
            out.extend_from_slice(png);
        }
        out
    }

    #[test]
    fn committed_ico_is_current() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon/mips-sim.ico");
        let fresh = ico_bytes();
        if std::env::var_os("MIPS_WRITE_ICO").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &fresh).unwrap();
        }
        let committed = std::fs::read(&path).unwrap_or_default();
        assert!(committed == fresh, "{} is out of date: rerun with MIPS_WRITE_ICO=1", path.display());
    }

    #[test]
    fn render_matches_the_drawing_at_64_px() {
        assert_eq!(render(SIZE), app_icon().rgba);
    }

    #[test]
    fn icon_has_expected_shape() {
        let icon = app_icon();
        assert_eq!(icon.rgba.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(pixel(0, 0), CLEAR, "rounded corners are transparent");
        assert_eq!(pixel(32, 32), CORE);
        assert_eq!(pixel(20, 20), CHIP);
        assert_eq!(pixel(5, 32), TILE);
        assert_eq!(pixel(22, 14), CHIP, "a pin above the chip");
    }
}
