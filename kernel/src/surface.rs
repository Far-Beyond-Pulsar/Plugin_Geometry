//! How textures lie on faces: alignments in metres, and hotspot atlases.
//!
//! A face's texture coordinate is `p . axis / scale + offset` per direction,
//! `scale` in metres per repeat and `offset` in repeats.

use std::collections::{BTreeSet, VecDeque};

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::polygon::Plane;
use crate::topology;
use crate::{Alignment, FaceId, Fitted, Shape};

fn wide(a: [f32; 3]) -> DVec3 {
    DVec3::new(a[0] as f64, a[1] as f64, a[2] as f64)
}

fn single(a: DVec3) -> [f32; 3] {
    [a.x as f32, a.y as f32, a.z as f32]
}

/// The directions of a face with no alignment of its own: in metres from the
/// object's origin, so faces in one plane line up, V running down a wall.
pub(crate) fn world_axes(normal: DVec3) -> (DVec3, DVec3) {
    let u = if normal.y.abs() < 0.9 {
        DVec3::Y.cross(normal).normalize()
    } else {
        DVec3::X
    };
    (u, u.cross(normal).normalize())
}

/// The face's alignment, written out if it has none.
pub(crate) fn alignment_of(shape: &Shape, face: FaceId) -> Option<Alignment> {
    let f = shape.faces.get(&face)?;
    if let Some(a) = f.alignment {
        return Some(a);
    }
    let (u, v) = world_axes(Plane::of(shape, f)?.normal);
    Some(Alignment {
        u_axis: single(u),
        v_axis: single(v),
        scale: [1.0, 1.0],
        offset: [0.0, 0.0],
    })
}

/// The face's extent along the alignment's directions, in metres.
pub fn face_bounds(shape: &Shape, face: FaceId, a: &Alignment) -> Option<([f64; 2], [f64; 2])> {
    let f = shape.faces.get(&face)?;
    let axes = [wide(a.u_axis), wide(a.v_axis)];
    let mut lo = [f64::MAX; 2];
    let mut hi = [f64::MIN; 2];
    for &v in &f.outline {
        let p = shape.at(v);
        for i in 0..2 {
            lo[i] = lo[i].min(p.dot(axes[i]));
            hi[i] = hi[i].max(p.dot(axes[i]));
        }
    }
    Some((lo, hi))
}

fn update(
    shape: &mut Shape,
    face: FaceId,
    change: impl FnOnce(&Shape, &mut Alignment) -> Option<()>,
) -> bool {
    let Some(mut a) = alignment_of(shape, face) else {
        return false;
    };
    if change(shape, &mut a).is_none() {
        return false;
    }
    shape.set_alignment(face, Some(a))
}

/// Back to metres from the object's origin.
pub fn align_to_world(shape: &mut Shape, face: FaceId) -> bool {
    shape.set_alignment(face, None)
}

/// The texture repeats `repeats` times across the face.
pub fn fit(shape: &mut Shape, face: FaceId, repeats: [f32; 2]) -> bool {
    update(shape, face, |shape, a| {
        let (lo, hi) = face_bounds(shape, face, a)?;
        for i in 0..2 {
            let extent = hi[i] - lo[i];
            if extent <= crate::TOLERANCE || repeats[i] <= 0.0 {
                return None;
            }
            a.scale[i] = (extent / repeats[i] as f64) as f32;
            a.offset[i] = (-lo[i] / a.scale[i] as f64) as f32;
        }
        Some(())
    })
}

/// Lines a side of the texture up with a side of the face: `0.0` the start,
/// `0.5` the middle, `1.0` the end; `None` leaves that direction.
pub fn justify(shape: &mut Shape, face: FaceId, u: Option<f32>, v: Option<f32>) -> bool {
    update(shape, face, |shape, a| {
        let (lo, hi) = face_bounds(shape, face, a)?;
        for (i, side) in [u, v].into_iter().enumerate() {
            let Some(side) = side else { continue };
            let at = lo[i] + (hi[i] - lo[i]) * side as f64;
            a.offset[i] = (side as f64 - at / a.scale[i] as f64) as f32;
        }
        Some(())
    })
}

/// Slides the texture by `by` repeats.
pub fn nudge(shape: &mut Shape, face: FaceId, by: [f32; 2]) -> bool {
    update(shape, face, |_, a| {
        a.offset[0] += by[0];
        a.offset[1] += by[1];
        Some(())
    })
}

