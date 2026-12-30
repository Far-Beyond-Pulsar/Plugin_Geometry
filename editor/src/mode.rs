//! The Geometry tool mode: the pointer, the keys, Escape and Delete, and the
//! context menu.

use engine_backend::subsystems::render::helio_renderer::SceneInteraction;
use std::sync::Arc;

use geometry_component::GeometryComponent;
use geometry_kernel::{Opening, Operation, Placement, Primitive, Shape, cut_opening, steps_for};
use glam::{DMat3, DVec2, DVec3};
use gpui::{AppContext as _, MouseButton};
use rust_i18n::t;
use ui_level_editor::{
    EditorCommand, LevelEditorState, ModeLayout, ModePanelContext, PointerKind, StatusReadout,
    ToolMenuItem, ToolMode, ToolModeContext, ToolModeId, ToolOverlay, ToolPointerEvent,
    ToolPointerResult,
};

use crate::commands::{self, Command};
use crate::drag::{self, Drag, DragKind, DragTarget};
use crate::pick::{self, View};
use crate::state::{Draft, Element, Elements, GeometryStateExt as _, Tool};
use crate::target::{self, Target};

pub const GEOMETRY_MODE: ToolModeId = ToolModeId("geometry.model");

/// How near the pointer must be to a corner or edge, in pixels.
const REACH: f64 = 9.0;
/// How far the pointer moves before a press is a drag.
const DRAG_START: f64 = 4.0;
/// Degrees per pixel of a rotation drag.
const TURN_PER_PIXEL: f32 = 0.5;

fn snap(value: f64, grid: f32) -> f64 {
    if grid <= 0.0 {
        value
    } else {
        (value / grid as f64).round() * grid as f64
    }
}

fn snap_point(p: DVec3, grid: f32) -> DVec3 {
    DVec3::new(snap(p.x, grid), snap(p.y, grid), snap(p.z, grid))
}

/// Where the pointer meets the level to build on: a floor under it, else the
/// ground plane.
fn ground(targets: &[Target], view: &View, direction: DVec3) -> Option<DVec3> {
    let floor = pick::face(targets, view.eye, direction).filter(|hit| hit.normal.y > 0.7);
    match floor {
        Some(hit) => Some(hit.point),
        None => pick::ray_plane(view.eye, direction, DVec3::ZERO, DVec3::Y),
    }
}

#[derive(Clone, Copy, Default)]
pub struct GeometryMode;

impl GeometryMode {
    fn pointer(
        &mut self,
        event: &ToolPointerEvent,
        ctx: &mut ToolModeContext,
    ) -> ToolPointerResult {
        let busy =
            ctx.state.geometry().drag.is_some() || !ctx.state.geometry().draft.points.is_empty();
        match event.kind {
            PointerKind::Down => {
                if event.button != Some(MouseButton::Left) || event.holding_mods.platform {
                    return ToolPointerResult::PassThrough;
                }
                self.press(event, ctx)
            }
            PointerKind::Drag | PointerKind::Hover => {
                if ctx.state.geometry().drag.is_some() {
                    self.move_drag(event, ctx);
                    ToolPointerResult::Consumed
                } else {
                    let tool = ctx.state.geometry();
                    if tool.tool != Tool::Select || tool.guides {
                        self.move_draft(event, ctx);
                    }
                    if busy {
                        ToolPointerResult::Consumed
                    } else {
                        ToolPointerResult::PassThrough
                    }
                }
            }
            PointerKind::Up => {
                if event.button == Some(MouseButton::Left) {
                    self.release(ctx)
                } else {
                    ToolPointerResult::PassThrough
                }
            }
            PointerKind::Scroll { .. } => ToolPointerResult::PassThrough,
        }
    }

