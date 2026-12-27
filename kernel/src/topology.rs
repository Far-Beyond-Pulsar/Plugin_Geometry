//! Edits that change which corners and faces a shape has.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec2, DVec3};

use crate::polygon::{self, Plane};
use crate::{Face, FaceId, Reason, Refusal, Shape, TOLERANCE, VertexId};

pub(crate) type Edge = (VertexId, VertexId);

/// The face that runs each directed edge.
pub(crate) fn owners(shape: &Shape) -> BTreeMap<Edge, FaceId> {
    shape
        .faces
        .iter()
        .flat_map(|(&id, f)| f.edges().map(move |e| (e, id)).collect::<Vec<_>>())
        .collect()
}

pub(crate) fn normal(shape: &Shape, face: FaceId) -> Option<DVec3> {
    let face = shape.faces.get(&face)?;
    Plane::of(shape, face).map(|p| p.normal)
}

/// Chains directed edges into closed loops.
pub(crate) fn chain(edges: &[Edge]) -> Vec<Vec<VertexId>> {
    let mut next: BTreeMap<VertexId, Vec<VertexId>> = BTreeMap::new();
    for &(a, b) in edges {
        next.entry(a).or_default().push(b);
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.iter().find(|(_, v)| !v.is_empty()) {
        let mut ring = vec![start];
        let mut at = start;
        loop {
            let Some(to) = next.get_mut(&at).and_then(Vec::pop) else {
                break;
            };
            if to == start {
                break;
            }
            // A vertex met again closes an inner loop of its own.
            if let Some(i) = ring.iter().position(|&v| v == to) {
                let inner: Vec<_> = ring.drain(i..).collect();
                loops.push(inner);
            }
            ring.push(to);
            at = to;
        }
        if ring.len() >= 3 {
            loops.push(ring);
        }
    }
    loops
}

/// The boundary of the union of `loops` (directed, counter-clockwise outlines
/// in one plane): edges met in both directions cancel.
fn union_boundary(loops: &[Vec<VertexId>]) -> Vec<Edge> {
    let mut count: BTreeMap<Edge, i32> = BTreeMap::new();
    for l in loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let (key, sign) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            *count.entry(key).or_default() += sign;
        }
    }
    count
        .into_iter()
        .filter_map(|((a, b), c)| match c.signum() {
            1 => Some((a, b)),
            -1 => Some((b, a)),
            _ => None,
        })
        .collect()
}

/// Splits `loops` in the plane of `normal` into faces: each outline (positive
/// area) with the openings (negative area) inside it.
pub(crate) fn faces_from_loops(
    shape: &Shape,
    loops: Vec<Vec<VertexId>>,
    normal: DVec3,
    template: &Face,
) -> Vec<Face> {
    let helper = if normal.y.abs() < 0.9 {
        DVec3::Y
    } else {
        DVec3::Z
    };
    let u = helper.cross(normal).normalize();
    let v = normal.cross(u);
    let flat = |l: &[VertexId]| -> Vec<DVec2> {
        l.iter()
            .map(|&i| {
                let p = shape.at(i);
                DVec2::new(p.dot(u), p.dot(v))
            })
            .collect()
    };
    let (mut outlines, mut holes) = (Vec::new(), Vec::new());
    for l in loops {
        let area = polygon::signed_area(&flat(&l));
        if area > TOLERANCE * TOLERANCE {
            outlines.push((area, l));
        } else if area < -TOLERANCE * TOLERANCE {
            holes.push(l);
        }
    }
    // Smallest first, so an opening goes to the innermost outline around it.
    outlines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Face> = outlines
        .into_iter()
        .map(|(_, l)| Face {
            outline: l,
            holes: Vec::new(),
            ..template.clone()
        })
        .collect();
    for hole in holes {
        let p = flat(&hole)[0];
        if let Some(face) = out.iter_mut().find(|f| {
            polygon::inside(std::slice::from_ref(&flat(&f.outline)), p)
        }) {
            face.holes.push(hole);
        }
    }
    out
}

