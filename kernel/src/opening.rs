//! A rectangle cut through every wall behind a face, across one shape or
//! several that stand against each other.
//!
//! A wall is a face pointing at the viewer and, behind it in the same shape, a
//! parallel face pointing away. Both faces stay one face: the rectangle becomes
//! a hole (a window) or, where one of its sides lies on the face's edge, a
//! notch in the outline (a door). The inside of the opening is then built
//! between the two.

use glam::{DMat3, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::polygon::{self, Plane};
use crate::{Face, FaceId, Reason, Refusal, Shape, TOLERANCE, VertexId};

/// The rectangle, on the face it was drawn on, in the common space of all the
/// shapes. Seen by the viewer it is `corner`, `corner + across`,
/// `corner + across + up`, `corner + up`; `across x up` points at the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub corner: [f32; 3],
    pub across: [f32; 3],
    pub up: [f32; 3],
    /// How far behind the rectangle a wall's far side may be.
    pub depth: f32,
}

/// Where a shape's object stands: its rotation (columns are its axes) and
/// position. Scale is not taken: scaling a shape moves its vertices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub rotation: [[f64; 3]; 3],
    pub origin: [f64; 3],
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            rotation: DMat3::IDENTITY.to_cols_array_2d(),
            origin: [0.0; 3],
        }
    }
}

/// The rectangle in one shape's local space.
struct Rect {
    corners: [DVec3; 4],
    /// Unit, towards the viewer.
    normal: DVec3,
    depth: f64,
}

impl Rect {
    fn new(opening: &Opening, placement: &Placement) -> Result<Rect, Refusal> {
        let wide = |a: [f32; 3]| DVec3::new(a[0] as f64, a[1] as f64, a[2] as f64);
        let (corner, across, up) = (wide(opening.corner), wide(opening.across), wide(opening.up));
        let depth = opening.depth as f64;
        let usable = corner.is_finite()
            && across.is_finite()
            && up.is_finite()
            && depth.is_finite()
            && depth > TOLERANCE
            && across.length() > 0.01
            && up.length() > 0.01
            && across.normalize().dot(up.normalize()).abs() < 1e-3;
        if !usable {
            return Err(Reason::BadNumber.into());
        }
        let turn = DMat3::from_cols_array_2d(&placement.rotation).transpose();
        let origin = DVec3::from_array(placement.origin);
        Ok(Rect {
            corners: [corner, corner + across, corner + across + up, corner + up]
                .map(|p| turn * (p - origin)),
            normal: turn * across.cross(up).normalize(),
            depth,
        })
    }
}

/// A face the rectangle goes through.
struct Hit {
    /// Distance behind the rectangle.
    t: f64,
    face: FaceId,
    faces_viewer: bool,
    /// The rectangle's side that lies on the face's edge.
    notch: Option<usize>,
}

struct Wall {
    front: Hit,
    back: Hit,
}

/// Cuts `opening` through every wall of every shape within its depth, or none.
/// Returns the shapes in the order given; one without a wall there is unchanged.
pub fn cut_opening(
    shapes: &[(&Shape, Placement)],
    opening: &Opening,
) -> Result<Vec<Shape>, Refusal> {
    let mut out = Vec::with_capacity(shapes.len());
    let mut walls_cut = 0;
    for &(shape, placement) in shapes {
        let rect = Rect::new(opening, &placement)?;
        let mut next = shape.clone();
        let walls = find_walls(shape, &rect)?;
        walls_cut += walls.len();
        for wall in &walls {
            cut_wall(&mut next, &rect, wall)?;
        }
        if !walls.is_empty() {
            next.prune();
            next.validate()?;
            next.check_size()?;
        }
        out.push(next);
    }
    if walls_cut == 0 {
        return Err(Reason::NothingBehind.into());
    }
    Ok(out)
}

fn find_walls(shape: &Shape, rect: &Rect) -> Result<Vec<Wall>, Refusal> {
    let mut hits = Vec::new();
    for (&id, face) in &shape.faces {
        let Some(plane) = Plane::of(shape, face) else {
            continue;
        };
        let align = plane.normal.dot(rect.normal);
        if align.abs() < 1.0 - 1e-6 {
            continue;
        }
        let t = -plane.distance(rect.corners[0]) / plane.normal.dot(-rect.normal);
        if t < -TOLERANCE || t > rect.depth + TOLERANCE || !polygon::is_planar(shape, face, &plane)
        {
            continue;
        }
        let flat: [DVec2; 4] = rect.corners.map(|c| plane.flat(c - rect.normal * t));
        if let Some(notch) = place(shape, face, &plane, &flat).map_err(|r| r.at(id))? {
            hits.push(Hit {
                t,
                face: id,
                faces_viewer: align > 0.0,
                notch: notch.0,
            });
        }
    }
    hits.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.face.cmp(&b.face)));
    let mut walls = Vec::new();
    let mut front: Option<Hit> = None;
    for hit in hits {
        if hit.faces_viewer {
            front = Some(hit);
        } else if let Some(front) = front.take()
            && hit.t - front.t > TOLERANCE
        {
            walls.push(Wall { front, back: hit });
        }
    }
    for wall in &walls {
        check_clear(shape, rect, wall)?;
    }
    Ok(walls)
}

