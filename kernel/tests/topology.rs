use geometry_kernel::{
    Atlas, FaceId, Hotspot, Operation, Primitive, Reason, Repeat, Shape, VertexId, apply,
    edge_loop, edge_ring, extrude_profile, flat_group, sweep,
};

fn block() -> Shape {
    Shape::block([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]).unwrap()
}

fn run(shape: &Shape, op: Operation) -> Shape {
    let next = apply(shape, &op)
        .unwrap_or_else(|e| panic!("{op:?}: {e}"))
        .shape;
    next.validate().unwrap();
    next
}

/// Faces of the block in order: bottom, top, -X, +X, -Z, +Z.
fn face(shape: &Shape, n: usize) -> FaceId {
    *shape.faces().keys().nth(n).unwrap()
}

fn edges_of(shape: &Shape, f: FaceId) -> Vec<(VertexId, VertexId)> {
    shape.faces()[&f].edges().collect()
}

fn closed(shape: &Shape, volume: f64) {
    assert!(shape.is_closed(), "open: {shape:?}");
    assert!(
        (shape.volume() - volume).abs() < 1e-3,
        "volume {} != {volume}",
        shape.volume()
    );
}

#[test]
fn primitives_are_closed_solids() {
    let block = Primitive::Block {
        size: [2.0, 3.0, 4.0],
    }
    .build()
    .unwrap();
    closed(&block, 24.0);
    let stairs = Primitive::Stairs {
        width: 1.0,
        height: 1.0,
        depth: 1.0,
        steps: 4,
    }
    .build()
    .unwrap();
    closed(&stairs, 0.625);
    let ramp = Primitive::Ramp {
        width: 1.0,
        height: 1.0,
        depth: 2.0,
    }
    .build()
    .unwrap();
    closed(&ramp, 1.0);
    let cylinder = Primitive::Cylinder {
        radius: 1.0,
        height: 1.0,
        sides: 16,
    }
    .build()
    .unwrap();
    assert!(cylinder.is_closed() && cylinder.volume() > 3.0);
    let arch = Primitive::Arch {
        width: 4.0,
        height: 3.0,
        depth: 0.5,
        opening_width: 2.0,
        opening_height: 2.0,
        segments: 8,
    }
    .build()
    .unwrap();
    assert!(arch.is_closed() && arch.volume() > 0.0);
    // An outline drawn the other way round still faces outwards.
    let l = [
        [0.0, 0.0],
        [0.0, 2.0],
        [1.0, 2.0],
        [1.0, 1.0],
        [2.0, 1.0],
        [2.0, 0.0],
    ];
    closed(&extrude_profile(&l, 1, 0.0, 1.0).unwrap(), 3.0);
}

#[test]
fn a_profile_swept_along_a_path_is_closed() {
    let profile = [[-0.5, 0.0], [0.5, 0.0], [0.5, 1.0], [-0.5, 1.0]];
    let straight = sweep(&profile, &[[0.0, 0.0, 0.0], [0.0, 0.0, -4.0]], false).unwrap();
    closed(&straight, 4.0);
    let bent = sweep(
        &profile,
        &[[0.0, 0.0, 0.0], [0.0, 0.0, -4.0], [4.0, 0.0, -4.0]],
        false,
    )
    .unwrap();
    assert!(bent.is_closed() && bent.volume() > 6.0);
}

#[test]
fn cutting_splitting_and_loops_keep_a_solid() {
    let shape = block();
    let top = face(&shape, 1);
    let edges = edges_of(&shape, top);
    let cut = run(
        &shape,
        Operation::Cut {
            from: (edges[0], 0.5),
            to: (edges[2], 0.5),
        },
    );
    assert_eq!(cut.faces().len(), 7);
    closed(&cut, 8.0);
    let looped = run(
        &shape,
        Operation::InsertLoop {
            edge: edges[0],
            at: 0.25,
        },
    );
    assert_eq!(looped.faces().len(), 10);
    closed(&looped, 8.0);
    assert_eq!(edge_ring(&shape, edges[0]).len(), 4);
    let ring_edge = looped
        .faces()
        .values()
        .flat_map(|f| f.edges())
        .find(|&(a, b)| edge_loop(&looped, (a, b)).len() == 4);
    assert!(ring_edge.is_some(), "the new ring is an edge loop");
    // Dissolving what was cut brings the face back.
    let new_edge = cut
        .faces()
        .values()
        .flat_map(|f| f.edges())
        .find(|&(a, b)| !shape.vertices().contains_key(&a) && !shape.vertices().contains_key(&b))
        .unwrap();
    let back = run(
        &cut,
        Operation::DissolveEdges {
            edges: vec![new_edge],
        },
    );
    assert_eq!(back.faces().len(), 6);
    closed(&back, 8.0);
}