    fn press(&self, event: &ToolPointerEvent, ctx: &mut ToolModeContext) -> ToolPointerResult {
        let view = View::new(ctx.camera, ctx.viewport);
        let direction = view.ray(event.norm_x, event.norm_y);
        let pointer = DVec2::new(event.norm_x as f64, event.norm_y as f64) * view.size;
        if ctx.state.geometry().draft.points.is_empty() {
            crate::overlay::refresh_player(ctx.state);
        }
        let tool = ctx.state.geometry();
        let all = target::all(ctx.state);
        // A press on a shape that is selected here, or with a tool that cuts
        // it, starts an edit: say first that someone else has it.
        if let Some(hit) = pick::face(&all, view.eye, direction) {
            let id = all[hit.target].id.clone();
            let edits = match tool.tool {
                Tool::Opening | Tool::Cut | Tool::Clip => true,
                Tool::Select => ctx.state.scene.selected_objects().contains(&id),
                _ => false,
            };
            if edits && crate::shared::hold_back(ctx.state, &[id]) {
                return ToolPointerResult::Consumed;
            }
        }
        match tool.tool {
            Tool::Select => self.press_select(event, ctx, &view, direction, pointer),
            Tool::Block | Tool::Stairs | Tool::Ramp | Tool::Cylinder | Tool::Arch => {
                if tool.draft.raising {
                    self.commit_box(ctx.state);
                } else if let Some(p) = ground(&all, &view, direction) {
                    let p = snap_point(p, tool.numbers.grid).to_array();
                    ctx.state.geometry_mut().draft = Draft {
                        points: vec![p, p],
                        height: tool.numbers.height,
                        cursor: Some(p),
                        ..Draft::default()
                    };
                }
                ToolPointerResult::Consumed
            }
            Tool::Polygon => {
                if tool.draft.raising {
                    self.commit_polygon(ctx.state);
                } else if let Some(p) = ground(&all, &view, direction) {
                    let p = snap_point(p, tool.numbers.grid);
                    let closes = tool.draft.points.len() >= 3
                        && tool
                            .draft
                            .points
                            .first()
                            .and_then(|&f| view.project(DVec3::from_array(f)))
                            .is_some_and(|s| s.distance(pointer) <= REACH);
                    let draft = &mut ctx.state.geometry_mut().draft;
                    if closes {
                        draft.raising = true;
                        draft.height = tool.numbers.height;
                    } else {
                        draft.points.push(p.to_array());
                    }
                }
                ToolPointerResult::Consumed
            }
            Tool::Opening => {
                if let Some(hit) = pick::face(&all, view.eye, direction)
                    && hit.normal.y.abs() < 0.3
                {
                    let p = snap_point(hit.point, tool.numbers.grid);
                    // A named size is placed whole; else the drag draws it.
                    let points = match tool.preset.and_then(|i| tool.openings.get(i)) {
                        Some(preset) => {
                            let target = &all[hit.target];
                            let bottom = target.shape.faces()[&hit.face]
                                .outline
                                .iter()
                                .map(|v| target.world_point(target.shape.vertices()[v]).y)
                                .fold(f64::MAX, f64::min);
                            crate::presets::corners(preset, p, hit.normal, bottom)
                                .map(|c| c.to_array())
                                .to_vec()
                        }
                        None => vec![p.to_array(); 2],
                    };
                    ctx.state.geometry_mut().draft = Draft {
                        points,
                        face: Some((all[hit.target].id.clone(), hit.face, hit.normal.to_array())),
                        ..Draft::default()
                    };
                }
                ToolPointerResult::Consumed
            }
            Tool::Cut => {
                self.press_cut(ctx.state, &view, pointer);
                ToolPointerResult::Consumed
            }
            Tool::Clip | Tool::Measure => {
                let point = pick::face(&all, view.eye, direction)
                    .map(|h| h.point)
                    .or_else(|| ground(&all, &view, direction));
                if let Some(p) = point {
                    let p = snap_point(p, tool.numbers.grid);
                    let draft = &mut ctx.state.geometry_mut().draft;
                    if draft.points.len() >= 2 {
                        draft.points.clear();
                    }
                    draft.points.push(p.to_array());
                    if tool.tool == Tool::Clip && draft.points.len() == 2 {
                        self.commit_clip(ctx.state, &view);
                    }
                }
                ToolPointerResult::Consumed
            }
        }
    }

