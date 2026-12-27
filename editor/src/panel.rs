//! The Geometry tool's panel: the tools and element kinds as icon grids, the
//! active tool's numbers, the operations that fit the selection ahead of the
//! rest (dimmed with the reason), and the surface in a section of its own.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::*;
use rust_i18n::t;
use ui::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState, TextInput},
    v_flex,
};
use ui_level_editor::extend::panel_kit;
use ui_level_editor::{LevelEditorPanel, LevelEditorState, ToolModeId};

use crate::commands::{self, Command, Selected, TABLE};
use crate::mode::set_element;
use crate::state::{Element, GeometryStateExt as _, Manipulator, Numbers, Tool};
use crate::target::{self, Target};

type SharedState = Arc<parking_lot::RwLock<LevelEditorState>>;
type Read = fn(&Numbers) -> f32;
type Write = fn(&mut Numbers, f32);

fn keyed(label: String, key: &str) -> String {
    if key.is_empty() {
        label
    } else {
        format!("{label} ({key})")
    }
}

const TOOLS: [(Tool, &str, IconName); 11] = [
    (Tool::Select, "Select", IconName::CursorPointer),
    (Tool::Block, "Block", IconName::Cube),
    (Tool::Polygon, "Polygon", IconName::Pentagon),
    (Tool::Stairs, "Stairs", IconName::Leaderboard),
    (Tool::Ramp, "Ramp", IconName::Triangle),
    (Tool::Cylinder, "Cylinder", IconName::Cylinder),
    (Tool::Arch, "Arch", IconName::Bridge3d),
    (Tool::Opening, "Opening", IconName::FrameSimple),
    (Tool::Cut, "Cut", IconName::Scissor),
    (Tool::Clip, "Clip", IconName::Cut),
    (Tool::Measure, "Measure", IconName::Ruler),
];

/// The operations of the surface section.
const SURFACE: [Command; 20] = [
    Command::Fit,
    Command::JustifyLeft,
    Command::JustifyCentre,
    Command::JustifyRight,
    Command::AlignWorld,
    Command::Wrap,
    Command::FollowQuads,
    Command::RotateTexture,
    Command::ScaleTextureUp,
    Command::ScaleTextureDown,
    Command::NudgeLeft,
    Command::NudgeRight,
    Command::NudgeUp,
    Command::NudgeDown,
    Command::CopyAlignment,
    Command::ApplyAlignment,
    Command::ReplaceMaterial,
    Command::ApplyHotspot,
    Command::ShuffleHotspot,
    Command::Refit,
];

/// The numbers that matter to `tool` now.
fn numbers_of(
    tool: Tool,
    selected: Selected,
    soft: bool,
    cut_away: bool,
    sweep: bool,
) -> Vec<&'static str> {
    let mut keys = vec!["Grid"];
    match tool {
        Tool::Block | Tool::Polygon | Tool::Ramp => keys.push("Height"),
        Tool::Stairs => keys.extend(["Height", "StepHeight"]),
        Tool::Cylinder | Tool::Arch => keys.extend(["Height", "Sides"]),
        Tool::Select => {
            if selected.faces || selected.edges {
                keys.push("Extrude");
            }
            if selected.faces {
                keys.push("Inset");
            }
            if selected.edges {
                keys.push("Bevel");
            }
            if selected.objects > 0 {
                keys.extend(["Hollow", "Thicken"]);
            }
            if soft {
                keys.push("SoftRadius");
            }
        }
        Tool::Opening | Tool::Cut | Tool::Clip | Tool::Measure => {}
    }
    if sweep {
        keys.push("SweepWidth");
        if !keys.contains(&"Height") {
            keys.push("Height");
        }
    }
    if cut_away {
        keys.push("CutHeight");
    }
    keys
}

