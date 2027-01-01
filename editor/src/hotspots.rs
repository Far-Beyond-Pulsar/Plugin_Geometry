//! Hotspot sheets: applying one to faces, and the editor that opens `.hotspot`
//! files.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use ui_common::document_io::Seen;

use geometry_api::{
    HOTSPOT_EXTENSION, HotspotSheet, MaterialEntry, format_materials, out_of_date, refit,
    sheet_for, slot_of,
};
use geometry_component::GeometryComponent;
use geometry_kernel::{Atlas, FaceId, Fitted, Hotspot, Operation, Repeat, Shape, apply};
use gpui::{App, AppContext as _, Window, *};
use plugin_editor_api::*;
use plugin_manager::{BuiltinEditorProvider, EditorContext};
use rust_i18n::t;
use ui::{
    ActiveTheme, IconName, Sizable,
    button::{Button, ButtonVariants as _},
    dock::{Panel, PanelEvent, PanelView},
    h_flex,
    input::{InputEvent, InputState, TextInput},
    v_flex,
};
use ui_common::document_io;
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;
use crate::target::{self, Target};

pub const PROVIDER_ID: &str = "com.pulsar.hotspot-editor";
pub const EDITOR_ID: &str = "hotspot-editor";

/// The project's hotspot sheets, with their material paths.
fn sheets(folder: &Path, out: &mut Vec<HotspotSheet>, depth: u32) {
    let Ok(entries) = engine_fs::virtual_fs::list_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = folder.join(&entry.name);
        if entry.is_dir {
            if depth < 8 && !entry.name.starts_with('.') && entry.name != "target" {
                sheets(&path, out, depth + 1);
            }
        } else if path.extension().is_some_and(|e| e == HOTSPOT_EXTENSION)
            && let Ok(bytes) = engine_fs::virtual_fs::read_file(&path)
            && let Ok(sheet) = HotspotSheet::load(&String::from_utf8_lossy(&bytes))
        {
            out.push(sheet);
        }
    }
}

type Sheets = Arc<Vec<HotspotSheet>>;

/// The sheets last read, by project folder.
static SHEETS: Mutex<Option<(PathBuf, Sheets)>> = Mutex::new(None);
/// Counts up when a sheet is saved here, for what was said about the old one.
static SAVES: AtomicU64 = AtomicU64::new(0);

pub fn saves() -> u64 {
    SAVES.load(Ordering::Relaxed)
}

/// The project's sheets. `reload` walks the project again; without it the
/// last walk answers, so an edit costs no file access.
pub fn project_sheets(reload: bool) -> Sheets {
    let Some(root) = engine_state::get_project_path().map(PathBuf::from) else {
        return Sheets::default();
    };
    if !reload {
        let cache = SHEETS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, list)) = cache.as_ref()
            && *of == root
        {
            return list.clone();
        }
    }
    let saves_before = saves();
    let mut found = Vec::new();
    // Walked without the lock: an edit must not wait for a walk elsewhere.
    sheets(&root, &mut found, 0);
    let found = Arc::new(found);
    // A sheet saved during the walk may be missing from it. Asked under the lock that
    // [`forget_sheets`] counts in, so a save cannot come between the question and the list.
    let mut cache = SHEETS.lock().unwrap_or_else(PoisonError::into_inner);
    if saves() == saves_before {
        *cache = Some((root, found.clone()));
    }
    drop(cache);
    found
}

/// Walk the project for its sheets in a task, so that the first edit of a
/// fitted face finds them.
pub fn read_ahead() {
    editor_task_queue::global().submit(
        editor_task_queue::TaskDescription::new(
            "Read the hotspot sheets",
            "assets",
            editor_task_queue::TaskDuration::Short,
        ),
        |_| {
            project_sheets(true);
            Ok::<(), String>(())
        },
    );
}

fn forget_sheets() {
    let mut cache = SHEETS.lock().unwrap_or_else(PoisonError::into_inner);
    *cache = None;
    SAVES.fetch_add(1, Ordering::Relaxed);
}

