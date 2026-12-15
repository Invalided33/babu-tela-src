//! The app's icon, drawn in build/icon.svg: a baboon (the "Babu" of the
//! name) holding a screen (the "Tela"). `cargo xtask icones` makes it into
//! what Windows and the app take: build/appicon.png, 512 px (the window,
//! the sign-in card, the notifications, the download page),
//! build/appicon-16.png (the tray and the title bar at 100 %), and
//! build/windows/icon.ico (the .exe's and the installer's, which Explorer,
//! the taskbar and the shortcuts show), in each size Windows asks for at
//! each scale of the screen, every one drawn from the vectors at its own
//! size; 16 px redrawn by hand (`SMALL`).

use resvg::{tiny_skia, usvg};

use crate::Result;
use crate::tools::root;

/// Windows' sizes for an app's icon (16 to 24 in lists and title bars, 24
/// to 48 in the taskbar, 32 to 96 in Explorer's views, 256 in the biggest).
const ICO_SIZES: &[u32] = &[16, 20, 24, 30, 32, 36, 40, 48, 64, 96, 128, 256];

/// The icon redrawn by hand for 16 px, where the drawing's eyes, fingers
/// and bars melt into the fur and the screen: over the drawing at that
/// size, each letter a colour of `PALETTE`, and a space keeps the pixel
/// the drawing gave (the plate). The eyes sit a pixel further apart than
/// they are, so there are two; the screen's edge is dimmer, as a line of
/// 1 px weighs here what one of 12 does at 512. Redo it when icon.svg
/// changes.
const SMALL: [&str; 16] = [
    "                ",
    "                ",
    "     dmmmmd     ",
    "    dmMMMMmd    ",
    "   dmmrrrrmmd   ",
    "   mmmeFFemmm   ",
    "  dmmmffffmmmd  ",
    "  dmmmfssfmmmd  ",
    "   dmmfssfmmd   ",
    "   dddfnnfddd   ",
    "  5hgh2222hgh6  ",
    "  1kgkiiiikgk3  ",
    "  1iwwwwiiiii3  ",
    "  2iiiiiuuuui4  ",
    "  522333344446  ",
    "                ",
];

const PALETTE: &[(char, [u8; 3])] = &[
    // The fur, its light at the top, and its edge.
    ('m', [0xb5, 0xa3, 0x78]),
    ('M', [0xcb, 0xba, 0x8e]),
    ('d', [0x85, 0x75, 0x53]),
    // The face: its brow, the eyes and between them, the snout and its
    // nostrils.
    ('r', [0x6e, 0x5c, 0x65]),
    ('e', [0xf5, 0xa8, 0x3a]),
    ('F', [0x3a, 0x2e, 0x34]),
    ('f', [0x4b, 0x3d, 0x44]),
    ('s', [0x7c, 0x69, 0x72]),
    ('n', [0x1a, 0x12, 0x14]),
    // The fingers over the screen's edge, and the gap between two.
    ('h', [0xc9, 0xb8, 0x8c]),
    ('k', [0x9b, 0x89, 0x61]),
    ('g', [0x7d, 0x6c, 0x4c]),
    // The screen's edge, lighter at the top left, and its corners.
    ('1', [0x5a, 0x60, 0xb4]),
    ('2', [0x52, 0x58, 0xac]),
    ('3', [0x3f, 0x45, 0x96]),
    ('4', [0x35, 0x3b, 0x86]),
    ('5', [0x3c, 0x3f, 0x85]),
    ('6', [0x2a, 0x2d, 0x6a]),
    // The screen, and its two bars.
    ('i', [0x1b, 0x1a, 0x4a]),
    ('w', [0xee, 0xf0, 0xff]),
    ('u', [0x68, 0x73, 0xff]),
];

pub fn render() -> Result {
    let build = root().join("build");
    let svg = std::fs::read(build.join("icon.svg"))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())?;
    std::fs::write(build.join("appicon.png"), png(&pixels(&tree, 512)?, 512)?)?;
    let small = by_hand(pixels(&tree, 16)?)?;
    std::fs::write(build.join("appicon-16.png"), png(&small, 16)?)?;
    let mut images = Vec::new();
    for &size in ICO_SIZES {
        let rgba = if size == 16 {
            small.clone()
        } else {
            pixels(&tree, size)?
        };
        images.push((size, png(&rgba, size)?));
    }
    std::fs::write(build.join("windows").join("icon.ico"), ico(&images))?;
    println!(
        "Ícone do app gravado em build/appicon.png, build/appicon-16.png e build/windows/icon.ico \
         ({} tamanhos)",
        images.len()
    );
    Ok(())
}

/// The drawing at `size` × `size` pixels, RGBA (not premultiplied).
fn pixels(tree: &usvg::Tree, size: u32) -> Result<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).ok_or("tamanho inválido")?;
    let s = size as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(s, s),
        &mut pixmap.as_mut(),
    );
    // tiny-skia keeps the colours premultiplied; a PNG keeps them apart.
    Ok(pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect())
}

/// The drawing at 16 px with `SMALL` over it.
fn by_hand(mut rgba: Vec<u8>) -> Result<Vec<u8>> {
    for (y, row) in SMALL.iter().enumerate() {
        if row.chars().count() != 16 {
            return Err(format!("a linha {y} do ícone de 16 px não tem 16 pontos").into());
        }
        for (x, c) in row.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let [r, g, b] = PALETTE
                .iter()
                .find(|(k, _)| *k == c)
                .map(|(_, rgb)| *rgb)
                .ok_or_else(|| format!("o ícone de 16 px usa \"{c}\", que não tem cor"))?;
            rgba[(y * 16 + x) * 4..][..4].copy_from_slice(&[r, g, b, 255]);
        }
    }
    Ok(rgba)
}

/// RGBA `size` × `size` as a PNG.
fn png(rgba: &[u8], size: u32) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(rgba, size, size, image::ExtendedColorType::Rgba8)?;
    Ok(out)
}

/// An .ico of these PNGs (Windows reads PNG in an .ico since Vista).
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        // 0 stands for 256.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        out.extend_from_slice(png);
    }
    out
}
