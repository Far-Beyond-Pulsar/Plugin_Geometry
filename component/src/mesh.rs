//! The engine mesh of a shape: smoothed normals, tangents, material sizes and
//! the content identity identical shapes share.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use geometry_api::MaterialEntry;
use geometry_kernel::{FaceId, Shape, VertexId};
use glam::{Vec2, Vec3};

/// The mesh data of a shape, in the object's space.
#[derive(Debug, Default, Clone)]
pub struct BuiltMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// `(material slot, first index, index count)`.
    pub sections: Vec<(u16, u32, u32)>,
    pub triangle_faces: Vec<FaceId>,
    /// Bounding sphere: centre and radius.
    pub bounds: [f32; 4],
    /// Equal for equal meshes, never zero.
    pub content: u128,
}

pub fn build_mesh(shape: &Shape, materials: &[MaterialEntry], smoothing_angle: f32) -> BuiltMesh {
    let flat = shape.render_mesh();
    let mut mesh = BuiltMesh {
        positions: flat.positions,
        normals: flat.normals,
        uvs: flat.uvs,
        indices: flat.indices,
        triangle_faces: flat.triangle_faces,
        sections: flat
            .sections
            .iter()
            .map(|s| (s.material, s.first_index, s.index_count))
            .collect(),
        ..BuiltMesh::default()
    };
    // The kernel's texture coordinates are in metres; a slot's size says how
    // large one repeat is.
    for &(slot, first, count) in &mesh.sections {
        let size = materials.get(slot as usize).map_or([1.0, 1.0], |m| m.size);
        let mut done = std::collections::HashSet::new();
        for &i in &mesh.indices[first as usize..(first + count) as usize] {
            if done.insert(i) {
                let uv = &mut mesh.uvs[i as usize];
                uv[0] /= size[0].max(0.001);
                uv[1] /= size[1].max(0.001);
            }
        }
    }
    smooth_normals(shape, &mut mesh, smoothing_angle);
    mesh.tangents = tangents(&mesh);
    mesh.bounds = bounds(&mesh.positions);
    mesh.content = content_id(&mesh, materials);
    mesh
}

/// `mesh` without the triangles of `hidden`, as the cut-away view draws it.
/// Its identity differs, so the whole mesh's buffers are not taken for it.
pub fn without_faces(
    mesh: &BuiltMesh,
    materials: &[MaterialEntry],
    hidden: &std::collections::BTreeSet<FaceId>,
) -> BuiltMesh {
    let mut out = BuiltMesh {
        indices: Vec::new(),
        sections: Vec::new(),
        triangle_faces: Vec::new(),
        ..mesh.clone()
    };
    for &(slot, first, count) in &mesh.sections {
        let start = out.indices.len() as u32;
        for t in (first / 3)..(first + count) / 3 {
            let face = mesh.triangle_faces[t as usize];
            if !hidden.contains(&face) {
                out.triangle_faces.push(face);
                let at = t as usize * 3;
                out.indices.extend_from_slice(&mesh.indices[at..at + 3]);
            }
        }
        let kept = out.indices.len() as u32 - start;
        if kept > 0 {
            out.sections.push((slot, start, kept));
        }
    }
    out.content = content_id(&out, materials);
    out
}

