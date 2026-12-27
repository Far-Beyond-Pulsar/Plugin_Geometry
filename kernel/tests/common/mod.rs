#![allow(dead_code)]
use geometry_kernel::*;

pub fn block(a: [f32; 3], b: [f32; 3]) -> Shape {
    Shape::block(a, b).unwrap()
}

pub fn run(shape: &Shape, op: Operation) -> Shape {
    apply(shape, &op).unwrap().shape
}

/// Block faces in the order `Shape::block` makes them.
pub const BOTTOM: FaceId = FaceId(0);
pub const TOP: FaceId = FaceId(1);
pub const LEFT: FaceId = FaceId(2);
pub const RIGHT: FaceId = FaceId(3);
pub const BACK: FaceId = FaceId(4);
pub const FRONT: FaceId = FaceId(5);

/// A rectangle on a wall facing +Z at depth `z`.
pub fn facing_z(x0: f32, x1: f32, y0: f32, y1: f32, z: f32) -> Opening {
    Opening {
        corner: [x0, y0, z],
        across: [x1 - x0, 0.0, 0.0],
        up: [0.0, y1 - y0, 0.0],
        depth: 1.0,
    }
}

/// Sound in every way a result must be: valid, closed, triangles that cover
/// each face exactly, and a collision mesh with no open edge or crack.
pub fn assert_solid(shape: &Shape) {
    shape.validate().unwrap();
    assert!(shape.is_closed(), "not closed");
    let mesh = shape.collision_mesh();
    let mut edges = std::collections::HashMap::new();
    for t in &mesh.triangles {
        for i in 0..3 {
            *edges.entry((t[i], t[(i + 1) % 3])).or_insert(0) += 1;
        }
    }
    for (&(a, b), &n) in &edges {
        assert_eq!(n, 1, "edge used twice");
        assert_eq!(edges.get(&(b, a)), Some(&1), "open edge {a} {b}");
    }
    // No corner lies in the middle of another triangle's side.
    let p = |i: u32| glam::Vec3::from_array(mesh.positions[i as usize]);
    for &(a, b) in edges.keys() {
        for v in 0..mesh.positions.len() as u32 {
            if v == a || v == b {
                continue;
            }
            let (s, e, q) = (p(a), p(b), p(v));
            let t = (q - s).dot(e - s) / (e - s).length_squared();
            assert!(
                !(t > 1e-4 && t < 1.0 - 1e-4 && q.distance(s.lerp(e, t)) < 1e-4),
                "corner {v} lies on edge {a}-{b}"
            );
        }
    }
}

pub fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3, "{a} != {b}");
}