/// The numbers the panel edits: locale key, read, write and their limits.
const NUMBERS: [(&str, Read, Write, f32, f32); 12] = [
    ("Grid", |n| n.grid, |n, v| n.grid = v, 0.0, 10.0),
    ("Height", |n| n.height, |n, v| n.height = v, 0.05, 100.0),
    (
        "StepHeight",
        |n| n.step_height,
        |n, v| n.step_height = v,
        0.02,
        2.0,
    ),
    (
        "Sides",
        |n| n.sides as f32,
        |n, v| n.sides = v as u32,
        3.0,
        128.0,
    ),
    ("Hollow", |n| n.hollow, |n, v| n.hollow = v, 0.01, 10.0),
    ("Inset", |n| n.inset, |n, v| n.inset = v, 0.01, 10.0),
    ("Bevel", |n| n.bevel, |n, v| n.bevel = v, 0.01, 10.0),
    ("Thicken", |n| n.thicken, |n, v| n.thicken = v, -10.0, 10.0),
    (
        "Extrude",
        |n| n.extrude,
        |n, v| n.extrude = v,
        -100.0,
        100.0,
    ),
    (
        "SoftRadius",
        |n| n.soft_radius,
        |n, v| n.soft_radius = v,
        0.1,
        50.0,
    ),
    (
        "SweepWidth",
        |n| n.sweep_width,
        |n, v| n.sweep_width = v,
        0.02,
        20.0,
    ),
    (
        "CutHeight",
        |n| n.cut_height,
        |n, v| n.cut_height = v,
        0.1,
        100.0,
    ),
];

pub(crate) struct GeometryPanel {
    owner: WeakEntity<LevelEditorPanel>,
    state: SharedState,
    focus_handle: FocusHandle,
    pump_started: bool,
    seen: (u64, u64),
    /// Hotspot sheets saved in the editor, as last seen.
    saves: u64,
    sections: crate::view::Sections,
    numbers: HashMap<&'static str, (Entity<InputState>, Subscription)>,
    search: Entity<InputState>,
    _search: Subscription,
    surface_open: bool,
}