/// Averages normals across edges that are soft: marked so, or bent by less
/// than the smoothing angle and not marked hard.
fn smooth_normals(shape: &Shape, mesh: &mut BuiltMesh, angle: f32) {
    let limit = angle.clamp(0.0, 180.0).to_radians().cos();
    let face_normal: BTreeMap<FaceId, Vec3> = mesh
        .triangle_faces
        .iter()
        .enumerate()
        .map(|(t, &face)| {
            let [a, b, c] = [0, 1, 2]
                .map(|i| Vec3::from_array(mesh.positions[mesh.indices[t * 3 + i] as usize]));
            (face, (b - a).cross(c - a).normalize_or_zero())
        })
        .collect();
    let mut at_corner: BTreeMap<VertexId, Vec<FaceId>> = BTreeMap::new();
    let mut owners: BTreeMap<(VertexId, VertexId), FaceId> = BTreeMap::new();
    for (&id, face) in shape.faces() {
        for &v in face.loops().flatten() {
            at_corner.entry(v).or_default().push(id);
        }
        for edge in face.edges() {
            owners.insert(edge, id);
        }
    }
    // For each corner, the faces that share a smooth fan get one normal.
    let mut smoothed: HashMap<(FaceId, [u32; 3]), Vec3> = HashMap::new();
    for (&v, faces) in &at_corner {
        let Some(&p) = shape.vertices().get(&v) else {
            continue;
        };
        let mut group: BTreeMap<FaceId, usize> =
            faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
        for (&(a, b), &f) in &owners {
            if a != v && b != v {
                continue;
            }
            let Some(&g) = owners.get(&(b, a)) else {
                continue;
            };
            let soft = shape.edge_flag(a, b).map_or_else(
                || {
                    face_normal
                        .get(&f)
                        .zip(face_normal.get(&g))
                        .is_some_and(|(n, m)| n.dot(*m) >= limit - 1e-6 && limit < 1.0)
                },
                |hard| !hard,
            );
            if soft {
                let (from, to) = (group.get(&f).copied(), group.get(&g).copied());
                if let (Some(from), Some(to)) = (from, to) {
                    for value in group.values_mut() {
                        if *value == from {
                            *value = to;
                        }
                    }
                }
            }
        }
        let mut sums: BTreeMap<usize, Vec3> = BTreeMap::new();
        for (f, g) in &group {
            *sums.entry(*g).or_default() += face_normal.get(f).copied().unwrap_or_default();
        }
        for (f, g) in &group {
            if let Some(sum) = sums
                .get(g)
                .filter(|_| group.values().filter(|x| *x == g).count() > 1)
            {
                smoothed.insert((*f, p.map(f32::to_bits)), sum.normalize_or_zero());
            }
        }
    }
    for (t, face) in mesh.triangle_faces.iter().enumerate() {
        for i in 0..3 {
            let index = mesh.indices[t * 3 + i] as usize;
            let key = (*face, mesh.positions[index].map(f32::to_bits));
            if let Some(n) = smoothed.get(&key) {
                mesh.normals[index] = n.to_array();
            }
        }
    }
}

fn tangents(mesh: &BuiltMesh) -> Vec<[f32; 4]> {
    let mut sum = vec![(Vec3::ZERO, Vec3::ZERO); mesh.positions.len()];
    for t in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|i| t[i] as usize);
        let p = [a, b, c].map(|i| Vec3::from_array(mesh.positions[i]));
        let uv = [a, b, c].map(|i| Vec2::from_array(mesh.uvs[i]));
        let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
        let (d1, d2) = (uv[1] - uv[0], uv[2] - uv[0]);
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() < 1e-12 {
            continue;
        }
        let u = (e1 * d2.y - e2 * d1.y) / det;
        let v = (e2 * d1.x - e1 * d2.x) / det;
        for i in [a, b, c] {
            sum[i].0 += u;
            sum[i].1 += v;
        }
    }
    sum.iter()
        .zip(&mesh.normals)
        .map(|(&(u, v), n)| {
            let n = Vec3::from_array(*n);
            let t = (u - n * n.dot(u)).normalize_or(n.any_orthonormal_vector());
            let sign = if n.cross(t).dot(v) < 0.0 { -1.0 } else { 1.0 };
            [t.x, t.y, t.z, sign]
        })
        .collect()
}

fn bounds(positions: &[[f32; 3]]) -> [f32; 4] {
    let mut lo = Vec3::MAX;
    let mut hi = Vec3::MIN;
    for p in positions {
        lo = lo.min(Vec3::from_array(*p));
        hi = hi.max(Vec3::from_array(*p));
    }
    if positions.is_empty() {
        return [0.0; 4];
    }
    let c = (lo + hi) * 0.5;
    [c.x, c.y, c.z, (hi - lo).length() * 0.5]
}

fn content_id(mesh: &BuiltMesh, materials: &[MaterialEntry]) -> u128 {
    let half = |seed: u64| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut h);
        mesh.indices.hash(&mut h);
        for v in mesh.positions.iter().chain(&mesh.normals) {
            v.map(f32::to_bits).hash(&mut h);
        }
        for v in &mesh.uvs {
            v.map(f32::to_bits).hash(&mut h);
        }
        mesh.sections.hash(&mut h);
        for m in materials {
            m.material.hash(&mut h);
        }
        h.finish()
    };
    let id = (half(1) as u128) << 64 | half(2) as u128;
    id.max(1)
}
