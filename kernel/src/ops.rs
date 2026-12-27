//! Edits as data: a shape and an operation in, a new shape or a reason out.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::polygon::{self, Plane};
use crate::topology;
use crate::validate::check_loops;
use crate::{Face, FaceId, Opening, Placement, Reason, Refusal, Shape, VertexId, cut_opening};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    MoveVertices {
        vertices: Vec<VertexId>,
        offset: [f32; 3],
    },
    MoveEdges {
        edges: Vec<(VertexId, VertexId)>,
        offset: [f32; 3],
    },
    /// Also push and pull.
    MoveFaces {
        faces: Vec<FaceId>,
        offset: [f32; 3],
    },
    /// Moves the faces and builds sides back to where they were.
    ExtrudeFaces {
        faces: Vec<FaceId>,
        offset: [f32; 3],
    },
    /// Grows a new face from each open edge.
    ExtrudeEdges {
        edges: Vec<(VertexId, VertexId)>,
        offset: [f32; 3],
    },
    DeleteFaces {
        faces: Vec<FaceId>,
    },
    /// Turns a box into a room: walls grow inwards, the floor downwards so the
    /// room's floor is where the box stood, and there is no ceiling.
    Hollow {
        thickness: f32,
    },
    /// A rectangular opening through every wall of this shape in its depth.
    Opening(Opening),
    SetMaterial {
        faces: Vec<FaceId>,
        material: u16,
    },
    /// `None` returns the edge to the smoothing angle.
    SetEdges {
        edges: Vec<(VertexId, VertexId)>,
        hard: Option<bool>,
    },
    /// Turns and resizes corners about `pivot`, then moves them by `offset`.
    /// `rotation` is in degrees about X, Y and Z, applied in that order.
    Transform {
        vertices: Vec<VertexId>,
        pivot: [f32; 3],
        scale: [f32; 3],
        rotation: [f32; 3],
        offset: [f32; 3],
    },
    /// Moves faces along their own normal (push and pull).
    PushFaces {
        faces: Vec<FaceId>,
        distance: f32,
    },
    /// A new corner on an edge, `at` of the way from its first corner.
    SplitEdge {
        edge: (VertexId, VertexId),
        at: f32,
    },
    /// Splits the face that has both corners.
    Connect {
        a: VertexId,
        b: VertexId,
    },
    /// The knife: a cut from a point on one edge to a point on another.
    Cut {
        from: ((VertexId, VertexId), f32),
        to: ((VertexId, VertexId), f32),
    },
    InsertLoop {
        edge: (VertexId, VertexId),
        at: f32,
    },
    Inset {
        faces: Vec<FaceId>,
        distance: f32,
    },
    Bridge {
        a: FaceId,
        b: FaceId,
    },
    Merge {
        vertices: Vec<VertexId>,
    },
    DissolveEdges {
        edges: Vec<(VertexId, VertexId)>,
    },
    DissolveVertices {
        vertices: Vec<VertexId>,
    },
    /// Closes open rims: those holding one of `edges`, or every one.
    FillHole {
        edges: Vec<(VertexId, VertexId)>,
    },
    /// Keeps what is behind the plane.
    Clip {
        point: [f32; 3],
        normal: [f32; 3],
        cap: bool,
    },
    /// Reflects the whole shape across the plane through `pivot` with the
    /// normal of axis 0 (X), 1 (Y) or 2 (Z).
    Mirror {
        axis: u8,
        pivot: f32,
    },
    Flip {
        faces: Vec<FaceId>,
    },
    Bevel {
        edges: Vec<(VertexId, VertexId)>,
        width: f32,
    },
    Thicken {
        distance: f32,
    },
    /// Moves corners, and those near them by less the farther they are.
    SoftMove {
        vertices: Vec<VertexId>,
        offset: [f32; 3],
        radius: f32,
    },
    SplitToQuads {
        faces: Vec<FaceId>,
    },
}

/// Something the edit did that was not asked for in so many words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// A bent face with more than four corners, or a hole, became flat ones.
    /// The first keeps the face's id.
    Split { face: FaceId, into: Vec<FaceId> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub shape: Shape,
    pub notices: Vec<Notice>,
}