/// Lays the faces kept fitted again where `shape` changed their size from what
/// `component` holds.
pub fn keep_fitted(component: &GeometryComponent, shape: &mut Shape) {
    if !shape
        .faces()
        .values()
        .any(|f| f.fitted.is_some_and(|f| f.keep))
    {
        return;
    }
    let Ok(Some(old)) = component.load_shape() else {
        return;
    };
    let resized = shape.resized_fitted_faces(&old);
    if !resized.is_empty() {
        let materials = component.material_entries();
        refit(shape, &resized, &materials, &project_sheets(false));
    }
}

/// The shapes of `targets` with faces from an older sheet, laid again, and how
/// many faces were. Locked objects are left.
pub fn refitted(
    targets: &[Target],
    sheets: &[HotspotSheet],
) -> Result<(Vec<(String, GeometryComponent)>, usize), String> {
    let mut writes = Vec::new();
    let mut count = 0;
    for target in targets {
        if target.locked {
            continue;
        }
        let mut shape = (*target.shape).clone();
        let materials = target.materials();
        let stale = out_of_date(&shape, &materials, sheets);
        count += refit(&mut shape, &stale, &materials, sheets);
        if shape != *target.shape {
            writes.push((
                target.id.clone(),
                target::with_shape(&target.component, &shape)?,
            ));
        }
    }
    Ok((writes, count))
}

/// Lays every face of the level that is from an older sheet again, as one undo
/// step.
pub fn refit_level(state: &mut LevelEditorState) -> Result<(), String> {
    let found = project_sheets(true);
    let (writes, count) = refitted(&target::all(state), &found)?;
    crate::commands::write_components(state, "refit", writes, Vec::new())?;
    state.geometry_mut().message = Some(t!("Geometry.Message.Refitted", count = count).to_string());
    Ok(())
}

/// A shape after a sheet was laid on some of its faces.
pub struct Laid {
    /// `None` when nothing changed.
    pub component: Option<GeometryComponent>,
    /// Faces no rectangle could be laid on.
    pub skipped: Vec<FaceId>,
}

/// Lays a rectangle of its material's sheet on each of `faces`.
pub fn laid(
    target: &Target,
    faces: &[FaceId],
    sheets: &[HotspotSheet],
    seed: u32,
    keep: bool,
) -> Result<Laid, String> {
    let mut shape = (*target.shape).clone();
    let mut materials = target.materials();
    let mut skipped = Vec::new();
    for &face in faces {
        let Some(current) = shape.faces().get(&face).map(|f| f.material) else {
            skipped.push(face);
            continue;
        };
        let on_face = materials.get(current as usize).map(|m| m.material.clone());
        // The sheet drawn on the face's material, else the only one there is.
        let sheet = sheet_for(sheets, on_face.as_deref().unwrap_or_default())
            .ok_or_else(|| t!("Geometry.Message.NoSheet").to_string())?;
        if sheet.atlas.apply(&mut shape, face, seed).is_none() {
            skipped.push(face);
            continue;
        }
        if !keep {
            let fitted = shape.faces()[&face].fitted;
            shape.set_fitted(face, fitted.map(|f| Fitted { keep: false, ..f }));
        }
        let slot = slot_of(
            &mut materials,
            &MaterialEntry {
                material: sheet.material.clone(),
                size: [1.0, 1.0],
            },
        );
        shape = apply(
            &shape,
            &Operation::SetMaterial {
                faces: vec![face],
                material: slot,
            },
        )
        .map_err(|e| e.to_string())?
        .shape;
    }
    let component = if shape == *target.shape {
        None
    } else {
        let mut component = target::with_shape(&target.component, &shape)?;
        component.materials = format_materials(&materials);
        Some(component)
    };
    Ok(Laid { component, skipped })
}