    fn press_select(
        &self,
        event: &ToolPointerEvent,
        ctx: &mut ToolModeContext,
        view: &View,
        direction: DVec3,
        pointer: DVec2,
    ) -> ToolPointerResult {
        let tool = ctx.state.geometry();
        let mods = event.holding_mods;
        // The gizmo's handles come before picking: the press goes on to it.
        if crate::handle::takes_press(tool.element, SceneInteraction::handle_under_pointer()) {
            // Someone else holding the object is warned of first.
            let chosen = ctx.state.scene.selected_objects();
            if crate::shared::hold_back(ctx.state, &chosen) {
                return ToolPointerResult::Consumed;
            }
            ctx.state.geometry_mut().handle_extrude = mods.shift;
            return ToolPointerResult::PassThrough;
        }
        let selected = target::selected(ctx.state);
        if tool.element == Element::Object {
            // Alt drags copies of the selected shapes; the rest is the
            // editor's own picking and gizmo.
            if mods.alt
                && let Some(hit) = pick::face(&selected, view.eye, direction)
            {
                self.begin_drag(
                    ctx.state,
                    DragKind::Copy,
                    &selected,
                    hit.point,
                    hit.normal,
                    pointer,
                );
                return ToolPointerResult::Consumed;
            }
            return ToolPointerResult::PassThrough;
        }
        // Elements are picked in the selected shapes, or in any when none is.
        let candidates = if selected.is_empty() {
            target::all(ctx.state)
        } else {
            selected
        };
        let hit = match tool.element {
            Element::Vertex => {
                pick::vertex(&candidates, view, pointer, REACH, tool.xray).map(|(i, v, point)| {
                    let mut elements = Elements::default();
                    elements.vertices.insert(v);
                    (i, elements, point, DVec3::Y)
                })
            }
            Element::Edge => {
                pick::edge(&candidates, view, pointer, REACH, tool.xray).map(|(i, e, t)| {
                    let mut elements = Elements::default();
                    elements.edges.insert(e);
                    let shape = &candidates[i].shape;
                    let point = candidates[i]
                        .world_point(shape.vertices()[&e.0])
                        .lerp(candidates[i].world_point(shape.vertices()[&e.1]), t);
                    (i, elements, point, DVec3::Y)
                })
            }
            _ => pick::face(&candidates, view.eye, direction).map(|hit| {
                let mut elements = Elements::default();
                elements.faces.insert(hit.face);
                (hit.target, elements, hit.point, hit.normal)
            }),
        };
        let Some((index, picked, point, normal)) = hit else {
            // Another shape under the pointer takes the selection.
            let everything = target::all(ctx.state);
            if let Some(hit) = pick::face(&everything, view.eye, direction) {
                let id = everything[hit.target].id.clone();
                ctx.state.scene.select_object(Some(id));
                return ToolPointerResult::Consumed;
            }
            ctx.state.geometry_mut().selection.clear();
            return ToolPointerResult::PassThrough;
        };
        let target = candidates[index].clone();
        if !ctx.state.scene.selected_objects().contains(&target.id) {
            ctx.state.scene.select_object(Some(target.id.clone()));
        }
        let existing = tool.selection.get(&target.id).cloned().unwrap_or_default();
        let already = picked.faces.is_subset(&existing.faces)
            && picked.edges.is_subset(&existing.edges)
            && picked.vertices.is_subset(&existing.vertices)
            && !existing.is_empty();
        let extrude = mods.shift && already;
        {
            let tool = ctx.state.geometry_mut();
            if mods.shift && !already {
                let entry = tool.selection.entry(target.id.clone()).or_default();
                entry.faces.extend(&picked.faces);
                entry.edges.extend(&picked.edges);
                entry.vertices.extend(&picked.vertices);
                return ToolPointerResult::Consumed;
            }
            if !already {
                tool.selection.clear();
                tool.selection.insert(target.id.clone(), picked);
            }
            tool.message = None;
        }
        if target.locked {
            return ToolPointerResult::Consumed;
        }
        let faces = tool_has_faces(ctx.state);
        let kind = drag::kind_for(ctx.state.geometry().manipulator, extrude, faces);
        let dragged = target::selected(ctx.state);
        self.begin_drag(ctx.state, kind, &dragged, point, normal, pointer);
        ToolPointerResult::Consumed
    }

