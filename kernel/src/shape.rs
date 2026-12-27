use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// The most faces one shape may have.
pub const MAX_FACES: usize = 2000;

/// Stays the same for the life of the vertex, and is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VertexId(pub u32);

/// Stays the same for the life of the face, and is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FaceId(pub u32);

/// How a texture lies on a face.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Alignment {
    pub u_axis: [f32; 3],
    pub v_axis: [f32; 3],
    /// Metres per repeat of the texture.
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Face {
    /// Counter-clockwise seen from the front.
    #[serde(rename = "o")]
    pub outline: Vec<VertexId>,
    /// Clockwise seen from the front.
    #[serde(rename = "h", default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<VertexId>>,
    /// Material slot.
    #[serde(rename = "m", default, skip_serializing_if = "is_zero")]
    pub material: u16,
    /// `None` lays the texture in metres along the face's own directions.
    #[serde(rename = "a", default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// Set while the alignment is the one a hotspot sheet gave; a change made
    /// by hand clears it.
    #[serde(rename = "f", default, skip_serializing_if = "Option::is_none")]
    pub fitted: Option<Fitted>,
}

/// What a hotspot sheet laid on a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fitted {
    /// The sheet's rectangles as they were then ([`crate::Atlas::stamp`]).
    #[serde(rename = "s")]
    pub sheet: u64,
    #[serde(rename = "d", default)]
    pub seed: u32,
    /// Lay it again when the face changes size.
    #[serde(rename = "k", default)]
    pub keep: bool,
}

fn is_zero(value: &u16) -> bool {
    *value == 0
}

impl Face {
    pub fn new(outline: Vec<VertexId>, material: u16) -> Self {
        Face {
            outline,
            holes: Vec::new(),
            material,
            alignment: None,
            fitted: None,
        }
    }

    pub fn loops(&self) -> impl Iterator<Item = &Vec<VertexId>> {
        std::iter::once(&self.outline).chain(&self.holes)
    }

    pub(crate) fn loops_mut(&mut self) -> impl Iterator<Item = &mut Vec<VertexId>> {
        std::iter::once(&mut self.outline).chain(&mut self.holes)
    }

    /// Every side of the face, in its winding.
    pub fn edges(&self) -> impl Iterator<Item = (VertexId, VertexId)> + '_ {
        self.loops()
            .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
    }
}

/// A solid (or open) shape.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    next_vertex: u32,
    next_face: u32,
    pub(crate) vertices: BTreeMap<VertexId, [f32; 3]>,
    pub(crate) faces: BTreeMap<FaceId, Face>,
    /// Edges marked hard (`true`) or soft, lower id first. Others follow the
    /// smoothing angle of whoever builds the mesh.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) edge_flags: Vec<(VertexId, VertexId, bool)>,
}

impl Shape {
    pub fn new() -> Self {
        Self::default()
    }

    /// A box between two opposite corners. Faces in order: bottom, top, -X,
    /// +X, -Z, +Z.
    pub fn block(a: [f32; 3], b: [f32; 3]) -> Result<Shape, crate::Refusal> {
        let finite = a.iter().chain(&b).all(|v| v.is_finite());
        if !finite || (0..3).any(|i| ((a[i] - b[i]).abs() as f64) <= crate::TOLERANCE) {
            return Err(crate::Reason::BadNumber.into());
        }
        let lo: [f32; 3] = std::array::from_fn(|i| a[i].min(b[i]));
        let hi: [f32; 3] = std::array::from_fn(|i| a[i].max(b[i]));
        let mut shape = Shape::new();
        // Bit 0 is X, bit 1 is Y, bit 2 is Z.
        let v: Vec<VertexId> = (0..8)
            .map(|c| {
                shape.add_vertex(std::array::from_fn(|i| {
                    if c & (1 << i) != 0 { hi[i] } else { lo[i] }
                }))
            })
            .collect();
        for quad in [
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ] {
            shape.add_face(Face::new(quad.iter().map(|&i| v[i]).collect(), 0));
        }
        Ok(shape)
    }

    pub fn vertices(&self) -> &BTreeMap<VertexId, [f32; 3]> {
        &self.vertices
    }

    pub fn faces(&self) -> &BTreeMap<FaceId, Face> {
        &self.faces
    }

