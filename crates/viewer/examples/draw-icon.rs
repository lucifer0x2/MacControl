//! Draws MacControl's icon in the sizes `iconutil` wants.
//!
//!     cargo run -p macremote-viewer --example draw-icon -- DIRECTORY.iconset
//!
//! `scripts/viewer/make-icon.sh` makes the app's icon file from them.

use std::path::Path;

/// The size in points, and the pixels per point. Without the largest, 512 at 2,
/// which would be more than all others together.
const SIZES: [(usize, usize); 9] =
    [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1)];

fn main() -> std::io::Result<()> {
    let directory = std::env::args().nth(1).expect("usage: draw-icon DIRECTORY.iconset");
    std::fs::create_dir_all(&directory)?;
    for (points, scale) in SIZES {
        let png = macremote_viewer::icon::of_maccontrol(points * scale).expect("a bitmap to draw into");
        let retina = if scale == 2 { "@2x" } else { "" };
        std::fs::write(Path::new(&directory).join(format!("icon_{points}x{points}{retina}.png")), png)?;
    }
    Ok(())
}