/// Applies `op` to a copy of `shape`. A refusal leaves nothing changed.
pub fn apply(shape: &Shape, op: &Operation) -> Result<Applied, Refusal> {
    let mut next = shape.clone();
    let mut notices = Vec::new();
    match op {
        Operation::MoveVertices { vertices, offset } => {
            move_vertices(&mut next, vertices.iter().copied(), *offset)?;
            notices = split_bent(&mut next);
        }
        Operation::MoveEdges { edges, offset } => {
            check_edges(&next, edges)?;
            move_vertices(&mut next, edges.iter().flat_map(|&(a, b)| [a, b]), *offset)?;
            notices = split_bent(&mut next);
        }
        Operation::MoveFaces { faces, offset } => {
            check_faces(&next, faces)?;
            let moved: Vec<VertexId> = faces
                .iter()
                .flat_map(|f| next.faces[f].loops().flatten().copied().collect::<Vec<_>>())
                .collect();
            move_vertices(&mut next, moved, *offset)?;
            notices = split_bent(&mut next);
        }
        Operation::ExtrudeFaces { faces, offset } => {
            check_faces(&next, faces)?;
            extrude_faces(&mut next, faces, *offset)?;
        }
        Operation::ExtrudeEdges { edges, offset } => {
            check_edges(&next, edges)?;
            extrude_edges(&mut next, edges, *offset)?;
        }
        Operation::DeleteFaces { faces } => {
            check_faces(&next, faces)?;
            for f in faces {
                next.faces.remove(f);
            }
            next.prune();
        }
        Operation::Hollow { thickness } => hollow(&mut next, *thickness)?,
        Operation::Opening(opening) => {
            next = cut_opening(&[(shape, Placement::default())], opening)?.remove(0);
        }
        Operation::SetMaterial { faces, material } => {
            check_faces(&next, faces)?;
            for f in faces {
                next.faces.get_mut(f).expect("checked").material = *material;
            }
        }
        Operation::SetEdges { edges, hard } => {
            check_edges(&next, edges)?;
            for &(a, b) in edges {
                next.set_edge_flag(a, b, *hard);
            }
        }
        Operation::Transform {
            vertices,
            pivot,
            scale,
            rotation,
            offset,
        } => {
            transform(&mut next, vertices, *pivot, *scale, *rotation, *offset)?;
            notices = split_bent(&mut next);
        }
        Operation::PushFaces { faces, distance } => {
            check_faces(&next, faces)?;
            if !distance.is_finite() {
                return Err(Reason::BadNumber.into());
            }
            let mut normals = DVec3::ZERO;
            for &f in faces {
                normals += topology::normal(&next, f).ok_or(Reason::FlatFace)?;
            }
            let n = normals.try_normalize().ok_or(Reason::BadNumber)? * *distance as f64;
            let moved: Vec<VertexId> = faces
                .iter()
                .flat_map(|f| next.faces[f].loops().flatten().copied().collect::<Vec<_>>())
                .collect();
            move_vertices(&mut next, moved, [n.x as f32, n.y as f32, n.z as f32])?;
            notices = split_bent(&mut next);
        }
        Operation::SplitEdge { edge, at } => {
            topology::split_edge(&mut next, edge.0, edge.1, *at)?;
        }
        Operation::Connect { a, b } => {
            topology::connect(&mut next, *a, *b)?;
        }
        Operation::Cut { from, to } => {
            let a = topology::split_edge(&mut next, from.0.0, from.0.1, from.1)?;
            let b = topology::split_edge(&mut next, to.0.0, to.0.1, to.1)?;
            topology::connect(&mut next, a, b)?;
        }
        Operation::InsertLoop { edge, at } => topology::insert_loop(&mut next, *edge, *at)?,
        Operation::Inset { faces, distance } => {
            check_faces(&next, faces)?;
            for &f in faces {
                topology::inset(&mut next, f, *distance)?;
            }
        }
        Operation::Bridge { a, b } => topology::bridge(&mut next, *a, *b)?,
        Operation::Merge { vertices } => {
            topology::merge_vertices(&mut next, vertices)?;
            notices = split_bent(&mut next);
        }
        Operation::DissolveEdges { edges } => topology::dissolve_edges(&mut next, edges)?,
        Operation::DissolveVertices { vertices } => {
            topology::dissolve_vertices(&mut next, vertices)?;
            notices = split_bent(&mut next);
        }
        Operation::FillHole { edges } => {
            topology::fill_hole(&mut next, edges)?;
            notices = split_bent(&mut next);
        }
        Operation::Clip { point, normal, cap } => {
            topology::clip(&mut next, wide(*point), wide(*normal), *cap)?;
        }
        Operation::Mirror { axis, pivot } => {
            let axis = *axis as usize;
            if axis > 2 || !pivot.is_finite() {
                return Err(Reason::BadNumber.into());
            }
            for p in next.vertices.values_mut() {
                p[axis] = 2.0 * pivot - p[axis];
            }
            let all: Vec<FaceId> = next.faces.keys().copied().collect();
            topology::flip(&mut next, &all);
        }
        Operation::Flip { faces } => {
            check_faces(&next, faces)?;
            topology::flip(&mut next, faces);
        }
        Operation::Bevel { edges, width } => topology::bevel(&mut next, edges, *width)?,
        Operation::Thicken { distance } => topology::thicken(&mut next, *distance)?,
        Operation::SoftMove {
            vertices,
            offset,
            radius,
        } => {
            soft_move(&mut next, vertices, *offset, *radius)?;
            notices = split_bent(&mut next);
        }
        Operation::SplitToQuads { faces } => {
            check_faces(&next, faces)?;
            topology::split_to_quads(&mut next, faces)?;
        }
    }
    next.validate()?;
    next.check_size()?;
    Ok(Applied {
        shape: next,
        notices,
    })
}

