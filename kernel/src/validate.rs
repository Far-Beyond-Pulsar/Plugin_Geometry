//! What is refused (cannot be built or edited) and what is only warned about.

use std::collections::{BTreeMap, BTreeSet};

use crate::polygon::{self, Plane};
use crate::{FaceId, MAX_FACES, Reason, Refusal, Shape, VertexId};

/// Looks wrong, but is often wanted while laying out a level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// A four-cornered face that is no longer flat. It is drawn along its
    /// shorter diagonal.
    Bent(FaceId),
    /// A closed shape whose faces point inwards.
    InsideOut,
}

impl Shape {
    /// The first thing that makes the shape impossible to build or edit.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.faces.len() > MAX_FACES {
            return Err(Reason::TooManyFaces.into());
        }
        if self.vertices.values().flatten().any(|v| !v.is_finite()) {
            return Err(Reason::BadNumber.into());
        }
        if !self.ids_in_range() {
            return Err(Reason::Missing.into());
        }
        let mut directed: BTreeMap<(VertexId, VertexId), FaceId> = BTreeMap::new();
        for (&id, face) in &self.faces {
            if face
                .loops()
                .flatten()
                .any(|v| !self.vertices.contains_key(v))
            {
                return Err(Reason::Missing.at(id));
            }
            let mut seen = BTreeSet::new();
            for l in face.loops() {
                if l.len() < 3 {
                    return Err(Reason::FlatFace.at(id));
                }
                if l.iter().any(|v| !seen.insert(*v)) {
                    return Err(Reason::SelfTouching.at(id));
                }
            }
            let Some(plane) = Plane::of(self, face) else {
                return Err(Reason::FlatFace.at(id));
            };
            check_loops(&polygon::flat_loops(self, face, &plane)).map_err(|r| r.at(id))?;
            // Two faces may share an edge only running opposite ways, so a
            // direction used twice covers both "three faces" and "wound alike".
            for edge in face.edges() {
                if let Some(other) = directed.insert(edge, id) {
                    return Err(Refusal {
                        reason: Reason::BadEdge,
                        faces: vec![other, id],
                    });
                }
            }
        }
        Ok(())
    }

    /// Whether every edge has a face on both sides.
    pub fn is_closed(&self) -> bool {
        let edges: BTreeSet<_> = self.faces.values().flat_map(|f| f.edges()).collect();
        !edges.is_empty() && edges.iter().all(|&(a, b)| edges.contains(&(b, a)))
    }

    /// Volume enclosed by a closed shape; negative when inside out.
    pub fn volume(&self) -> f64 {
        let mesh = self.collision_mesh();
        mesh.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| {
                    let p = mesh.positions[i as usize];
                    glam::DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64)
                });
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    pub fn warnings(&self) -> Vec<Warning> {
        let mut out = Vec::new();
        for (&id, face) in &self.faces {
            if let Some(plane) = Plane::of(self, face)
                && !polygon::is_planar(self, face, &plane)
            {
                out.push(Warning::Bent(id));
            }
        }
        if self.is_closed() && self.volume() < 0.0 {
            out.push(Warning::InsideOut);
        }
        out
    }
}

/// Outline and holes, flattened: no crossing or touching, holes inside the
/// outline, wound the other way and not inside each other.
pub(crate) fn check_loops(loops: &[Vec<glam::DVec2>]) -> Result<(), Reason> {
    let segments: Vec<(usize, usize, glam::DVec2, glam::DVec2)> = loops
        .iter()
        .enumerate()
        .flat_map(|(l, p)| (0..p.len()).map(move |i| (l, i, p[i], p[(i + 1) % p.len()])))
        .collect();
    for (i, a) in segments.iter().enumerate() {
        // A side shorter than the tolerance is two corners in one place.
        if a.2.distance(a.3) <= crate::TOLERANCE {
            return Err(Reason::SelfTouching);
        }
        for b in &segments[i + 1..] {
            let next = a.0 == b.0 && {
                let n = loops[a.0].len();
                (a.1 + 1) % n == b.1 || (b.1 + 1) % n == a.1
            };
            if next {
                // Neighbours share one corner; they must not fold back.
                let (shared, pa, pb) = if a.3 == b.2 {
                    (a.3, a.2, b.3)
                } else {
                    (a.2, a.3, b.2)
                };
                if polygon::point_segment_distance(pa, shared, pb) <= crate::TOLERANCE
                    || polygon::point_segment_distance(pb, shared, pa) <= crate::TOLERANCE
                {
                    return Err(Reason::SelfTouching);
                }
            } else if polygon::segments_touch(a.2, a.3, b.2, b.3) {
                return Err(Reason::SelfTouching);
            }
        }
    }
    let outline = std::slice::from_ref(&loops[0]);
    for (h, hole) in loops.iter().enumerate().skip(1) {
        if !polygon::inside(outline, hole[0]) || polygon::signed_area(hole) >= 0.0 {
            return Err(Reason::HoleOutside);
        }
        let in_other = loops
            .iter()
            .enumerate()
            .skip(1)
            .any(|(o, other)| o != h && polygon::inside(std::slice::from_ref(other), hole[0]));
        if in_other {
            return Err(Reason::SelfTouching);
        }
    }
    Ok(())
}