    fn begin_drag(
        &self,
        state: &mut LevelEditorState,
        kind: DragKind,
        targets: &[Target],
        point: DVec3,
        normal: DVec3,
        pointer: DVec2,
    ) {
        let selection = state.geometry().selection;
        let targets = targets
            .iter()
            .filter(|t| !t.locked)
            .filter_map(|t| {
                let elements = selection.get(&t.id).cloned().unwrap_or_default();
                (kind == DragKind::Copy || !elements.is_empty()).then(|| DragTarget {
                    preview: (*t.shape).clone(),
                    target: t.clone(),
                    elements,
                })
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return;
        }
        state.geometry_mut().drag = Some(Drag {
            kind,
            targets,
            start: point,
            start_pointer: pointer,
            axis: normal,
            offset: DVec3::ZERO,
            angle: 0.0,
            factor: 1.0,
            typed: String::new(),
            copies: 1,
            moved: false,
        });
    }

    fn move_drag(&self, event: &ToolPointerEvent, ctx: &mut ToolModeContext) {
        let view = View::new(ctx.camera, ctx.viewport);
        let direction = view.ray(event.norm_x, event.norm_y);
        let pointer = DVec2::new(event.norm_x as f64, event.norm_y as f64) * view.size;
        let tool = ctx.state.geometry();
        let Some(mut drag) = tool.drag.clone() else {
            return;
        };
        if !drag.moved && pointer.distance(drag.start_pointer) < DRAG_START {
            return;
        }
        drag.moved = true;
        let grid = tool.numbers.grid;
        let typed: Option<f64> = drag.typed.parse().ok();
        match drag.kind {
            DragKind::Push => {
                let t = pick::closest_on_line(view.eye, direction, drag.start, drag.axis);
                let t = typed.map_or_else(|| snap(t, grid), |v| v * t.signum());
                drag.offset = drag.axis * t;
            }
            DragKind::Extrude if drag.axis.y.abs() < 0.99 || tool.element == Element::Face => {
                let t = pick::closest_on_line(view.eye, direction, drag.start, drag.axis);
                let t = typed.map_or_else(|| snap(t, grid), |v| v * t.signum());
                drag.offset = drag.axis * t;
            }
            DragKind::Move | DragKind::Copy | DragKind::Extrude => {
                // The ground plane, or a plane facing the camera with Ctrl.
                let normal = if event.holding_mods.control {
                    let f = view.forward();
                    DVec3::new(f.x, 0.0, f.z).normalize_or(DVec3::Z)
                } else {
                    DVec3::Y
                };
                if let Some(p) = pick::ray_plane(view.eye, direction, drag.start, normal) {
                    let mut offset = snap_point(p - drag.start, grid);
                    if tool.snap_to_corner {
                        let others = target::all(ctx.state);
                        if let Some((_, _, corner)) =
                            pick::vertex(&others, &view, pointer, REACH * 2.0, true)
                        {
                            offset = corner - drag.start;
                        }
                    }
                    if let Some(length) = typed {
                        offset = offset.normalize_or_zero() * length;
                    }
                    drag.offset = offset;
                }
            }
            DragKind::Rotate => {
                let degrees = (pointer.x - drag.start_pointer.x) as f32 * TURN_PER_PIXEL;
                drag.angle = typed.map_or_else(|| (degrees / 15.0).round() * 15.0, |v| v as f32);
            }
            DragKind::Scale => {
                let factor = 1.0 + (pointer.x - drag.start_pointer.x) as f32 / 200.0;
                drag.factor = typed.map_or(factor.max(0.05), |v| v as f32);
            }
        }
        ctx.state.geometry_mut().drag = Some(drag);
        drag::update(ctx.state);
    }

    fn move_draft(&self, event: &ToolPointerEvent, ctx: &mut ToolModeContext) {
        let view = View::new(ctx.camera, ctx.viewport);
        let direction = view.ray(event.norm_x, event.norm_y);
        let tool = ctx.state.geometry();
        let all = target::all(ctx.state);
        let grid = tool.numbers.grid;
        let base = tool.draft.points.first().map(|&p| DVec3::from_array(p));
        if tool.draft.raising {
            // The height follows the pointer on a vertical line at the base.
            if let Some(&last) = tool.draft.points.last() {
                let t =
                    pick::closest_on_line(view.eye, direction, DVec3::from_array(last), DVec3::Y);
                let height = snap(t, grid).max(grid.max(0.05) as f64) as f32;
                ctx.state.geometry_mut().draft.height = height;
            }
            return;
        }
        let cursor = match (tool.tool, base, &tool.draft.face) {
            (Tool::Opening, Some(base), Some((_, _, normal))) => {
                pick::ray_plane(view.eye, direction, base, DVec3::from_array(*normal))
            }
            (_, Some(base), _) if tool.tool != Tool::Polygon => {
                pick::ray_plane(view.eye, direction, base, DVec3::Y)
            }
            _ => ground(&all, &view, direction),
        };
        let Some(cursor) = cursor else {
            return;
        };
        let cursor = snap_point(cursor, grid).to_array();
        let dragging = event.kind == PointerKind::Drag;
        let draft = &mut ctx.state.geometry_mut().draft;
        draft.cursor = Some(cursor);
        if dragging
            && draft.points.len() == 2
            && !(tool.tool == Tool::Opening && tool.preset.is_some())
            && !matches!(
                tool.tool,
                Tool::Polygon | Tool::Clip | Tool::Measure | Tool::Cut
            )
        {
            draft.points[1] = cursor;
        }
    }

    fn release(&self, ctx: &mut ToolModeContext) -> ToolPointerResult {
        let tool = ctx.state.geometry();
        if tool.drag.is_some() {
            self.end_drag(ctx.state);
            return ToolPointerResult::Consumed;
        }
        match tool.tool {
            Tool::Block | Tool::Stairs | Tool::Ramp | Tool::Cylinder | Tool::Arch => {
                if let (Some(a), Some(b)) = (tool.draft.points.first(), tool.draft.points.get(1))
                    && (a[0] - b[0]).abs() > 0.01
                    && (a[2] - b[2]).abs() > 0.01
                    && !tool.draft.raising
                {
                    ctx.state.geometry_mut().draft.raising = true;
                    // Only a block takes its height from the pointer.
                    if tool.tool != Tool::Block {
                        self.commit_box(ctx.state);
                    }
                }
                ToolPointerResult::Consumed
            }
            Tool::Opening => {
                if tool.draft.points.len() == 2 {
                    self.commit_opening(ctx.state);
                }
                ToolPointerResult::Consumed
            }
            Tool::Select => ToolPointerResult::PassThrough,
            _ => ToolPointerResult::Consumed,
        }
    }

    fn end_drag(&self, state: &mut LevelEditorState) {
        let Some(drag) = state.geometry().drag else {
            return;
        };
        if !drag.moved {
            state.geometry_mut().drag = None;
            return;
        }
        if drag.kind != DragKind::Copy {
            drag::finish(state);
            return;
        }
        state.geometry_mut().drag = None;
        let mut add = Vec::new();
        for t in &drag.targets {
            let world = state.scene.world();
            let object = ui_level_editor::scene_edit::objects::get_all_objects(&world)
                .into_iter()
                .find(|o| o.id == t.target.id);
            drop(world);
            let Some(object) = object else { continue };
            for i in 1..=drag.copies {
                let p = DVec3::from_array(object.transform.position) + drag.offset * i as f64;
                add.push((
                    format!("{} copy {i}", object.name),
                    t.target.component.clone(),
                    p.to_array(),
                    object.transform.rotation,
                ));
            }
        }
        commands::write_components(state, "copy", Vec::new(), add);
    }

    fn commit_box(&self, state: &mut LevelEditorState) {
        let tool = state.geometry();
        let (Some(a), Some(b)) = (tool.draft.points.first(), tool.draft.points.get(1)) else {
            return;
        };
        let (a, b) = (DVec3::from_array(*a), DVec3::from_array(*b));
        let (width, depth) = ((b.x - a.x).abs() as f32, (b.z - a.z).abs() as f32);
        let height = tool.draft.height.max(0.05);
        let numbers = &tool.numbers;
        let (name, primitive) = match tool.tool {
            Tool::Stairs => (
                t!("Geometry.Name.stairs"),
                Primitive::Stairs {
                    width,
                    height,
                    depth,
                    steps: steps_for(height, numbers.step_height),
                },
            ),
            Tool::Ramp => (
                t!("Geometry.Name.ramp"),
                Primitive::Ramp {
                    width,
                    height,
                    depth,
                },
            ),
            Tool::Cylinder => (
                t!("Geometry.Name.cylinder"),
                Primitive::Cylinder {
                    radius: width.min(depth) / 2.0,
                    height,
                    sides: numbers.sides,
                },
            ),
            Tool::Arch => {
                let opening_width = width * 0.6;
                (
                    t!("Geometry.Name.arch"),
                    Primitive::Arch {
                        width,
                        height,
                        depth: depth.max(0.1),
                        opening_width,
                        opening_height: (height * 0.75).max(opening_width / 2.0),
                        segments: (numbers.sides / 2).max(4),
                    },
                )
            }
            _ => (
                t!("Geometry.Name.block"),
                Primitive::Block {
                    size: [width, height, depth],
                },
            ),
        };
        let position = [(a.x + b.x) / 2.0, a.y, (a.z + b.z) / 2.0];
        let result = target::create_primitive(state, &name, &primitive, position);
        let tool = state.geometry_mut();
        tool.draft = Draft::default();
        match result {
            Ok(_) => tool.message = None,
            Err(error) => tool.message = Some(error),
        }
    }

    fn commit_polygon(&self, state: &mut LevelEditorState) {
        let tool = state.geometry();
        let points = &tool.draft.points;
        if points.len() < 3 {
            return;
        }
        let n = points.len() as f64;
        let centre = points
            .iter()
            .fold(DVec3::ZERO, |s, &p| s + DVec3::from_array(p))
            / n;
        let base = DVec3::from_array(points[0]).y;
        let primitive = Primitive::Prism {
            points: points
                .iter()
                .map(|p| [(p[0] - centre.x) as f32, (p[2] - centre.z) as f32])
                .collect(),
            height: tool.draft.height.max(0.05),
        };
        let result = target::create_primitive(
            state,
            &t!("Geometry.Name.shape"),
            &primitive,
            [centre.x, base, centre.z],
        );
        let tool = state.geometry_mut();
        tool.draft = Draft::default();
        tool.message = result.err();
    }

    /// Cuts the drawn rectangle through every wall behind it.
    fn commit_opening(&self, state: &mut LevelEditorState) {
        let tool = state.geometry();
        let (Some(a), Some(b), Some((_, _, normal))) = (
            tool.draft.points.first(),
            tool.draft.points.get(1),
            tool.draft.face.clone(),
        ) else {
            return;
        };
        state.geometry_mut().draft = Draft::default();
        let (a, b, n) = (
            DVec3::from_array(*a),
            DVec3::from_array(*b),
            DVec3::from_array(normal),
        );
        let b_y = b.y;
        // Seen from the front, `across x up` points at the viewer.
        let right = DVec3::Y.cross(n).normalize_or_zero();
        let (ua, ub) = (a.dot(right), b.dot(right));
        let (width, height) = ((ub - ua).abs(), (b.y - a.y).abs());
        if width < 0.05 || height < 0.05 {
            return;
        }
        let corner = a + right * (ua.min(ub) - ua) - DVec3::Y * (a.y - a.y.min(b.y));
        let single = |v: DVec3| [v.x as f32, v.y as f32, v.z as f32];
        let opening = Opening {
            corner: single(corner),
            across: single(right * width),
            up: single(DVec3::Y * height),
            depth: tool.numbers.opening_depth,
        };
        let player = tool.player;
        let targets = target::all(state);
        let shapes: Vec<(&Shape, Placement)> = targets
            .iter()
            .map(|t| {
                let rotation = DMat3::from_cols(
                    t.matrix.x_axis.truncate().normalize_or_zero(),
                    t.matrix.y_axis.truncate().normalize_or_zero(),
                    t.matrix.z_axis.truncate().normalize_or_zero(),
                );
                (
                    &*t.shape,
                    Placement {
                        rotation: rotation.to_cols_array_2d(),
                        origin: t.matrix.w_axis.truncate().to_array(),
                    },
                )
            })
            .collect();
        match cut_opening(&shapes, &opening) {
            Ok(cut) => {
                let writes: Vec<(String, GeometryComponent)> = targets
                    .iter()
                    .zip(cut)
                    .filter(|(t, shape)| !t.locked && *shape != *t.shape)
                    .filter_map(|(t, shape)| {
                        Some((t.id.clone(), target::with_shape(&t.component, &shape).ok()?))
                    })
                    .collect();
                commands::write_components(state, "opening", writes, Vec::new());
                // The sill is measured from the bottom of the wall drawn on.
                let bottom = tool.draft.face.as_ref().and_then(|(id, face, _)| {
                    let target = targets.iter().find(|t| &t.id == id)?;
                    target
                        .shape
                        .faces()
                        .get(face)?
                        .outline
                        .iter()
                        .map(|v| target.world_point(target.shape.vertices()[v]).y)
                        .reduce(f64::min)
                });
                let sill = bottom.map_or(0.0, |b| (a.y.min(b_y) - b).max(0.0));
                state.geometry_mut().last_opening =
                    Some([width as f32, height as f32, sill as f32]);
                // A warning, never a refusal.
                let fits = height >= player.height as f64 && width >= 2.0 * player.radius as f64;
                state.geometry_mut().message = (!fits && a.y.min(b.y) < 0.1)
                    .then(|| t!("Geometry.Message.PlayerWontFit").to_string());
            }
            Err(refusal) => state.geometry_mut().message = Some(refusal.to_string()),
        }
    }

    fn commit_clip(&self, state: &mut LevelEditorState, view: &View) {
        let tool = state.geometry();
        let (Some(a), Some(b)) = (tool.draft.points.first(), tool.draft.points.get(1)) else {
            return;
        };
        let (a, b) = (DVec3::from_array(*a), DVec3::from_array(*b));
        state.geometry_mut().draft = Draft::default();
        let Some(mut normal) = (b - a).cross(DVec3::Y).try_normalize() else {
            return;
        };
        // The side towards the camera goes.
        if (view.eye - a).dot(normal) < 0.0 {
            normal = -normal;
        }
        for target in target::selected(state) {
            let point = target.local_point(a);
            let n = target.local_vector(normal);
            let op = Operation::Clip {
                point: [point.x as f32, point.y as f32, point.z as f32],
                normal: n,
                cap: true,
            };
            if let Err(refusal) = target::edit(state, &target.id, &op) {
                state.geometry_mut().message = Some(refusal.to_string());
            }
        }
        commands::prune_selection(state);
    }

    fn press_cut(&self, state: &mut LevelEditorState, view: &View, pointer: DVec2) {
        let tool = state.geometry();
        let targets = target::selected(state);
        let Some((i, edge, t)) = pick::edge(&targets, view, pointer, REACH, tool.xray) else {
            return;
        };
        let target = &targets[i];
        let point = target
            .world_point(target.shape.vertices()[&edge.0])
            .lerp(target.world_point(target.shape.vertices()[&edge.1]), t);
        let t = t.clamp(0.02, 0.98) as f32;
        let first = tool.cut_from.clone();
        match first {
            Some((id, from, at)) if id == target.id && from != edge => {
                let op = Operation::Cut {
                    from: (from, at),
                    to: (edge, t),
                };
                let result = target::edit(state, &id, &op);
                let tool = state.geometry_mut();
                tool.cut_from = None;
                tool.draft = Draft::default();
                tool.message = result.err().map(|r| r.to_string());
            }
            _ => {
                let tool = state.geometry_mut();
                tool.cut_from = Some((target.id.clone(), edge, t));
                tool.draft = Draft {
                    points: vec![point.to_array()],
                    ..Draft::default()
                };
            }
        }
    }

    /// Escape steps back once.
    fn step_back(&self, state: &mut LevelEditorState) -> bool {
        let tool = state.geometry();
        if tool.search.is_some() {
            state.geometry_mut().search = None;
        } else if tool.drag.is_some() {
            drag::cancel(state);
        } else if !tool.draft.points.is_empty() {
            let tool = state.geometry_mut();
            tool.draft = Draft::default();
            tool.cut_from = None;
        } else if tool.tool != Tool::Select {
            state.geometry_mut().tool = Tool::Select;
        } else if tool.selection.values().any(|e| !e.is_empty()) {
            state.geometry_mut().selection.clear();
        } else if tool.element != Element::Object {
            state.geometry_mut().element = Element::Object;
        } else {
            state.editor.requested_tool_mode = Some(ToolModeId::LEVEL_EDIT);
        }
        true
    }

    /// A digit or the point typed during a drag sets the distance.
    fn type_into_drag(&self, state: &mut LevelEditorState, key: &str) -> bool {
        let Some(mut drag) = state.geometry().drag else {
            return false;
        };
        match key {
            "enter" => {
                state
                    .geometry_mut()
                    .drag
                    .iter_mut()
                    .for_each(|d| d.moved = true);
                self.end_drag(state);
                return true;
            }
            "backspace" => {
                drag.typed.pop();
            }
            k if k.len() == 1 && (k.as_bytes()[0].is_ascii_digit() || k == "." || k == "-") => {
                if drag.kind == DragKind::Copy {
                    drag.copies = k.parse().unwrap_or(drag.copies).max(1);
                } else {
                    drag.typed.push_str(k);
                }
            }
            _ => return false,
        }
        drag.moved = true;
        // A typed distance keeps the drag's direction.
        if let Ok(length) = drag.typed.parse::<f64>() {
            match drag.kind {
                DragKind::Rotate => drag.angle = length as f32,
                DragKind::Scale => drag.factor = length as f32,
                _ => {
                    let direction = drag
                        .offset
                        .try_normalize()
                        .unwrap_or(drag.axis.normalize_or(DVec3::Y));
                    drag.offset = direction * length;
                }
            }
        }
        state.geometry_mut().drag = Some(drag);
        drag::update(state);
        true
    }

    /// Enter with the polygon tool: closes the outline, or finishes the shape
    /// being raised.
    pub(crate) fn finish_polygon(state: &mut LevelEditorState) -> bool {
        let tool = state.geometry();
        if tool.tool != Tool::Polygon {
            return false;
        }
        if tool.draft.raising {
            Self.commit_polygon(state);
        } else if tool.draft.points.len() >= 3 {
            let height = tool.numbers.height;
            let draft = &mut state.geometry_mut().draft;
            draft.raising = true;
            draft.height = height;
        }
        true
    }

    pub(crate) fn set_tool(state: &mut LevelEditorState, tool: Tool) {
        let current = state.geometry_mut();
        current.tool = tool;
        current.draft = Draft::default();
        current.cut_from = None;
        current.message = None;
    }
}

fn tool_has_faces(state: &LevelEditorState) -> bool {
    state
        .geometry()
        .selection
        .values()
        .any(|e| !e.faces.is_empty())
}

/// Sets what a click selects, keeping what makes sense.
pub fn set_element(state: &mut LevelEditorState, element: Element) {
    let tool = state.geometry_mut();
    if tool.element != element {
        tool.element = element;
        tool.selection.clear();
    }
    tool.tool = Tool::Select;
    tool.draft = Draft::default();
}

impl ToolMode for GeometryMode {
    fn id(&self) -> ToolModeId {
        GEOMETRY_MODE
    }