/// Merges faces that lie in one plane into as few faces as they make.
pub(crate) fn merge(shape: &mut Shape, faces: &BTreeSet<FaceId>) -> Result<Vec<FaceId>, Refusal> {
    let mut ids = faces.iter().copied();
    let first = ids.next().ok_or(Reason::Missing)?;
    let n = normal(shape, first).ok_or(Reason::Missing)?;
    let origin = shape.at(shape.faces.get(&first).ok_or(Reason::Missing)?.outline[0]);
    let mut loops = Vec::new();
    for id in faces {
        let face = shape.faces.get(id).ok_or(Reason::Missing)?;
        let other = normal(shape, *id).ok_or(Reason::Missing)?;
        let flat = face
            .loops()
            .flatten()
            .all(|&v| (shape.at(v) - origin).dot(n).abs() <= TOLERANCE * 10.0);
        if other.dot(n) < 0.999 || !flat {
            return Err(Reason::NotFlat.at(*id));
        }
        loops.extend(face.loops().cloned());
    }
    let template = shape.faces[&first].clone();
    let merged = faces_from_loops(shape, chain(&union_boundary(&loops)), n, &template);
    if merged.is_empty() {
        return Err(Reason::FlatFace.at(first));
    }
    for id in faces {
        shape.faces.remove(id);
    }
    let mut out = Vec::new();
    for (i, face) in merged.into_iter().enumerate() {
        if i == 0 {
            shape.faces.insert(first, face);
            out.push(first);
        } else {
            out.push(shape.add_face(face));
        }
    }
    shape.prune();
    Ok(out)
}

/// Puts a new corner on the edge `a`-`b` at `t` of the way from `a`, in every
/// face that has the edge.
pub(crate) fn split_edge(
    shape: &mut Shape,
    a: VertexId,
    b: VertexId,
    t: f32,
) -> Result<VertexId, Refusal> {
    if !(t > 0.0 && t < 1.0) {
        return Err(Reason::BadNumber.into());
    }
    let (pa, pb) = (
        shape.position(a).ok_or(Reason::Missing)?,
        shape.position(b).ok_or(Reason::Missing)?,
    );
    let known = owners(shape);
    if !known.contains_key(&(a, b)) && !known.contains_key(&(b, a)) {
        return Err(Reason::Missing.into());
    }
    let mid = shape.add_point(pa.lerp(pb, t as f64));
    for face in shape.faces.values_mut() {
        for l in face.loops_mut() {
            let n = l.len();
            if let Some(i) = (0..n).find(|&i| {
                let e = (l[i], l[(i + 1) % n]);
                e == (a, b) || e == (b, a)
            }) {
                l.insert(i + 1, mid);
            }
        }
    }
    if let Some(flag) = shape.edge_flag(a, b) {
        shape.set_edge_flag(a, b, None);
        shape.set_edge_flag(a, mid, Some(flag));
        shape.set_edge_flag(mid, b, Some(flag));
    }
    Ok(mid)
}

/// Splits the face that has both corners along the line between them.
pub(crate) fn connect(shape: &mut Shape, a: VertexId, b: VertexId) -> Result<FaceId, Refusal> {
    let id = shape
        .faces
        .iter()
        .find(|(_, f)| {
            let n = f.outline.len();
            match (
                f.outline.iter().position(|&v| v == a),
                f.outline.iter().position(|&v| v == b),
            ) {
                (Some(i), Some(j)) => (i + 1) % n != j && (j + 1) % n != i && i != j,
                _ => false,
            }
        })
        .map(|(&id, _)| id)
        .ok_or(Reason::NotOnOneFace)?;
    let face = shape.faces[&id].clone();
    let n = face.outline.len();
    let i = face.outline.iter().position(|&v| v == a).expect("found");
    let j = face.outline.iter().position(|&v| v == b).expect("found");
    let walk = |from: usize, to: usize| -> Vec<VertexId> {
        (0..=(to + n - from) % n)
            .map(|k| face.outline[(from + k) % n])
            .collect()
    };
    let mut first = Face {
        outline: walk(i, j),
        holes: Vec::new(),
        ..face.clone()
    };
    let mut second = Face {
        outline: walk(j, i),
        holes: Vec::new(),
        ..face.clone()
    };
    if !face.holes.is_empty() {
        let plane = Plane::of(shape, &face).ok_or(Reason::FlatFace)?;
        let ring: Vec<DVec2> = first.outline.iter().map(|&v| plane.flat(shape.at(v))).collect();
        for hole in &face.holes {
            let p = plane.flat(shape.at(hole[0]));
            if polygon::inside(std::slice::from_ref(&ring), p) {
                first.holes.push(hole.clone());
            } else {
                second.holes.push(hole.clone());
            }
        }
    }
    shape.faces.insert(id, first);
    Ok(shape.add_face(second))
}