/// Lays a rectangle of its material's sheet on each selected face.
pub fn apply_selected(state: &mut LevelEditorState) -> Result<(), String> {
    if engine_state::get_project_path().is_none() {
        return Err(t!("Geometry.Message.NoProject").to_string());
    }
    let found = project_sheets(true);
    if found.is_empty() {
        return Err(t!("Geometry.Message.NoSheet").to_string());
    }
    let tool = state.geometry();
    let mut writes = Vec::new();
    for target in target::selected(state) {
        let Some(elements) = tool.selection.get(&target.id) else {
            continue;
        };
        let faces: Vec<_> = elements.faces.iter().copied().collect();
        let laid = laid(&target, &faces, &found, tool.seed, !tool.fit_loosely)?;
        if let Some(component) = laid.component {
            writes.push((target.id, component));
        }
    }
    crate::commands::write_components(state, "apply_hotspot", writes, Vec::new())
}

fn whole_sheet() -> HotspotSheet {
    HotspotSheet {
        pixels: [1024, 1024],
        atlas: Atlas {
            spots: vec![Hotspot {
                name: "All".into(),
                min: [0.0, 0.0],
                size: [1.0, 1.0],
                real: [1.0, 1.0],
                rotate: false,
                mirror: false,
                repeat: Repeat::None,
                inset: 0.0,
                weight: 1.0,
            }],
        },
        ..Default::default()
    }
}

/// Cuts the rectangle at `index` in two, side by side or one over the other.
pub fn split_spot(sheet: &mut HotspotSheet, index: usize, across: bool) {
    let Some(spot) = sheet.atlas.spots.get_mut(index) else {
        return;
    };
    let axis = usize::from(!across);
    spot.size[axis] /= 2.0;
    spot.real[axis] /= 2.0;
    let mut other = spot.clone();
    other.min[axis] += other.size[axis];
    other.name = format!("Rectangle {}", sheet.atlas.spots.len() + 1);
    sheet.atlas.spots.insert(index + 1, other);
}

struct HotspotEditor {
    path: PathBuf,
    project: Option<PathBuf>,
    sheet: HotspotSheet,
    chosen: usize,
    dirty: bool,
    error: Option<String>,
    /// The read of the file in flight: nothing is edited or saved until it
    /// is there.
    loading: Option<Task<()>>,
    /// The sheet's material `image` was looked up for.
    image_of: Option<String>,
    /// The material's picture, when the project has it.
    image: Option<PathBuf>,
    focus_handle: FocusHandle,
    material: Entity<InputState>,
    name: Entity<InputState>,
    width: Entity<InputState>,
    height: Entity<InputState>,
    shown: Option<usize>,
    _subscriptions: Vec<Subscription>,
    /// What the file held when it was last read or written here.
    seen: Seen,
    me: WeakEntity<Self>,
}