    fn label(&self) -> String {
        t!("Geometry.Mode").to_string()
    }

    fn icon(&self) -> ui::IconName {
        ui::IconName::Cube
    }

    fn description(&self) -> String {
        t!("Geometry.ModeDescription").to_string()
    }

    fn layout(&self) -> ModeLayout {
        ModeLayout {
            show_right_dock: true,
            dock_width: Some(380.0),
        }
    }

    fn build_panels(
        &self,
        ctx: &mut ModePanelContext<'_, '_>,
    ) -> Vec<Arc<dyn ui::dock::PanelView>> {
        let state = ctx.state.clone();
        let owner = ctx.owner.clone();
        let panel = {
            let window = &mut *ctx.window;
            ctx.cx
                .new(|cx| crate::panel::GeometryPanel::new(state, owner, window, cx))
        };
        vec![Arc::new(panel)]
    }

    fn on_mode_entered(&mut self, ctx: &mut ToolModeContext) {
        commands::prune_selection(ctx.state);
        crate::overlay::refresh_player(ctx.state);
        crate::presets::refresh(ctx.state);
        crate::hotspots::read_ahead();
    }

    fn on_mode_exited(&mut self, ctx: &mut ToolModeContext) {
        drag::cancel(ctx.state);
        crate::handle::remove(ctx.state);
        // The level outside the tool shows whole shapes.
        crate::view::clear_sections(ctx.state);
        let tool = ctx.state.geometry_mut();
        tool.draft = Draft::default();
        tool.cut_from = None;
        tool.message = None;
    }

