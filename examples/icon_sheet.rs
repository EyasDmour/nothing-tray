//! Writes every icon state at every tray size to a PPM image: `cargo run --example icon_sheet -- sheet.ppm`

use nothing_tray::icon::{render, Glyph};

const SIZES: [usize; 8] = [16, 20, 24, 28, 32, 36, 40, 48];
const CELL: usize = 56;
const ZOOM: usize = 2;

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1).expect("usage: icon_sheet <output.ppm>");
    let level = |percent, charging| Glyph::Level { percent, charging };
    let glyphs = [
        level(85, false),
        level(74, true),
        level(100, false),
        level(100, true),
        level(20, false),
        level(5, true),
        Glyph::Paused,
        Glyph::NoReading,
    ];
    let (width, height) = (CELL * glyphs.len(), CELL * SIZES.len() * 2);
    let mut sheet = vec![[0u8; 3]; width * height];
    for (row, pixel) in sheet.iter_mut().enumerate() {
        *pixel = if row / width < height / 2 { [32; 3] } else { [238; 3] };
    }
    for (theme, light) in [false, true].into_iter().enumerate() {
        for (row, size) in SIZES.into_iter().enumerate() {
            for (column, glyph) in glyphs.into_iter().enumerate() {
                for (i, bgra) in
                    render(glyph, light, size).as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 0)
                {
                    let x = column * CELL + 4 + i % size;
                    let y = (theme * SIZES.len() + row) * CELL + 4 + i / size;
                    sheet[y * width + x] = [bgra[2], bgra[1], bgra[0]];
                }
            }
        }
    }
    let mut out = format!("P6 {} {} 255\n", width * ZOOM, height * ZOOM).into_bytes();
    for y in 0..height * ZOOM {
        for x in 0..width * ZOOM {
            out.extend(sheet[y / ZOOM * width + x / ZOOM]);
        }
    }
    std::fs::write(path, out)
}
