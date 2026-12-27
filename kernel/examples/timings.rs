//! How long the kernel's share of picking, the guides, a drag and its release
//! takes against the face count. Run in release:
//! `cargo run --release -p geometry_kernel --example timings`.
//!
//! It times the geometry only: no viewport, no scene and no physics cooking.

use std::hint::black_box;
use std::time::Instant;

use geometry_kernel::{Operation, Primitive, Shape, apply};
use glam::{DMat4, DVec3};

/// A row of separate blocks with at least `faces` faces.
fn blocks(faces: usize) -> Shape {
    let block = Primitive::Block {
        size: [1.0, 1.0, 1.0],
    }
    .build()
    .expect("a block");
    let mut shape = block.clone();
    let mut x = 0;
    while shape.faces().len() + block.faces().len() <= faces {
        x += 1;
        let moved = DMat4::from_translation(DVec3::new(2.0 * x as f64, 0.0, 0.0));
        shape.join(&block.placed(moved.to_cols_array_2d(), &[0]));
    }
    shape
}

/// The mean of twenty runs, in milliseconds.
fn time<T>(run: impl Fn() -> T) -> f64 {
    let start = Instant::now();
    for _ in 0..20 {
        black_box(run());
    }
    start.elapsed().as_secs_f64() * 1000.0 / 20.0
}

/// What picking does with each face: its triangles, then a test of each.
fn pick(shape: &Shape) -> usize {
    let mut hits = 0;
    for &face in shape.faces().keys() {
        for t in shape.face_triangles(face) {
            let [a, b, c] = t.map(|v| glam::Vec3::from_array(shape.vertices()[&v]));
            hits += usize::from((b - a).cross(c - a).y > 0.0);
        }
    }
    hits
}

fn main() {
    println!("faces | pick/guides ms | drag frame ms | release ms | load ms");
    for wanted in [6, 100, 500, 1000, 2000] {
        let shape = blocks(wanted);
        let face = *shape.faces().keys().next().expect("a face");
        let op = Operation::MoveVertices {
            vertices: shape.faces()[&face].outline.clone(),
            offset: [0.0, 0.01, 0.0],
        };
        let saved = shape.save().expect("saves");
        let picking = time(|| pick(&shape));
        let drag = time(|| apply(&shape, &op).expect("moves").shape.render_mesh());
        let release = time(|| {
            let next = apply(&shape, &op).expect("moves").shape;
            (next.save(), next.render_mesh(), next.collision_mesh())
        });
        let load = time(|| Shape::load(&saved).expect("loads"));
        println!(
            "{:5} | {picking:14.3} | {drag:13.3} | {release:10.3} | {load:7.3}",
            shape.faces().len()
        );
    }
}
