//! From the pointer to the level: the camera's ray, projection to pixels and
//! what of a shape lies under the pointer.

use geometry_kernel::{FaceId, VertexId};
use glam::{DVec2, DVec3, Vec3};
use ui_level_editor::{CameraFrame, ViewportFrame};

use crate::target::Target;

/// The view one pointer event was made in.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
    /// Half the view's height at unit distance.
    half: f64,
    pub size: DVec2,
}

impl View {
    pub fn new(camera: CameraFrame, viewport: ViewportFrame) -> Self {
        let (sy, cy) = (camera.yaw as f64).sin_cos();
        let (sp, cp) = (camera.pitch as f64).sin_cos();
        let forward = DVec3::new(sy * cp, sp, -cy * cp);
        let world_up = if forward.y.abs() > 0.999 {
            DVec3::Z
        } else {
            DVec3::Y
        };
        let right = forward.cross(world_up).normalize();
        Self {
            eye: DVec3::from_array(camera.position),
            forward,
            right,
            up: right.cross(forward),
            half: ((camera.fov as f64).to_radians() * 0.5).tan(),
            size: DVec2::new(
                (viewport.width as f64).max(1.0),
                (viewport.height as f64).max(1.0),
            ),
        }
    }

    /// The direction through a point of the viewport (0 to 1 each way).
    pub fn ray(&self, x: f32, y: f32) -> DVec3 {
        let aspect = self.size.x / self.size.y;
        let right = (x as f64 * 2.0 - 1.0) * self.half * aspect;
        let up = (1.0 - y as f64 * 2.0) * self.half;
        (self.forward + self.right * right + self.up * up).normalize()
    }

    /// Where a world point shows, in pixels; `None` behind the camera.
    pub fn project(&self, point: DVec3) -> Option<DVec2> {
        let d = point - self.eye;
        let depth = d.dot(self.forward);
        if depth < 0.01 {
            return None;
        }
        let aspect = self.size.x / self.size.y;
        let x = d.dot(self.right) / (depth * self.half * aspect);
        let y = d.dot(self.up) / (depth * self.half);
        Some(DVec2::new((x + 1.0) * 0.5, (1.0 - y) * 0.5) * self.size)
    }

    pub fn forward(&self) -> DVec3 {
        self.forward
    }
}

/// Where the ray meets the plane through `point` with `normal`, ahead of it.
pub fn ray_plane(origin: DVec3, direction: DVec3, point: DVec3, normal: DVec3) -> Option<DVec3> {
    let along = direction.dot(normal);
    if along.abs() < 1e-6 {
        return None;
    }
    let t = (point - origin).dot(normal) / along;
    (t > 0.0).then(|| origin + direction * t)
}

/// How far along the line `point + axis * t` the ray comes closest.
pub fn closest_on_line(origin: DVec3, direction: DVec3, point: DVec3, axis: DVec3) -> f64 {
    let w = point - origin;
    let (a, b, c) = (
        axis.dot(axis),
        axis.dot(direction),
        direction.dot(direction),
    );
    let (d, e) = (axis.dot(w), direction.dot(w));
    let denom = a * c - b * b;
    if denom.abs() < 1e-9 {
        return 0.0;
    }
    (b * e - c * d) / denom
}

