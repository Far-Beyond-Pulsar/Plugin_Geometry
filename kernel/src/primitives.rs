//! Shapes made from a few numbers: the parameters are kept until an element
//! is edited by hand, so a stair can have its height changed later.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{Face, Reason, Refusal, Shape, TOLERANCE, VertexId, topology};

/// The most sides or steps a primitive takes.
const MAX_PARTS: u32 = 128;

/// A shape given by numbers. It stands on Y = 0, centred in X and Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Primitive {
    Block {
        size: [f32; 3],
    },
    /// Climbs towards -Z.
    Stairs {
        width: f32,
        height: f32,
        depth: f32,
        steps: u32,
    },
    /// Rises towards -Z.
    Ramp {
        width: f32,
        height: f32,
        depth: f32,
    },
    Cylinder {
        radius: f32,
        height: f32,
        sides: u32,
    },
    /// A wall with a round-topped way through it.
    Arch {
        width: f32,
        height: f32,
        depth: f32,
        opening_width: f32,
        opening_height: f32,
        segments: u32,
    },
    /// A drawn outline (X, Z) pushed up.
    Prism {
        points: Vec<[f32; 2]>,
        height: f32,
    },
}

/// The steps for a stair `height` tall with steps near `step_height`.
pub fn steps_for(height: f32, step_height: f32) -> u32 {
    if step_height <= 0.0 || !(height / step_height).is_finite() {
        return 1;
    }
    ((height / step_height).round() as u32).clamp(1, MAX_PARTS)
}

impl Primitive {
    pub fn build(&self) -> Result<Shape, Refusal> {
        let positive = |values: &[f32]| {
            if values
                .iter()
                .all(|v| v.is_finite() && (*v as f64) > TOLERANCE)
            {
                Ok(())
            } else {
                Err(Refusal::from(Reason::BadNumber))
            }
        };
        match self {
            Primitive::Block { size: [w, h, d] } => {
                positive(&[*w, *h, *d])?;
                Shape::block([-w / 2.0, 0.0, -d / 2.0], [w / 2.0, *h, d / 2.0])
            }
            &Primitive::Stairs {
                width,
                height,
                depth,
                steps,
            } => {
                positive(&[width, height, depth])?;
                if steps == 0 || steps > MAX_PARTS {
                    return Err(Reason::BadNumber.into());
                }
                // The side, in (Z, Y), from the bottom front.
                let (tread, rise) = (depth / steps as f32, height / steps as f32);
                let mut side = vec![[depth / 2.0, 0.0]];
                for i in 0..steps {
                    let z = depth / 2.0 - i as f32 * tread;
                    side.push([z, (i + 1) as f32 * rise]);
                    side.push([z - tread, (i + 1) as f32 * rise]);
                }
                side.push([-depth / 2.0, 0.0]);
                side_prism(&side, width)
            }
            &Primitive::Ramp {
                width,
                height,
                depth,
            } => {
                positive(&[width, height, depth])?;
                side_prism(
                    &[
                        [depth / 2.0, 0.0],
                        [-depth / 2.0, height],
                        [-depth / 2.0, 0.0],
                    ],
                    width,
                )
            }
            &Primitive::Cylinder {
                radius,
                height,
                sides,
            } => {
                positive(&[radius, height])?;
                if !(3..=MAX_PARTS).contains(&sides) {
                    return Err(Reason::BadNumber.into());
                }
                let points: Vec<[f32; 2]> = (0..sides)
                    .map(|i| {
                        let a = std::f32::consts::TAU * i as f32 / sides as f32;
                        [radius * a.cos(), radius * a.sin()]
                    })
                    .collect();
                extrude_profile(&points, 1, 0.0, height)
            }
            &Primitive::Arch {
                width,
                height,
                depth,
                opening_width,
                opening_height,
                segments,
            } => {
                positive(&[width, height, depth, opening_width, opening_height])?;
                if !(2..=MAX_PARTS).contains(&segments)
                    || opening_width >= width
                    || opening_height >= height
                    || opening_height < opening_width / 2.0
                {
                    return Err(Reason::BadNumber.into());
                }
                let r = opening_width / 2.0;
                let spring = opening_height - r;
                // The front, in (X, Y).
                let mut front = vec![[-width / 2.0, 0.0], [-r, 0.0]];
                for i in 0..=segments {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / segments as f32);
                    let y = spring + r * a.sin();
                    if y > TOLERANCE as f32 {
                        front.push([r * a.cos(), y]);
                    }
                }
                front.extend([
                    [r, 0.0],
                    [width / 2.0, 0.0],
                    [width / 2.0, height],
                    [-width / 2.0, height],
                ]);
                extrude_profile(&front, 2, -depth / 2.0, depth)
            }
            Primitive::Prism { points, height } => {
                positive(&[*height])?;
                extrude_profile(points, 1, 0.0, *height)
            }
        }
    }

    /// The outline drawn on the ground, if this is one.
    pub fn height(&self) -> f32 {
        match *self {
            Primitive::Block { size } => size[1],
            Primitive::Stairs { height, .. }
            | Primitive::Ramp { height, .. }
            | Primitive::Cylinder { height, .. }
            | Primitive::Arch { height, .. }
            | Primitive::Prism { height, .. } => height,
        }
    }
}