/// The rectangle lies on the face, with this side on the face's edge, if any.
struct Placed(Option<usize>);

/// Where the rectangle lies on a face in the same plane: `None` if it misses
/// the face.
fn place(
    shape: &Shape,
    face: &Face,
    plane: &Plane,
    rect: &[DVec2; 4],
) -> Result<Option<Placed>, Reason> {
    let loops = polygon::flat_loops(shape, face, plane);
    let x = (rect[1] - rect[0]).normalize();
    let y = (rect[3] - rect[0]).normalize();
    let size = DVec2::new(rect[0].distance(rect[1]), rect[0].distance(rect[3]));
    let local = |p: DVec2| DVec2::new((p - rect[0]).dot(x), (p - rect[0]).dot(y));
    let mut notch = None;
    let mut touched = 0;
    let mut crossed = None;
    for (l, points) in loops.iter().enumerate() {
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            // A side of the face lying along a side of the rectangle and
            // holding all of it, whichever way round the two run.
            let on = |c: DVec2| polygon::point_segment_distance(c, a, b) <= TOLERANCE;
            if let Some(side) = (0..4).find(|&s| on(rect[s]) && on(rect[(s + 1) % 4])) {
                if l != 0 {
                    crossed = Some(Reason::TouchesOpening);
                    continue;
                }
                // Reaching the end of that side means touching the next one too.
                let at_end = [rect[side], rect[(side + 1) % 4]]
                    .iter()
                    .any(|&c| c.distance(a) <= TOLERANCE || c.distance(b) <= TOLERANCE);
                notch = Some(side);
                touched += if at_end { 2 } else { 1 };
                continue;
            }
            // Against the closed rectangle: touching a corner counts.
            if meets_box(local(a), local(b), size, TOLERANCE) {
                crossed = Some(if l == 0 {
                    Reason::CrossesEdge
                } else {
                    Reason::TouchesOpening
                });
            }
        }
    }
    let centre = (rect[0] + rect[2]) * 0.5;
    let on_face = polygon::inside(&loops, centre);
    // Overlapping in part, with the centre off the face.
    let overlaps = loops.iter().enumerate().any(|(l, points)| {
        l == 0
            && (0..points.len()).any(|i| {
                meets_box(
                    local(points[i]),
                    local(points[(i + 1) % points.len()]),
                    size,
                    -TOLERANCE,
                )
            })
    });
    let in_hole = !on_face && polygon::inside(std::slice::from_ref(&loops[0]), centre);
    if !on_face {
        if overlaps {
            return Err(Reason::CrossesEdge);
        }
        if in_hole {
            return Err(Reason::TouchesOpening);
        }
        return Ok(None);
    }
    if touched > 1 {
        return Err(Reason::TooManyEdges);
    }
    if let Some(reason) = crossed {
        return Err(reason);
    }
    Ok(Some(Placed(notch)))
}

/// Whether a segment meets the box `0..size`, grown by `grow`.
fn meets_box(a: DVec2, b: DVec2, size: DVec2, grow: f64) -> bool {
    let (lo, hi) = (DVec2::splat(-grow), size + grow);
    let d = b - a;
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for i in 0..2 {
        if d[i].abs() < 1e-12 {
            if a[i] < lo[i] || a[i] > hi[i] {
                return false;
            }
        } else {
            let (mut s, mut t) = ((lo[i] - a[i]) / d[i], (hi[i] - a[i]) / d[i]);
            if s > t {
                std::mem::swap(&mut s, &mut t);
            }
            enter = enter.max(s);
            leave = leave.min(t);
        }
    }
    enter <= leave
}

