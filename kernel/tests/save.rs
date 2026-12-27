mod common;
use common::*;
use geometry_kernel::*;

#[test]
fn round_trip_is_exact() {
    let mut shape = run(
        &block([-0.1, 0.3, 1.0 / 3.0], [4.7, 3.3, 5.0]),
        Operation::Hollow { thickness: 0.2 },
    );
    shape = run(
        &shape,
        Operation::SetMaterial {
            faces: vec![TOP],
            material: 7,
        },
    );
    let edge = shape.faces()[&TOP].edges().next().unwrap();
    shape = run(
        &shape,
        Operation::SetEdges {
            edges: vec![edge],
            hard: Some(false),
        },
    );
    assert!(shape.set_alignment(
        TOP,
        Some(Alignment {
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 0.0, 1.0],
            scale: [2.0, 0.5],
            offset: [0.1, 0.7]
        })
    ));
    let text = shape.save().unwrap();
    assert!(text.starts_with("geometry:1:"));
    let loaded = Shape::load(&text).unwrap();
    assert_eq!(loaded, shape);
    assert_eq!(loaded.save().unwrap(), text);
}

#[test]
fn bad_values_are_refused() {
    let text = block([0.0; 3], [1.0; 3]).save().unwrap();
    assert_eq!(Shape::load("brick"), Err(LoadError::NotAShape));
    assert_eq!(
        Shape::load(&text.replace(":1:", ":2:")),
        Err(LoadError::Newer(2))
    );
    assert_eq!(
        Shape::load(&text[..text.len() - 8]),
        Err(LoadError::Damaged)
    );
    assert_eq!(Shape::load("geometry:1:!!!!"), Err(LoadError::Damaged));
}

/// A wall panel of `n` x `m` faces with random heights of corners.
fn grid(n: u32, m: u32) -> Shape {
    let mut seed = 7u64;
    let mut jitter = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 40) as f32 / 16_777_216.0) * 0.3
    };
    let mut vertices = serde_json::Map::new();
    for y in 0..=m {
        for x in 0..=n {
            let id = y * (n + 1) + x;
            vertices.insert(
                id.to_string(),
                serde_json::json!([x as f32 + jitter(), y as f32 + jitter(), 0.0]),
            );
        }
    }
    let mut faces = serde_json::Map::new();
    for y in 0..m {
        for x in 0..n {
            let a = y * (n + 1) + x;
            faces.insert(
                (y * n + x).to_string(),
                serde_json::json!({ "o": [a, a + 1, a + n + 2, a + n + 1], "m": x % 4 }),
            );
        }
    }
    let value = serde_json::json!({
        "next_vertex": (n + 1) * (m + 1), "next_face": n * m,
        "vertices": vertices, "faces": faces,
    });
    serde_json::from_value(value).unwrap()
}

#[test]
fn the_saved_size_of_a_large_shape() {
    // The limit's worst plain case: 2000 faces, no two corners alike.
    let shape = grid(50, 40);
    assert_eq!(shape.faces().len(), MAX_FACES);
    shape.validate().unwrap();
    let start = std::time::Instant::now();
    let text = shape.save().unwrap();
    let saved = start.elapsed();
    let plain = serde_json::to_vec(&shape).unwrap().len();
    let start = std::time::Instant::now();
    assert_eq!(Shape::load(&text).unwrap(), shape);
    let loaded = start.elapsed();
    let start = std::time::Instant::now();
    assert_eq!(shape.collision_mesh().triangles.len(), 4000);
    let meshed = start.elapsed();
    let start = std::time::Instant::now();
    apply(
        &shape,
        &Operation::SetMaterial {
            faces: vec![FaceId(0)],
            material: 1,
        },
    )
    .unwrap();
    let edited = start.elapsed();
    println!(
        "2000 faces: {plain} bytes plain, {} saved; save {saved:?}, load {loaded:?}, mesh {meshed:?}, edit {edited:?}",
        text.len()
    );
    assert!(text.len() < MAX_SAVED_BYTES / 2);

    // Every face textured by hand as well.
    let mut aligned = shape.clone();
    for i in 0..MAX_FACES as u32 {
        let s = 1.0 + i as f32 * 0.001;
        aligned.set_alignment(
            FaceId(i),
            Some(Alignment {
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, -1.0, 0.0],
                scale: [s, s],
                offset: [s, s],
            }),
        );
    }
    println!(
        "with alignment on every face: {} saved",
        aligned.save().unwrap().len()
    );
}

#[test]
fn one_face_too_many_is_refused() {
    let shape = grid(50, 40);
    let edge = shape.faces()[&FaceId(0)].edges().next().unwrap();
    let refusal = apply(
        &shape,
        &Operation::ExtrudeEdges {
            edges: vec![edge],
            offset: [0.0, -1.0, 0.0],
        },
    )
    .unwrap_err();
    assert_eq!(refusal.reason, Reason::TooManyFaces);
}

/// A door in a wall, as version 1 saved it. Never regenerate this value: every
/// later version has to keep loading it.
const VERSION_1: &str = "geometry:1:eJxV0FtqwzAQBdC96Ps2zOjlx1ZKKCWo0J8W2hACxnvPjCzZ4w8ZfObqytbifsrz/vEof/fydDNnbPD1eSvySnA6+r6Vfzcvjtz8TheCrje6+CscC8Uz+ZYKB4WWMhRNlyyRZKo2yaZpk8EUbTKK8GnXJOJPwtTIH8RtnyFvqvrvBVPWLZq2bsnUVVvh9BL7vS3uVxIjIghcp9zRI2NAUPPdSIIZNRe6MYLkklo8cl6UwfKI4NS6U59HjGAZEyYk2Z11mvdG3ZowKQ4dJ01rWf2icc9SLZITovq0O+sRXibXdV1fILqGcA==";

#[test]
fn a_shape_saved_by_version_1_still_loads() {
    let shape = Shape::load(VERSION_1).unwrap();
    assert_solid(&shape);
    assert_eq!(shape.faces().len(), 10);
    near(shape.volume(), (4.0 * 3.0 - 2.0) * 0.2);
}
