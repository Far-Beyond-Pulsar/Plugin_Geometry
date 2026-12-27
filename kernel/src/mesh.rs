//! Triangles for drawing and for collision, each knowing its face.

use std::collections::BTreeMap;

use glam::DVec3;

use crate::polygon::{self, Plane};
use crate::{Face, FaceId, Shape, VertexId};

/// The run of indices that draws with one material slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub material: u16,
    pub first_index: u32,
    pub index_count: u32,
}

/// Flat shaded: corners are not shared between faces. Smoothing edges by angle
/// or edge mark is left to the component that builds the engine mesh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// The face of each triangle, for picking and highlighting.
    pub triangle_faces: Vec<FaceId>,
    pub sections: Vec<Section>,
}

/// Corners are shared between faces, so a physics engine can tell that two
/// triangles are neighbours and not catch a character on the seam.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CollisionMesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub triangle_faces: Vec<FaceId>,
}

impl Shape {
    /// Triangles of one face as vertex ids, wound like the face.
    pub fn face_triangles(&self, id: FaceId) -> Vec<[VertexId; 3]> {
        self.faces
            .get(&id)
            .map(|f| triangles(self, f))
            .unwrap_or_default()
    }

    pub fn render_mesh(&self) -> RenderMesh {
        let mut mesh = RenderMesh::default();
        let mut order: Vec<(u16, FaceId)> =
            self.faces.iter().map(|(&id, f)| (f.material, id)).collect();
        order.sort();
        for (material, id) in order {
            let face = &self.faces[&id];
            let Some(plane) = Plane::of(self, face) else {
                continue;
            };
            let first_index = mesh.indices.len() as u32;
            // A bent face gets one normal per triangle, a flat one shares.
            let flat = polygon::is_planar(self, face, &plane);
            let mut shared: BTreeMap<VertexId, u32> = BTreeMap::new();
            for triangle in triangles(self, face) {
                let [a, b, c] = triangle.map(|v| self.at(v));
                let normal = if flat {
                    plane.normal
                } else {
                    (b - a).cross(c - a).normalize_or(plane.normal)
                };
                for v in triangle {
                    let known = if flat { shared.get(&v).copied() } else { None };
                    let index = known.unwrap_or_else(|| {
                        let index = mesh.positions.len() as u32;
                        mesh.positions.push(self.vertices[&v]);
                        mesh.normals.push(single(normal));
                        mesh.uvs.push(uv(face, &plane, self.at(v)));
                        shared.insert(v, index);
                        index
                    });
                    mesh.indices.push(index);
                }
                mesh.triangle_faces.push(id);
            }
            let index_count = mesh.indices.len() as u32 - first_index;
            match mesh.sections.last_mut() {
                Some(s) if s.material == material => s.index_count += index_count,
                _ => mesh.sections.push(Section {
                    material,
                    first_index,
                    index_count,
                }),
            }
        }
        mesh
    }

    pub fn collision_mesh(&self) -> CollisionMesh {
        let mut mesh = CollisionMesh::default();
        let index: BTreeMap<VertexId, u32> = self
            .vertices
            .keys()
            .enumerate()
            .map(|(i, &v)| (v, i as u32))
            .collect();
        mesh.positions = self.vertices.values().copied().collect();
        for (&id, face) in &self.faces {
            for t in triangles(self, face) {
                mesh.triangles.push(t.map(|v| index[&v]));
                mesh.triangle_faces.push(id);
            }
        }
        mesh
    }
}

fn single(v: DVec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

fn uv(face: &Face, plane: &Plane, p: DVec3) -> [f32; 2] {
    let wide = |a: [f32; 3]| DVec3::new(a[0] as f64, a[1] as f64, a[2] as f64);
    let (u, v, scale, offset) = match face.alignment {
        Some(a) => (wide(a.u_axis), wide(a.v_axis), a.scale, a.offset),
        None => {
            let (u, v) = crate::surface::world_axes(plane.normal);
            (u, v, [1.0, 1.0], [0.0, 0.0])
        }
    };
    let divide = |value: f64, scale: f32| {
        if scale != 0.0 {
            value / scale as f64
        } else {
            value
        }
    };
    [
        (divide(p.dot(u), scale[0]) + offset[0] as f64) as f32,
        (divide(p.dot(v), scale[1]) + offset[1] as f64) as f32,
    ]
}

fn triangles(shape: &Shape, face: &Face) -> Vec<[VertexId; 3]> {
    let Some(plane) = Plane::of(shape, face) else {
        return Vec::new();
    };
    // A bent face of four corners splits along its shorter diagonal.
    if face.holes.is_empty() && face.outline.len() == 4 && !polygon::is_planar(shape, face, &plane)
    {
        let [a, b, c, d] = [
            face.outline[0],
            face.outline[1],
            face.outline[2],
            face.outline[3],
        ];
        return if shape.at(a).distance(shape.at(c)) <= shape.at(b).distance(shape.at(d)) {
            vec![[a, b, c], [a, c, d]]
        } else {
            vec![[b, c, d], [b, d, a]]
        };
    }
    let ids: Vec<VertexId> = face.loops().flatten().copied().collect();
    polygon::triangulate(&polygon::flat_loops(shape, face, &plane))
        .into_iter()
        .map(|t| t.map(|i| ids[i]))
        .collect()
}