/// Refuses a tunnel that other parts of the shape stand in: a corner or edge
/// inside it, or a face across it.
fn check_clear(shape: &Shape, rect: &Rect, wall: &Wall) -> Result<(), Refusal> {
    let [c0, c1, _, c3] = rect.corners;
    let axes = [(c1 - c0).normalize(), (c3 - c0).normalize(), -rect.normal];
    let lo = DVec3::new(TOLERANCE, TOLERANCE, wall.front.t + TOLERANCE);
    let hi = DVec3::new(
        c0.distance(c1) - TOLERANCE,
        c0.distance(c3) - TOLERANCE,
        wall.back.t - TOLERANCE,
    );
    let local = |p: DVec3| DVec3::from_array(axes.map(|a| (p - c0).dot(a)));
    for (&id, face) in &shape.faces {
        for (a, b) in face.edges() {
            let (a, b) = (local(shape.at(a)), local(shape.at(b)));
            let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
            for i in 0..3 {
                let d = b[i] - a[i];
                if d.abs() < 1e-12 {
                    if a[i] <= lo[i] || a[i] >= hi[i] {
                        enter = 2.0;
                    }
                } else {
                    let (s, t) = ((lo[i] - a[i]) / d, (hi[i] - a[i]) / d);
                    enter = enter.max(s.min(t));
                    leave = leave.min(s.max(t));
                }
            }
            if enter < leave {
                return Err(Reason::Obstructed.at(id));
            }
        }
        // A face wide enough to cross the tunnel with no edge in it is met by
        // the tunnel's long edges or middle.
        let Some(plane) = Plane::of(shape, face) else {
            continue;
        };
        let loops = polygon::flat_loops(shape, face, &plane);
        let centre = (rect.corners[0] + rect.corners[2]) * 0.5;
        for start in rect
            .corners
            .iter()
            .map(|&c| c.lerp(centre, 1e-3))
            .chain([centre])
        {
            let from = start - rect.normal * (wall.front.t + TOLERANCE);
            let to = start - rect.normal * (wall.back.t - TOLERANCE);
            let (da, db) = (plane.distance(from), plane.distance(to));
            if da * db < 0.0 && polygon::inside(&loops, plane.flat(from.lerp(to, da / (da - db)))) {
                return Err(Reason::Obstructed.at(id));
            }
        }
    }
    Ok(())
}

/// The face that runs `from -> to`, other than `not`.
fn face_with_edge(shape: &Shape, from: VertexId, to: VertexId, not: FaceId) -> Option<FaceId> {
    shape
        .faces
        .iter()
        .find(|&(&id, f)| id != not && f.edges().any(|e| e == (from, to)))
        .map(|(&id, _)| id)
}

