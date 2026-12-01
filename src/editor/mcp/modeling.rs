//! MCP access to the model editor: object and component selection, mesh
//! operations, transforms, primitives, UV and armature commands.
//!
//! Edits that only touch the model document run synchronously on Bevy's main
//! thread and share the document's undo history. Commands that need the live
//! model viewport (mode switches, UV and bone tools, framing) are delivered as
//! regular editor actions and answered once the viewer has processed them.
use std::collections::BTreeSet;

use bevy::prelude::*;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{
    Action, Editor,
    model_document::{self as document, Mode, Object, Operation, Pivot},
    model_mesh::{BevelOptions, ComponentHit, Edge, Element, Geometry},
    ui::{ModelViewAction, model_viewer::editing},
};
use editing::{EditAction, bones::BoneAction, uv::UvAction};

/// Upper bound for distances, sizes and translations accepted from clients.
const LIMIT: f32 = 10_000.0;

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct ModelArgs {
    /// model_id from open_model or get_model_state. Defaults to the open model tab.
    pub model_id: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct OpenModelArgs {
    /// Exact project-relative GLB path returned by list_assets.
    pub asset: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct GeometryArgs {
    pub model_id: usize,
    /// Object ID from get_model_state. Defaults to the active object.
    pub object_id: Option<usize>,
    /// First vertex and face index to return.
    #[serde(default)]
    pub offset: usize,
    /// Maximum number of vertices and faces, 1–2000. Defaults to 500.
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct ModelEditArgs {
    pub model_id: usize,
    pub edit: ModelEdit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum SelectMode {
    #[default]
    Replace,
    Add,
    Subtract,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum ElementKind {
    Vertex,
    Edge,
    Face,
}

impl From<ElementKind> for Element {
    fn from(kind: ElementKind) -> Self {
        match kind {
            ElementKind::Vertex => Element::Vertex,
            ElementKind::Edge => Element::Edge,
            ElementKind::Face => Element::Face,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum ModelMode {
    Object,
    Edit,
    Uv,
    Armature,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum SelectAction {
    All,
    None,
    Invert,
    Linked,
    Grow,
    Shrink,
    EdgeLoop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum PivotMode {
    Median,
    Bounds,
    ObjectOrigin,
    WorldOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum PrimitiveShape {
    Cube,
    Sphere,
    Plane,
    Cylinder,
}

/// One model-editor change. Every geometry change is a single undo step.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::editor) enum ModelEdit {
    /// Switch between object, edit (mesh), uv and armature modes. Use open_paint_model for painting.
    SetMode { mode: ModelMode },
    /// Select objects by ID in Object mode. The last ID becomes active.
    SelectObjects {
        ids: Vec<usize>,
        #[serde(default)]
        mode: SelectMode,
    },
    /// Select vertices, edges ([a, b] vertex pairs) or faces of the active object in Edit mode.
    SelectElements {
        kind: ElementKind,
        #[serde(default)]
        indices: Vec<usize>,
        #[serde(default)]
        edges: Vec<[usize; 2]>,
        #[serde(default)]
        mode: SelectMode,
    },
    /// Whole-selection commands. edge_loop extends selected edges along their loops.
    Select { action: SelectAction },
    /// Convert the current component selection to another element kind.
    SetElementKind { kind: ElementKind },
    /// Run a mesh or object operation from list_model_operations. amount sets the
    /// distance used by extrude, inset and merge_distance.
    Operate {
        name: String,
        amount: Option<f32>,
    },
    /// Bevel selected edges, or vertices with vertices: true.
    Bevel {
        #[serde(default)]
        vertices: bool,
        /// Offset width in model units.
        amount: f32,
        /// 1–64 segments. Defaults to 1.
        segments: Option<usize>,
        /// Profile shape between 0 (concave) and 1 (convex). Defaults to 0.5.
        profile: Option<f32>,
        clamp_overlap: Option<bool>,
        harden_normals: Option<bool>,
        /// Material slot index for new bevel faces.
        material: Option<usize>,
    },
    /// Move, rotate and scale the current selection (objects, components or bones) around a pivot.
    TransformSelection {
        /// World-space offset.
        translate: Option<[f32; 3]>,
        /// Euler XYZ degrees around the pivot.
        rotate_degrees: Option<[f32; 3]>,
        /// Scale factors around the pivot.
        scale: Option<[f32; 3]>,
        /// World-space pivot. Defaults to the document pivot mode.
        pivot: Option<[f32; 3]>,
    },
    /// Rename an object, change its local transform or hide it.
    SetObject {
        object_id: usize,
        name: Option<String>,
        position: Option<[f32; 3]>,
        rotation_degrees: Option<[f32; 3]>,
        scale: Option<[f32; 3]>,
        hidden: Option<bool>,
    },
    /// Add a primitive as a new object (Object mode) or into the active mesh (Edit mode).
    AddPrimitive {
        shape: PrimitiveShape,
        /// Edge length or diameter in model units. Defaults to 1.
        size: Option<f32>,
        /// World-space centre. Defaults to the origin.
        position: Option<[f32; 3]>,
        name: Option<String>,
    },
    /// Cut the active mesh with a world-space plane through point with the given normal.
    Bisect { point: [f32; 3], normal: [f32; 3] },
    SetPivot { pivot: PivotMode },
    /// Assign an existing material slot to the selected faces.
    AssignMaterial { object_id: usize, slot: usize },
    /// Hide the selected objects.
    Hide,
    /// Reveal all hidden objects.
    Reveal,
    Undo {
        #[serde(default = "one")]
        steps: usize,
    },
    Redo {
        #[serde(default = "one")]
        steps: usize,
    },
    /// Viewport editing options.
    SetOptions {
        xray: Option<bool>,
        proportional: Option<bool>,
        /// Proportional editing radius in model units.
        influence: Option<f32>,
        connected: Option<bool>,
        snap: Option<bool>,
        local: Option<bool>,
    },
    /// Frame the selection in the model viewport.
    Focus,
    /// Armature command in Armature mode: add, extrude, delete, parent, parent_connected,
    /// clear_parent, toggle_connected, mirror, symmetrize, auto_name, select_all,
    /// deselect, invert or select (with index).
    Bones { action: String, index: Option<usize> },
    /// UV editor command in UV mode: unwrap, preview, accept, dismiss, suggest, pack, fit,
    /// fit_tile, select_all, deselect, select_loop, mark_seam, clear_seam, rotate,
    /// rotate_back, flip_u, flip_v, scale_up, scale_down, detect_udim or cancel.
    Uv { action: String },
}

fn one() -> usize {
    1
}

pub(in crate::editor) const OPERATIONS: &[&str] = &[
    "extrude", "inset", "subdivide", "triangulate", "tris_to_quads", "dissolve", "delete",
    "delete_faces", "duplicate", "merge_center", "merge_distance", "fill", "flip_normals",
    "recalculate_normals", "smooth", "shade_smooth", "shade_flat", "mirror_x", "mirror_y",
    "mirror_z", "loop_cut", "slide_edges", "slide_edges_reverse", "bevel_vertices",
    "bevel_edges", "mark_uv_seam", "clear_uv_seam", "project_uv_x", "project_uv_y",
    "project_uv_z", "spherical_uv", "separate", "join", "apply_transform",
    "origin_to_geometry",
];

fn operation(name: &str) -> Result<Operation, String> {
    Ok(match name {
        "extrude" => Operation::Extrude,
        "inset" => Operation::Inset,
        "subdivide" => Operation::Subdivide,
        "triangulate" => Operation::Triangulate,
        "tris_to_quads" => Operation::Quads,
        "dissolve" => Operation::Dissolve,
        "delete" => Operation::Delete,
        "delete_faces" => Operation::DeleteFaces,
        "duplicate" => Operation::Duplicate,
        "merge_center" => Operation::MergeCenter,
        "merge_distance" => Operation::MergeDistance,
        "fill" => Operation::Fill,
        "flip_normals" => Operation::FlipNormals,
        "recalculate_normals" => Operation::RecalculateNormals,
        "smooth" => Operation::Smooth,
        "shade_smooth" => Operation::ShadeSmooth,
        "shade_flat" => Operation::ShadeFlat,
        "mirror_x" => Operation::Mirror(0),
        "mirror_y" => Operation::Mirror(1),
        "mirror_z" => Operation::Mirror(2),
        "loop_cut" => Operation::LoopCut,
        "slide_edges" => Operation::SlideEdges { reverse: false },
        "slide_edges_reverse" => Operation::SlideEdges { reverse: true },
        "bevel_vertices" => Operation::BevelVertices,
        "bevel_edges" => Operation::BevelEdges,
        "mark_uv_seam" => Operation::MarkUvSeam,
        "clear_uv_seam" => Operation::ClearUvSeam,
        "project_uv_x" => Operation::ProjectUv(0),
        "project_uv_y" => Operation::ProjectUv(1),
        "project_uv_z" => Operation::ProjectUv(2),
        "spherical_uv" => Operation::SphericalUv,
        "separate" => Operation::Separate,
        "join" => Operation::Join,
        "apply_transform" => Operation::ApplyTransform,
        "origin_to_geometry" => Operation::OriginToGeometry,
        _ => return Err(format!("Unknown model operation '{name}'; use one of: {}", OPERATIONS.join(", "))),
    })
}

fn bone_action(name: &str, index: Option<usize>) -> Result<BoneAction, String> {
    Ok(match name {
        "add" => BoneAction::Add,
        "extrude" => BoneAction::Extrude,
        "delete" => BoneAction::Delete,
        "parent" => BoneAction::Parent { connected: false },
        "parent_connected" => BoneAction::Parent { connected: true },
        "clear_parent" => BoneAction::ClearParent,
        "toggle_connected" => BoneAction::ToggleConnected,
        "mirror" => BoneAction::Mirror,
        "symmetrize" => BoneAction::Symmetrize,
        "auto_name" => BoneAction::AutoName,
        "select_all" => BoneAction::SelectAll,
        "deselect" => BoneAction::Deselect,
        "invert" => BoneAction::Invert,
        "select" => BoneAction::Select(index.ok_or("Pass the bone index to select")?),
        _ => return Err(format!("Unknown bone action '{name}'")),
    })
}

fn uv_action(name: &str) -> Result<UvAction, String> {
    Ok(match name {
        "unwrap" => UvAction::Unwrap,
        "preview" => UvAction::Preview,
        "accept" => UvAction::Accept,
        "dismiss" => UvAction::Dismiss,
        "suggest" => UvAction::Suggest,
        "pack" => UvAction::Pack,
        "fit" => UvAction::Fit,
        "fit_tile" => UvAction::FitTile,
        "select_all" => UvAction::SelectAll,
        "deselect" => UvAction::Deselect,
        "select_loop" => UvAction::SelectLoop,
        "mark_seam" => UvAction::MarkSeam,
        "clear_seam" => UvAction::ClearSeam,
        "rotate" => UvAction::Rotate,
        "rotate_back" => UvAction::RotateBack,
        "flip_u" => UvAction::FlipU,
        "flip_v" => UvAction::FlipV,
        "scale_up" => UvAction::ScaleUp,
        "scale_down" => UvAction::ScaleDown,
        "detect_udim" => UvAction::DetectUdim,
        "cancel" => UvAction::Cancel,
        _ => return Err(format!("Unknown UV action '{name}'")),
    })
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Object => "object",
        Mode::Edit => "edit",
        Mode::Uv => "uv",
        Mode::Paint => "paint",
        Mode::Armature => "armature",
    }
}

fn element_name(kind: Element) -> &'static str {
    match kind {
        Element::Vertex => "vertex",
        Element::Edge => "edge",
        Element::Face => "face",
    }
}

fn pivot_name(pivot: Pivot) -> &'static str {
    match pivot {
        Pivot::Median => "median",
        Pivot::Bounds => "bounds",
        Pivot::ObjectOrigin => "object_origin",
        Pivot::WorldOrigin => "world_origin",
    }
}

fn degrees(rotation: Quat) -> [f32; 3] {
    let (x, y, z) = rotation.to_euler(EulerRot::XYZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

fn from_degrees(values: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        values[0].to_radians(),
        values[1].to_radians(),
        values[2].to_radians(),
    )
}

fn vector(values: [f32; 3], what: &str) -> Result<Vec3, String> {
    let value = Vec3::from(values);
    if !value.is_finite() || value.abs().max_element() > LIMIT {
        return Err(format!("{what} must contain finite values within ±{LIMIT}"));
    }
    Ok(value)
}

fn scale(values: [f32; 3]) -> Result<Vec3, String> {
    let value = vector(values, "scale")?;
    if value.abs().min_element() < 1.0e-4 || value.abs().max_element() > 1000.0 {
        return Err("Each scale component must be between 0.0001 and 1000 in magnitude".into());
    }
    Ok(value)
}

fn bounds(geometry: &Geometry) -> Option<[[f32; 3]; 2]> {
    let first = *geometry.positions.first()?;
    let (min, max) = geometry
        .positions
        .iter()
        .fold((first, first), |(min, max), p| (min.min(*p), max.max(*p)));
    Some([min.to_array(), max.to_array()])
}

fn object_json(doc: &document::Document, object: &Object) -> Value {
    let geometry = &*object.geometry;
    json!({
        "id": object.id,
        "name": object.name,
        "active": doc.active == Some(object.id),
        "selected": doc.selected.contains(&object.id),
        "hidden": object.hidden,
        "position": object.transform.translation.to_array(),
        "rotation_degrees": degrees(object.transform.rotation),
        "scale": object.transform.scale.to_array(),
        "vertices": geometry.positions.len(),
        "faces": geometry.faces.len(),
        "edges": geometry.edges().len(),
        "uv_seams": geometry.uv_seams.len(),
        "materials": object.materials.len(),
        "local_bounds": bounds(geometry),
    })
}

const PREVIEW: usize = 64;

fn selection_json(doc: &document::Document) -> Value {
    let selection = &doc.selection;
    let geometry = doc.active().map(|object| &*object.geometry);
    let (vertices, faces) = geometry.map_or((BTreeSet::new(), BTreeSet::new()), |mesh| {
        (selection.selected_vertices(mesh), selection.selected_faces(mesh))
    });
    json!({
        "element": element_name(selection.kind),
        "vertices": selection.vertices.iter().take(PREVIEW).collect::<Vec<_>>(),
        "edges": selection.edges.iter().take(PREVIEW).map(|edge| [edge.0, edge.1]).collect::<Vec<_>>(),
        "faces": selection.faces.iter().take(PREVIEW).collect::<Vec<_>>(),
        "selected_vertex_count": vertices.len(),
        "selected_face_count": faces.len(),
        "selected_edge_count": selection.edges.len(),
        "center": doc.selection_center().map(|v| v.to_array()),
        "pivot": doc.pivot().map(|v| v.to_array()),
    })
}

/// The open model tab, or a specific one when the client names it.
fn model_index(editor: &Editor, requested: Option<usize>) -> Result<usize, String> {
    let open = editor
        .viewing_model
        .filter(|_| editor.viewing_image.is_none())
        .ok_or("Open a 3D model with open_model first")?;
    match requested {
        Some(index) if index != open => {
            Err("The model is not the active tab; call open_model or get_model_state again".into())
        }
        _ => Ok(open),
    }
}

pub(in crate::editor) fn state(
    editor: &Editor,
    editing: &editing::State,
    args: ModelArgs,
) -> Result<Value, String> {
    let index = model_index(editor, args.model_id)?;
    let asset = editor.project.catalog.get(index).map(|model| &model.asset);
    let Some(doc) = editing.documents.get(&index) else {
        if let Some(error) = editing.errors.get(&index) {
            return Err(error.clone());
        }
        return Ok(json!({"model_id": index, "asset": asset, "status": "loading"}));
    };
    Ok(json!({
        "model_id": index,
        "asset": asset,
        "status": "ready",
        "mode": mode_name(doc.mode),
        "dirty": editor.dirty_models.contains(&index),
        "saving": editing.saving_model(index),
        "busy": editing.gesture.is_some() || doc.paint_busy,
        "message": editing.status,
        "objects": doc.objects.iter().map(|object| object_json(doc, object)).collect::<Vec<_>>(),
        "active_object": doc.active,
        "selected_objects": doc.selected,
        "selection": selection_json(doc),
        "pivot_mode": pivot_name(doc.pivot_mode),
        "amount": doc.amount,
        "bones": doc.armature.bones.len(),
        "options": {
            "xray": editing.xray, "proportional": editing.proportional,
            "influence": editing.influence, "connected": editing.connected,
            "snap": editing.snap, "local": editing.local,
        },
        "undo_count": doc.undo.len(),
        "redo_count": doc.redo.len(),
        "revision": doc.revision,
    }))
}

pub(in crate::editor) fn geometry(
    editor: &Editor,
    editing: &editing::State,
    args: GeometryArgs,
) -> Result<Value, String> {
    let index = model_index(editor, Some(args.model_id))?;
    let doc = editing.documents.get(&index).ok_or("Wait for the model to load")?;
    let id = args.object_id.or(doc.active).ok_or("Choose an object")?;
    let object = doc
        .objects
        .iter()
        .find(|object| object.id == id)
        .ok_or("Unknown object ID; use get_model_state")?;
    let limit = args.limit.unwrap_or(500);
    if !(1..=2000).contains(&limit) {
        return Err("limit must be between 1 and 2000".into());
    }
    let mesh = &*object.geometry;
    let next = |total: usize| {
        let next = args.offset.saturating_add(limit);
        (next < total).then_some(next)
    };
    Ok(json!({
        "model_id": index,
        "object_id": id,
        "space": "object-local; multiply by the object transform for world coordinates",
        "vertex_total": mesh.positions.len(),
        "face_total": mesh.faces.len(),
        "offset": args.offset,
        "next_vertex_offset": next(mesh.positions.len()),
        "next_face_offset": next(mesh.faces.len()),
        "vertices": mesh.positions.iter().enumerate().skip(args.offset).take(limit)
            .map(|(index, position)| json!({"index": index, "position": position.to_array()}))
            .collect::<Vec<_>>(),
        "faces": mesh.faces.iter().enumerate().skip(args.offset).take(limit)
            .map(|(index, face)| json!({
                "index": index,
                "vertices": face.corners.iter().map(|corner| corner.vertex).collect::<Vec<_>>(),
                "material": face.material,
                "smooth": face.smooth,
                "normal": mesh.normal(face).to_array(),
                "center": mesh.center(face).to_array(),
            }))
            .collect::<Vec<_>>(),
    }))
}

pub(in crate::editor) fn open(
    editor: &mut Editor,
    editing: &editing::State,
    args: OpenModelArgs,
) -> Result<Value, String> {
    if editor.browser_popup || editor.hdri_library_open || editing.gesture.is_some() {
        return Err("Finish the active edit or close the asset picker first".into());
    }
    let index = editor
        .project
        .catalog
        .iter()
        .position(|item| item.asset == args.asset)
        .ok_or("Choose a project model from list_assets")?;
    if !std::path::Path::new(&args.asset)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("glb"))
    {
        return Err("Choose a GLB model for editing".into());
    }
    if let Some(error) = editing.errors.get(&index) {
        return Err(error.clone());
    }
    editor.open_model_tab(index);
    Ok(json!({"model_id": index, "asset": args.asset, "status": "opening"}))
}

/// What happens after the edit is applied.
pub(in crate::editor) enum Outcome {
    Done(Value),
    /// The action must pass through the model viewer; reply after it runs.
    Dispatch(Action),
}

fn edit_action(action: EditAction) -> Action {
    Action::ModelView(ModelViewAction::Edit(action))
}

fn select_set<T: Ord + Copy>(
    current: &mut BTreeSet<T>,
    values: impl IntoIterator<Item = T>,
    mode: SelectMode,
) {
    if mode == SelectMode::Replace {
        current.clear();
    }
    for value in values {
        if mode == SelectMode::Subtract {
            current.remove(&value);
        } else {
            current.insert(value);
        }
    }
}

pub(in crate::editor) fn edit(
    editor: &Editor,
    editing: &mut editing::State,
    args: ModelEditArgs,
) -> Result<Outcome, String> {
    let index = model_index(editor, Some(args.model_id))?;
    if editing.gesture.is_some() {
        return Err("Finish the active modeling gesture in the editor first".into());
    }
    if editing.saving_model(index) {
        return Err("Wait for the model to finish saving".into());
    }
    let doc = editing
        .documents
        .get_mut(&index)
        .ok_or("Wait for the model to load")?;
    if doc.paint_busy || doc.paint_pending {
        return Err("Wait for the current paint operation to finish".into());
    }
    let dispatch = |action| Ok(Outcome::Dispatch(edit_action(action)));
    let in_edit_mode = |doc: &document::Document| {
        if doc.mode == Mode::Edit {
            Ok(())
        } else {
            Err("Switch to edit mode first with set_mode".to_string())
        }
    };
    match args.edit {
        ModelEdit::SetMode { mode } => {
            let mode = match mode {
                ModelMode::Object => Mode::Object,
                ModelMode::Edit => Mode::Edit,
                ModelMode::Uv => Mode::Uv,
                ModelMode::Armature => Mode::Armature,
            };
            return dispatch(EditAction::Mode(mode));
        }
        ModelEdit::Focus => return dispatch(EditAction::Focus),
        ModelEdit::Bones { action, index } => {
            if doc.mode != Mode::Armature {
                return Err("Switch to armature mode first with set_mode".into());
            }
            return dispatch(EditAction::Bones(bone_action(&action, index)?));
        }
        ModelEdit::Uv { action } => {
            if doc.mode != Mode::Uv {
                return Err("Switch to uv mode first with set_mode".into());
            }
            return Ok(Outcome::Dispatch(Action::ModelView(ModelViewAction::Uv(uv_action(
                &action,
            )?))));
        }
        ModelEdit::SelectObjects { ids, mode } => {
            if doc.mode != Mode::Object {
                return Err("Object selection requires object mode".into());
            }
            if let Some(id) = ids.iter().find(|id| !doc.objects.iter().any(|o| o.id == **id)) {
                return Err(format!("Unknown object ID {id}"));
            }
            select_set(&mut doc.selected, ids.iter().copied(), mode);
            if let Some(&last) = ids.last().filter(|_| mode != SelectMode::Subtract) {
                doc.active = Some(last);
            }
            doc.selection.clear();
            doc.ui_revision += 1;
        }
        ModelEdit::SelectElements { kind, indices, edges, mode } => {
            in_edit_mode(doc)?;
            let mesh = doc.active().ok_or("Choose an object")?.geometry.clone();
            let kind = Element::from(kind);
            let hits: Vec<ComponentHit> = match kind {
                Element::Vertex | Element::Face => {
                    if !edges.is_empty() {
                        return Err("Use indices for vertices and faces".into());
                    }
                    let total = if kind == Element::Vertex { mesh.positions.len() } else { mesh.faces.len() };
                    if let Some(bad) = indices.iter().find(|&&i| i >= total) {
                        return Err(format!("Index {bad} is out of range; the object has {total}"));
                    }
                    indices
                        .iter()
                        .map(|&i| if kind == Element::Vertex { ComponentHit::Vertex(i) } else { ComponentHit::Face(i) })
                        .collect()
                }
                Element::Edge => {
                    if !indices.is_empty() {
                        return Err("Use edges with [a, b] vertex pairs for edge selection".into());
                    }
                    let known = mesh.edges();
                    edges
                        .iter()
                        .map(|&[a, b]| {
                            let edge = Edge::new(a, b);
                            known
                                .contains_key(&edge)
                                .then_some(ComponentHit::Edge(edge))
                                .ok_or_else(|| format!("Edge [{a}, {b}] does not exist"))
                        })
                        .collect::<Result<_, _>>()?
                }
            };
            if mode == SelectMode::Replace || doc.selection.kind != kind {
                doc.selection.clear();
                doc.selection.kind = kind;
            }
            for hit in hits {
                doc.selection.click(hit, false, mode == SelectMode::Subtract);
            }
            doc.ui_revision += 1;
        }
        ModelEdit::Select { action } => {
            if doc.mode == Mode::Object {
                doc.selected = match action {
                    SelectAction::None => BTreeSet::new(),
                    SelectAction::Invert => doc
                        .objects
                        .iter()
                        .filter(|o| !doc.selected.contains(&o.id))
                        .map(|o| o.id)
                        .collect(),
                    SelectAction::All => doc.objects.iter().filter(|o| !o.hidden).map(|o| o.id).collect(),
                    _ => return Err("This selection command requires edit mode".into()),
                };
            } else {
                in_edit_mode(doc)?;
                let mesh = doc.active().ok_or("Choose an object")?.geometry.clone();
                match action {
                    SelectAction::All => doc.selection.all(&mesh),
                    SelectAction::None => doc.selection.clear(),
                    SelectAction::Invert => doc.selection.invert(&mesh),
                    SelectAction::Linked => doc.selection.connected(&mesh, false, false),
                    SelectAction::Grow => doc.selection.connected(&mesh, true, false),
                    SelectAction::Shrink => doc.selection.connected(&mesh, false, true),
                    SelectAction::EdgeLoop => {
                        if doc.selection.kind != Element::Edge {
                            return Err("Edge loops need edge selection; use set_element_kind".into());
                        }
                        doc.selection.edges = mesh.edge_loops(&doc.selection.edges);
                    }
                }
            }
            doc.ui_revision += 1;
        }
        ModelEdit::SetElementKind { kind } => {
            in_edit_mode(doc)?;
            let mesh = doc.active().ok_or("Choose an object")?.geometry.clone();
            doc.selection.convert(kind.into(), &mesh);
            doc.ui_revision += 1;
        }
        ModelEdit::Operate { name, amount } => {
            let op = operation(&name)?;
            if let Some(amount) = amount {
                if !amount.is_finite() || amount <= 0.0 || amount > LIMIT {
                    return Err(format!("amount must be positive and at most {LIMIT}"));
                }
            }
            if matches!(op, Operation::BevelVertices | Operation::BevelEdges) {
                return Err("Use the bevel edit with an explicit amount".into());
            }
            let previous = doc.amount;
            if let Some(amount) = amount {
                doc.amount = amount;
            }
            let result = doc.operate(op);
            if amount.is_some() && result.is_err() {
                doc.amount = previous;
            }
            result?;
        }
        ModelEdit::Bevel { vertices, amount, segments, profile, clamp_overlap, harden_normals, material } => {
            in_edit_mode(doc)?;
            if !amount.is_finite() || amount <= 0.0 || amount > LIMIT {
                return Err(format!("amount must be positive and at most {LIMIT}"));
            }
            let segments = segments.unwrap_or(1);
            if !(1..=64).contains(&segments) {
                return Err("segments must be between 1 and 64".into());
            }
            let profile = profile.unwrap_or(0.5);
            if !(0.0..=1.0).contains(&profile) {
                return Err("profile must be between 0 and 1".into());
            }
            let options = BevelOptions {
                amount,
                segments,
                profile,
                clamp_overlap: clamp_overlap.unwrap_or(true),
                harden_normals: harden_normals.unwrap_or(false),
                material,
                ..BevelOptions::default()
            };
            let before = doc.snapshot();
            if let Err(error) = doc.preview_bevel(&before, vertices, options).and_then(|()| doc.validate()) {
                doc.restore(before);
                return Err(error);
            }
            doc.checkpoint(before);
        }
        ModelEdit::TransformSelection { translate, rotate_degrees, scale: factors, pivot } => {
            if translate.is_none() && rotate_degrees.is_none() && factors.is_none() {
                return Err("Pass translate, rotate_degrees or scale".into());
            }
            let translate = translate.map(|v| vector(v, "translate")).transpose()?.unwrap_or(Vec3::ZERO);
            let rotation = rotate_degrees
                .map(|v| vector(v, "rotate_degrees").map(|v| from_degrees(v.to_array())))
                .transpose()?
                .unwrap_or(Quat::IDENTITY);
            let factors = factors.map(scale).transpose()?.unwrap_or(Vec3::ONE);
            let pivot = match pivot {
                Some(pivot) => vector(pivot, "pivot")?,
                None => doc.pivot().ok_or("Select objects, components or bones to transform")?,
            };
            if doc.mode == Mode::Uv || doc.mode == Mode::Paint {
                return Err("Transform the selection in object, edit or armature mode".into());
            }
            let matrix = Mat4::from_translation(pivot + translate)
                * Mat4::from_quat(rotation)
                * Mat4::from_scale(factors)
                * Mat4::from_translation(-pivot);
            let proportional = (doc.mode == Mode::Edit && editing.proportional)
                .then_some((editing.influence, editing.connected));
            let before = doc.snapshot();
            doc.transform(&before, matrix, proportional);
            if let Err(error) = doc.validate() {
                doc.restore(before);
                return Err(error);
            }
            doc.checkpoint(before);
        }
        ModelEdit::SetObject { object_id, name, position, rotation_degrees, scale: factors, hidden } => {
            let before = doc.snapshot();
            let object = doc
                .objects
                .iter_mut()
                .find(|object| object.id == object_id)
                .ok_or("Unknown object ID; use get_model_state")?;
            if let Some(name) = name {
                let name = name.trim();
                if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
                    return Err("Object names need 1–128 printable characters".into());
                }
                object.name = name.into();
            }
            if let Some(position) = position {
                object.transform.translation = vector(position, "position")?;
            }
            if let Some(rotation) = rotation_degrees {
                object.transform.rotation = from_degrees(vector(rotation, "rotation_degrees")?.to_array());
            }
            if let Some(factors) = factors {
                object.transform.scale = scale(factors)?;
            }
            if let Some(hidden) = hidden {
                object.hidden = hidden;
            }
            if let Err(error) = doc.validate() {
                doc.restore(before);
                return Err(error);
            }
            doc.checkpoint(before);
        }
        ModelEdit::AddPrimitive { shape, size, position, name } => {
            let size = size.unwrap_or(1.0);
            if !size.is_finite() || !(0.001..=1000.0).contains(&size) {
                return Err("size must be between 0.001 and 1000".into());
            }
            let position = position.map(|p| vector(p, "position")).transpose()?.unwrap_or(Vec3::ZERO);
            if doc.mode != Mode::Object && doc.mode != Mode::Edit {
                return Err("Add primitives in object or edit mode".into());
            }
            let mesh = match shape {
                PrimitiveShape::Cube => Mesh::from(Cuboid::from_size(Vec3::ONE)),
                PrimitiveShape::Sphere => Mesh::from(Sphere::new(0.5)),
                PrimitiveShape::Plane => Mesh::from(Plane3d::default().mesh().size(1.0, 1.0)),
                PrimitiveShape::Cylinder => Mesh::from(Cylinder::new(0.5, 1.0)),
            };
            let mut geometry = Geometry::default();
            document::from_mesh(&mesh, &mut geometry, 0)?;
            for p in &mut geometry.positions {
                *p *= size;
            }
            let before = doc.snapshot();
            if doc.mode == Mode::Edit {
                let object = doc.active_mut().ok_or("Choose an object")?;
                let offset = object.geometry.positions.len();
                let matrix = object.transform.to_matrix().inverse() * Mat4::from_translation(position);
                object.geometry.positions.extend(geometry.positions.into_iter().map(|p| matrix.transform_point3(p)));
                let first = object.geometry.faces.len();
                object.geometry.faces.extend(geometry.faces.into_iter().map(|mut face| {
                    for corner in &mut face.corners {
                        corner.vertex += offset;
                    }
                    face
                }));
                let last = object.geometry.faces.len();
                doc.selection.clear();
                doc.selection.kind = Element::Face;
                doc.selection.faces = (first..last).collect();
            } else {
                let id = doc.objects.iter().map(|o| o.id).max().unwrap_or(0) + 1;
                let materials = doc
                    .active()
                    .map_or(Vec::new(), |o| o.materials.first().cloned().into_iter().collect());
                let label = match shape {
                    PrimitiveShape::Cube => "Куб",
                    PrimitiveShape::Sphere => "Сфера",
                    PrimitiveShape::Plane => "Плоскость",
                    PrimitiveShape::Cylinder => "Цилиндр",
                };
                let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or(label.into());
                doc.objects.push(Object {
                    id,
                    source_node: None,
                    name,
                    geometry: geometry.into(),
                    transform: Transform::from_translation(position),
                    materials,
                    hidden: false,
                });
                doc.select_object(id, false);
            }
            if let Err(error) = doc.validate() {
                doc.restore(before);
                return Err(error);
            }
            doc.checkpoint(before);
        }
        ModelEdit::Bisect { point, normal } => {
            in_edit_mode(doc)?;
            let point = vector(point, "point")?;
            let normal = vector(normal, "normal")?.normalize_or_zero();
            if normal == Vec3::ZERO {
                return Err("normal must be a non-zero vector".into());
            }
            let before = doc.snapshot();
            let object = doc.active_mut().ok_or("Choose an object")?;
            let inverse = object.transform.to_matrix().inverse();
            let local_origin = inverse.transform_point3(point);
            let local_normal = object.transform.to_matrix().transpose().transform_vector3(normal).normalize_or_zero();
            if let Err(error) = object
                .geometry
                .bisect(local_normal, local_normal.dot(local_origin))
                .and_then(|()| doc.validate())
            {
                doc.restore(before);
                return Err(error);
            }
            doc.checkpoint(before);
        }
        ModelEdit::SetPivot { pivot } => {
            doc.pivot_mode = match pivot {
                PivotMode::Median => Pivot::Median,
                PivotMode::Bounds => Pivot::Bounds,
                PivotMode::ObjectOrigin => Pivot::ObjectOrigin,
                PivotMode::WorldOrigin => Pivot::WorldOrigin,
            };
            doc.ui_revision += 1;
        }
        ModelEdit::AssignMaterial { object_id, slot } => {
            if !doc.can_assign_material() {
                return Err("Select faces in edit mode to assign a material".into());
            }
            let material = doc
                .objects
                .iter()
                .find(|o| o.id == object_id)
                .and_then(|o| o.materials.get(slot))
                .cloned()
                .ok_or("Unknown material slot")?;
            let fallback = doc
                .active()
                .and_then(|o| o.materials.first())
                .map(|slot| slot.material.clone())
                .unwrap_or_default();
            doc.assign_material(material, &fallback)?;
        }
        ModelEdit::Hide | ModelEdit::Reveal => {
            let hide = matches!(args.edit, ModelEdit::Hide);
            if hide && doc.selected.is_empty() {
                return Err("Select objects to hide".into());
            }
            for object in &mut doc.objects {
                if !hide || doc.selected.contains(&object.id) {
                    object.hidden = hide;
                }
            }
            doc.revision += 1;
            doc.ui_revision += 1;
        }
        ModelEdit::Undo { steps } | ModelEdit::Redo { steps } => {
            if !(1..=32).contains(&steps) {
                return Err("steps must be between 1 and 32".into());
            }
            let redo = matches!(args.edit, ModelEdit::Redo { .. });
            let mut applied = 0;
            for _ in 0..steps {
                let available = if redo { doc.redo.len() } else { doc.undo.len() };
                if available == 0 {
                    break;
                }
                if redo { doc.redo() } else { doc.undo() }
                applied += 1;
            }
            if applied == 0 {
                return Err(if redo { "Nothing to redo" } else { "Nothing to undo" }.into());
            }
        }
        ModelEdit::SetOptions { xray, proportional, influence, connected, snap, local } => {
            if let Some(influence) = influence {
                if !influence.is_finite() || !(0.001..=LIMIT).contains(&influence) {
                    return Err("influence must be between 0.001 and 10000".into());
                }
                editing.influence = influence;
            }
            if let Some(value) = xray {
                editing.xray = value;
            }
            if let Some(value) = proportional {
                editing.proportional = value;
            }
            if let Some(value) = connected {
                editing.connected = value;
            }
            if let Some(value) = snap {
                editing.snap = value;
            }
            if let Some(value) = local {
                editing.local = value;
            }
        }
    }
    state(editor, editing, ModelArgs { model_id: Some(index) }).map(Outcome::Done)
}