#[test]
fn inset_bridge_and_fill() {
    let shape = block();
    let top = face(&shape, 1);
    let inset = run(
        &shape,
        Operation::Inset {
            faces: vec![top],
            distance: 0.5,
        },
    );
    assert_eq!(inset.faces().len(), 10);
    closed(&inset, 8.0);
    assert_eq!(
        apply(
            &shape,
            &Operation::Inset {
                faces: vec![top],
                distance: 1.5
            }
        )
        .unwrap_err()
        .reason,
        Reason::InsetTooFar
    );
    // A hole through the block: inset both ends, then bridge them.
    let bottom = face(&shape, 0);
    let both = run(
        &inset,
        Operation::Inset {
            faces: vec![bottom],
            distance: 0.5,
        },
    );
    let tunnel = run(&both, Operation::Bridge { a: top, b: bottom });
    closed(&tunnel, 8.0 - 2.0);
    // Delete a face and fill it again.
    let open = run(&shape, Operation::DeleteFaces { faces: vec![top] });
    let filled = run(&open, Operation::FillHole { edges: vec![] });
    closed(&filled, 8.0);
}

#[test]
fn clip_mirror_bevel_and_thicken() {
    let shape = block();
    let clipped = run(
        &shape,
        Operation::Clip {
            point: [1.0, 1.0, 1.0],
            normal: [1.0, 0.0, 0.0],
            cap: true,
        },
    );
    closed(&clipped, 4.0);
    assert_eq!(clipped.faces().len(), 6);
    let diagonal = run(
        &shape,
        Operation::Clip {
            point: [1.0, 1.0, 1.0],
            normal: [1.0, 1.0, 1.0],
            cap: true,
        },
    );
    closed(&diagonal, 4.0);
    let mirrored = run(
        &clipped,
        Operation::Mirror {
            axis: 0,
            pivot: 1.0,
        },
    );
    closed(&mirrored, 4.0);
    let top = face(&shape, 1);
    let edge = edges_of(&shape, top)[0];
    let beveled = run(
        &shape,
        Operation::Bevel {
            edges: vec![edge],
            width: 0.5,
        },
    );
    closed(&beveled, 8.0 - 0.5 * 0.5 * 0.5 * 2.0);
    let surface = run(
        &shape,
        Operation::DeleteFaces {
            faces: (1..6).map(|i| face(&shape, i)).collect(),
        },
    );
    let slab = run(&surface, Operation::Thicken { distance: 0.25 });
    closed(&slab, 1.0);
}

#[test]
fn merge_dissolve_and_quads() {
    let shape = block();
    let top = face(&shape, 1);
    let corners = shape.faces()[&top].outline.clone();
    let wedge = run(
        &shape,
        Operation::Merge {
            vertices: corners[..2].to_vec(),
        },
    );
    assert!(wedge.is_closed());
    let hex = Primitive::Cylinder {
        radius: 1.0,
        height: 1.0,
        sides: 8,
    }
    .build()
    .unwrap();
    let caps: Vec<FaceId> = hex.faces().keys().copied().take(2).collect();
    let quads = run(&hex, Operation::SplitToQuads { faces: caps });
    assert!(quads.faces().values().all(|f| f.outline.len() <= 4));
    assert!(quads.is_closed());
    assert_eq!(flat_group(&shape, top, 1.0), vec![top]);
}

