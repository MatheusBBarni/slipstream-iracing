//! Rasterises the app icon (`assets/brand/slipstream-icon.svg`) at build time,
//! so the SVG stays the only source:
//!
//! * straight-alpha RGBA frames, one per tray size, which `tray.rs` draws its
//!   connection badge on;
//! * on Windows, an `.ico` embedded as icon resource 1. GPUI's Windows platform
//!   loads that resource for every window (title bar, taskbar, Alt+Tab), and
//!   Explorer shows it for the exe.

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

const SVG: &str = "../../assets/brand/slipstream-icon.svg";
/// Frames for the tray, which uses the shell's small-icon size (16 px at 100 %
/// scaling, 20, 24, 32... above). Keep in step with `tray.rs`.
const TRAY_SIZES: [u32; 6] = [16, 20, 24, 32, 40, 48];
/// The sizes Windows asks an `.ico` for across DPI settings and views.
const ICO_SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={SVG}");
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let tree = usvg::Tree::from_data(&fs::read(SVG)?, &usvg::Options::default())?;

    for size in TRAY_SIZES {
        let rgba: Vec<u8> = render(&tree, size)?
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        fs::write(out.join(format!("icon-{size}.rgba")), rgba)?;
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let ico = out.join("slipstream.ico");
        write_ico(&tree, &ico)?;
        let rc = out.join("slipstream.rc");
        // The path is a C string in the .rc file: escape its backslashes.
        let ico_path = ico.display().to_string().replace('\\', "\\\\");
        fs::write(&rc, format!("1 ICON \"{ico_path}\"\n"))?;
        embed_resource::compile(&rc, embed_resource::NONE).manifest_optional()?;
    }
    Ok(())
}

fn render(tree: &usvg::Tree, size: u32) -> Result<tiny_skia::Pixmap, Box<dyn Error>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("icon size is zero")?;
    let scale = size as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

/// Writes an `.ico` of PNG frames (Windows Vista and later read PNG frames at
/// any size).
fn write_ico(tree: &usvg::Tree, path: &Path) -> Result<(), Box<dyn Error>> {
    let mut frames = Vec::new();
    for size in ICO_SIZES {
        frames.push((size, render(tree, size)?.encode_png()?));
    }
    let count = u16::try_from(frames.len())?;
    let mut ico = Vec::new();
    // ICONDIR: reserved, type 1 (icon), frame count.
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * u32::from(count);
    for (size, png) in &frames {
        // 0 stands for 256.
        let side = u8::try_from(*size).unwrap_or(0);
        let len = u32::try_from(png.len())?;
        // ICONDIRENTRY: width, height, palette, reserved, planes, bits per
        // pixel, byte length, offset.
        ico.extend_from_slice(&[side, side, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&len.to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += len;
    }
    for (_, png) in &frames {
        ico.extend_from_slice(png);
    }
    fs::write(path, ico)?;
    Ok(())
}
