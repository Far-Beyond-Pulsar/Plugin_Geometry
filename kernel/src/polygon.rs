//! Flat polygons with holes: projection to the face's own plane, the tests
//! validation needs, and triangulation.

use glam::{DVec2, DVec3};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

use crate::{Face, Shape, TOLERANCE};

/// Twice the area vector of a loop (Newell), right also for a bent loop.
pub(crate) fn area_vector(points: &[DVec3]) -> DVec3 {
    let origin = points.first().copied().unwrap_or(DVec3::ZERO);
    (0..points.len())
        .map(|i| (points[i] - origin).cross(points[(i + 1) % points.len()] - origin))
        .sum()
}

/// A face's plane: a point, the unit normal and two directions in it, with
/// `u x v = normal` so windings keep their sense.
pub(crate) struct Plane {
    pub origin: DVec3,
    pub normal: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}

impl Plane {
    pub fn of(shape: &Shape, face: &Face) -> Option<Plane> {
        let points: Vec<DVec3> = face.outline.iter().map(|&v| shape.at(v)).collect();
        let area = area_vector(&points);
        if points.len() < 3 || area.length() * 0.5 <= TOLERANCE * TOLERANCE {
            return None;
        }
        let normal = area.normalize();
        let origin = points.iter().copied().sum::<DVec3>() / points.len() as f64;
        let helper = if normal.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::Z
        };
        let u = helper.cross(normal).normalize();
        Some(Plane {
            origin,
            normal,
            u,
            v: normal.cross(u),
        })
    }

    pub fn flat(&self, p: DVec3) -> DVec2 {
        DVec2::new((p - self.origin).dot(self.u), (p - self.origin).dot(self.v))
    }

    pub fn distance(&self, p: DVec3) -> f64 {
        (p - self.origin).dot(self.normal)
    }
}

/// Whether every corner and hole corner lies in the plane.
pub(crate) fn is_planar(shape: &Shape, face: &Face, plane: &Plane) -> bool {
    face.loops()
        .flatten()
        .all(|&v| plane.distance(shape.at(v)).abs() <= TOLERANCE)
}

pub(crate) fn flat_loops(shape: &Shape, face: &Face, plane: &Plane) -> Vec<Vec<DVec2>> {
    face.loops()
        .map(|l| l.iter().map(|&v| plane.flat(shape.at(v))).collect())
        .collect()
}

pub(crate) fn signed_area(points: &[DVec2]) -> f64 {
    0.5 * (0..points.len())
        .map(|i| points[i].perp_dot(points[(i + 1) % points.len()]))
        .sum::<f64>()
}

pub(crate) fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Whether two segments cross or come within tolerance of each other.
pub(crate) fn segments_touch(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
        return true;
    }
    point_segment_distance(a, c, d) <= TOLERANCE
        || point_segment_distance(b, c, d) <= TOLERANCE
        || point_segment_distance(c, a, b) <= TOLERANCE
        || point_segment_distance(d, a, b) <= TOLERANCE
}

/// Even-odd test over all loops: inside the outline and outside the holes.
pub(crate) fn inside(loops: &[Vec<DVec2>], p: DVec2) -> bool {
    let mut inside = false;
    for l in loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Triangles of a polygon with holes, as indices into the loops' points taken
/// in order, wound counter-clockwise. The loops must not cross or touch.
pub(crate) fn triangulate(loops: &[Vec<DVec2>]) -> Vec<[usize; 3]> {
    let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let mut handles = Vec::new();
    let mut index_of = Vec::new();
    for l in loops {
        let mut ring = Vec::with_capacity(l.len());
        for p in l {
            // Projection noise would otherwise give values spade rejects.
            let clean = |v: f64| if v.abs() < 1e-12 { 0.0 } else { v };
            let Ok(handle) = cdt.insert(Point2::new(clean(p.x), clean(p.y))) else {
                return Vec::new();
            };
            if handle.index() == index_of.len() {
                index_of.push(handles.len() + ring.len());
            }
            ring.push(handle);
        }
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            if a != b && cdt.can_add_constraint(a, b) {
                cdt.add_constraint(a, b);
            }
        }
        handles.extend(ring);
    }
    // In or out by counting the outline and hole sides crossed from the hull
    // inwards. Unlike testing a triangle's centre, this cannot misjudge a
    // sliver, and a sliver left out would open a crack.
    let mut inside = vec![None; cdt.num_all_faces()];
    let mut queue: Vec<_> = cdt
        .convex_hull()
        .filter_map(|edge| {
            let edge = if edge.face().is_outer() {
                edge.rev()
            } else {
                edge
            };
            edge.face()
                .as_inner()
                .map(|f| (f.fix(), edge.is_constraint_edge()))
        })
        .collect();
    while let Some((face, is_inside)) = queue.pop() {
        if inside[face.index()].is_some() {
            continue;
        }
        inside[face.index()] = Some(is_inside);
        for edge in cdt.face(face).adjacent_edges() {
            if let Some(next) = edge.rev().face().as_inner() {
                queue.push((next.fix(), is_inside != edge.is_constraint_edge()));
            }
        }
    }
    cdt.inner_faces()
        .filter(|t| inside[t.fix().index()] == Some(true))
        .map(|t| t.vertices().map(|v| index_of[v.fix().index()]))
        .collect()
}