impl GeometryPanel {
    pub(crate) fn new(
        state: SharedState,
        owner: WeakEntity<LevelEditorPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("Geometry.AllOperations").to_string())
        });
        let shared = state.clone();
        let _search = cx.subscribe_in(
            &search,
            window,
            move |_, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).text().to_string();
                    shared.write().geometry_mut().search = (!text.is_empty()).then_some(text);
                    cx.notify();
                }
            },
        );
        Self {
            owner,
            state,
            focus_handle: cx.focus_handle(),
            pump_started: false,
            seen: (0, 0),
            saves: crate::hotspots::saves(),
            sections: Default::default(),
            numbers: HashMap::new(),
            search,
            _search,
            surface_open: false,
        }
    }

    fn start_pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pump_started {
            return;
        }
        self.pump_started = true;
        ui_level_editor::extend::spawn_frame_pump(&cx.entity(), window, |this, _, cx| {
            // A rebuilt shape has a new part, which the cut-away view takes.
            {
                let mut state = this.state.write();
                // Only while the tool is on: it removes its handle when left.
                if state.editor.tool_mode_registry.selected_id().0 == crate::GEOMETRY_MODE.0 {
                    crate::handle::sync(&mut state);
                }
                this.sections.follow(&mut state);
            }
            if this.saves != crate::hotspots::saves() {
                this.saves = crate::hotspots::saves();
                crate::problems::publish(&this.state.read());
                cx.notify();
            }
            let seen = {
                let state = this.state.read();
                (state.geometry().revision, state.scene.rebuild_epoch)
            };
            if seen != this.seen {
                this.seen = seen;
                // The grids write the state alone: the viewport follows here.
                let _ = this.owner.update(cx, |_, cx| cx.notify());
                cx.notify();
            }
        });
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: String,
        chosen: bool,
        reason: Option<String>,
        apply: impl Fn(&mut LevelEditorState) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.state.clone();
        let owner = self.owner.clone();
        let button = Button::new(id.into())
            .label(label)
            .small()
            .disabled(reason.is_some());
        let button = if chosen {
            button.primary()
        } else {
            button.ghost()
        };
        let button = match reason {
            Some(reason) => button.tooltip(reason),
            None => button,
        };
        button
            .on_click(cx.listener(move |_, _, _, cx| {
                apply(&mut state.write());
                // The viewport shows the change too.
                let _ = owner.update(cx, |_, cx| cx.notify());
                cx.notify();
            }))
            .into_any_element()
    }

    fn command(&self, command: Command, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entry = commands::entry_for(command)?;
        // A key the user can change is shown as it is bound now.
        let bound = crate::keys::shown(entry.id, cx);
        let key = if bound.is_empty() && !crate::keys::SHORTCUTS.iter().any(|s| s.shows == entry.id)
        {
            entry.key.to_string()
        } else {
            bound
        };
        let reason = commands::unavailable(&self.state.read(), entry);
        let label = keyed(commands::label(entry.id), &key);
        Some(self.button(
            entry.id,
            label,
            false,
            reason,
            move |state| commands::run(state, command),
            cx,
        ))
    }

    fn row(&self, title: &str, children: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        v_flex()
            .w_full()
            .gap_1()
            .child(panel_kit::section(
                &theme,
                crate::text(format!("Geometry.Section.{title}")),
            ))
            .child(h_flex().flex_wrap().gap_1().children(children))
            .into_any_element()
    }

    fn number(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (key, read, write, min, max) = NUMBERS[index];
        let value = format!("{}", read(&self.state.read().geometry().numbers));
        if !self.numbers.contains_key(key) {
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value.clone(), window, cx);
                input
            });
            let state = self.state.clone();
            let subscription = cx.subscribe_in(
                &input,
                window,
                move |_, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        if let Ok(v) = input.read(cx).text().to_string().trim().parse::<f32>()
                            && v.is_finite()
                        {
                            write(&mut state.write().geometry_mut().numbers, v.clamp(min, max));
                        }
                        cx.notify();
                    }
                },
            );
            self.numbers.insert(key, (input, subscription));
        }
        let input = &self.numbers[key].0;
        if input.read(cx).text().to_string() != value
            && !input.read(cx).focus_handle(cx).is_focused(window)
        {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .child(crate::text(format!("Geometry.Number.{key}"))),
            )
            .child(div().w(px(100.)).child(TextInput::new(input).small()))
            .into_any_element()
    }

    /// The selected shapes' fullness and what is wrong with them.
    fn shapes(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let targets = target::selected(&self.state.read());
        let (scaled, concave) = {
            let state = self.state.read();
            let world = state.scene.world();
            (
                targets.iter().any(Target::is_scaled),
                targets.iter().any(|t| t.needs_convex(&world)),
            )
        };
        let mut lines = Vec::new();
        for target in &targets {
            let full = target.fullness();
            lines.push(format!(
                "{}: {} {}, {:.0}% {}",
                target.id,
                target.shape.faces().len(),
                t!("Geometry.Faces"),
                full * 100.0,
                t!("Geometry.Full"),
            ));
            for warning in target.warnings() {
                lines.push(crate::problems::warning_text(warning));
            }
        }
        let mut offers = Vec::new();
        if scaled {
            lines.push(t!("Geometry.Offer.Scaled").to_string());
            offers.extend(self.command(Command::ApplyScale, cx));
        }
        if concave {
            lines.push(t!("Geometry.Offer.Convex").to_string());
            offers.extend(self.command(Command::ConvexCollision, cx));
        }
        v_flex()
            .gap_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(lines.into_iter().map(|l| div().child(l)))
            .child(h_flex().flex_wrap().gap_1().children(offers))
            .into_any_element()
    }
}

impl EventEmitter<ui::dock::PanelEvent> for GeometryPanel {}
ui_common::panel_boilerplate!(GeometryPanel);