    pub fn position(&self, v: VertexId) -> Option<DVec3> {
        self.vertices
            .get(&v)
            .map(|p| DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64))
    }

    /// Callers have checked that the vertex exists.
    pub(crate) fn at(&self, v: VertexId) -> DVec3 {
        self.position(v).expect("vertex of a validated shape")
    }

    pub(crate) fn add_vertex(&mut self, p: [f32; 3]) -> VertexId {
        let id = VertexId(self.next_vertex);
        self.next_vertex += 1;
        self.vertices.insert(id, p);
        id
    }

    pub(crate) fn add_point(&mut self, p: DVec3) -> VertexId {
        self.add_vertex([p.x as f32, p.y as f32, p.z as f32])
    }

    pub(crate) fn add_face(&mut self, face: Face) -> FaceId {
        let id = FaceId(self.next_face);
        self.next_face += 1;
        self.faces.insert(id, face);
        id
    }

    /// Ids handed out must stay above every id in use, or a later edit would
    /// reuse one. A hand-made or damaged saved value could break that.
    pub(crate) fn ids_in_range(&self) -> bool {
        self.vertices.keys().all(|v| v.0 < self.next_vertex)
            && self.faces.keys().all(|f| f.0 < self.next_face)
    }

    /// Drops vertices and edge marks that no face uses.
    pub(crate) fn prune(&mut self) {
        let used: BTreeSet<VertexId> = self
            .faces
            .values()
            .flat_map(|f| f.loops().flatten().copied())
            .collect();
        self.vertices.retain(|v, _| used.contains(v));
        let edges: BTreeSet<(VertexId, VertexId)> = self
            .faces
            .values()
            .flat_map(|f| f.edges().map(|(a, b)| (a.min(b), a.max(b))))
            .collect();
        self.edge_flags.retain(|&(a, b, _)| edges.contains(&(a, b)));
    }

    pub fn edge_flag(&self, a: VertexId, b: VertexId) -> Option<bool> {
        let key = (a.min(b), a.max(b));
        self.edge_flags
            .iter()
            .find(|e| (e.0, e.1) == key)
            .map(|e| e.2)
    }

    pub(crate) fn set_edge_flag(&mut self, a: VertexId, b: VertexId, hard: Option<bool>) {
        let key = (a.min(b), a.max(b));
        self.edge_flags.retain(|e| (e.0, e.1) != key);
        if let Some(hard) = hard {
            self.edge_flags.push((key.0, key.1, hard));
            self.edge_flags.sort();
        }
    }

    pub fn set_alignment(&mut self, face: FaceId, alignment: Option<Alignment>) -> bool {
        self.faces
            .get_mut(&face)
            .map(|f| {
                f.alignment = alignment;
                f.fitted = None;
            })
            .is_some()
    }

    pub fn set_fitted(&mut self, face: FaceId, fitted: Option<Fitted>) -> bool {
        self.faces
            .get_mut(&face)
            .map(|f| f.fitted = fitted)
            .is_some()
    }

    /// The faces kept fitted that are new or whose corners moved since `old`.
    pub fn resized_fitted_faces(&self, old: &Shape) -> Vec<FaceId> {
        let corners = |shape: &Shape, face: &Face| -> Vec<[f32; 3]> {
            face.loops()
                .flatten()
                .filter_map(|v| shape.vertices.get(v).copied())
                .collect()
        };
        self.faces
            .iter()
            .filter(|(_, face)| face.fitted.is_some_and(|f| f.keep))
            .filter(|(id, face)| {
                old.faces
                    .get(id)
                    .is_none_or(|before| corners(old, before) != corners(self, face))
            })
            .map(|(&id, _)| id)
            .collect()
    }
}

impl Shape {
    /// The shape moved by a column-major matrix into another object's space,
    /// its material slots renumbered by `slots`.
    pub fn placed(&self, matrix: [[f64; 4]; 4], slots: &[u16]) -> Shape {
        let matrix = glam::DMat4::from_cols_array_2d(&matrix);
        let mut out = self.clone();
        for p in out.vertices.values_mut() {
            let q = matrix.transform_point3(DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64));
            *p = [q.x as f32, q.y as f32, q.z as f32];
        }
        let mirrored = matrix.determinant() < 0.0;
        for face in out.faces.values_mut() {
            face.material = slots
                .get(face.material as usize)
                .copied()
                .unwrap_or(face.material);
            // A texture alignment was written for the old space.
            face.alignment = None;
            face.fitted = face.fitted.filter(|f| f.keep);
            if mirrored {
                for l in face.loops_mut() {
                    l.reverse();
                }
            }
        }
        out
    }

    /// Adds every corner and face of `other`, with new ids.
    pub fn join(&mut self, other: &Shape) {
        let ids: BTreeMap<VertexId, VertexId> = other
            .vertices
            .iter()
            .map(|(&v, &p)| (v, self.add_vertex(p)))
            .collect();
        for face in other.faces.values() {
            let mut face = face.clone();
            for l in face.loops_mut() {
                for v in l {
                    *v = ids[v];
                }
            }
            self.add_face(face);
        }
        for &(a, b, hard) in &other.edge_flags {
            self.set_edge_flag(ids[&a], ids[&b], Some(hard));
        }
    }

    /// This shape without `faces`, and a shape of just those faces.
    pub fn detach(&self, faces: &[FaceId]) -> (Shape, Shape) {
        let taken: BTreeSet<FaceId> = faces.iter().copied().collect();
        let mut rest = self.clone();
        rest.faces.retain(|id, _| !taken.contains(id));
        rest.prune();
        let mut out = self.clone();
        out.faces.retain(|id, _| taken.contains(id));
        out.prune();
        (rest, out)
    }
}