fn wide(p: [f32; 3]) -> DVec3 {
    DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64)
}

fn transform(
    shape: &mut Shape,
    vertices: &[VertexId],
    pivot: [f32; 3],
    scale: [f32; 3],
    rotation: [f32; 3],
    offset: [f32; 3],
) -> Result<(), Refusal> {
    let numbers = pivot.iter().chain(&scale).chain(&rotation).chain(&offset);
    if !numbers.clone().all(|v| v.is_finite()) || scale.iter().any(|s| s.abs() < 1e-4) {
        return Err(Reason::BadNumber.into());
    }
    let turn = glam::DQuat::from_euler(
        glam::EulerRot::ZYX,
        (rotation[2] as f64).to_radians(),
        (rotation[1] as f64).to_radians(),
        (rotation[0] as f64).to_radians(),
    );
    let set: BTreeSet<VertexId> = vertices.iter().copied().collect();
    if set.is_empty() {
        return Err(Reason::Missing.into());
    }
    let (pivot, scale, offset) = (wide(pivot), wide(scale), wide(offset));
    for &v in &set {
        let p = shape.position(v).ok_or(Reason::Missing)?;
        let q = pivot + turn * ((p - pivot) * scale) + offset;
        shape
            .vertices
            .insert(v, [q.x as f32, q.y as f32, q.z as f32]);
    }
    // A mirrored whole shape would be inside out.
    if set.len() == shape.vertices.len() && scale.x * scale.y * scale.z < 0.0 {
        let all: Vec<FaceId> = shape.faces.keys().copied().collect();
        topology::flip(shape, &all);
    }
    Ok(())
}

fn soft_move(
    shape: &mut Shape,
    vertices: &[VertexId],
    offset: [f32; 3],
    radius: f32,
) -> Result<(), Refusal> {
    if !radius.is_finite() || radius < 0.0 || offset.iter().any(|v| !v.is_finite()) {
        return Err(Reason::BadNumber.into());
    }
    let held: Vec<DVec3> = vertices
        .iter()
        .map(|&v| shape.position(v).ok_or(Reason::Missing))
        .collect::<Result<_, _>>()?;
    if held.is_empty() {
        return Err(Reason::Missing.into());
    }
    let ids: Vec<VertexId> = shape.vertices.keys().copied().collect();
    for v in ids {
        let p = shape.at(v);
        let near = held
            .iter()
            .map(|h| h.distance(p))
            .fold(f64::INFINITY, f64::min);
        let weight = if vertices.contains(&v) {
            1.0
        } else if near < radius as f64 {
            let t = 1.0 - near / radius as f64;
            t * t * (3.0 - 2.0 * t)
        } else {
            continue;
        };
        let q = p + wide(offset) * weight;
        shape
            .vertices
            .insert(v, [q.x as f32, q.y as f32, q.z as f32]);
    }
    Ok(())
}

fn check_faces(shape: &Shape, faces: &[FaceId]) -> Result<(), Refusal> {
    if faces.is_empty() || faces.iter().any(|f| !shape.faces.contains_key(f)) {
        return Err(Reason::Missing.into());
    }
    Ok(())
}