/// The edge opposite `(a, b)` in a four-cornered face, in the direction that
/// keeps `a`'s side.
fn opposite(face: &Face, a: VertexId, b: VertexId) -> Option<Edge> {
    if face.outline.len() != 4 || !face.holes.is_empty() {
        return None;
    }
    let i = (0..4).find(|&i| face.outline[i] == a && face.outline[(i + 1) % 4] == b)?;
    Some((face.outline[(i + 3) % 4], face.outline[(i + 2) % 4]))
}

/// The edges a ring through `edge` crosses, in order, each with the side that
/// matches `edge.0` first.
pub fn edge_ring(shape: &Shape, edge: (VertexId, VertexId)) -> Vec<(VertexId, VertexId)> {
    let owners = owners(shape);
    let start = edge;
    let mut ring = vec![start];
    let mut seen: BTreeSet<Edge> = [key(start)].into();
    for reverse in [false, true] {
        let (mut a, mut b) = start;
        loop {
            // The face on this side runs the edge one way or the other.
            let (face, run) = if !reverse {
                (owners.get(&(a, b)), (a, b))
            } else {
                (owners.get(&(b, a)), (b, a))
            };
            let Some(face) = face else { break };
            let Some((c, d)) = opposite(&shape.faces[face], run.0, run.1) else {
                break;
            };
            // `c` sits beside `run.0`.
            let next = if run == (a, b) { (c, d) } else { (d, c) };
            if !seen.insert(key(next)) {
                break;
            }
            ring.push(next);
            (a, b) = next;
        }
    }
    ring
}

/// The edges that carry on straight from `edge` through corners where four
/// edges meet (an edge loop).
pub fn edge_loop(shape: &Shape, edge: (VertexId, VertexId)) -> Vec<(VertexId, VertexId)> {
    let owners = owners(shape);
    let mut around: BTreeMap<VertexId, BTreeSet<VertexId>> = BTreeMap::new();
    for &(a, b) in owners.keys() {
        around.entry(a).or_default().insert(b);
        around.entry(b).or_default().insert(a);
    }
    let faces_of = |a: VertexId, b: VertexId| -> Vec<FaceId> {
        [owners.get(&(a, b)), owners.get(&(b, a))]
            .into_iter()
            .flatten()
            .copied()
            .collect()
    };
    let mut out = vec![edge];
    let mut seen: BTreeSet<Edge> = [key(edge)].into();
    for (mut from, mut to) in [edge, (edge.1, edge.0)] {
        loop {
            let Some(next_of) = around.get(&to) else { break };
            if next_of.len() != 4 {
                break;
            }
            let here = faces_of(from, to);
            let Some(&next) = next_of
                .iter()
                .find(|&&n| n != from && faces_of(to, n).iter().all(|f| !here.contains(f)))
            else {
                break;
            };
            if !seen.insert(key((to, next))) {
                break;
            }
            out.push((to, next));
            (from, to) = (to, next);
        }
    }
    out
}

/// The faces joined to `face` that lie within `degrees` of its direction.
pub fn flat_group(shape: &Shape, face: FaceId, degrees: f32) -> Vec<FaceId> {
    let owners = owners(shape);
    let Some(n) = normal(shape, face) else {
        return Vec::new();
    };
    let limit = (degrees as f64).to_radians().cos() - 1e-9;
    let mut seen: BTreeSet<FaceId> = [face].into();
    let mut queue = vec![face];
    while let Some(id) = queue.pop() {
        for (a, b) in shape.faces[&id].edges() {
            if let Some(&other) = owners.get(&(b, a))
                && !seen.contains(&other)
                && normal(shape, other).is_some_and(|m| m.dot(n) >= limit)
            {
                seen.insert(other);
                queue.push(other);
            }
        }
    }
    seen.into_iter().collect()
}