/// Keeps the texture coordinate at the face's middle while `change` edits.
fn about_centre(
    shape: &Shape,
    face: FaceId,
    a: &mut Alignment,
    change: impl FnOnce(&mut Alignment),
) -> Option<()> {
    let f = shape.faces.get(&face)?;
    let centre = f.outline.iter().map(|&v| shape.at(v)).sum::<DVec3>() / f.outline.len() as f64;
    let uv = |a: &Alignment| {
        [
            centre.dot(wide(a.u_axis)) / a.scale[0] as f64 + a.offset[0] as f64,
            centre.dot(wide(a.v_axis)) / a.scale[1] as f64 + a.offset[1] as f64,
        ]
    };
    let before = uv(a);
    change(a);
    let after = uv(a);
    a.offset[0] += (before[0] - after[0]) as f32;
    a.offset[1] += (before[1] - after[1]) as f32;
    Some(())
}

pub fn rotate_uv(shape: &mut Shape, face: FaceId, degrees: f32) -> bool {
    let Some(normal) = topology::normal(shape, face) else {
        return false;
    };
    update(shape, face, |shape, a| {
        about_centre(shape, face, a, |a| {
            let turn = DQuat::from_axis_angle(normal, (degrees as f64).to_radians());
            a.u_axis = single(turn * wide(a.u_axis));
            a.v_axis = single(turn * wide(a.v_axis));
        })
    })
}

/// Makes the texture `factor` times as large.
pub fn scale_uv(shape: &mut Shape, face: FaceId, factor: [f32; 2]) -> bool {
    if factor.iter().any(|f| !f.is_finite() || f.abs() < 1e-3) {
        return false;
    }
    update(shape, face, |shape, a| {
        about_centre(shape, face, a, |a| {
            a.scale[0] *= factor[0];
            a.scale[1] *= factor[1];
        })
    })
}

/// Continues `from`'s texture across the shared edge onto `to`.
pub fn wrap(shape: &mut Shape, from: FaceId, to: FaceId) -> bool {
    let (Some(f), Some(g)) = (shape.faces.get(&from), shape.faces.get(&to)) else {
        return false;
    };
    let back: BTreeSet<_> = g.edges().collect();
    let Some((a, b)) = f.edges().find(|&(a, b)| back.contains(&(b, a))) else {
        return false;
    };
    let (Some(n), Some(m), Some(source)) = (
        topology::normal(shape, from),
        topology::normal(shape, to),
        alignment_of(shape, from),
    ) else {
        return false;
    };
    let edge = (shape.at(b) - shape.at(a)).normalize();
    // Turn about the shared edge until the first face lies in the second.
    let angle = n.cross(m).dot(edge).atan2(n.dot(m));
    let turn = DQuat::from_axis_angle(edge, angle);
    let mut next = Alignment {
        u_axis: single(turn * wide(source.u_axis)),
        v_axis: single(turn * wide(source.v_axis)),
        ..source
    };
    let p = shape.at(a);
    for i in 0..2 {
        let axis = |a: &Alignment| wide(if i == 0 { a.u_axis } else { a.v_axis });
        let here = p.dot(axis(&source)) / source.scale[i] as f64 + source.offset[i] as f64;
        next.offset[i] = (here - p.dot(axis(&next)) / next.scale[i] as f64) as f32;
    }
    shape.set_alignment(to, Some(next))
}

/// Wraps outwards from `start` over every one of `faces` joined to it, so a
/// run of faces (a curved wall) reads as one surface.
pub fn follow(shape: &mut Shape, start: FaceId, faces: &[FaceId]) -> usize {
    let mut waiting: BTreeSet<FaceId> = faces.iter().copied().filter(|&f| f != start).collect();
    let owners = topology::owners(shape);
    let mut queue = VecDeque::from([start]);
    let mut done = 0;
    while let Some(face) = queue.pop_front() {
        let Some(f) = shape.faces.get(&face) else {
            continue;
        };
        let next: Vec<FaceId> = f
            .edges()
            .filter_map(|(a, b)| owners.get(&(b, a)).copied())
            .filter(|f| waiting.remove(f))
            .collect();
        for other in next {
            if wrap(shape, face, other) {
                done += 1;
                queue.push_back(other);
            }
        }
    }
    done
}

/// The direction a strip in an atlas may repeat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    None,
    U,
    V,
}

