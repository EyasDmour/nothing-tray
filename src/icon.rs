//! Draws the tray icon at the exact pixel size Windows asks for.

const RED: [u8; 4] = [0x35, 0x39, 0xE5, 255];
const GREEN: [u8; 4] = [0x50, 0xAF, 0x4C, 255];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Level { percent: u8, charging: bool },
    Paused,
    NoReading,
}

/// 3x5 digits, one row per entry, leftmost column in bit 2.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];
const ROWS: usize = 5;

/// Square icon as top-down BGRA. Every pixel is fully opaque or fully transparent.
pub fn render(glyph: Glyph, light_taskbar: bool, size: usize) -> Vec<u8> {
    let (cells, color, charging) = match glyph {
        Glyph::Level { percent, charging } => {
            (level_cells(percent), if percent <= 20 { RED } else { foreground(light_taskbar) }, charging)
        }
        Glyph::Paused => (vec![[true; ROWS], [false; ROWS], [true; ROWS]], muted(light_taskbar), false),
        Glyph::NoReading => {
            let dash = [false, false, true, false, false];
            (vec![dash, dash, dash, [false; ROWS], dash, dash, dash], muted(light_taskbar), false)
        }
    };

    let mut pixels = vec![0; size * size * 4];
    let mut fill = |x: usize, y: usize, w: usize, h: usize, color: [u8; 4]| {
        for row in y..y + h {
            for column in x..x + w {
                let at = (row * size + column) * 4;
                pixels[at..at + 4].copy_from_slice(&color);
            }
        }
    };

    let dot = size / 4;
    let cell_h = size / 8;
    let cell_w = cell_h.min(size / cells.len());
    // Large icons have room to separate the cells into a dot matrix.
    let gap = usize::from(cell_w >= 4);
    let left = (size - cells.len() * cell_w + gap) / 2;
    let free = if charging { size - dot } else { size };
    let top = (free - ROWS * cell_h + gap) / 2;
    for (column, rows) in cells.iter().enumerate() {
        for (row, _) in rows.iter().enumerate().filter(|(_, on)| **on) {
            fill(left + column * cell_w, top + row * cell_h, cell_w - gap, cell_h - gap, color);
        }
    }
    if charging {
        fill(size - dot, size - dot, dot, dot, GREEN);
    }
    pixels
}

/// Columns of lit cells, with one blank column between digits.
fn level_cells(percent: u8) -> Vec<[bool; ROWS]> {
    if percent >= 100 {
        // A one-column "1" lets three digits fit.
        let zero = digit_cells(0);
        return [vec![[true; ROWS], [false; ROWS]], zero.to_vec(), vec![[false; ROWS]], zero.to_vec()]
            .concat();
    }
    let ones = digit_cells(percent % 10).to_vec();
    if percent < 10 {
        return ones;
    }
    [digit_cells(percent / 10).to_vec(), vec![[false; ROWS]], ones].concat()
}

fn digit_cells(digit: u8) -> [[bool; ROWS]; 3] {
    [4, 2, 1].map(|bit| DIGITS[digit as usize].map(|row| row & bit != 0))
}

fn foreground(light_taskbar: bool) -> [u8; 4] {
    if light_taskbar {
        [17, 17, 17, 255]
    } else {
        [255, 255, 255, 255]
    }
}

fn muted(light_taskbar: bool) -> [u8; 4] {
    if light_taskbar {
        [0x66, 0x66, 0x66, 255]
    } else {
        [0x9E, 0x9E, 0x9E, 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tray icon sizes at 100% to 300% scaling.
    const SIZES: [usize; 8] = [16, 20, 24, 28, 32, 36, 40, 48];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const BLACK: [u8; 4] = [17, 17, 17, 255];

    fn level(percent: u8, charging: bool) -> Glyph {
        Glyph::Level { percent, charging }
    }

    fn colors(glyph: Glyph, light: bool, size: usize) -> Vec<[u8; 4]> {
        let mut found: Vec<[u8; 4]> =
            render(glyph, light, size).as_chunks().0.iter().copied().filter(|p: &[u8; 4]| p[3] > 0).collect();
        found.sort();
        found.dedup();
        found
    }

    #[test]
    fn every_level_is_distinct_at_every_size() {
        for size in SIZES {
            let mut seen = std::collections::HashSet::new();
            for percent in 0..=100 {
                let image = render(level(percent, false), false, size);
                assert_eq!(image.len(), size * size * 4);
                assert!(seen.insert(image), "{percent}% at {size}px");
            }
            assert!(seen.insert(render(Glyph::Paused, false, size)));
            assert!(seen.insert(render(Glyph::NoReading, false, size)));
        }
    }

    #[test]
    fn digits_contrast_with_the_taskbar() {
        assert_eq!(colors(level(75, false), false, 16), [WHITE]);
        assert_eq!(colors(level(75, false), true, 16), [BLACK]);
    }

    #[test]
    fn twenty_percent_and_below_is_red() {
        assert_eq!(colors(level(20, false), false, 16), [RED]);
        assert_eq!(colors(level(21, false), false, 16), [WHITE]);
    }

    #[test]
    fn charging_adds_a_green_dot_without_covering_the_digits() {
        for size in SIZES {
            for percent in [0, 75, 100] {
                let count = |charging, color: [u8; 4]| {
                    render(level(percent, charging), true, size)
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| **p == color)
                        .count()
                };
                let digits = if percent <= 20 { RED } else { BLACK };
                assert!(count(true, GREEN) > 0);
                assert_eq!(count(true, digits), count(false, digits), "{percent}% at {size}px");
            }
        }
    }
}
