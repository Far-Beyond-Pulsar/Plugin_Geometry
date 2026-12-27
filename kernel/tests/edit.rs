mod common;
use common::*;
use geometry_kernel::*;

fn refused(shape: &Shape, op: Operation) -> Refusal {
    let before = shape.clone();
    let refusal = apply(shape, &op).unwrap_err();
    assert_eq!(*shape, before);
    refusal
}

fn cube() -> Shape {
    block([0.0; 3], [2.0; 3])
}

#[test]
fn a_block_is_solid_and_points_outwards() {
    let cube = cube();
    assert_solid(&cube);
    near(cube.volume(), 8.0);
    assert!(cube.warnings().is_empty());
    assert!(Shape::block([0.0; 3], [1.0, 0.0, 1.0]).is_err());
}

#[test]
fn moves() {
    let pushed = run(
        &cube(),
        Operation::MoveFaces {
            faces: vec![TOP],
            offset: [0.0, 1.0, 0.0],
        },
    );
    assert_solid(&pushed);
    near(pushed.volume(), 12.0);
    let edge: Vec<_> = cube().faces()[&TOP].edges().take(1).collect();
    let slid = run(
        &cube(),
        Operation::MoveEdges {
            edges: edge.clone(),
            offset: [0.0, 1.0, 0.0],
        },
    );
    assert_solid(&slid);
    // Two sides stay flat, the top stays flat (tilted).
    assert!(slid.warnings().is_empty());
    let bent = run(
        &cube(),
        Operation::MoveVertices {
            vertices: vec![edge[0].0],
            offset: [0.0, 0.5, 0.0],
        },
    );
    assert_solid(&bent);
    assert_eq!(bent.warnings(), vec![Warning::Bent(TOP)]);
}

#[test]
fn a_bent_face_with_a_hole_is_split_into_flat_ones() {
    let wall = block([0.0, 0.0, -0.2], [4.0, 3.0, 0.0]);
    let cut = run(&wall, Operation::Opening(facing_z(1.0, 2.0, 1.0, 2.0, 0.0)));
    let corner = cut.faces()[&FRONT].outline[0];
    let applied = apply(
        &cut,
        &Operation::MoveVertices {
            vertices: vec![corner],
            offset: [0.0, 0.0, 0.5],
        },
    )
    .unwrap();
    let Some(Notice::Split { face, into }) = applied.notices.first() else {
        panic!()
    };
    assert_eq!(*face, FRONT);
    assert_eq!(into[0], FRONT);
    assert_solid(&applied.shape);
    assert!(
        applied
            .shape
            .warnings()
            .iter()
            .all(|w| *w != Warning::Bent(FRONT))
    );
}

#[test]
fn extrude_and_push_in() {
    for distance in [1.0, -1.0] {
        let out = run(
            &cube(),
            Operation::ExtrudeFaces {
                faces: vec![TOP],
                offset: [0.0, distance, 0.0],
            },
        );
        if distance > 0.0 {
            assert_solid(&out);
            assert_eq!(out.faces().len(), 10);
            near(out.volume(), 12.0);
        }
    }
    // Two neighbouring faces move as one region: no side between them.
    let both = run(
        &cube(),
        Operation::ExtrudeFaces {
            faces: vec![TOP, RIGHT],
            offset: [1.0, 1.0, 0.0],
        },
    );
    assert!(both.is_closed());
    assert_eq!(both.faces().len(), 6 + 6);
}

#[test]
fn extrude_an_open_edge_and_delete() {
    let open = run(&cube(), Operation::DeleteFaces { faces: vec![TOP] });
    assert!(!open.is_closed());
    let edge: Vec<_> = cube().faces()[&TOP].edges().take(1).collect();
    let flap = run(
        &open,
        Operation::ExtrudeEdges {
            edges: edge.clone(),
            offset: [0.0, 1.0, 0.0],
        },
    );
    assert_eq!(flap.faces().len(), 6);
    let refusal = refused(
        &cube(),
        Operation::ExtrudeEdges {
            edges: edge,
            offset: [0.0, 1.0, 0.0],
        },
    );
    assert_eq!(refusal.reason, Reason::EdgeNotOpen);
}

#[test]
fn ids_stay_and_are_not_reused() {
    let out = run(&cube(), Operation::DeleteFaces { faces: vec![TOP] });
    let out = run(
        &out,
        Operation::ExtrudeFaces {
            faces: vec![BOTTOM],
            offset: [0.0, -1.0, 0.0],
        },
    );
    assert!(out.faces().contains_key(&BOTTOM));
    assert!(!out.faces().contains_key(&TOP));
}

