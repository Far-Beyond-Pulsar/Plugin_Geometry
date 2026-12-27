mod common;
use common::*;
use geometry_kernel::*;

fn refused(shape: &Shape, opening: Opening) -> Reason {
    let before = shape.clone();
    let refusal = apply(shape, &Operation::Opening(opening)).unwrap_err();
    assert_eq!(*shape, before);
    refusal.reason
}

/// A free-standing wall 4 x 3, 0.2 thick.
fn wall() -> Shape {
    block([0.0, 0.0, -0.2], [4.0, 3.0, 0.0])
}

fn room(origin_x: f32) -> Shape {
    // Inside: 4 x 3 x 4, floor at 0, walls 0.2 thick.
    run(
        &block([origin_x, 0.0, 0.0], [origin_x + 4.4, 3.0, 4.4]),
        Operation::Hollow { thickness: 0.2 },
    )
}

#[test]
fn a_window_is_a_hole_in_one_face() {
    let cut = run(
        &wall(),
        Operation::Opening(facing_z(1.0, 2.0, 1.0, 2.0, 0.0)),
    );
    assert_solid(&cut);
    assert_eq!(cut.faces()[&FRONT].holes.len(), 1);
    assert_eq!(cut.faces()[&BACK].holes.len(), 1);
    assert_eq!(
        cut.faces()[&FRONT].outline.len(),
        4,
        "no vertex added to the outline"
    );
    assert_eq!(cut.faces().len(), 10);
    near(cut.volume(), (4.0 * 3.0 - 1.0) * 0.2);
}

#[test]
fn a_door_in_a_free_wall_splits_the_face_under_it() {
    let cut = run(
        &wall(),
        Operation::Opening(facing_z(1.0, 2.0, 0.0, 2.0, 0.0)),
    );
    assert_solid(&cut);
    assert!(cut.faces()[&FRONT].holes.is_empty());
    assert_eq!(cut.faces()[&FRONT].outline.len(), 8);
    near(cut.volume(), (4.0 * 3.0 - 2.0) * 0.2);
    // Nothing under the doorway.
    assert_eq!(cut.faces().len(), 6 + 3 + 1);
}

#[test]
fn openings_on_every_side_of_the_rectangle_and_from_behind() {
    // Notch at the top, left and right edges.
    for (x0, x1, y0, y1) in [
        (1.0, 2.0, 1.0, 3.0),
        (0.0, 1.0, 1.0, 2.0),
        (3.0, 4.0, 1.0, 2.0),
    ] {
        let cut = run(&wall(), Operation::Opening(facing_z(x0, x1, y0, y1, 0.0)));
        assert_solid(&cut);
        near(cut.volume(), (12.0 - ((x1 - x0) * (y1 - y0)) as f64) * 0.2);
    }
    // Drawn on the back face, looking towards +Z.
    let from_behind = Opening {
        corner: [2.0, 0.0, -0.2],
        across: [-1.0, 0.0, 0.0],
        up: [0.0, 2.0, 0.0],
        depth: 1.0,
    };
    let cut = run(&wall(), Operation::Opening(from_behind));
    assert_solid(&cut);
    near(cut.volume(), (12.0 - 2.0) * 0.2);
}

#[test]
fn a_door_cut_from_inside_and_from_outside_a_room() {
    let room = room(0.0);
    assert_solid(&room);
    // The room's floor is where the block stood; walls 0.2.
    near(room.volume(), 4.4 * 3.2 * 4.4 - 4.0 * 3.0 * 4.0);
    let outside = facing_z(1.5, 2.5, 0.0, 2.0, 4.4);
    // From inside, on the same wall, looking towards +Z.
    let inside = Opening {
        corner: [2.5, 0.0, 4.2],
        across: [-1.0, 0.0, 0.0],
        up: [0.0, 2.0, 0.0],
        depth: 1.0,
    };
    for opening in [outside, inside] {
        let cut = run(&room, Operation::Opening(opening));
        assert_solid(&cut);
        near(cut.volume(), room.volume() - 1.0 * 2.0 * 0.2);
    }
}

#[test]
fn several_openings_and_a_notch_beside_a_notch() {
    let mut shape = room(0.0);
    for (x0, x1, y0, y1) in [
        (0.5, 1.2, 0.0, 2.0),
        (1.6, 2.3, 0.0, 2.0),
        (2.8, 3.6, 1.0, 2.0),
    ] {
        shape = run(&shape, Operation::Opening(facing_z(x0, x1, y0, y1, 4.4)));
        assert_solid(&shape);
    }
    near(shape.volume(), room(0.0).volume() - (1.4 + 1.4 + 0.8) * 0.2);
    // A window above a door, and doors through the free wall twice.
    shape = run(
        &shape,
        Operation::Opening(facing_z(0.5, 1.2, 2.2, 2.6, 4.4)),
    );
    assert_solid(&shape);
    let mut free = wall();
    for x in [0.5, 2.0] {
        free = run(
            &free,
            Operation::Opening(facing_z(x, x + 1.0, 0.0, 2.0, 0.0)),
        );
        assert_solid(&free);
    }
    near(free.volume(), (12.0 - 4.0) * 0.2);
}