/// Puts the rectangle `ring` (counter-clockwise for the viewer) into a wall
/// face, as a hole or as a notch in its outline. For a notch, returns the
/// side's corners in the order the outline now passes them.
fn cut_face(
    shape: &mut Shape,
    hit: &Hit,
    ring: &[VertexId; 4],
    reversed: bool,
) -> Option<(VertexId, VertexId)> {
    // `ring` is counter-clockwise for the viewer. A hole in a face pointing at
    // the viewer runs the other way round it; in a face pointing away, the
    // same way.
    let step: usize = if reversed { 1 } else { 3 };
    let face = shape.faces.get_mut(&hit.face).expect("hit face");
    let Some(side) = hit.notch else {
        face.holes
            .push((0..4).map(|i| ring[(i * step) % 4]).collect());
        return None;
    };
    // The side's ends, in the order the face's outline passes them.
    let (first, second) = if reversed {
        (ring[(side + 1) % 4], ring[side])
    } else {
        (ring[side], ring[(side + 1) % 4])
    };
    let first_index = (0..4).find(|&i| ring[i] == first).expect("corner");
    // Round the rectangle from `first` to `second`, the long way.
    let path: Vec<VertexId> = (0..4).map(|i| ring[(first_index + i * step) % 4]).collect();
    let (p, q) = (shape.at(first), shape.at(second));
    let outline = &shape.faces[&hit.face].outline;
    let at = (0..outline.len()).find(|&i| {
        let a = shape.at(outline[i]);
        let b = shape.at(outline[(i + 1) % outline.len()]);
        let on = |c: DVec3| {
            let t = ((c - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            c.distance(a.lerp(b, t)) <= 4.0 * TOLERANCE
        };
        on(p) && on(q) && (b - a).dot(q - p) > 0.0
    })?;
    let outline = &mut shape.faces.get_mut(&hit.face).expect("hit face").outline;
    outline.splice(at + 1..at + 1, path);
    Some((first, second))
}

fn cut_wall(shape: &mut Shape, rect: &Rect, wall: &Wall) -> Result<(), Refusal> {
    let ring = |shape: &mut Shape, t: f64| -> [VertexId; 4] {
        rect.corners.map(|c| shape.add_point(c - rect.normal * t))
    };
    let front = ring(shape, wall.front.t);
    let back = ring(shape, wall.back.t);
    let material = shape.faces[&wall.front.face].material;
    let notched = |shape: &mut Shape, hit: &Hit, ring: &[VertexId; 4], reversed| match (
        hit.notch,
        cut_face(shape, hit, ring, reversed),
    ) {
        (None, _) => Ok(None),
        (Some(side), Some(ends)) => Ok(Some((side, ends))),
        (Some(_), None) => Err(Reason::CrossesEdge.at(hit.face)),
    };
    let front_notch = notched(shape, &wall.front, &front, false)?;
    let back_notch = notched(shape, &wall.back, &back, true)?;

    // The faces that shared the notched edges.
    let front_next = front_notch.and_then(|(_, (p, q))| neighbour(shape, wall.front.face, p, q));
    let back_next = back_notch.and_then(|(_, (p, q))| neighbour(shape, wall.back.face, p, q));
    let mut merged_side = None;
    match (front_notch, front_next, back_notch, back_next) {
        // One face lies across both edges in the plane of the opening's side,
        // as under a free-standing wall: the strip is cut out of it.
        (Some((s, f)), Some(n), Some((b, k)), Some(m)) if s == b && n.face == m.face => {
            cut_strip(shape, n.face, (f.1, f.0), (k.1, k.0))?;
            merged_side = Some(s);
        }
        _ => {
            // Each neighbour gains the two new corners on its edge, so no
            // crack opens between it and the opening's inside.
            for (notch, next) in [(front_notch, front_next), (back_notch, back_next)] {
                if let (Some((_, (p, q))), Some(n)) = (notch, next) {
                    insert_between(shape, n.face, n.from, n.to, &[q, p]);
                }
            }
        }
    }
    // The inside: one face per side of the rectangle, except a side that lies
    // on the wall's edge with nothing to close (a slot open to the air).
    for i in 0..4 {
        if merged_side == Some(i) {
            continue;
        }
        let on_front = front_notch.is_some_and(|n| n.0 == i);
        let on_back = back_notch.is_some_and(|n| n.0 == i);
        if on_front != on_back {
            // One side of the wall ends exactly at the opening's edge and the
            // other goes on: the strip between has its neighbour already.
            let next = if on_front { front_next } else { back_next };
            if next.is_some_and(|n| coplanar_with_side(shape, n.face, &front, &back, i)) {
                return Err(Reason::NoThickness.into());
            }
        }
        let j = (i + 1) % 4;
        shape.add_face(Face::new(
            vec![front[i], front[j], back[j], back[i]],
            material,
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Neighbour {
    face: FaceId,
    /// Its edge that the notch lies on, in its own direction.
    from: VertexId,
    to: VertexId,
}

/// The face that runs the other way along the outline edge of `face` that now
/// holds the notch `p .. q`.
fn neighbour(shape: &Shape, face: FaceId, p: VertexId, q: VertexId) -> Option<Neighbour> {
    let outline = &shape.faces[&face].outline;
    let n = outline.len();
    let ip = outline.iter().position(|&v| v == p)?;
    let iq = outline.iter().position(|&v| v == q)?;
    let a = outline[(ip + n - 1) % n];
    let b = outline[(iq + 1) % n];
    face_with_edge(shape, b, a, face).map(|other| Neighbour {
        face: other,
        from: b,
        to: a,
    })
}

/// Inserts `points` into the edge `from -> to` of a face.
fn insert_between(
    shape: &mut Shape,
    face: FaceId,
    from: VertexId,
    to: VertexId,
    points: &[VertexId],
) {
    for l in shape.faces.get_mut(&face).expect("face").loops_mut() {
        let n = l.len();
        if let Some(i) = (0..n).find(|&i| l[i] == from && l[(i + 1) % n] == to) {
            l.splice(i + 1..i + 1, points.iter().copied());
            return;
        }
    }
}

fn coplanar_with_side(
    shape: &Shape,
    face: FaceId,
    front: &[VertexId; 4],
    back: &[VertexId; 4],
    side: usize,
) -> bool {
    let Some(plane) = Plane::of(shape, &shape.faces[&face]) else {
        return false;
    };
    let inward = (shape.at(back[side]) - shape.at(front[side])).normalize();
    let along = (shape.at(front[(side + 1) % 4]) - shape.at(front[side])).normalize();
    let side_normal = along.cross(inward).normalize();
    // The same plane, facing the other way: it would lie on the new face.
    plane.normal.dot(side_normal) < -1.0 + 1e-6
        && plane.distance(shape.at(front[side])).abs() <= TOLERANCE
}

/// Cuts out of `face` the strip between the notch edges `a.0 -> a.1` of the
/// front wall face and `b.0 -> b.1` of the back one, both given as `face` must
/// run them. The face falls into two, or a ring becomes one piece.
fn cut_strip(
    shape: &mut Shape,
    face: FaceId,
    a: (VertexId, VertexId),
    b: (VertexId, VertexId),
) -> Result<(), Refusal> {
    let refuse = || Reason::NoThickness.at(face);
    let original = shape.faces[&face].clone();
    // Put the corners into the two edges first; `a.0 -> a.1` then is an edge.
    let (p, q) = a;
    let (r, s) = b;
    for (first, second, near) in [(p, q, a), (r, s, b)] {
        // The face's edge that the notch lies on, running the same way.
        let (x, y) = (shape.at(near.0), shape.at(near.1));
        let edge = shape.faces[&face].edges().find(|&(u, v)| {
            let (u, v) = (shape.at(u), shape.at(v));
            let on = |c: DVec3| {
                let t = ((c - u).dot(v - u) / (v - u).length_squared()).clamp(0.0, 1.0);
                c.distance(u.lerp(v, t)) <= 4.0 * TOLERANCE
            };
            on(x) && on(y) && (v - u).dot(y - x) > 0.0
        });
        let (from, to) = edge.ok_or_else(refuse)?;
        insert_between(shape, face, from, to, &[first, second]);
    }
    let cut = shape.faces[&face].clone();
    let mut loops: Vec<Vec<VertexId>> = cut.loops().cloned().collect();
    // Rotates a loop to start at `v`.
    let starting = |l: &[VertexId], v: VertexId| -> Option<Vec<VertexId>> {
        let i = l.iter().position(|&x| x == v)?;
        Some(l[i..].iter().chain(&l[..i]).copied().collect())
    };
    let ip = loops
        .iter()
        .position(|l| l.contains(&p))
        .ok_or_else(refuse)?;
    let ir = loops
        .iter()
        .position(|l| l.contains(&r))
        .ok_or_else(refuse)?;
    let mut pieces = Vec::new();
    if ip == ir {
        // [q ... r] and [s ... p].
        let from_q = starting(&loops[ip], q).ok_or_else(refuse)?;
        let at_s = from_q.iter().position(|&v| v == s).ok_or_else(refuse)?;
        pieces.push(from_q[..at_s].to_vec());
        pieces.push(from_q[at_s..].to_vec());
        loops.remove(ip);
    } else {
        // q ... p, then s ... r, as one loop.
        let mut joined = starting(&loops[ip], q).ok_or_else(refuse)?;
        joined.extend(starting(&loops[ir], s).ok_or_else(refuse)?);
        pieces.push(joined);
        loops.remove(ip.max(ir));
        loops.remove(ip.min(ir));
    }
    // What is left of the loops are holes (or an outline kept when two holes
    // were joined); give each to the piece that holds it.
    let plane = Plane::of(shape, &original).ok_or_else(refuse)?;
    let flat =
        |l: &[VertexId]| -> Vec<DVec2> { l.iter().map(|&v| plane.flat(shape.at(v))).collect() };
    let mut outlines = Vec::new();
    for piece in pieces.into_iter().chain(loops) {
        let area = polygon::signed_area(&flat(&piece));
        outlines.push((area, piece));
    }
    let holes: Vec<Vec<VertexId>> = outlines
        .iter()
        .filter(|o| o.0 < 0.0)
        .map(|o| o.1.clone())
        .collect();
    outlines.retain(|o| o.0 > 0.0);
    if outlines.is_empty() {
        return Err(refuse());
    }
    let mut faces: Vec<Face> = outlines
        .iter()
        .map(|o| Face {
            outline: o.1.clone(),
            holes: Vec::new(),
            ..original.clone()
        })
        .collect();
    for hole in holes {
        let point = flat(&hole)[0];
        let home = faces
            .iter_mut()
            .find(|f| polygon::inside(&[flat(&f.outline)], point))
            .ok_or_else(refuse)?;
        home.holes.push(hole);
    }
    let mut faces = faces.into_iter();
    shape.faces.insert(face, faces.next().expect("not empty"));
    for extra in faces {
        shape.add_face(extra);
    }
    Ok(())
}