    fn overlay(&self, state: &LevelEditorState) -> ToolOverlay {
        crate::overlay::overlay(state)
    }

    fn status(&self, ctx: &ToolModeContext) -> Option<StatusReadout> {
        let tool = ctx.state.geometry();
        let text = tool.message.clone().unwrap_or_else(|| {
            t!(match tool.tool {
                Tool::Select => "Geometry.Hint.Select",
                Tool::Block => "Geometry.Hint.Block",
                Tool::Polygon => "Geometry.Hint.Polygon",
                Tool::Opening => "Geometry.Hint.Opening",
                Tool::Cut => "Geometry.Hint.Cut",
                Tool::Clip => "Geometry.Hint.Clip",
                Tool::Measure => "Geometry.Hint.Measure",
                Tool::Stairs | Tool::Ramp | Tool::Cylinder | Tool::Arch =>
                    "Geometry.Hint.Footprint",
            })
            .to_string()
        });
        Some(StatusReadout {
            text,
            tooltip: None,
        })
    }

    fn on_pointer(
        &mut self,
        event: &ToolPointerEvent,
        ctx: &mut ToolModeContext,
    ) -> ToolPointerResult {
        let result = self.pointer(event, ctx);
        crate::handle::sync(ctx.state);
        result
    }

    fn on_key(&mut self, key: &gpui::Keystroke, ctx: &mut ToolModeContext) -> bool {
        // The rest of the mode's keys are bound actions ([`crate::keys`]).
        let state = &mut *ctx.state;
        if state.geometry().drag.is_none() || key.modifiers.modified() {
            return false;
        }
        if key.key == "v" {
            state.geometry_mut().snap_to_corner = true;
            return true;
        }
        self.type_into_drag(state, &key.key)
    }