#[test]
fn broken_edits_are_refused_with_a_reason() {
    let top = cube().faces()[&TOP].outline.clone();
    // A corner onto its neighbour, across its face, and a face flattened.
    let onto = cube().position(top[1]).unwrap() - cube().position(top[0]).unwrap();
    let onto = [onto.x as f32, onto.y as f32, onto.z as f32];
    let refusal = refused(
        &cube(),
        Operation::MoveVertices {
            vertices: vec![top[0]],
            offset: onto,
        },
    );
    assert!(matches!(
        refusal.reason,
        Reason::SelfTouching | Reason::FlatFace
    ));
    assert!(!refusal.faces.is_empty());
    assert_eq!(
        refused(
            &cube(),
            Operation::MoveFaces {
                faces: vec![TOP],
                offset: [0.0, -2.0, 0.0]
            }
        )
        .reason,
        Reason::FlatFace
    );
    assert_eq!(
        refused(
            &cube(),
            Operation::ExtrudeFaces {
                faces: vec![TOP],
                offset: [0.0; 3]
            }
        )
        .reason,
        Reason::FlatFace
    );
    assert_eq!(
        refused(
            &cube(),
            Operation::MoveFaces {
                faces: vec![FaceId(99)],
                offset: [1.0; 3]
            }
        )
        .reason,
        Reason::Missing
    );
    assert_eq!(
        refused(
            &cube(),
            Operation::MoveFaces {
                faces: vec![TOP],
                offset: [f32::NAN, 0.0, 0.0]
            }
        )
        .reason,
        Reason::BadNumber
    );
    // A window dragged out of its wall.
    let wall = block([0.0, 0.0, -0.2], [4.0, 3.0, 0.0]);
    let cut = run(&wall, Operation::Opening(facing_z(1.0, 2.0, 1.0, 2.0, 0.0)));
    let hole: Vec<VertexId> = [FRONT, BACK]
        .iter()
        .flat_map(|f| cut.faces()[f].holes[0].clone())
        .collect();
    let refusal = refused(
        &cut,
        Operation::MoveVertices {
            vertices: hole.clone(),
            offset: [5.0, 0.0, 0.0],
        },
    );
    assert_eq!(refusal.reason, Reason::HoleOutside);
    // Moved within the wall it is fine.
    let moved = run(
        &cut,
        Operation::MoveVertices {
            vertices: hole,
            offset: [1.5, 0.0, 0.0],
        },
    );
    assert_solid(&moved);
    assert_eq!(
        refused(&cube(), Operation::Hollow { thickness: 1.0 }).reason,
        Reason::WallTooThick
    );
    assert_eq!(
        refused(
            &run(&cube(), Operation::Hollow { thickness: 0.1 }),
            Operation::Hollow { thickness: 0.1 }
        )
        .reason,
        Reason::NotABox
    );
}

#[test]
fn random_moves_give_a_valid_shape_or_a_refusal() {
    let mut seed = 1u64;
    let mut random = move |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let mut shape = run(
        &block([0.0; 3], [4.0, 3.0, 4.0]),
        Operation::Hollow { thickness: 0.25 },
    );
    let (mut done, mut no) = (0, 0);
    for step in 0..400 {
        let faces: Vec<_> = shape.faces().keys().copied().collect();
        let vertices: Vec<_> = shape.vertices().keys().copied().collect();
        let face = faces[random(faces.len() as u64) as usize];
        let offset = std::array::from_fn(|_| (random(9) as f32 - 4.0) * 0.25);
        let op = match step % 4 {
            0 => Operation::MoveVertices {
                vertices: vec![vertices[random(vertices.len() as u64) as usize]],
                offset,
            },
            1 => Operation::MoveFaces {
                faces: vec![face],
                offset,
            },
            2 if faces.len() < 150 => Operation::ExtrudeFaces {
                faces: vec![face],
                offset,
            },
            _ => Operation::Opening(facing_z(
                random(12) as f32 * 0.25,
                random(12) as f32 * 0.25 + 1.0,
                random(6) as f32 * 0.25,
                2.0,
                4.0,
            )),
        };
        match apply(&shape, &op) {
            Ok(applied) => {
                assert_eq!(
                    apply(&shape, &op).unwrap(),
                    applied,
                    "same input, same result"
                );
                shape = applied.shape;
                shape.validate().unwrap();
                assert!(
                    shape.is_closed(),
                    "step {step} {op:?} {:?}",
                    applied.notices
                );
                shape.render_mesh();
                done += 1;
            }
            Err(_) => no += 1,
        }
    }
    assert!(done > 20 && no > 20, "{done} {no}");
}

#[test]
fn triangles_carry_stable_face_ids_and_materials() {
    let painted = run(
        &cube(),
        Operation::SetMaterial {
            faces: vec![TOP, LEFT],
            material: 3,
        },
    );
    let mesh = painted.render_mesh();
    assert_eq!(mesh.indices.len(), 36);
    assert_eq!(mesh.triangle_faces.len(), 12);
    assert_eq!(mesh.sections.len(), 2);
    assert_eq!(
        mesh.sections[1],
        Section {
            material: 3,
            first_index: 24,
            index_count: 12
        }
    );
    assert_eq!(&mesh.triangle_faces[8..], [TOP, TOP, LEFT, LEFT]);
    // Normals point away from the centre, windings agree with them.
    for t in mesh.indices.chunks(3) {
        let p = |i: u32| glam::Vec3::from_array(mesh.positions[i as usize]);
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        assert!(n.dot(p(t[0]) - glam::Vec3::ONE) > 0.0);
        assert!(n.dot(glam::Vec3::from_array(mesh.normals[t[0] as usize])) > 0.0);
    }
    // Texture in metres: a 2 m face spans 2 repeats.
    let span = |axis: usize| {
        let values: Vec<f32> = mesh.uvs[..4].iter().map(|u| u[axis]).collect();
        values.iter().cloned().fold(f32::MIN, f32::max)
            - values.iter().cloned().fold(f32::MAX, f32::min)
    };
    near(span(0) as f64, 2.0);
    near(span(1) as f64, 2.0);
    let collision = painted.collision_mesh();
    assert_eq!(collision.positions.len(), 8);
    assert_eq!(collision.triangle_faces.len(), 12);
}

#[test]
fn operations_round_trip_as_data() {
    let op = Operation::Opening(facing_z(1.0, 2.0, 0.0, 2.0, 0.0));
    let text = serde_json::to_string(&op).unwrap();
    assert_eq!(serde_json::from_str::<Operation>(&text).unwrap(), op);
}