/// The faces that share a corner with any of `faces`, `faces` included.
pub fn grow(shape: &Shape, faces: &[FaceId]) -> Vec<FaceId> {
    let corners: BTreeSet<VertexId> = faces
        .iter()
        .filter_map(|f| shape.faces.get(f))
        .flat_map(|f| f.loops().flatten().copied())
        .collect();
    shape
        .faces
        .iter()
        .filter(|(_, f)| f.loops().flatten().any(|v| corners.contains(v)))
        .map(|(&id, _)| id)
        .collect()
}

pub(crate) fn key((a, b): Edge) -> Edge {
    (a.min(b), a.max(b))
}

/// Cuts a new ring of edges across the ring of four-cornered faces through
/// `edge`, at `t` of the way from its first corner.
pub(crate) fn insert_loop(shape: &mut Shape, edge: Edge, t: f32) -> Result<(), Refusal> {
    let ring = edge_ring(shape, edge);
    if ring.len() < 2 {
        return Err(Reason::NoRing.into());
    }
    let mids: Vec<VertexId> = ring
        .iter()
        .map(|&(a, b)| split_edge(shape, a, b, t))
        .collect::<Result<_, _>>()?;
    for i in 0..mids.len() {
        let (a, b) = (mids[i], mids[(i + 1) % mids.len()]);
        // The last pair closes the ring; an open ring has no face for it.
        let shared = shape
            .faces
            .values()
            .any(|f| f.outline.contains(&a) && f.outline.contains(&b));
        if shared {
            match connect(shape, a, b) {
                Ok(_) => {}
                Err(r) if r.reason == Reason::NotOnOneFace => {}
                Err(r) => return Err(r),
            }
        }
    }
    Ok(())
}

/// Draws the face again inside itself, `distance` in from every side.
pub(crate) fn inset(shape: &mut Shape, id: FaceId, distance: f32) -> Result<(), Refusal> {
    let d = distance as f64;
    if !d.is_finite() || d <= TOLERANCE {
        return Err(Reason::BadNumber.into());
    }
    let face = shape.faces.get(&id).ok_or(Reason::Missing)?.clone();
    let plane = Plane::of(shape, &face).ok_or(Reason::FlatFace)?;
    let n = face.outline.len();
    let points: Vec<DVec3> = face.outline.iter().map(|&v| shape.at(v)).collect();
    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let (prev, at, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        // The inward direction of each side, in the face's plane.
        let a = plane.normal.cross((at - prev).normalize_or_zero());
        let b = plane.normal.cross((next - at).normalize_or_zero());
        let sum = a + b;
        let along = 1.0 + a.dot(b);
        if along <= 1e-6 {
            return Err(Reason::SelfTouching.at(id));
        }
        inner.push(at + sum * (d / along));
    }
    let ids: Vec<VertexId> = inner.into_iter().map(|p| shape.add_point(p)).collect();
    // A side that turned round means the inset is wider than the face.
    for i in 0..n {
        let j = (i + 1) % n;
        if (shape.at(ids[j]) - shape.at(ids[i])).dot(points[j] - points[i]) <= 0.0 {
            return Err(Reason::InsetTooFar.at(id));
        }
    }
    shape.faces.get_mut(&id).expect("own id").outline = ids.clone();
    for i in 0..n {
        let j = (i + 1) % n;
        shape.add_face(Face::new(
            vec![face.outline[i], face.outline[j], ids[j], ids[i]],
            face.material,
        ));
    }
    Ok(())
}

