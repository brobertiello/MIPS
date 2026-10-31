//! Narrow-dock tests of the Variables columns (POLISH-RUN, RB §12, R67).

use super::*;

/// R67: the 1024 merged dock (376 px of table) shrinks name and type first,
/// so the value keeps its preferred width; the 380 px dock still keeps the
/// value's 80 px minimum, and wide docks use the board widths.
#[test]
fn name_and_type_give_way_before_the_value() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    let mut checked = false;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let s = metrics(ui).s;
        let name_w = text_w(ui, NAME_W, true);
        let at = |w: f32| columns(ui, Rect::from_min_size(pos2(12.0, 0.0), vec2(w, 10.0)));
        let wide = at(536.0);
        assert!((wide[1] - wide[0] - name_w).abs() < 0.01, "{wide:?}");
        let merged = at(376.0);
        assert!(merged[1] - merged[0] < name_w - 1.0, "the name gives way: {merged:?}");
        assert!(merged[1] - merged[0] >= name_w * NAME_TYPE_MIN - 0.5, "{merged:?}");
        assert!(merged[3] - merged[2] >= VALUE_PREF_W * s - 0.5, "the value keeps its room: {merged:?}");
        for w in [356.0, 300.0, 240.0] {
            let e = at(w);
            assert!(e[3] - e[2] >= VALUE_MIN_W * s - 0.5, "{w}: {e:?}");
            assert!(e[1] >= e[0] && e[2] >= e[1] && e[4] == 12.0 + w, "{w}: {e:?}");
        }
        checked = true;
    });
    out.textures_delta.clear();
    assert!(checked);
}