impl HotspotEditor {
    fn new(
        path: PathBuf,
        project: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let seen = Seen::default();
        let noted = seen.clone();
        let loading = document_io::read_in(
            window,
            cx,
            &path,
            move |path| {
                noted.note_file(path);
                engine_fs::virtual_fs::read_file(path)
                    .map_err(|e| e.to_string())
                    .and_then(|b| {
                        HotspotSheet::load(&String::from_utf8_lossy(&b)).map_err(|e| e.to_string())
                    })
            },
            |this: &mut Self, read, window, cx| {
                match read {
                    Ok(sheet) => this.sheet = sheet,
                    Err(error) => this.error = Some(error),
                }
                let material = this.sheet.material.clone();
                this.material
                    .update(cx, |i, cx| i.set_value(material, window, cx));
                this.loading = None;
                cx.notify();
            },
        );
        let mut input = |cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let (material, name, width, height) = (input(cx), input(cx), input(cx), input(cx));
        let _subscriptions = [&material, &name, &width, &height]
            .map(|field| {
                cx.subscribe_in(
                    field,
                    window,
                    |this: &mut Self, _, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            this.take_fields(cx);
                        }
                    },
                )
            })
            .into();
        Self {
            seen,
            me: cx.weak_entity(),
            path,
            project,
            sheet: HotspotSheet::default(),
            chosen: 0,
            dirty: false,
            error: None,
            loading: Some(loading),
            image_of: None,
            image: None,
            focus_handle: cx.focus_handle(),
            material,
            name,
            width,
            height,
            shown: None,
            _subscriptions,
        }
    }

    fn take_fields(&mut self, cx: &mut Context<Self>) {
        if self.loading.is_some() {
            return;
        }
        let text = |i: &Entity<InputState>| i.read(cx).text().to_string();
        let material = text(&self.material);
        let name = text(&self.name);
        let size = [text(&self.width), text(&self.height)].map(|t| t.trim().parse::<f32>().ok());
        let mut next = self.sheet.clone();
        next.material = material;
        if let Some(spot) = next.atlas.spots.get_mut(self.chosen)
            && self.shown == Some(self.chosen)
        {
            spot.name = name;
            for (real, value) in spot.real.iter_mut().zip(size) {
                if let Some(v) = value.filter(|v| v.is_finite() && *v > 0.0) {
                    *real = v;
                }
            }
        }
        if next != self.sheet {
            self.sheet = next;
            self.dirty = true;
            cx.notify();
        }
    }

    fn change(&mut self, edit: impl FnOnce(&mut HotspotSheet, usize), cx: &mut Context<Self>) {
        edit(&mut self.sheet, self.chosen);
        self.chosen = self
            .chosen
            .min(self.sheet.atlas.spots.len().saturating_sub(1));
        self.shown = None;
        self.dirty = true;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        // How it went is in the panel.
        drop(self.save_then(false, cx));
    }

    /// With `keep_theirs`, a file someone else wrote since it was read is not
    /// replaced.
    fn save_then(&mut self, keep_theirs: bool, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        if self.loading.is_some() {
            return Task::ready(Err("the sheet is still being read".to_owned()));
        }
        self.take_fields(cx);
        let written = self.sheet.clone();
        let text = written.save();
        let seen = self.seen.clone();
        document_io::write_then(
            cx,
            self.path.clone(),
            move |path| {
                if keep_theirs {
                    seen.check(path, text.as_bytes())?;
                }
                engine_fs::virtual_fs::write_file_atomically(path, text.as_bytes())
                    .map_err(|e| e.to_string())?;
                seen.note(text.as_bytes());
                Ok(())
            },
            move |this: &mut Self, result, cx| {
                match result {
                    Ok(()) => {
                        // Edits made while it was written are not saved.
                        this.dirty = this.sheet != written;
                        this.error = None;
                        // A picture that was missing may be in the project now.
                        this.image_of = None;
                        forget_sheets();
                    }
                    Err(error) => this.error = Some(error.clone()),
                }
                cx.notify();
            },
        )
    }

    /// Look the material's picture up in a task when the material changed.
    fn find_image(&mut self, cx: &mut Context<Self>) {
        if self.image_of.as_ref() == Some(&self.sheet.material) {
            return;
        }
        let material = self.sheet.material.clone();
        self.image_of = Some(material.clone());
        self.image = None;
        let file = self
            .project
            .as_ref()
            .filter(|_| !material.is_empty())
            .map(|root| root.join(&material));
        let Some(file) = file else {
            return;
        };
        let found = cx
            .background_executor()
            .spawn(async move { engine_fs::virtual_fs::is_file(&file).then_some(file) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                // Not of a material since replaced.
                if this.image_of.as_ref() == Some(&material) {
                    this.image = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn name_text(&self) -> String {
        let name = self
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if self.dirty {
            format!("{name} *")
        } else {
            name
        }
    }
}

impl Focusable for HotspotEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for HotspotEditor {}

impl Panel for HotspotEditor {
    fn panel_name(&self) -> &'static str {
        "hotspot_editor"
    }

    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name_text().into())
    }

    fn panel_file_path(&self, _: &App) -> Option<PathBuf> {
        Some(self.path.clone())
    }

    fn tab_unsaved(&self, _: &App) -> bool {
        self.dirty
    }

    // Text still in a field is taken by the save.
    fn can_save_tab(&self, _: &App) -> bool {
        self.loading.is_none()
    }

    fn save_tab(&mut self, _: &mut Window, cx: &mut App) -> ui::dock::SaveTab {
        document_io::save_later(self.me.clone(), cx, |editor, cx| editor.save_then(true, cx))
    }

    fn title(&self, _: &Window, _: &App) -> AnyElement {
        self.name_text().into_any_element()
    }
}