/// Removes two faces and joins their rims with four-cornered faces.
pub(crate) fn bridge(shape: &mut Shape, a: FaceId, b: FaceId) -> Result<(), Refusal> {
    let fa = shape.faces.get(&a).ok_or(Reason::Missing)?.clone();
    let fb = shape.faces.get(&b).ok_or(Reason::Missing)?.clone();
    let n = fa.outline.len();
    if a == b || fb.outline.len() != n || !fa.holes.is_empty() || !fb.holes.is_empty() {
        return Err(Reason::CornersDiffer.into());
    }
    if fa.outline.iter().any(|v| fb.outline.contains(v)) {
        return Err(Reason::BadEdge.into());
    }
    let cost = |k: usize| -> f64 {
        (0..n)
            .map(|i| {
                shape
                    .at(fa.outline[i])
                    .distance_squared(shape.at(fb.outline[(k + n - i) % n]))
            })
            .sum()
    };
    let k = (0..n)
        .min_by(|&x, &y| cost(x).total_cmp(&cost(y)))
        .expect("at least three corners");
    let other = |i: usize| fb.outline[(k + n - i % n) % n];
    shape.faces.remove(&a);
    shape.faces.remove(&b);
    for i in 0..n {
        shape.add_face(Face::new(
            vec![
                fa.outline[i],
                fa.outline[(i + 1) % n],
                other(i + 1),
                other(i),
            ],
            fa.material,
        ));
    }
    shape.prune();
    Ok(())
}

/// Brings the corners together at their middle. Faces left with no size go.
pub(crate) fn merge_vertices(shape: &mut Shape, vertices: &[VertexId]) -> Result<(), Refusal> {
    let set: BTreeSet<VertexId> = vertices.iter().copied().collect();
    if set.len() < 2 {
        return Err(Reason::Missing.into());
    }
    let mut middle = DVec3::ZERO;
    for &v in &set {
        middle += shape.position(v).ok_or(Reason::Missing)?;
    }
    middle /= set.len() as f64;
    let kept = shape.add_point(middle);
    let ids: Vec<FaceId> = shape.faces.keys().copied().collect();
    for id in ids {
        let face = shape.faces.get_mut(&id).expect("own id");
        for l in face.loops_mut() {
            for v in l.iter_mut() {
                if set.contains(v) {
                    *v = kept;
                }
            }
            l.dedup();
            if l.len() > 1 && l.first() == l.last() {
                l.pop();
            }
        }
        face.holes.retain(|h| h.len() >= 3);
        let gone = face.outline.len() < 3
            || Plane::of(shape, &shape.faces[&id].clone()).is_none();
        if gone {
            shape.faces.remove(&id);
        }
    }
    shape.prune();
    Ok(())
}

/// Removes edges, joining the two faces of each.
pub(crate) fn dissolve_edges(shape: &mut Shape, edges: &[Edge]) -> Result<(), Refusal> {
    if edges.is_empty() {
        return Err(Reason::Missing.into());
    }
    for &(a, b) in edges {
        let owners = owners(shape);
        let (Some(&f), Some(&g)) = (owners.get(&(a, b)), owners.get(&(b, a))) else {
            // Already gone with an earlier one.
            continue;
        };
        merge(shape, &[f, g].into())?;
    }
    drop_straight_corners(shape);
    Ok(())
}

/// Removes corners: one between two edges simply goes; one where more edges
/// meet takes them with it, joining the faces around it.
pub(crate) fn dissolve_vertices(shape: &mut Shape, vertices: &[VertexId]) -> Result<(), Refusal> {
    if vertices.is_empty() {
        return Err(Reason::Missing.into());
    }
    for &v in vertices {
        if !shape.vertices.contains_key(&v) {
            continue;
        }
        let around: BTreeSet<FaceId> = shape
            .faces
            .iter()
            .filter(|(_, f)| f.loops().flatten().any(|&c| c == v))
            .map(|(&id, _)| id)
            .collect();
        let neighbours: BTreeSet<VertexId> = owners(shape)
            .keys()
            .filter_map(|&(a, b)| {
                (a == v)
                    .then_some(b)
                    .or_else(|| (b == v).then_some(a))
            })
            .collect();
        if neighbours.len() > 2 {
            merge(shape, &around)?;
        }
        for face in shape.faces.values_mut() {
            for l in face.loops_mut() {
                if l.len() > 3 {
                    l.retain(|&c| c != v);
                }
            }
        }
        shape.prune();
    }
    Ok(())
}

