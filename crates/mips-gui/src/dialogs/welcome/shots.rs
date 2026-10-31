//! Shots of the Welcome window (PLAN §0 rule 14), to `target/shots/dialogs_b/`:
//!
//! * `welcome_{light,dark,phosphor}.png`: `5-windows/WinWelcome.png` (factorial
//!   loaded in Write, the two session-restore cards from this module's
//!   builders under the scrim, R43).
//! * `welcome_back.png`: the user's own file ("Welcome back — {name} is open").
//! * `welcome_960.png`: the same at 960 × 600.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_b_ --test-threads=1`.

use super::{reopen_failed_notice, restored_draft_notice};
use crate::notify::{Notifier, Ttl};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};

/// factorial.asm in Write with the Welcome window and (when `cards`) the restore cards.
fn welcome(width: f32, height: f32, theme: ThemeChoice, cards: bool) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
    shot.app(|app| {
        app.shell.notifier = Notifier::default();
        if cards {
            app.shell.notifier.push(1.0, reopen_failed_notice(r"D:\USB\old_labs\lab2.asm", None).ttl(Ttl::Secs(1e9)));
            app.shell
                .notifier
                .push(1.0, restored_draft_notice("factorial.asm", Some("10:41".into())).ttl(Ttl::Secs(1e9)));
        }
        app.shell.windows.show_welcome = true;
    });
    shot.frames(3);
    shot
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_b_ --test-threads=1`"]
fn shots_dialogs_b_welcome() {
    let dir = out_dir("dialogs_b");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        welcome(1440.0, 900.0, theme, true).save(dir.join(format!("welcome_{name}.png")));
    }
    welcome(960.0, 600.0, ThemeChoice::Light, false).save(dir.join("welcome_960.png"));
    let mut shot = welcome(1440.0, 900.0, ThemeChoice::Light, false);
    shot.app(|app| {
        app.doc.path = Some(std::path::PathBuf::from(r"C:\labs\lab2.asm"));
        app.shell.example_name = None;
    });
    shot.frames(3).save(dir.join("welcome_back.png"));
}