impl Render for HotspotEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.loading.is_some() {
            return document_io::loading_view(cx);
        }
        self.find_image(cx);
        let theme = cx.theme().clone();
        let spot = self.sheet.atlas.spots.get(self.chosen).cloned();
        if self.shown != Some(self.chosen)
            && let Some(spot) = &spot
        {
            self.shown = Some(self.chosen);
            for (input, value) in [
                (&self.name, spot.name.clone()),
                (&self.width, spot.real[0].to_string()),
                (&self.height, spot.real[1].to_string()),
            ] {
                input.update(cx, |i, cx| i.set_value(value, window, cx));
            }
        }
        let image = self.image.clone();
        let mut canvas = div()
            .relative()
            .size(px(512.))
            .bg(theme.muted)
            .children(image.map(|p| img(p).absolute().size_full()));
        for (i, s) in self.sheet.atlas.spots.iter().enumerate() {
            let chosen = i == self.chosen;
            canvas = canvas.child(
                div()
                    .id(SharedString::from(format!("spot-{i}")))
                    .absolute()
                    .left(relative(s.min[0]))
                    .top(relative(s.min[1]))
                    .w(relative(s.size[0]))
                    .h(relative(s.size[1]))
                    .border_1()
                    .border_color(if chosen { theme.primary } else { theme.border })
                    .bg(theme.primary.opacity(if chosen { 0.25 } else { 0.05 }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.take_fields(cx);
                        this.chosen = i;
                        cx.notify();
                    }))
                    .child(div().text_xs().child(s.name.clone())),
            );
        }
        let button = |id: &'static str, label: String| Button::new(id).label(label).small();
        let field = |label: String, input: &Entity<InputState>| {
            h_flex()
                .gap_2()
                .items_center()
                .child(div().w(px(90.)).text_xs().child(label))
                .child(div().w(px(200.)).child(TextInput::new(input).small()))
        };
        let flag = |name: &str, on: bool| {
            format!(
                "{}: {}",
                crate::text(format!("Geometry.Hotspot.{name}")),
                if on {
                    t!("Geometry.Yes")
                } else {
                    t!("Geometry.No")
                }
            )
        };
        let spot = spot.unwrap_or_else(|| whole_sheet().atlas.spots[0].clone());
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .bg(theme.background)
            .text_color(theme.foreground)
            .track_focus(&self.focus_handle)
            .children(
                self.error
                    .clone()
                    .map(|e| div().text_color(theme.danger).child(e)),
            )
            .child(field(
                t!("Geometry.Hotspot.Material").to_string(),
                &self.material,
            ))
            .child(
                h_flex().items_start().gap_3().child(canvas).child(
                    v_flex()
                        .gap_2()
                        .child(field(t!("Geometry.Hotspot.Name").to_string(), &self.name))
                        .child(field(t!("Geometry.Hotspot.Width").to_string(), &self.width))
                        .child(field(
                            t!("Geometry.Hotspot.Height").to_string(),
                            &self.height,
                        ))
                        .child(
                            button(
                                "split-across",
                                t!("Geometry.Hotspot.SplitAcross").to_string(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(|s, i| split_spot(s, i, true), cx)
                            })),
                        )
                        .child(
                            button("split-down", t!("Geometry.Hotspot.SplitDown").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.change(|s, i| split_spot(s, i, false), cx)
                                })),
                        )
                        .child(
                            button("rotate", flag("Rotate", spot.rotate)).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.change(
                                        |s, i| {
                                            if let Some(x) = s.atlas.spots.get_mut(i) {
                                                x.rotate = !x.rotate;
                                            }
                                        },
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            button("mirror", flag("Mirror", spot.mirror)).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.change(
                                        |s, i| {
                                            if let Some(x) = s.atlas.spots.get_mut(i) {
                                                x.mirror = !x.mirror;
                                            }
                                        },
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            button(
                                "repeat",
                                format!("{}: {:?}", t!("Geometry.Hotspot.Repeat"), spot.repeat),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(
                                    |s, i| {
                                        if let Some(x) = s.atlas.spots.get_mut(i) {
                                            x.repeat = match x.repeat {
                                                Repeat::None => Repeat::U,
                                                Repeat::U => Repeat::V,
                                                Repeat::V => Repeat::None,
                                            };
                                        }
                                    },
                                    cx,
                                )
                            })),
                        )
                        .child(
                            button("remove", t!("Geometry.Hotspot.Remove").to_string()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.change(
                                        |s, i| {
                                            if s.atlas.spots.len() > 1 {
                                                s.atlas.spots.remove(i);
                                            }
                                        },
                                        cx,
                                    )
                                }),
                            ),
                        )
                        .child(
                            button("save", t!("Geometry.Hotspot.Save").to_string())
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        ),
                ),
            )
            .into_any_element()
    }
}