#[test]
fn surfaces_fit_wrap_and_hotspots() {
    let mut shape = block();
    let (side, next) = (face(&shape, 5), face(&shape, 3));
    assert!(geometry_kernel::fit(&mut shape, side, [2.0, 1.0]));
    let mesh = shape.render_mesh();
    let us: Vec<f32> = (0..mesh.indices.len())
        .step_by(3)
        .filter(|&t| mesh.triangle_faces[t / 3] == side)
        .flat_map(|t| (0..3).map(move |i| (t, i)))
        .map(|(t, i)| mesh.uvs[mesh.indices[t + i] as usize][0])
        .collect();
    assert!(us.iter().copied().fold(f32::MAX, f32::min).abs() < 1e-4);
    assert!((us.iter().copied().fold(f32::MIN, f32::max) - 2.0).abs() < 1e-4);
    assert!(geometry_kernel::wrap(&mut shape, side, next));
    assert!(geometry_kernel::rotate_uv(&mut shape, next, 90.0));
    let atlas = Atlas {
        spots: vec![
            Hotspot {
                name: "wall".into(),
                min: [0.0, 0.0],
                size: [0.5, 0.5],
                real: [2.0, 2.0],
                rotate: false,
                mirror: false,
                repeat: Repeat::None,
                inset: 0.0,
                weight: 1.0,
            },
            Hotspot {
                name: "trim".into(),
                min: [0.5, 0.0],
                size: [0.5, 0.1],
                real: [2.0, 0.2],
                rotate: true,
                mirror: true,
                repeat: Repeat::U,
                inset: 0.01,
                weight: 1.0,
            },
        ],
    };
    assert_eq!(atlas.apply(&mut shape, side, 7), Some(0));
    let first = shape.faces()[&side].alignment;
    assert_eq!(atlas.apply(&mut shape, side, 7), Some(0));
    assert_eq!(shape.faces()[&side].alignment, first, "deterministic");
}

/// Whatever is asked, the shape stays valid or the edit is refused.
#[test]
fn random_edits_never_break_a_shape() {
    let mut state = 0x1234_5678_u64;
    let mut roll = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n.max(1) as u64) as usize
    };
    for _ in 0..200 {
        let mut shape = block();
        for _ in 0..25 {
            let faces: Vec<FaceId> = shape.faces().keys().copied().collect();
            let vertices: Vec<VertexId> = shape.vertices().keys().copied().collect();
            let edges: Vec<(VertexId, VertexId)> =
                shape.faces().values().flat_map(|f| f.edges()).collect();
            let f = faces[roll(faces.len())];
            let e = edges[roll(edges.len())];
            let v = vertices[roll(vertices.len())];
            let w = vertices[roll(vertices.len())];
            let x = (roll(9) as f32 - 4.0) * 0.25;
            let op = match roll(18) {
                0 => Operation::MoveVertices {
                    vertices: vec![v],
                    offset: [x, 0.25, 0.0],
                },
                1 => Operation::ExtrudeFaces {
                    faces: vec![f],
                    offset: [0.0, x, 0.0],
                },
                2 => Operation::DeleteFaces { faces: vec![f] },
                3 => Operation::Cut {
                    from: (e, 0.5),
                    to: (edges[roll(edges.len())], 0.25),
                },
                4 => Operation::InsertLoop { edge: e, at: 0.5 },
                5 => Operation::Inset {
                    faces: vec![f],
                    distance: 0.1,
                },
                6 => Operation::Bridge {
                    a: f,
                    b: faces[roll(faces.len())],
                },
                7 => Operation::Merge {
                    vertices: vec![v, w],
                },
                8 => Operation::DissolveEdges { edges: vec![e] },
                9 => Operation::DissolveVertices { vertices: vec![v] },
                10 => Operation::FillHole { edges: vec![] },
                11 => Operation::Clip {
                    point: [x, 1.0, x],
                    normal: [1.0, x, 0.5],
                    cap: roll(2) == 0,
                },
                12 => Operation::Mirror {
                    axis: roll(3) as u8,
                    pivot: x,
                },
                13 => Operation::Bevel {
                    edges: vec![e],
                    width: 0.1,
                },
                14 => Operation::Thicken { distance: 0.1 },
                15 => Operation::PushFaces {
                    faces: vec![f],
                    distance: x,
                },
                16 => Operation::Connect { a: v, b: w },
                _ => Operation::SplitToQuads { faces: vec![f] },
            };
            if let Ok(applied) = apply(&shape, &op) {
                applied
                    .shape
                    .validate()
                    .unwrap_or_else(|e| panic!("{op:?}: {e}"));
                let saved = applied.shape.save();
                if let Ok(text) = saved {
                    assert_eq!(Shape::load(&text).unwrap(), applied.shape);
                }
                applied.shape.render_mesh();
                if !applied.shape.faces().is_empty() && applied.shape.faces().len() < 200 {
                    shape = applied.shape;
                }
            }
        }
    }
}
