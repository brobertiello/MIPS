//! The window icon, drawn procedurally (a processor chip on a blue tile) so
//! no image files are needed.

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

#[cfg(test)]
mod tests {
    use super::*;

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