/// One rectangle of a material sheet meant for faces of a certain size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hotspot {
    pub name: String,
    /// Corner and size in the sheet, 0 to 1.
    pub min: [f32; 2],
    pub size: [f32; 2],
    /// The size it was made for, in metres.
    pub real: [f32; 2],
    #[serde(default)]
    pub rotate: bool,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub repeat: Repeat,
    /// Kept clear inside the rectangle, as a part of the sheet.
    #[serde(default)]
    pub inset: f32,
    #[serde(default = "one")]
    pub weight: f32,
}

fn one() -> f32 {
    1.0
}

/// The rectangles of one material sheet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Atlas {
    pub spots: Vec<Hotspot>,
}

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

impl Atlas {
    /// Changes when a rectangle changes: tells a face laid from an older sheet.
    pub fn stamp(&self) -> u64 {
        let text = serde_json::to_vec(&self.spots).expect("a sheet is plain data");
        // FNV-1a: the same in every run and every build.
        text.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
            (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }

    /// Lays the rectangle that suits the face best on it. The choice depends
    /// only on the face, the sheet and `seed`. Returns the rectangle's index.
    pub fn apply(&self, shape: &mut Shape, face: FaceId, seed: u32) -> Option<usize> {
        let f = shape.faces.get(&face)?;
        let (u, v) = world_axes(Plane::of(shape, f)?.normal);
        let mut a = Alignment {
            u_axis: single(u),
            v_axis: single(v),
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
        };
        let (lo, hi) = face_bounds(shape, face, &a)?;
        let extent = [hi[0] - lo[0], hi[1] - lo[1]];
        if extent.iter().any(|e| *e <= crate::TOLERANCE) {
            return None;
        }
        // How far a size is from the face's, as a ratio either way.
        let off = |spot: &Hotspot, turned: bool| -> f64 {
            let real = if turned {
                [spot.real[1], spot.real[0]]
            } else {
                spot.real
            };
            let repeats = match (spot.repeat, turned) {
                (Repeat::None, _) => None,
                (Repeat::U, false) | (Repeat::V, true) => Some(0),
                (Repeat::V, false) | (Repeat::U, true) => Some(1),
            };
            (0..2)
                .filter(|i| Some(*i) != repeats)
                .map(|i| (extent[i] / (real[i] as f64).max(1e-3)).ln().abs())
                .sum()
        };
        let mut choices: Vec<(f64, usize, bool)> = Vec::new();
        for (i, spot) in self.spots.iter().enumerate() {
            if spot.weight <= 0.0 || spot.size.iter().any(|s| *s - 2.0 * spot.inset <= 0.0) {
                continue;
            }
            choices.push((off(spot, false), i, false));
            if spot.rotate {
                choices.push((off(spot, true), i, true));
            }
        }
        let best = choices.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        choices.retain(|c| c.0 <= best + 0.15);
        let total: f64 = choices.iter().map(|c| self.spots[c.1].weight as f64).sum();
        let draw = mix((face.0 as u64) << 32 | seed as u64);
        let mut at = (draw >> 11) as f64 / (1u64 << 53) as f64 * total;
        let &(_, index, turned) = choices
            .iter()
            .find(|c| {
                at -= self.spots[c.1].weight as f64;
                at <= 0.0
            })
            .or_else(|| choices.last())?;
        let spot = &self.spots[index];
        let (mut lo, mut hi) = (lo, hi);
        if turned {
            // A quarter turn: along is up.
            (a.u_axis, a.v_axis) = (single(v), single(-u));
            (lo, hi) = face_bounds(shape, face, &a)?;
        }
        let mut min = [spot.min[0] + spot.inset, spot.min[1] + spot.inset];
        let mut size = [
            spot.size[0] - 2.0 * spot.inset,
            spot.size[1] - 2.0 * spot.inset,
        ];
        if spot.mirror && mix(draw) & 1 == 1 {
            min[0] += size[0];
            size[0] = -size[0];
        }
        let repeats = match spot.repeat {
            Repeat::None => None,
            Repeat::U => Some(0),
            Repeat::V => Some(1),
        };
        for i in 0..2 {
            let extent = hi[i] - lo[i];
            // A strip keeps its real size along its run.
            let metres = if Some(i) == repeats {
                spot.real[i] as f64
            } else {
                extent
            };
            a.scale[i] = (metres / size[i] as f64) as f32;
            a.offset[i] = (min[i] as f64 - lo[i] / a.scale[i] as f64) as f32;
        }
        shape.set_alignment(face, Some(a));
        shape
            .set_fitted(
                face,
                Some(Fitted {
                    sheet: self.stamp(),
                    seed,
                    keep: true,
                }),
            )
            .then_some(index)
    }
}