/// Opens `.hotspot` files.
pub struct HotspotEditorProvider;

impl HotspotEditorProvider {
    pub fn create() -> Arc<dyn BuiltinEditorProvider> {
        Arc::new(Self)
    }
}

impl BuiltinEditorProvider for HotspotEditorProvider {
    fn provider_id(&self) -> &str {
        PROVIDER_ID
    }

    fn file_types(&self) -> Vec<FileTypeDefinition> {
        vec![FileTypeDefinition {
            id: FileTypeId::new(HOTSPOT_EXTENSION),
            extension: HOTSPOT_EXTENSION.to_owned(),
            display_name: t!("Geometry.Hotspot.FileType").to_string(),
            icon: IconName::Cube,
            color: gpui::rgb(0xE8A030).into(),
            structure: FileStructure::Standalone,
            default_content: serde_json::from_str(&whole_sheet().save()).unwrap_or_default(),
            creation_directory: None,
            cook: plugin_editor_api::file_types::copy_file_for_cook,
            categories: vec!["Geometry".to_owned()],
        }]
    }

    fn editors(&self) -> Vec<EditorMetadata> {
        vec![EditorMetadata {
            id: EditorId::new(EDITOR_ID),
            display_name: t!("Geometry.Hotspot.Editor").to_string(),
            supported_file_types: vec![FileTypeId::new(HOTSPOT_EXTENSION)],
        }]
    }

    fn can_handle(&self, editor_id: &EditorId) -> bool {
        editor_id.as_str() == EDITOR_ID
    }

    fn create_editor(
        &self,
        file_path: PathBuf,
        editor_context: &EditorContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Arc<dyn PanelView>, PluginError> {
        let project = editor_context.project_root.clone();
        let panel = cx.new(|cx| HotspotEditor::new(file_path, project, window, cx));
        Ok(Arc::new(panel))
    }
}

#[cfg(test)]
mod tests {
    // Not the UI framework's attribute of the same name.
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn splitting_keeps_the_sheet_covered() {
        let mut sheet = whole_sheet();
        split_spot(&mut sheet, 0, true);
        split_spot(&mut sheet, 0, false);
        let area: f32 = sheet
            .atlas
            .spots
            .iter()
            .map(|s| s.size[0] * s.size[1])
            .sum();
        assert_eq!(sheet.atlas.spots.len(), 3);
        assert!((area - 1.0).abs() < 1e-6);
        assert_eq!(
            HotspotSheet::load(&sheet.save()).unwrap().atlas,
            sheet.atlas
        );
    }
}