    fn key_context(&self, state: &LevelEditorState) -> &'static str {
        if state.geometry().drag.is_some() {
            crate::keys::DRAG_CONTEXT
        } else {
            crate::keys::CONTEXT
        }
    }

    fn on_key_up(&mut self, key: &gpui::Keystroke, ctx: &mut ToolModeContext) {
        if key.key == "v" && ctx.state.geometry().snap_to_corner {
            ctx.state.geometry_mut().snap_to_corner = false;
        }
    }

    fn on_command(&mut self, command: EditorCommand, ctx: &mut ToolModeContext) -> bool {
        let state = &mut *ctx.state;
        match command {
            EditorCommand::Cancel => self.step_back(state),
            EditorCommand::Delete => {
                let tool = state.geometry();
                if tool.element == Element::Object || tool.selection.values().all(|e| e.is_empty())
                {
                    return false;
                }
                if tool.selection.values().any(|e| !e.faces.is_empty()) {
                    commands::run(state, Command::Delete);
                } else {
                    commands::run(state, Command::Dissolve);
                }
                true
            }
            EditorCommand::Duplicate => false,
        }
    }

    fn context_menu(&self, state: &LevelEditorState) -> Vec<ToolMenuItem> {
        let tool = state.geometry();
        if tool.element == Element::Object || tool.tool != Tool::Select {
            return Vec::new();
        }
        let wanted: &[Command] = match tool.element {
            Element::Face => &[
                Command::Extrude,
                Command::Inset,
                Command::Bridge,
                Command::Detach,
                Command::Flip,
                Command::Fit,
                Command::CopyAlignment,
                Command::ApplyAlignment,
            ],
            Element::Edge => &[
                Command::InsertLoop,
                Command::Bevel,
                Command::Extrude,
                Command::Dissolve,
                Command::SelectLoop,
                Command::SelectRing,
                Command::HardEdge,
                Command::SoftEdge,
            ],
            _ => &[
                Command::Connect,
                Command::Merge,
                Command::Dissolve,
                Command::SoftMove,
            ],
        };
        let mut items: Vec<ToolMenuItem> = wanted
            .iter()
            .filter_map(|&c| commands::entry_for(c))
            .map(|e| {
                let reason = commands::unavailable(state, e);
                ToolMenuItem {
                    id: e.id,
                    enabled: reason.is_none(),
                    label: match reason {
                        Some(r) => format!("{} ({r})", commands::label(e.id)),
                        None => commands::label(e.id),
                    },
                }
            })
            .collect();
        items.push(ToolMenuItem {
            id: "",
            label: String::new(),
            enabled: true,
        });
        items.push(ToolMenuItem {
            id: "all",
            label: t!("Geometry.AllOperations").to_string(),
            enabled: true,
        });
        items
    }

    fn on_menu(&mut self, id: &str, ctx: &mut ToolModeContext) {
        if id == "all" {
            ctx.state.geometry_mut().search = Some(String::new());
            return;
        }
        if let Some(entry) = commands::TABLE.iter().find(|e| e.id == id) {
            commands::run(ctx.state, entry.command);
        }
    }

    fn clone_box(&self) -> Box<dyn ToolMode> {
        Box::new(*self)
    }
}