/// A side given in (Z, Y), pushed across X.
fn side_prism(side: &[[f32; 2]], width: f32) -> Result<Shape, Refusal> {
    // Axis 0 takes its profile as (Y, Z).
    let points: Vec<[f32; 2]> = side.iter().map(|&[z, y]| [y, z]).collect();
    extrude_profile(&points, 0, -width / 2.0, width)
}

/// A simple polygon in the plane across `axis` (0: (Y, Z), 1: (X, Z),
/// 2: (X, Y)), pushed from `from` by `length`.
pub fn extrude_profile(
    points: &[[f32; 2]],
    axis: usize,
    from: f32,
    length: f32,
) -> Result<Shape, Refusal> {
    let finite = points.iter().flatten().all(|v| v.is_finite()) && from.is_finite();
    if !finite || !length.is_finite() || (length.abs() as f64) <= TOLERANCE || points.len() < 3 {
        return Err(Reason::BadNumber.into());
    }
    if points.len() > 500 || axis > 2 {
        return Err(Reason::TooManyFaces.into());
    }
    let at = |p: [f32; 2], along: f32| -> [f32; 3] {
        match axis {
            0 => [along, p[0], p[1]],
            1 => [p[0], along, p[1]],
            _ => [p[0], p[1], along],
        }
    };
    let mut shape = Shape::new();
    let n = points.len();
    let low: Vec<VertexId> = points
        .iter()
        .map(|&p| shape.add_vertex(at(p, from)))
        .collect();
    let high: Vec<VertexId> = points
        .iter()
        .map(|&p| shape.add_vertex(at(p, from + length)))
        .collect();
    shape.add_face(Face::new(low.iter().rev().copied().collect(), 0));
    shape.add_face(Face::new(high.clone(), 0));
    for i in 0..n {
        let j = (i + 1) % n;
        shape.add_face(Face::new(vec![low[i], low[j], high[j], high[i]], 0));
    }
    finish(shape)
}

/// A profile (across, up) carried along a path; open ends are closed.
pub fn sweep(profile: &[[f32; 2]], path: &[[f32; 3]], closed: bool) -> Result<Shape, Refusal> {
    if profile.len() < 3 || path.len() < 2 || (closed && path.len() < 3) {
        return Err(Reason::BadNumber.into());
    }
    if profile.len() * path.len() > 2 * crate::MAX_FACES {
        return Err(Reason::TooManyFaces.into());
    }
    let points: Vec<DVec3> = path
        .iter()
        .map(|p| DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64))
        .collect();
    if points.iter().any(|p| !p.is_finite()) {
        return Err(Reason::BadNumber.into());
    }
    let count = points.len();
    let direction = |i: usize| (points[(i + 1) % count] - points[i]).normalize_or_zero();
    let mut shape = Shape::new();
    let mut rings: Vec<Vec<VertexId>> = Vec::with_capacity(count);
    for i in 0..count {
        let before = (closed || i > 0).then(|| direction((i + count - 1) % count));
        let after = (closed || i + 1 < count).then(|| direction(i));
        let tangent = (before.unwrap_or(DVec3::ZERO) + after.unwrap_or(DVec3::ZERO))
            .try_normalize()
            .ok_or(Reason::SelfTouching)?;
        let side = tangent.cross(DVec3::Y).try_normalize().unwrap_or(DVec3::X);
        let up = side.cross(tangent);
        // Stretched at a corner so both straight runs keep the profile's width.
        let bend = after
            .or(before)
            .map_or(1.0, |d| d.dot(tangent).abs().max(0.5));
        rings.push(
            profile
                .iter()
                .map(|p| {
                    let q = points[i] + side * (p[0] as f64 / bend) + up * p[1] as f64;
                    shape.add_point(q)
                })
                .collect(),
        );
    }
    let n = profile.len();
    let spans = if closed { count } else { count - 1 };
    for i in 0..spans {
        let (a, b) = (&rings[i], &rings[(i + 1) % count]);
        for j in 0..n {
            let k = (j + 1) % n;
            shape.add_face(Face::new(vec![a[j], a[k], b[k], b[j]], 0));
        }
    }
    if !closed {
        shape.add_face(Face::new(rings[0].iter().rev().copied().collect(), 0));
        shape.add_face(Face::new(rings[count - 1].clone(), 0));
    }
    finish(shape)
}

/// Faces outwards, and refused if the numbers did not make a shape.
fn finish(mut shape: Shape) -> Result<Shape, Refusal> {
    shape.validate()?;
    if shape.volume() < 0.0 {
        let all: Vec<_> = shape.faces.keys().copied().collect();
        topology::flip(&mut shape, &all);
    }
    shape.validate()?;
    shape.check_size()?;
    Ok(shape)
}