impl Render for GeometryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start_pump(window, cx);
        let theme = cx.theme().clone();
        let tool = self.state.read().geometry();
        let selected = Selected::of(&self.state.read());

        let tools = panel_kit::tool_grid(
            &theme,
            self.state.clone(),
            TOOLS
                .iter()
                .map(|(t, id, icon)| {
                    let t = *t;
                    panel_kit::ToolSpec {
                        id,
                        icon: icon.clone(),
                        label: crate::text(format!("Geometry.Tool.{id}")),
                        active: tool.tool == t,
                        apply: Arc::new(move |state| {
                            let tool = state.geometry_mut();
                            tool.tool = t;
                            tool.draft = Default::default();
                            tool.cut_from = None;
                            tool.message = None;
                        }),
                    }
                })
                .collect(),
        );
        // The chosen tool's key, as it is bound now.
        let key = TOOLS
            .iter()
            .find(|(t, ..)| *t == tool.tool)
            .map(|(_, id, _)| {
                let key = crate::keys::shown(&format!("Tool.{id}"), cx);
                keyed(crate::text(format!("Geometry.Tool.{id}")), &key)
            });
        let can_sweep = crate::sweep::can_sweep(&self.state.read());
        let sweep = self.button(
            "tool-sweep",
            t!("Geometry.Tool.Sweep").to_string(),
            false,
            (!can_sweep).then(|| t!("Geometry.Needs.Spline").to_string()),
            crate::sweep::create,
            cx,
        );

        let elements = panel_kit::tool_grid(
            &theme,
            self.state.clone(),
            [
                (Element::Vertex, "Vertex", IconName::SelectPoint3d),
                (Element::Edge, "Edge", IconName::SelectEdge3d),
                (Element::Face, "Face", IconName::SelectFace3d),
                (Element::Object, "Object", IconName::BoxIso),
            ]
            .into_iter()
            .map(|(element, id, icon)| panel_kit::ToolSpec {
                id,
                icon,
                label: crate::text(format!("Geometry.Element.{id}")),
                active: tool.element == element,
                apply: Arc::new(move |state| set_element(state, element)),
            })
            .collect(),
        );

        // What a drag does matters with the Select tool alone.
        let drag_row = (tool.tool == Tool::Select).then(|| {
            let manipulators: Vec<_> = [
                (Manipulator::Push, "Push"),
                (Manipulator::Move, "Move"),
                (Manipulator::Rotate, "Rotate"),
                (Manipulator::Scale, "Scale"),
            ]
            .into_iter()
            .map(|(m, id)| {
                let key = crate::keys::shown(&format!("Manipulator.{id}"), cx);
                self.button(
                    format!("manipulator-{id}"),
                    keyed(crate::text(format!("Geometry.Manipulator.{id}")), &key),
                    tool.manipulator == m,
                    None,
                    move |state| crate::keys::set_manipulator(state, m),
                    cx,
                )
            })
            .collect();
            self.row("Drag", manipulators, cx)
        });

        let toggles: Vec<_> = [
            (
                "XRay",
                tool.xray,
                (|s: &mut LevelEditorState| {
                    let t = s.geometry_mut();
                    t.xray = !t.xray;
                }) as fn(&mut LevelEditorState),
            ),
            ("Guides", tool.guides, |s| {
                let t = s.geometry_mut();
                t.guides = !t.guides;
            }),
            ("Soft", tool.soft, |s| {
                let t = s.geometry_mut();
                t.soft = !t.soft;
            }),
            ("CutAway", tool.cut_away, |s| {
                let t = s.geometry_mut();
                t.cut_away = !t.cut_away;
            }),
        ]
        .into_iter()
        .map(|(id, on, set)| {
            panel_kit::checkbox_row(
                self.state.clone(),
                format!("toggle-{id}"),
                crate::text(format!("Geometry.Toggle.{id}")),
                on,
                move |state, _| set(state),
            )
            .into_any_element()
        })
        .collect();

        let mut openings = Vec::new();
        if tool.tool == Tool::Opening {
            openings.push(self.button(
                "preset-none",
                t!("Geometry.Preset.Draw").to_string(),
                tool.preset.is_none(),
                None,
                |state| state.geometry_mut().preset = None,
                cx,
            ));
            for (i, preset) in tool.openings.iter().enumerate() {
                openings.push(self.button(
                    format!("preset-{i}"),
                    format!("{} ({} x {})", preset.name, preset.width, preset.height),
                    tool.preset == Some(i),
                    None,
                    move |state| state.geometry_mut().preset = Some(i),
                    cx,
                ));
            }
            openings.push(
                self.button(
                    "preset-keep",
                    t!("Geometry.Preset.Keep").to_string(),
                    false,
                    tool.last_opening
                        .is_none()
                        .then(|| t!("Geometry.Preset.NoneCut").to_string()),
                    crate::presets::keep_last,
                    cx,
                ),
            );
        }
        let openings_row = (!openings.is_empty()).then(|| self.row("Openings", openings, cx));

        let wanted = numbers_of(tool.tool, selected, tool.soft, tool.cut_away, can_sweep);
        let numbers: Vec<_> = (0..NUMBERS.len())
            .filter(|&i| wanted.contains(&NUMBERS[i].0))
            .map(|i| self.number(i, window, cx))
            .collect();

        // The operations outside the surface section: those that fit first.
        let filter = tool.search.clone().unwrap_or_default().to_lowercase();
        let (fitting, others): (Vec<_>, Vec<_>) = TABLE
            .iter()
            .filter(|e| !SURFACE.contains(&e.command))
            .filter(|e| filter.is_empty() || commands::label(e.id).to_lowercase().contains(&filter))
            .partition(|e| selected.fits(e.needs));
        let fitting: Vec<_> = fitting
            .into_iter()
            .filter_map(|e| self.command(e.command, cx))
            .collect();
        let others: Vec<_> = others
            .into_iter()
            .filter_map(|e| self.command(e.command, cx))
            .collect();

        let surface_open = self.surface_open;
        let surface_header = panel_kit::collapsible_header(
            &theme,
            "geometry-surface",
            t!("Geometry.Section.Surface").to_string(),
            !surface_open,
            None,
            cx.listener(|this, _, _, cx| {
                this.surface_open = !this.surface_open;
                cx.notify();
            }),
        );
        let surface_body = surface_open.then(|| {
            let fit = commands::entry_for(Command::Fit).expect("in the table");
            let reason = commands::unavailable(&self.state.read(), fit)
                .filter(|_| tool.element != Element::Object);
            let swatches: Vec<_> = (1u8..=9)
                .map(|n| {
                    self.button(
                        format!("blockout-{n}"),
                        format!("{n}"),
                        false,
                        reason.clone(),
                        move |state| commands::run(state, Command::Blockout(n)),
                        cx,
                    )
                })
                .collect();
            let surface: Vec<_> = SURFACE
                .into_iter()
                .filter_map(|c| self.command(c, cx))
                .collect();
            let fitted = panel_kit::checkbox_row(
                self.state.clone(),
                "toggle-KeepFitted".to_string(),
                crate::text("Geometry.Toggle.KeepFitted".to_string()),
                !tool.fit_loosely,
                |state, _| {
                    let t = state.geometry_mut();
                    t.fit_loosely = !t.fit_loosely;
                },
            );
            v_flex()
                .w_full()
                .gap_1()
                .child(self.row("Materials", swatches, cx))
                .child(h_flex().flex_wrap().gap_1().children(surface))
                .child(fitted)
        });

        let message = tool
            .message
            .clone()
            .map(|m| div().p_2().text_sm().text_color(theme.danger).child(m));
        let shapes = self.shapes(cx);
        let owner = self.owner.clone();
        let exit = Button::new("geometry-done")
            .label(t!("Geometry.Done").to_string())
            .small()
            .on_click(cx.listener({
                let state = self.state.clone();
                move |_, _, _, cx| {
                    state.write().editor.requested_tool_mode = Some(ToolModeId::LEVEL_EDIT);
                    let _ = owner.update(cx, |_, cx| cx.notify());
                }
            }));
        let files = vec![
            self.button(
                "save-mesh",
                t!("Geometry.SaveMesh").to_string(),
                false,
                commands::unavailable(
                    &self.state.read(),
                    commands::entry_for(Command::Hollow).expect("in the table"),
                ),
                crate::export::save_selected,
                cx,
            ),
            self.button(
                "bake",
                t!("Geometry.Bake").to_string(),
                false,
                None,
                crate::export::bake,
                cx,
            ),
            exit.into_any_element(),
        ];
        let numbers_row = self.row("Numbers", numbers, cx);
        let options_row = self.row("Options", toggles, cx);
        let operations_row = self.row("Operations", fitting, cx);
        let files_row = self.row("Files", files, cx);

        div()
            .id("geometry-panel")
            .size_full()
            .overflow_y_scroll()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .children(message)
                    .child(tools)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .children(key),
                            )
                            .child(sweep),
                    )
                    .child(panel_kit::section(
                        &theme,
                        t!("Geometry.Section.Select").to_string(),
                    ))
                    .child(elements)
                    .children(drag_row)
                    .children(openings_row)
                    .child(numbers_row)
                    .child(shapes)
                    .child(operations_row)
                    .child(TextInput::new(&self.search).small())
                    .child(h_flex().flex_wrap().gap_1().children(others))
                    .child(surface_header)
                    .children(surface_body)
                    .child(options_row)
                    .child(files_row),
            )
    }
}

impl ui::dock::Panel for GeometryPanel {
    fn panel_name(&self) -> &'static str {
        "geometry.panel"
    }

    fn title(&self, _: &Window, _: &App) -> AnyElement {
        t!("Geometry.Mode").to_string().into_any_element()
    }
}