fn check_edges(shape: &Shape, edges: &[(VertexId, VertexId)]) -> Result<(), Refusal> {
    let known: BTreeSet<_> = shape.faces.values().flat_map(|f| f.edges()).collect();
    if edges.is_empty()
        || edges
            .iter()
            .any(|&(a, b)| !known.contains(&(a, b)) && !known.contains(&(b, a)))
    {
        return Err(Reason::Missing.into());
    }
    Ok(())
}

fn offset_point(p: [f32; 3], offset: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| p[i] + offset[i])
}

fn move_vertices(
    shape: &mut Shape,
    vertices: impl IntoIterator<Item = VertexId>,
    offset: [f32; 3],
) -> Result<(), Refusal> {
    // Each vertex once, however many selected elements share it.
    let set: BTreeSet<VertexId> = vertices.into_iter().collect();
    if set.is_empty() {
        return Err(Reason::Missing.into());
    }
    for v in set {
        let p = shape.vertices.get_mut(&v).ok_or(Reason::Missing)?;
        *p = offset_point(*p, offset);
    }
    Ok(())
}

/// Splits bent faces that cannot be drawn as they are into flat triangles.
fn split_bent(shape: &mut Shape) -> Vec<Notice> {
    let mut notices = Vec::new();
    let ids: Vec<FaceId> = shape.faces.keys().copied().collect();
    for id in ids {
        let face = shape.faces[&id].clone();
        if face.holes.is_empty() && face.outline.len() <= 4 {
            continue;
        }
        let Some(plane) = Plane::of(shape, &face) else {
            continue;
        };
        // A face whose flattened outline already touches itself is left for
        // validation to refuse: splitting it would hide that.
        let loops = polygon::flat_loops(shape, &face, &plane);
        if polygon::is_planar(shape, &face, &plane) || check_loops(&loops).is_err() {
            continue;
        }
        let corners: Vec<VertexId> = face.loops().flatten().copied().collect();
        let mut into = Vec::new();
        for t in polygon::triangulate(&loops) {
            let piece = Face {
                outline: t.map(|i| corners[i]).to_vec(),
                holes: Vec::new(),
                ..face.clone()
            };
            if into.is_empty() {
                shape.faces.insert(id, piece);
                into.push(id);
            } else {
                into.push(shape.add_face(piece));
            }
        }
        if !into.is_empty() {
            notices.push(Notice::Split { face: id, into });
        }
    }
    notices
}

fn extrude_faces(shape: &mut Shape, faces: &[FaceId], offset: [f32; 3]) -> Result<(), Refusal> {
    let selected: BTreeSet<FaceId> = faces.iter().copied().collect();
    let edges: BTreeSet<(VertexId, VertexId)> = selected
        .iter()
        .flat_map(|f| shape.faces[f].edges())
        .collect();
    // The rim of the selected region: edges whose other side is not selected.
    let rim: Vec<(VertexId, VertexId, u16)> = selected
        .iter()
        .flat_map(|f| {
            let face = &shape.faces[f];
            face.edges().map(move |(a, b)| (a, b, face.material))
        })
        .filter(|&(a, b, _)| !edges.contains(&(b, a)))
        .collect();
    let outside: BTreeSet<VertexId> = shape
        .faces
        .iter()
        .filter(|(id, _)| !selected.contains(id))
        .flat_map(|(_, f)| f.loops().flatten().copied())
        .collect();
    // Rim vertices stay behind for the sides and get a moved copy; vertices
    // inside the region just move.
    let mut moved: BTreeMap<VertexId, VertexId> = BTreeMap::new();
    for &(a, b, _) in &rim {
        for v in [a, b] {
            if let std::collections::btree_map::Entry::Vacant(e) = moved.entry(v) {
                let copy = shape.add_vertex(offset_point(shape.vertices[&v], offset));
                e.insert(copy);
            }
        }
    }
    let inner: BTreeSet<VertexId> = edges
        .iter()
        .map(|e| e.0)
        .filter(|v| !moved.contains_key(v) && !outside.contains(v))
        .collect();
    if !inner.is_empty() {
        move_vertices(shape, inner, offset)?;
    }
    for f in &selected {
        for l in shape.faces.get_mut(f).expect("checked").loops_mut() {
            for v in l {
                if let Some(&copy) = moved.get(v) {
                    *v = copy;
                }
            }
        }
    }
    for (a, b, material) in rim {
        shape.add_face(Face::new(vec![a, b, moved[&b], moved[&a]], material));
    }
    shape.prune();
    Ok(())
}