/// Removes corners in the middle of a straight side that no other face turns at.
pub(crate) fn drop_straight_corners(shape: &mut Shape) {
    let mut around: BTreeMap<VertexId, BTreeSet<VertexId>> = BTreeMap::new();
    for &(a, b) in owners(shape).keys() {
        around.entry(a).or_default().insert(b);
        around.entry(b).or_default().insert(a);
    }
    let straight: BTreeSet<VertexId> = around
        .into_iter()
        .filter(|(v, n)| {
            let n: Vec<_> = n.iter().copied().collect();
            n.len() == 2 && {
                let (a, p, b) = (shape.at(n[0]), shape.at(*v), shape.at(n[1]));
                (p - a).cross(b - p).length() <= TOLERANCE * a.distance(b)
                    && (p - a).dot(b - p) > 0.0
            }
        })
        .map(|(v, _)| v)
        .collect();
    for face in shape.faces.values_mut() {
        for l in face.loops_mut() {
            if l.iter().filter(|v| !straight.contains(v)).count() >= 3 {
                l.retain(|v| !straight.contains(v));
            }
        }
    }
    shape.prune();
}

/// Closes the openings whose rim holds one of `edges` (every opening when empty).
pub(crate) fn fill_hole(shape: &mut Shape, edges: &[Edge]) -> Result<(), Refusal> {
    let owners = owners(shape);
    let open: Vec<Edge> = owners
        .keys()
        .filter(|&&(a, b)| !owners.contains_key(&(b, a)))
        .map(|&(a, b)| (b, a))
        .collect();
    let loops = chain(&open);
    let wanted: BTreeSet<Edge> = edges.iter().map(|&e| key(e)).collect();
    let mut filled = 0;
    for ring in loops {
        let n = ring.len();
        let touches = wanted.is_empty()
            || (0..n).any(|i| wanted.contains(&key((ring[i], ring[(i + 1) % n]))));
        if touches {
            let (a, b) = (ring[1], ring[0]);
            let material = owners
                .get(&(a, b))
                .map_or(0, |f| shape.faces[f].material);
            shape.add_face(Face::new(ring, material));
            filled += 1;
        }
    }
    if filled == 0 {
        return Err(Reason::NoHole.into());
    }
    Ok(())
}

/// Turns the faces round.
pub(crate) fn flip(shape: &mut Shape, faces: &[FaceId]) {
    for id in faces {
        if let Some(face) = shape.faces.get_mut(id) {
            for l in face.loops_mut() {
                l.reverse();
            }
        }
    }
}

