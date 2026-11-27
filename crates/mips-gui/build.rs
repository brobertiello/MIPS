//! Build script of mips-gui: bundle IBM Plex when its TTFs are present
//! (SS §2.1, PLAN §3 C3).
//!
//! `cfg(mips_plex_fonts)` is set only when all seven files exist in
//! `assets/fonts`, so `src/fonts.rs` never `include_bytes!`s a missing file.
//! The list must match `fonts::PLEX_FILES` (a unit test checks it).
//!
//! On Windows it also embeds `assets/icon/mips-sim.ico` and the file version
//! information, so Explorer, the taskbar and Apps show the app's icon and name.

use std::path::Path;

const PLEX_FILES: [&str; 7] = [
    "IBMPlexSans-Regular.ttf",
    "IBMPlexSans-Medium.ttf",
    "IBMPlexSans-SemiBold.ttf",
    "IBMPlexSans-Bold.ttf",
    "IBMPlexMono-Regular.ttf",
    "IBMPlexMono-Medium.ttf",
    "IBMPlexMono-SemiBold.ttf",
];

fn main() {
    println!("cargo::rustc-check-cfg=cfg(mips_plex_fonts)");
    // A directory is scanned for any change, so adding or removing a TTF reruns this script.
    println!("cargo::rerun-if-changed=assets/fonts");
    let dir = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("fonts");
    if PLEX_FILES.iter().all(|file| dir.join(file).is_file()) {
        println!("cargo::rustc-cfg=mips_plex_fonts");
    }
    windows_resources();
}

/// Icon and version information for the Windows exe.
fn windows_resources() {
    println!("cargo::rerun-if-changed=assets/icon/mips-sim.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/mips-sim.ico")
            .set("ProductName", "MIPS Assembly Simulator")
            .set("FileDescription", "MIPS Assembly Simulator")
            .set("InternalName", "mips-sim")
            .set("OriginalFilename", "mips-sim.exe")
            .set("LegalCopyright", "Copyright (c) 2026 Brandon Robertiello. MIT License.");
        if let Err(e) = res.compile() {
            // A missing resource compiler only costs the icon, not the build.
            println!("cargo::warning=mips-sim.exe built without its icon: {e}");
        }
    }
}
