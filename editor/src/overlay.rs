//! What the Geometry tool draws over the viewport: the selection's corners,
//! edges and faces, what is being drawn, refused faces and the layout guides.

use geometry_kernel::{FaceId, Shape};
use glam::DVec3;
use physics_api::character::CharacterController;
use pulsar_scene_model::world_ext::SceneWorldExt as _;
use ui_level_editor::{
    LevelEditorState, OverlayDepth, OverlayLabel, OverlayLine, OverlayPoint, OverlayTriangle,
    ToolOverlay,
};

use crate::state::{Element, GeometryStateExt as _, Tool};
use crate::target::{self, Target};

const WIRE: [f32; 4] = [0.9, 0.9, 0.95, 0.55];
const SELECTED: [f32; 4] = [1.0, 0.6, 0.1, 1.0];
const FILL: [f32; 4] = [1.0, 0.6, 0.1, 0.25];
const FAULT: [f32; 4] = [1.0, 0.15, 0.1, 0.5];
const DRAFT: [f32; 4] = [0.3, 0.8, 1.0, 1.0];
const GUIDE: [f32; 4] = [1.0, 0.85, 0.2, 0.8];
const OTHER: [f32; 4] = [0.4, 1.0, 0.5, 0.9];

/// The player the guides measure against: the project's character controller
/// when the level holds one, else the physics plugin's defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    pub height: f32,
    pub radius: f32,
    /// A taller step cannot be walked up.
    pub step_height: f32,
    /// Steeper ground cannot be walked on.
    pub slope_degrees: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            height: 1.8,
            radius: 0.35,
            step_height: 0.35,
            slope_degrees: 45.0,
        }
    }
}

/// Reads the level's character controller into the tool's state. Looks at
/// every object, so it runs when a tool starts, never in a frame.
pub fn refresh_player(state: &mut LevelEditorState) {
    let found = CharacterController::resolve().and_then(|class| {
        let world = state.scene.world();
        let (class_height, class_radius) = (class.height, class.radius);
        world.descendants_of(None).into_iter().find_map(|object| {
            let on = class.on(&world, object)?;
            Some(Player {
                height: *class_height.get(&world, on)?,
                radius: *class_radius.get(&world, on)?,
                step_height: *class.step_height.get(&world, on)?,
                slope_degrees: *class.slope_limit_degrees.get(&world, on)?,
            })
        })
    });
    let player = found.unwrap_or_default();
    if state.geometry().player != player {
        state.geometry_mut().player = player;
    }
}

struct Draw {
    out: ToolOverlay,
}

impl Draw {
    fn line(&mut self, a: DVec3, b: DVec3, color: [f32; 4], width: f32, depth: OverlayDepth) {
        self.out.lines.push(OverlayLine {
            from: a.to_array(),
            to: b.to_array(),
            color,
            width,
            depth,
        });
    }

    fn point(&mut self, p: DVec3, color: [f32; 4], size: f32, depth: OverlayDepth) {
        self.out.points.push(OverlayPoint {
            position: p.to_array(),
            color,
            size,
            depth,
        });
    }

    fn label(&mut self, p: DVec3, text: String) {
        self.out.labels.push(OverlayLabel {
            position: p.to_array(),
            text,
            color: [1.0; 4],
        });
    }

    fn face(&mut self, target: &Target, shape: &Shape, face: FaceId, color: [f32; 4]) {
        for t in shape.face_triangles(face) {
            self.out.triangles.push(OverlayTriangle {
                corners: t.map(|v| target.world_point(shape.vertices()[&v]).to_array()),
                color,
                depth: OverlayDepth::Tested,
            });
        }
    }

    /// Stripes across a face's triangles.
    fn hatch(&mut self, target: &Target, shape: &Shape, face: FaceId) {
        for t in shape.face_triangles(face) {
            let p = t.map(|v| target.world_point(shape.vertices()[&v]));
            for k in 1..6 {
                let f = k as f64 / 6.0;
                self.line(
                    p[0].lerp(p[1], f),
                    p[0].lerp(p[2], f),
                    GUIDE,
                    1.0,
                    OverlayDepth::Tested,
                );
            }
        }
    }
}

fn normal_of(target: &Target, shape: &Shape, face: FaceId) -> Option<DVec3> {
    let t = shape.face_triangles(face).into_iter().next()?;
    let [a, b, c] = t.map(|v| target.world_point(shape.vertices()[&v]));
    (b - a).cross(c - a).try_normalize()
}