/// Keeps the part behind the plane through `point` facing `normal`, closing
/// the cut when `cap`.
pub(crate) fn clip(
    shape: &mut Shape,
    point: DVec3,
    normal: DVec3,
    cap: bool,
) -> Result<(), Refusal> {
    let n = normal.try_normalize().ok_or(Reason::BadNumber)?;
    let side = |shape: &Shape, v: VertexId| (shape.at(v) - point).dot(n);
    let distances: BTreeMap<VertexId, f64> = shape
        .vertices
        .keys()
        .map(|&v| {
            let d = side(shape, v);
            (v, if d.abs() <= TOLERANCE { 0.0 } else { d })
        })
        .collect();
    if distances.values().all(|&d| d <= 0.0) {
        return Err(Reason::PlaneMisses.into());
    }
    if distances.values().all(|&d| d >= 0.0) {
        return Err(Reason::NothingLeft.into());
    }
    let mut cuts: BTreeMap<Edge, VertexId> = BTreeMap::new();
    let ids: Vec<FaceId> = shape.faces.keys().copied().collect();
    for id in ids {
        let face = shape.faces[&id].clone();
        let corners: Vec<f64> = face.loops().flatten().map(|v| distances[v]).collect();
        if corners.iter().all(|&d| d <= 0.0) {
            continue;
        }
        if corners.iter().all(|&d| d >= 0.0) {
            shape.faces.remove(&id);
            continue;
        }
        // Cut triangle by triangle, then join what is left of this face.
        let face_normal = Plane::of(shape, &face).ok_or(Reason::FlatFace)?.normal;
        let mut pieces = Vec::new();
        for t in shape.face_triangles(id) {
            let mut ring = Vec::with_capacity(4);
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                let (da, db) = (distances[&a], distances[&b]);
                if da <= 0.0 {
                    ring.push(a);
                }
                if da * db < 0.0 {
                    let cut = *cuts.entry(key((a, b))).or_insert_with(|| {
                        let (lo, hi) = key((a, b));
                        let (dl, dh) = (distances[&lo], distances[&hi]);
                        let p = shape.at(lo).lerp(shape.at(hi), dl / (dl - dh));
                        shape.add_point(p)
                    });
                    ring.push(cut);
                }
            }
            if ring.len() >= 3 {
                pieces.push(ring);
            }
        }
        shape.faces.remove(&id);
        let merged = faces_from_loops(shape, chain(&union_boundary(&pieces)), face_normal, &face);
        for (i, piece) in merged.into_iter().enumerate() {
            if i == 0 {
                shape.faces.insert(id, piece);
            } else {
                shape.add_face(piece);
            }
        }
    }
    // The diagonals of the triangles leave corners on straight sides.
    drop_straight_corners(shape);
    if cap {
        let owners = owners(shape);
        let on_plane =
            |shape: &Shape, v: VertexId| (shape.at(v) - point).dot(n).abs() <= TOLERANCE * 10.0;
        let open: Vec<Edge> = owners
            .keys()
            .filter(|&&(a, b)| {
                !owners.contains_key(&(b, a)) && on_plane(shape, a) && on_plane(shape, b)
            })
            .map(|&(a, b)| (b, a))
            .collect();
        let material = shape.faces.values().next().map_or(0, |f| f.material);
        let caps = faces_from_loops(shape, chain(&open), n, &Face::new(Vec::new(), material));
        for face in caps {
            shape.add_face(face);
        }
    }
    shape.prune();
    if shape.faces.is_empty() {
        return Err(Reason::NothingLeft.into());
    }
    Ok(())
}

/// Whether no corner of the shape is in front of any of its faces.
pub fn is_convex(shape: &Shape) -> bool {
    shape.faces.values().all(|f| {
        let Some(plane) = Plane::of(shape, f) else {
            return false;
        };
        shape
            .vertices
            .keys()
            .all(|&v| plane.distance(shape.at(v)) <= TOLERANCE * 10.0)
    })
}

/// Replaces edges of a convex shape with a flat face `width` in from each.
pub(crate) fn bevel(shape: &mut Shape, edges: &[Edge], width: f32) -> Result<(), Refusal> {
    let w = width as f64;
    if !w.is_finite() || w <= TOLERANCE {
        return Err(Reason::BadNumber.into());
    }
    if !is_convex(shape) {
        return Err(Reason::BevelNeedsConvex.into());
    }
    let owners = owners(shape);
    let mut planes = Vec::new();
    for &(a, b) in edges {
        let (Some(&f), Some(&g)) = (owners.get(&(a, b)), owners.get(&(b, a))) else {
            return Err(Reason::Missing.into());
        };
        let (nf, ng) = (
            normal(shape, f).ok_or(Reason::Missing)?,
            normal(shape, g).ok_or(Reason::Missing)?,
        );
        let mean = (nf + ng).try_normalize().ok_or(Reason::Missing)?;
        // The direction into face `f` from its edge.
        let inward = nf.cross((shape.at(b) - shape.at(a)).normalize_or_zero());
        planes.push((shape.at(a) + inward * w, mean));
    }
    if planes.is_empty() {
        return Err(Reason::Missing.into());
    }
    for (point, n) in planes {
        clip(shape, point, n, true)?;
    }
    Ok(())
}