fn extrude_edges(
    shape: &mut Shape,
    edges: &[(VertexId, VertexId)],
    offset: [f32; 3],
) -> Result<(), Refusal> {
    let mut owner: BTreeMap<(VertexId, VertexId), FaceId> = BTreeMap::new();
    for (&id, face) in &shape.faces {
        owner.extend(face.edges().map(|e| (e, id)));
    }
    let mut moved: BTreeMap<VertexId, VertexId> = BTreeMap::new();
    let mut done = BTreeSet::new();
    for &(a, b) in edges {
        if !done.insert((a.min(b), a.max(b))) {
            continue;
        }
        // In the winding of the face that has it.
        let (a, b) = if owner.contains_key(&(a, b)) {
            (a, b)
        } else {
            (b, a)
        };
        let face = owner[&(a, b)];
        if owner.contains_key(&(b, a)) {
            return Err(Reason::EdgeNotOpen.at(face));
        }
        for v in [a, b] {
            if let std::collections::btree_map::Entry::Vacant(e) = moved.entry(v) {
                let copy = shape.add_vertex(offset_point(shape.vertices[&v], offset));
                e.insert(copy);
            }
        }
        let material = shape.faces[&face].material;
        shape.add_face(Face::new(vec![b, a, moved[&a], moved[&b]], material));
    }
    Ok(())
}

fn hollow(shape: &mut Shape, thickness: f32) -> Result<(), Refusal> {
    let t = thickness;
    if !t.is_finite() || (t as f64) <= crate::TOLERANCE {
        return Err(Reason::BadNumber.into());
    }
    if shape.faces.len() != 6 || shape.vertices.len() != 8 || !shape.is_closed() {
        return Err(Reason::NotABox.into());
    }
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in shape.vertices.values() {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let near = |a: f32, b: f32| ((a - b).abs() as f64) <= crate::TOLERANCE;
    let corner = shape
        .vertices
        .values()
        .all(|p| (0..3).all(|i| near(p[i], lo[i]) || near(p[i], hi[i])));
    let quads = shape
        .faces
        .values()
        .all(|f| f.holes.is_empty() && f.outline.len() == 4);
    if !corner || !quads || shape.volume() <= 0.0 {
        return Err(Reason::NotABox.into());
    }
    if [0, 2]
        .iter()
        .any(|&i| ((hi[i] - lo[i] - 2.0 * t) as f64) <= crate::TOLERANCE)
    {
        return Err(Reason::WallTooThick.into());
    }
    let normal = |face: &Face| {
        Plane::of(shape, face)
            .map(|p| p.normal)
            .unwrap_or(DVec3::ZERO)
    };
    let top = shape
        .faces
        .iter()
        .find(|(_, f)| normal(f).y > 0.5)
        .map(|(&id, _)| id)
        .ok_or(Reason::NotABox)?;
    let top_face = shape.faces[&top].clone();
    // The floor goes down: the box's bottom corners move below where it stood.
    let bottom: Vec<VertexId> = shape
        .vertices
        .iter()
        .filter(|(_, p)| near(p[1], lo[1]))
        .map(|(&v, _)| v)
        .collect();
    for v in bottom {
        shape.vertices.get_mut(&v).expect("own id")[1] = lo[1] - t;
    }
    // The room's corners, each paired with the outer top corner above it.
    let rim: Vec<VertexId> = top_face.outline.clone();
    let mut inner_top = Vec::new();
    let mut inner_floor = Vec::new();
    for &v in &rim {
        let p = shape.vertices[&v];
        let inset = |i: usize| {
            if near(p[i], lo[i]) {
                p[i] + t
            } else {
                p[i] - t
            }
        };
        let (x, z) = (inset(0), inset(2));
        inner_top.push(shape.add_vertex([x, hi[1], z]));
        inner_floor.push(shape.add_vertex([x, lo[1], z]));
    }
    // The top becomes the rim of the walls and keeps its id.
    shape.faces.get_mut(&top).expect("own id").holes =
        vec![inner_top.iter().rev().copied().collect()];
    shape.add_face(Face::new(inner_floor.clone(), top_face.material));
    for i in 0..4 {
        let j = (i + 1) % 4;
        shape.add_face(Face::new(
            vec![inner_top[i], inner_top[j], inner_floor[j], inner_floor[i]],
            top_face.material,
        ));
    }
    Ok(())
}