fn guides(draw: &mut Draw, target: &Target, shape: &Shape, player: Player) {
    for &face in shape.faces().keys() {
        let Some(n) = normal_of(target, shape, face) else {
            continue;
        };
        let slope = n.y.clamp(-1.0, 1.0).acos().to_degrees() as f32;
        // Floors and ramps too steep to walk on.
        if n.y > 0.05 && slope > player.slope_degrees {
            draw.hatch(target, shape, face);
        }
        // Walls too tall to step onto but low enough to look like a step.
        if n.y.abs() < 0.05 {
            let heights: Vec<f64> = shape.faces()[&face]
                .outline
                .iter()
                .map(|v| target.world_point(shape.vertices()[v]).y)
                .collect();
            let tall = heights.iter().copied().fold(f64::MIN, f64::max)
                - heights.iter().copied().fold(f64::MAX, f64::min);
            if tall > player.step_height as f64 && tall < 1.0 {
                draw.hatch(target, shape, face);
            }
        }
    }
}

/// A capsule outline standing on `foot`.
fn capsule(draw: &mut Draw, foot: DVec3, player: Player) {
    let (h, r) = (player.height as f64, player.radius as f64);
    let ring = |y: f64| {
        (0..12).map(move |i| {
            let a = std::f64::consts::TAU * i as f64 / 12.0;
            foot + DVec3::new(a.cos() * r, y, a.sin() * r)
        })
    };
    for y in [r, h - r] {
        let points: Vec<DVec3> = ring(y).collect();
        for i in 0..points.len() {
            draw.line(
                points[i],
                points[(i + 1) % points.len()],
                GUIDE,
                1.0,
                OverlayDepth::Tested,
            );
        }
    }
    for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let side = DVec3::new(x * r, 0.0, z * r);
        draw.line(
            foot + side + DVec3::Y * r,
            foot + side + DVec3::Y * (h - r),
            GUIDE,
            1.0,
            OverlayDepth::Tested,
        );
        draw.line(
            foot + side + DVec3::Y * (h - r),
            foot + DVec3::Y * h,
            GUIDE,
            1.0,
            OverlayDepth::Tested,
        );
        draw.line(
            foot + side + DVec3::Y * r,
            foot,
            GUIDE,
            1.0,
            OverlayDepth::Tested,
        );
    }
}

pub fn overlay(state: &LevelEditorState) -> ToolOverlay {
    let tool = state.geometry();
    let mut draw = Draw {
        out: ToolOverlay::default(),
    };
    let depth = if tool.xray {
        OverlayDepth::OnTop
    } else {
        OverlayDepth::Tested
    };
    let targets = target::selected(state);
    for target in &targets {
        let shape = tool
            .drag
            .as_ref()
            .and_then(|d| d.targets.iter().find(|t| t.target.id == target.id))
            .or_else(|| {
                tool.handle_preview
                    .iter()
                    .find(|t| t.target.id == target.id)
            })
            .map_or(&*target.shape, |t| &t.preview);
        let elements = tool.selection.get(&target.id).cloned().unwrap_or_default();
        let mut edges = std::collections::BTreeSet::new();
        for face in shape.faces().values() {
            edges.extend(face.edges().map(|(a, b)| (a.min(b), a.max(b))));
        }
        for (a, b) in edges {
            let (pa, pb) = (
                target.world_point(shape.vertices()[&a]),
                target.world_point(shape.vertices()[&b]),
            );
            let chosen = elements.edges.contains(&(a, b));
            let color = if chosen { SELECTED } else { WIRE };
            let width = if chosen {
                3.0
            } else if shape.edge_flag(a, b) == Some(true) {
                2.0
            } else {
                1.0
            };
            draw.line(pa, pb, color, width, depth);
        }
        if tool.element == Element::Vertex {
            for (&v, &p) in shape.vertices() {
                let chosen = elements.vertices.contains(&v);
                draw.point(
                    target.world_point(p),
                    if chosen { SELECTED } else { WIRE },
                    if chosen { 9.0 } else { 6.0 },
                    depth,
                );
            }
        }
        for &face in &elements.faces {
            if shape.faces().contains_key(&face) {
                draw.face(target, shape, face, FILL);
            }
        }
        for (id, face) in &tool.faults {
            if *id == target.id && shape.faces().contains_key(face) {
                draw.face(target, shape, *face, FAULT);
            }
        }
        if tool.guides {
            guides(&mut draw, target, shape, tool.player);
        }
    }
    draft(&mut draw, &tool);
    if let Some(drag) = &tool.drag {
        let distance = drag.offset.length();
        if drag.moved && distance > 0.0 {
            let text = match drag.kind {
                crate::drag::DragKind::Copy => format!("{distance:.2} m x {}", drag.copies),
                _ => format!("{distance:.2} m"),
            };
            draw.label(drag.start + drag.offset, text);
            draw.line(
                drag.start,
                drag.start + drag.offset,
                OTHER,
                1.0,
                OverlayDepth::OnTop,
            );
        }
        if drag.kind == crate::drag::DragKind::Copy {
            for t in &drag.targets {
                for i in 1..=drag.copies {
                    let shift = drag.offset * i as f64;
                    for face in t.target.shape.faces().values() {
                        for (a, b) in face.edges() {
                            draw.line(
                                t.target.world_point(t.target.shape.vertices()[&a]) + shift,
                                t.target.world_point(t.target.shape.vertices()[&b]) + shift,
                                OTHER,
                                1.0,
                                OverlayDepth::OnTop,
                            );
                        }
                    }
                }
            }
        }
    }
    if let Some(cursor) = tool.draft.cursor
        && tool.guides
    {
        capsule(&mut draw, DVec3::from_array(cursor), tool.player);
    }
    // Who else has a shape of the level selected.
    for held in crate::shared::held(state) {
        let shape = &held.target.shape;
        let mut top: Option<DVec3> = None;
        for face in shape.faces().values() {
            for (a, b) in face.edges().filter(|(a, b)| a < b) {
                draw.line(
                    held.target.world_point(shape.vertices()[&a]),
                    held.target.world_point(shape.vertices()[&b]),
                    held.color,
                    2.0,
                    OverlayDepth::Tested,
                );
            }
        }
        for &p in shape.vertices().values() {
            let p = held.target.world_point(p);
            if top.is_none_or(|t| p.y > t.y) {
                top = Some(p);
            }
        }
        if let Some(at) = top {
            draw.label(at, held.names);
        }
    }
    draw.out
}