fn ray_triangle(origin: DVec3, direction: DVec3, corners: [DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (corners[1] - corners[0], corners[2] - corners[0]);
    let p = direction.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = origin - corners[0];
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = direction.dot(q) / det;
    if u < -1e-9 || v < -1e-9 || u + v > 1.0 + 1e-9 {
        return None;
    }
    let t = e2.dot(q) / det;
    (t > 1e-6).then_some(t)
}

/// A face under the pointer.
#[derive(Clone, Copy, Debug)]
pub struct FaceHit {
    pub target: usize,
    pub face: FaceId,
    pub point: DVec3,
    /// World normal.
    pub normal: DVec3,
    pub distance: f64,
}

/// The nearest face of any target along the ray.
pub fn face(targets: &[Target], eye: DVec3, direction: DVec3) -> Option<FaceHit> {
    let mut best: Option<FaceHit> = None;
    for (index, target) in targets.iter().enumerate() {
        for &face in target.shape.faces().keys() {
            for t in target.shape.face_triangles(face) {
                let corners = t.map(|v| target.world_point(target.shape.vertices()[&v]));
                if let Some(distance) = ray_triangle(eye, direction, corners)
                    && best.is_none_or(|b| distance < b.distance)
                    && !target.hidden.contains(&face)
                    && !target.cut_off(target.local_point(eye + direction * distance).y)
                {
                    let normal = (corners[1] - corners[0])
                        .cross(corners[2] - corners[0])
                        .normalize_or_zero();
                    best = Some(FaceHit {
                        target: index,
                        face,
                        point: eye + direction * distance,
                        normal,
                        distance,
                    });
                }
            }
        }
    }
    best
}

/// The corner of a target nearest the pointer within `pixels`; corners behind
/// the shape are skipped unless `through`.
pub fn vertex(
    targets: &[Target],
    view: &View,
    pointer: DVec2,
    pixels: f64,
    through: bool,
) -> Option<(usize, VertexId, DVec3)> {
    let mut best: Option<(f64, usize, VertexId, DVec3)> = None;
    for (index, target) in targets.iter().enumerate() {
        for (&v, &p) in target.shape.vertices() {
            if target.cut_off(p[1] as f64) {
                continue;
            }
            let world = target.world_point(p);
            let Some(screen) = view.project(world) else {
                continue;
            };
            let near = screen.distance(pointer);
            if near <= pixels
                && best.is_none_or(|b| near < b.0)
                && (through || visible(targets, view, world))
            {
                best = Some((near, index, v, world));
            }
        }
    }
    best.map(|(_, t, v, p)| (t, v, p))
}

fn visible(targets: &[Target], view: &View, point: DVec3) -> bool {
    let to = point - view.eye;
    let distance = to.length();
    face(targets, view.eye, to / distance).is_none_or(|hit| hit.distance > distance - 0.01)
}

/// The edge nearest the pointer within `pixels`, with where on it the pointer
/// is (0 at its first corner).
pub fn edge(
    targets: &[Target],
    view: &View,
    pointer: DVec2,
    pixels: f64,
    through: bool,
) -> Option<(usize, (VertexId, VertexId), f64)> {
    let mut best: Option<(f64, usize, (VertexId, VertexId), f64)> = None;
    for (index, target) in targets.iter().enumerate() {
        for f in target.shape.faces().values() {
            for (a, b) in f.edges() {
                let ends = [a, b].map(|v| target.shape.vertices()[&v][1] as f64);
                if target.cut_off(ends[0].min(ends[1])) {
                    continue;
                }
                let (pa, pb) = (
                    target.world_point(target.shape.vertices()[&a]),
                    target.world_point(target.shape.vertices()[&b]),
                );
                let (Some(sa), Some(sb)) = (view.project(pa), view.project(pb)) else {
                    continue;
                };
                let ab = sb - sa;
                let t = ((pointer - sa).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                let near = pointer.distance(sa + ab * t);
                if near <= pixels
                    && best.is_none_or(|x| near < x.0)
                    && (through || visible(targets, view, pa.lerp(pb, t)))
                {
                    best = Some((
                        near,
                        index,
                        (a.min(b), a.max(b)),
                        if a < b { t } else { 1.0 - t },
                    ));
                }
            }
        }
    }
    best.map(|(_, i, e, t)| (i, e, t))
}

/// The local normal of a face, for hatching guides.
pub fn face_normal(target: &Target, face: FaceId) -> Option<Vec3> {
    let t = target.shape.face_triangles(face).into_iter().next()?;
    let [a, b, c] = t.map(|v| Vec3::from_array(target.shape.vertices()[&v]));
    Some((b - a).cross(c - a).normalize_or_zero())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_projects_back_along_its_ray() {
        let camera = CameraFrame {
            position: [1.0, 2.0, 3.0],
            yaw: 0.4,
            pitch: -0.3,
            fov: 60.0,
        };
        let view = View::new(
            camera,
            ViewportFrame {
                width: 800.0,
                height: 600.0,
            },
        );
        let point = view.eye + view.ray(0.3, 0.7) * 7.0;
        let screen = view.project(point).unwrap();
        assert!((screen - DVec2::new(240.0, 420.0)).length() < 1e-3);
    }
}