#[test]
fn one_opening_through_two_touching_walls() {
    // Room B stands against room A's +X wall.
    let (a, b) = (room(0.0), room(4.4));
    // Drawn inside room A on its +X wall (x = 4.2), looking towards +X.
    for (y0, y1) in [(0.0, 2.0), (1.0, 2.0)] {
        let opening = Opening {
            corner: [4.2, y0, 1.5],
            across: [0.0, 0.0, 1.0],
            up: [0.0, y1 - y0, 0.0],
            depth: 1.0,
        };
        let cut = cut_opening(
            &[(&a, Placement::default()), (&b, Placement::default())],
            &opening,
        )
        .unwrap();
        for (old, new) in [&a, &b].iter().zip(&cut) {
            assert_solid(new);
            near(new.volume(), old.volume() - ((y1 - y0) * 0.2) as f64);
        }
    }
}

#[test]
fn a_placed_and_turned_shape_is_cut_in_its_own_space() {
    // The wall turned a quarter turn about Y and moved away.
    let placement = Placement {
        rotation: [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        origin: [100.0, 5.0, -30.0],
    };
    // Its front (+Z) now faces +X at x = 100; local x runs along -Z.
    let opening = Opening {
        corner: [100.0, 5.0, -31.0],
        across: [0.0, 0.0, -1.0],
        up: [0.0, 2.0, 0.0],
        depth: 1.0,
    };
    let shape = wall();
    let cut = cut_opening(&[(&shape, placement)], &opening).unwrap();
    assert_solid(&cut[0]);
    near(cut[0].volume(), (12.0 - 2.0) * 0.2);
}

#[test]
fn refusals_say_why() {
    let cut = run(
        &wall(),
        Operation::Opening(facing_z(1.0, 2.0, 1.0, 2.0, 0.0)),
    );
    // Overlapping, inside, around and touching the window.
    for (x0, x1, y0, y1) in [
        (1.5, 2.5, 1.5, 2.5),
        (1.2, 1.8, 1.2, 1.8),
        (0.5, 2.5, 0.5, 2.5),
        (2.0, 3.0, 1.0, 2.0),
    ] {
        assert_eq!(
            refused(&cut, facing_z(x0, x1, y0, y1, 0.0)),
            Reason::TouchesOpening,
            "{x0} {y0}"
        );
    }
    let wall = wall();
    assert_eq!(
        refused(&wall, facing_z(3.5, 4.5, 1.0, 2.0, 0.0)),
        Reason::CrossesEdge
    );
    assert_eq!(
        refused(&wall, facing_z(3.0, 4.5, 0.0, 2.0, 0.0)),
        Reason::CrossesEdge
    );
    assert_eq!(
        refused(&wall, facing_z(0.0, 1.0, 0.0, 2.0, 0.0)),
        Reason::TooManyEdges
    );
    assert_eq!(
        refused(&wall, facing_z(1.0, 2.0, 0.0, 3.0, 0.0)),
        Reason::TooManyEdges
    );
    assert_eq!(
        refused(&wall, facing_z(6.0, 7.0, 1.0, 2.0, 0.0)),
        Reason::NothingBehind
    );
    let thin = Opening {
        depth: 0.1,
        ..facing_z(1.0, 2.0, 1.0, 2.0, 0.0)
    };
    assert_eq!(refused(&wall, thin), Reason::NothingBehind);
    assert_eq!(
        refused(&wall, facing_z(1.0, 1.0, 1.0, 2.0, 0.0)),
        Reason::BadNumber
    );
}

#[test]
fn a_refusal_on_the_second_shape_changes_neither() {
    let a = wall();
    // Behind A, but only half as wide.
    let b = block([0.0, 0.0, -0.4], [1.5, 3.0, -0.2]);
    let refusal = cut_opening(
        &[(&a, Placement::default()), (&b, Placement::default())],
        &facing_z(1.0, 2.0, 1.0, 2.0, 0.0),
    )
    .unwrap_err();
    assert_eq!(refusal.reason, Reason::CrossesEdge);
}

#[test]
fn a_slot_through_the_rim_of_an_open_room() {
    let room = room(0.0);
    let cut = run(&room, Operation::Opening(facing_z(1.0, 2.0, 2.0, 3.0, 4.4)));
    assert_solid(&cut);
    near(cut.volume(), room.volume() - 1.0 * 1.0 * 0.2);
}

/// Adds the faces of `other` to `shape` as they are.
fn together(shape: &Shape, other: &Shape) -> Shape {
    let mut a = serde_json::to_value(shape).unwrap();
    let b = serde_json::to_value(other).unwrap();
    let (vertices, faces) = (
        a["next_vertex"].as_u64().unwrap(),
        a["next_face"].as_u64().unwrap(),
    );
    for (id, p) in b["vertices"].as_object().unwrap() {
        a["vertices"][(id.parse::<u64>().unwrap() + vertices).to_string()] = p.clone();
    }
    for (id, face) in b["faces"].as_object().unwrap() {
        let mut face = face.clone();
        for v in face["o"].as_array_mut().unwrap() {
            *v = (v.as_u64().unwrap() + vertices).into();
        }
        a["faces"][(id.parse::<u64>().unwrap() + faces).to_string()] = face;
    }
    a["next_vertex"] = (vertices + b["next_vertex"].as_u64().unwrap()).into();
    a["next_face"] = (faces + b["next_face"].as_u64().unwrap()).into();
    serde_json::from_value(a).unwrap()
}

#[test]
fn something_inside_the_wall_is_refused() {
    let wall = block([0.0, 0.0, -0.5], [4.0, 3.0, 0.0]);
    // A shelf: one flat face, sideways to the opening.
    let shelf = |a, b| {
        run(
            &block(a, b),
            Operation::DeleteFaces {
                faces: vec![BOTTOM, LEFT, RIGHT, BACK, FRONT],
            },
        )
    };
    let inside = together(&wall, &shelf([1.4, 1.4, -0.3], [1.6, 1.5, -0.2]));
    assert_eq!(
        refused(&inside, facing_z(1.0, 2.0, 1.0, 2.0, 0.0)),
        Reason::Obstructed
    );
    // A plane across the whole tunnel, with no corner in it.
    let plane = shelf([-1.0, 1.4, -0.3], [5.0, 1.5, -0.2]);
    let across = together(&wall, &plane);
    assert_eq!(
        refused(&across, facing_z(1.0, 2.0, 1.0, 2.0, 0.0)),
        Reason::Obstructed
    );
}

/// Windows and doors at random, from both sides of two touching rooms. Every
/// one is either cut, leaving both rooms watertight with exactly that much
/// wall gone, or refused.
#[test]
fn random_openings_stay_watertight() {
    let mut seed = 3u64;
    let mut random = move |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let mut cuts = 0;
    let mut doors = 0;
    for _ in 0..12 {
        let mut rooms = vec![room(0.0), room(4.4)];
        for _ in 0..60 {
            let width = (random(6) + 2) as f32 * 0.2;
            let bottom = if random(2) == 0 {
                0.0
            } else {
                (random(12) + 1) as f32 * 0.2
            };
            let height = (random(8) + 2) as f32 * 0.2;
            let start = random(22) as f32 * 0.2;
            let up = [0.0, height, 0.0];
            // The shared wall from either room, or a room's outer front wall.
            let opening = match random(4) {
                0 => Opening {
                    corner: [4.2, bottom, start],
                    across: [0.0, 0.0, width],
                    up,
                    depth: 1.0,
                },
                1 => Opening {
                    corner: [4.6, bottom, start + width],
                    across: [0.0, 0.0, -width],
                    up,
                    depth: 1.0,
                },
                2 => facing_z(start, start + width, bottom, bottom + height, 4.4),
                _ => facing_z(
                    start + 4.4,
                    start + 4.4 + width,
                    bottom,
                    bottom + height,
                    4.4,
                ),
            };
            let input: Vec<_> = rooms.iter().map(|r| (r, Placement::default())).collect();
            let Ok(next) = cut_opening(&input, &opening) else {
                continue;
            };
            let mut removed = 0.0;
            for (old, new) in rooms.iter().zip(&next) {
                assert_solid(new);
                removed += old.volume() - new.volume();
            }
            let walls = if through_the_shared_wall(&opening) {
                2.0
            } else {
                1.0
            };
            near(removed, walls * (width * height) as f64 * 0.2);
            rooms = next;
            cuts += 1;
            doors += (bottom == 0.0) as u32;
        }
    }
    println!("{cuts} openings cut, {doors} of them doors");
    assert!(cuts > 80 && doors > 20);
}

fn through_the_shared_wall(opening: &Opening) -> bool {
    opening.across[2] != 0.0
}