fn draft(draw: &mut Draw, tool: &crate::state::GeometryTool) {
    let points: Vec<DVec3> = tool
        .draft
        .points
        .iter()
        .map(|&p| DVec3::from_array(p))
        .collect();
    let cursor = tool.draft.cursor.map(DVec3::from_array);
    for &p in &points {
        draw.point(p, DRAFT, 7.0, OverlayDepth::OnTop);
    }
    let on_top = OverlayDepth::OnTop;
    match tool.tool {
        Tool::Polygon => {
            for pair in points.windows(2) {
                draw.line(pair[0], pair[1], DRAFT, 2.0, on_top);
            }
            if let (Some(&last), Some(c)) = (points.last(), cursor)
                && !tool.draft.raising
            {
                draw.line(last, c, DRAFT, 1.0, on_top);
            }
            if tool.draft.raising {
                if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
                    draw.line(last, first, DRAFT, 2.0, on_top);
                }
                let up = DVec3::Y * tool.draft.height as f64;
                for i in 0..points.len() {
                    draw.line(
                        points[i] + up,
                        points[(i + 1) % points.len()] + up,
                        DRAFT,
                        2.0,
                        on_top,
                    );
                    draw.line(points[i], points[i] + up, DRAFT, 1.0, on_top);
                }
                if let Some(&first) = points.first() {
                    draw.label(first + up, format!("{:.2} m", tool.draft.height));
                }
            }
        }
        Tool::Block | Tool::Stairs | Tool::Ramp | Tool::Cylinder | Tool::Arch => {
            let (Some(&a), Some(&b)) = (points.first(), points.get(1)) else {
                return;
            };
            let corners = [
                a,
                DVec3::new(b.x, a.y, a.z),
                DVec3::new(b.x, a.y, b.z),
                DVec3::new(a.x, a.y, b.z),
            ];
            let up = DVec3::Y * tool.draft.height as f64;
            for i in 0..4 {
                let j = (i + 1) % 4;
                draw.line(corners[i], corners[j], DRAFT, 2.0, on_top);
                if tool.draft.raising {
                    draw.line(corners[i] + up, corners[j] + up, DRAFT, 2.0, on_top);
                    draw.line(corners[i], corners[i] + up, DRAFT, 1.0, on_top);
                }
            }
            draw.label(
                (a + b) * 0.5,
                format!("{:.2} x {:.2} m", (b.x - a.x).abs(), (b.z - a.z).abs()),
            );
            if tool.draft.raising {
                draw.label(corners[0] + up, format!("{:.2} m", tool.draft.height));
            }
        }
        Tool::Opening => {
            if let (Some(&a), Some(&b)) = (points.first(), points.get(1)) {
                let across = DVec3::new(b.x - a.x, 0.0, b.z - a.z);
                let (c, d) = (a + across, b - across);
                for (p, q) in [(a, c), (c, b), (b, d), (d, a)] {
                    draw.line(p, q, DRAFT, 2.0, on_top);
                }
                draw.label(
                    (a + b) * 0.5,
                    format!("{:.2} x {:.2} m", across.length(), (b.y - a.y).abs()),
                );
            }
        }
        Tool::Measure | Tool::Clip | Tool::Cut => {
            if let Some(&a) = points.first() {
                let end = points.get(1).copied().or(cursor);
                if let Some(b) = end {
                    draw.line(a, b, DRAFT, 2.0, on_top);
                    if tool.tool == Tool::Measure {
                        draw.label((a + b) * 0.5, format!("{:.3} m", a.distance(b)));
                    }
                }
            }
        }
        Tool::Select => {}
    }
}
