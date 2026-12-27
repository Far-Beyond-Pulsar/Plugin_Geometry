//! Lays rectangles side by side in one square, for the lightmap coordinates of
//! a mesh made of many flat faces.

/// Where each rectangle goes, and what turns metres into the square's 0..1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Packing {
    pub origins: Vec<[f32; 2]>,
    pub scale: f32,
}

/// The side of the lightmap the gaps are sized for, and the gap, in texels.
const RESOLUTION: f32 = 1024.0;
const GAP: f32 = 2.0;

/// Packs `sizes` (in metres) in rows, tallest first, with a gap round each so
/// that no two share a texel.
pub fn pack(sizes: &[[f32; 2]]) -> Packing {
    let area: f32 = sizes.iter().map(|s| s[0].max(0.0) * s[1].max(0.0)).sum();
    let widest = sizes.iter().map(|s| s[0]).fold(0.0, f32::max);
    let side = area.sqrt().max(widest).max(1e-3);
    let gap = side * GAP / RESOLUTION;
    let row_width = (side * 1.1).max(widest + 2.0 * gap);
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b][1].total_cmp(&sizes[a][1]).then(a.cmp(&b)));
    let mut origins = vec![[0.0; 2]; sizes.len()];
    let (mut x, mut y, mut row, mut used) = (gap, gap, 0.0f32, 0.0f32);
    for i in order {
        let [w, h] = sizes[i];
        if x > gap && x + w + gap > row_width {
            x = gap;
            y += row + gap;
            row = 0.0;
        }
        origins[i] = [x, y];
        x += w + gap;
        row = row.max(h);
        used = used.max(x);
    }
    let extent = used.max(y + row + gap).max(1e-3);
    Packing {
        origins,
        scale: 1.0 / extent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_stay_inside_and_apart() {
        let sizes: Vec<[f32; 2]> = (0..200)
            .map(|i| [0.2 + (i % 7) as f32, 0.1 + (i % 5) as f32 * 0.7])
            .collect();
        let packing = pack(&sizes);
        let rects: Vec<[f32; 4]> = sizes
            .iter()
            .zip(&packing.origins)
            .map(|(s, o)| {
                [o[0], o[1], o[0] + s[0], o[1] + s[1]].map(|v| v * packing.scale)
            })
            .collect();
        for (i, a) in rects.iter().enumerate() {
            assert!(a[0] >= 0.0 && a[1] >= 0.0 && a[2] <= 1.0 && a[3] <= 1.0);
            for b in &rects[i + 1..] {
                let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }
}