/// Gives a surface a thickness: a second skin `distance` behind it, joined at
/// its open edges.
pub(crate) fn thicken(shape: &mut Shape, distance: f32) -> Result<(), Refusal> {
    let d = distance as f64;
    if !d.is_finite() || d.abs() <= TOLERANCE {
        return Err(Reason::BadNumber.into());
    }
    let mut normals: BTreeMap<VertexId, Vec<DVec3>> = BTreeMap::new();
    for (&id, face) in &shape.faces {
        let Some(n) = normal(shape, id) else { continue };
        for &v in face.loops().flatten() {
            let list = normals.entry(v).or_default();
            if !list.iter().any(|m| m.dot(n) > 0.9999) {
                list.push(n);
            }
        }
    }
    let edges = owners(shape);
    let open: Vec<(Edge, u16)> = edges
        .iter()
        .filter(|((a, b), _)| !edges.contains_key(&(*b, *a)))
        .map(|(&e, f)| (e, shape.faces[f].material))
        .collect();
    let mut copy = BTreeMap::new();
    for (&v, list) in &normals {
        // Far enough that every face around the corner moves by `d`.
        let sum: DVec3 = list.iter().copied().sum();
        let mean = sum.normalize_or_zero();
        let least = list.iter().map(|n| n.dot(mean)).fold(1.0_f64, f64::min);
        let p = shape.at(v) - mean * (d / least.max(0.2));
        copy.insert(v, shape.add_point(p));
    }
    let faces: Vec<Face> = shape.faces.values().cloned().collect();
    for mut face in faces {
        for l in face.loops_mut() {
            l.reverse();
            for v in l.iter_mut() {
                *v = copy[v];
            }
        }
        shape.add_face(face);
    }
    for ((a, b), material) in open {
        shape.add_face(Face::new(vec![b, a, copy[&a], copy[&b]], material));
    }
    // Behind the surface or in front of it, the solid faces outwards.
    if shape.is_closed() && shape.volume() < 0.0 {
        let all: Vec<FaceId> = shape.faces.keys().copied().collect();
        flip(shape, &all);
    }
    Ok(())
}

/// Splits faces of more than four corners into four-cornered ones (with a
/// triangle where the count is odd).
pub(crate) fn split_to_quads(shape: &mut Shape, faces: &[FaceId]) -> Result<(), Refusal> {
    for &id in faces {
        let face = shape.faces.get(&id).ok_or(Reason::Missing)?.clone();
        if face.holes.is_empty() && face.outline.len() <= 4 {
            continue;
        }
        let n = normal(shape, id).ok_or(Reason::FlatFace)?;
        let mut pieces: Vec<Vec<VertexId>> = shape
            .face_triangles(id)
            .into_iter()
            .map(|t| t.to_vec())
            .collect();
        // Join triangle pairs across their longest side while the result stays convex.
        let convex = |ring: &[VertexId]| {
            (0..ring.len()).all(|i| {
                let a = shape.at(ring[i]);
                let b = shape.at(ring[(i + 1) % ring.len()]);
                let c = shape.at(ring[(i + 2) % ring.len()]);
                (b - a).cross(c - b).dot(n) > TOLERANCE * TOLERANCE
            })
        };
        let mut done = Vec::new();
        while let Some(piece) = pieces.pop() {
            let mut best: Option<(f64, usize, Vec<VertexId>)> = None;
            for (j, other) in pieces.iter().enumerate() {
                let edges = union_boundary(&[piece.clone(), other.clone()]);
                if edges.len() != 4 {
                    continue;
                }
                let ring = chain(&edges);
                if ring.len() == 1 && convex(&ring[0]) {
                    let shared: Vec<_> = piece.iter().filter(|v| other.contains(v)).collect();
                    let length = shape.at(*shared[0]).distance(shape.at(*shared[1]));
                    if best.as_ref().is_none_or(|b| length > b.0) {
                        best = Some((length, j, ring[0].clone()));
                    }
                }
            }
            match best {
                Some((_, j, ring)) => {
                    pieces.remove(j);
                    done.push(ring);
                }
                None => done.push(piece),
            }
        }
        for (i, outline) in done.into_iter().enumerate() {
            let piece = Face {
                outline,
                holes: Vec::new(),
                ..face.clone()
            };
            if i == 0 {
                shape.faces.insert(id, piece);
            } else {
                shape.add_face(piece);
            }
        }
    }
    Ok(())
}
