//! Model documents, kept alive across tabs and isolated from scene instances.
use super::*;
use crate::editor::{
    model_primitives::{Parameters, Primitive},
    model_document::{
        self as document, Document, MaterialSlot, Mode, Object, Operation, Pivot, Snapshot,
    },
    model_mesh::{Edge, Element, Geometry, Selection as MeshSelection},
};
use bevy::{
    gltf::{GltfMaterial, GltfMesh},
    mesh::{Indices, PrimitiveTopology},
    tasks::{AsyncComputeTaskPool, Task, block_on, poll_once},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

#[path = "model_edit_snap.rs"]
mod snapping;
use input::{BevelControl, LoopCutControl};
use snapping::SnapTarget;

#[path = "model_area.rs"]
pub(super) mod area;
#[path = "model_bones.rs"]
pub(in crate::editor) mod bones;
#[path = "model_edit_controls.rs"]
pub(in crate::editor) mod controls;
#[path = "model_transform_cursor.rs"]
pub(super) mod transform_cursor;
#[path = "model_edit_handles.rs"]
pub(super) mod handles;
#[path = "model_edit_input.rs"]
pub(super) mod input;
#[path = "model_selection.rs"]
pub(super) mod selection;
#[path = "model_uv.rs"]
pub(in crate::editor) mod uv;
#[path = "model_wireframe.rs"]
pub(super) mod wireframe;
#[path = "model_xray.rs"]
pub(super) mod xray;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::editor) enum FaceSides {
    #[default]
    Auto,
    Front,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::editor) enum EditAction {
    Menu,
    Mode(Mode),
    ToggleMode,
    Element(Element),
    Operate(Operation),
    ExtrudeTool,
    BeginExtrude,
    BevelTool,
    BeginBevel { vertices: bool },
    BeginLoopCut,
    AdjustLoopCut,
    LoopCut(LoopCutControl),
    AdjustBevel,
    Bevel(BevelControl),
    SelectAll,
    Deselect,
    Invert,
    Linked,
    SelectEdgeLoop,
    CreateMaterial,
    AssignMaterial { object: usize, slot: usize },
    Grow,
    Shrink,
    SelectObject(usize),
    RevertTransform(TransformProperty),
    Tool(Tool),
    Begin(Tool),
    Cancel,
    Save,
    Undo,
    Redo,
    Xray,
    FaceSides(FaceSides),
    Wireframe,
    Local,
    Snap,
    SnapTarget(SnapTarget),
    Pivot(Pivot),
    Proportional,
    Connected,
    AddMenu,
    PrimitiveDialog(Primitive),
    InsertPrimitive,
    Hide,
    Reveal,
    Focus,
    BoxSelect,
    Bisect,
    BeginKnife { only_selected: bool },
    Bones(bones::BoneAction),
}

/// Shared header controls act on the currently opened model document.
pub(in crate::editor) fn toolbar_action(action: Action) -> Option<EditAction> {
    match action {
        Action::Tool(tool) => Some(EditAction::Tool(tool)),
        Action::LocalSpace => Some(EditAction::Local),
        Action::Snap => Some(EditAction::Snap),
        _ => None,
    }
}

fn model_transform_revert(doc: &Document, property: TransformProperty) -> Option<Transform> {
    let object = doc
        .active()
        .filter(|obj| !obj.hidden && doc.mode == Mode::Object)?;
    let saved = doc
        .saved
        .iter()
        .find(|saved| saved.id == object.id)
        .map_or(Transform::IDENTITY, |saved| saved.transform);
    let reverted = property.restore(object.transform, saved);
    (reverted != object.transform).then_some(reverted)
}

pub(in crate::editor) type SaveReply = Box<dyn FnOnce(Result<std::path::PathBuf, String>) + Send + Sync>;

struct Saving {
    index: usize,
    objects: Vec<Object>,
    custom_bakes: Arc<Vec<crate::editor::model_paint_data::custom::Recipe>>,
    bake_settings: crate::editor::model_bake_settings::Settings,
    cage_edits: Arc<crate::editor::model_cage_data::Edits>,
    armature: Arc<document::armature::Armature>,
    recovery_edits: u64,
    task: Task<Result<document::glb::Glb, String>>,
    reply: Option<SaveReply>,
}

#[path = "model_recovery.rs"]
pub(in crate::editor) mod recovery;

pub(super) fn write_model_metadata(
    source: &mut document::glb::Glb,
    custom: &[crate::editor::model_paint_data::custom::Recipe],
    settings: &crate::editor::model_bake_settings::Settings,
) -> Result<(), String> {
    crate::editor::model_paint_data::custom::write_document(&mut source.json, custom)?;
    crate::editor::model_bake_settings::write(&mut source.json, &source.path, settings)
}

#[derive(Clone)]
struct RenderedObject {
    entity: Entity,
    geometry: document::MeshData,
    materials: Vec<(Handle<StandardMaterial>, Option<document::udim::Tile>)>,
    edges: Arc<BTreeMap<Edge, Vec<usize>>>,
}

#[derive(Resource)]
pub(in crate::editor) struct State {
    pub documents: HashMap<usize, Document>,
    pub(in crate::editor) errors: HashMap<usize, String>,
    pub(in crate::editor) paint_open_request: Option<usize>,
    rendered: Option<(Entity, u64)>,
    render_objects: HashMap<usize, RenderedObject>,
    default_material: Handle<StandardMaterial>,
    pub gesture: Option<input::Gesture>,
    last_bevel: HashMap<usize, input::LastBevel>,
    last_loop_cut: HashMap<usize, input::LastLoopCut>,
    pub hover: Option<crate::editor::viewport::TransformHandle>,
    pub bone_hover: Option<document::armature::Pick>,
    bvh: input::Bvh,
    pub(super) bvh_stamp: Option<(usize, u64)>,
    pub(super) last_model: Option<usize>,
    pub tool: Tool,
    pub(super) extrude_tool: bool,
    pub(super) bevel_tool: bool,
    pub xray: bool,
    face_sides: FaceSides,
    pub local: bool,
    pub snap: bool,
    snap_target: SnapTarget,
    pub proportional: bool,
    pub connected: bool,
    pub influence: f32,
    pub menu: bool,
    pub add_menu: bool,
    pub pending_primitive: Option<(usize, Primitive, Parameters, String)>,
    pub box_start: Option<Vec2>,
    pub box_auto: bool,
    pub box_armed: bool,
    pub bisect_start: Option<Vec2>,
    pub bisect: bool,
    saving: Option<Saving>,
    recovery: recovery::Store,
    pub status: String,
    drafts: BTreeSet<usize>,
    input_error: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            documents: HashMap::new(),
            errors: HashMap::new(),
            paint_open_request: None,
            rendered: None,
            render_objects: HashMap::new(),
            default_material: default(),
            gesture: None,
            last_bevel: HashMap::new(),
            last_loop_cut: HashMap::new(),
            hover: None,
            bone_hover: None,
            bvh: default(),
            bvh_stamp: None,
            last_model: None,
            tool: Tool::Universal,
            extrude_tool: false,
            bevel_tool: false,
            xray: false,
            face_sides: FaceSides::Auto,
            local: false,
            snap: false,
            snap_target: SnapTarget::Step,
            proportional: false,
            connected: false,
            influence: 1.0,
            menu: false,
            add_menu: false,
            pending_primitive: None,
            box_start: None,
            box_auto: false,
            box_armed: false,
            bisect_start: None,
            bisect: false,
            saving: None,
            recovery: recovery::Store::default(),
            status: String::new(),
            drafts: default(),
            input_error: None,
        }
    }
}
impl State {
    fn document_dirty(&self, index: usize, doc: &Document) -> bool {
        self.gesture
            .as_ref()
            .filter(|gesture| gesture.model == index)
            .and_then(input::Gesture::committed_bevel_state)
            .map_or_else(
                || doc.dirty(),
                |state| doc.paint_pending || state.objects != doc.saved
                    || state.custom_bakes != doc.saved_custom_bakes
                    || state.bake_settings != doc.saved_bake_settings
                    || doc.preview_shader_dirty()
                    || (!Arc::ptr_eq(&state.cage_edits, &doc.saved_cage_edits)
                        && state.cage_edits != doc.saved_cage_edits)
                    || (!Arc::ptr_eq(&state.armature, &doc.saved_armature)
                        && *state.armature != *doc.saved_armature),
            )
    }

    pub(in crate::editor) fn saving_model(&self, index: usize) -> bool {
        self.saving
            .as_ref()
            .is_some_and(|saving| saving.index == index)
    }
    fn start_save(&mut self, index: usize, editor: &mut Editor) {
        self.start_save_with_reply(index, editor, None);
    }

    pub(in crate::editor) fn start_save_with_reply(&mut self, index: usize, editor: &mut Editor, reply: Option<SaveReply>) {
        match self.prepare_save(index, editor) {
            Ok(mut saving) => {
                saving.reply = reply;
                self.saving = Some(saving);
                editor.status = "Сохранение GLB…".into();
            }
            Err(error) => {
                editor.status = format!("Не удалось сохранить модель · {error}");
                if let Some(reply) = reply {
                    reply(Err(error));
                }
            }
        }
    }

    fn prepare_save(&mut self, index: usize, editor: &Editor) -> Result<Saving, String> {
        if let Some(error) = &self.input_error {
            return Err(error.clone());
        }
        if self.saving.is_some() {
            return Err("Дождитесь сохранения модели".into());
        }
        let doc = self.documents.get_mut(&index).ok_or("Модель ещё не открыта")?;
        if doc.paint_busy {
            return Err("Дождитесь завершения мазка".into());
        }
        if let Some(model) = editor.project.catalog.get(index) {
            doc.source.path = document::source_path(&editor.root, &model.asset)?;
        }
        doc.validate()?;
        let mut source = doc.source_for_save();
        let custom_bakes = doc.custom_bakes.clone();
        let baked_recipes = custom_bakes.clone();
        let bake_settings = doc.bake_settings.clone();
        let settings = bake_settings.clone();
        let cage_edits = doc.cage_edits.clone();
        let cage = cage_edits.clone();
        let objects = doc.objects.clone();
        let original = doc.original.clone();
        let work = objects.clone();
        let root = editor.root.clone();
        Ok(Saving {
            index,
            objects,
            custom_bakes,
            bake_settings,
            cage_edits,
            armature: doc.armature.clone(),
            recovery_edits: doc.recovery_edits,
            reply: None,
            task: AsyncComputeTaskPool::get().spawn(async move {
                write_model_metadata(&mut source, &baked_recipes, &settings)?;
                source.save_with_cage(&work, &original, Some(&cage))?;
                crate::asset_registry::scan::record_save(&root, &source.path)
                    .map_err(|e| format!("Модель сохранена, ошибка обновления реестра: {e}"))?;
                Ok(source)
            }),
        })
    }
    pub fn mode(&self, index: Option<usize>) -> Mode {
        index
            .and_then(|i| self.documents.get(&i))
            .map_or(Mode::Object, |doc| doc.mode)
    }
    pub fn active(&self, action: EditAction, index: Option<usize>) -> bool {
        let doc = index.and_then(|i| self.documents.get(&i));
        match action {
            EditAction::Bevel(control) => self
                .gesture
                .as_ref()
                .is_some_and(|gesture| gesture.bevel_control_active(control)),
            EditAction::LoopCut(control) => self
                .gesture
                .as_ref()
                .is_some_and(|gesture| gesture.loop_control_active(control)),
            EditAction::Mode(mode) => self.mode(index) == mode,
            EditAction::Element(kind) => doc.is_some_and(|d| d.selection.kind == kind),
            EditAction::Tool(tool) => !self.extrude_tool && !self.bevel_tool && self.tool == tool,
            EditAction::BevelTool => self.bevel_tool && self.mode(index) == Mode::Edit,
            EditAction::ExtrudeTool => self.extrude_tool && self.mode(index) == Mode::Edit,
            EditAction::BeginBevel { vertices: false } => self
                .gesture
                .as_ref()
                .is_some_and(input::Gesture::is_beveling),
            EditAction::BeginLoopCut => self
                .gesture
                .as_ref()
                .is_some_and(input::Gesture::is_loop_cutting),
            EditAction::SelectObject(id) => doc.is_some_and(|d| d.selected.contains(&id)),
            EditAction::Xray => self.xray,
            EditAction::FaceSides(sides) => self.face_sides == sides,
            EditAction::Wireframe => doc.is_some_and(|d| d.paint_uv.show_wire_3d),
            EditAction::Local => self.local,
            EditAction::Snap => self.snap,
            EditAction::SnapTarget(target) => self.snap_target == target,
            EditAction::Pivot(mode) => doc.is_some_and(|d| d.pivot_mode == mode),
            EditAction::Proportional => self.proportional,
            EditAction::Connected => self.connected,
            EditAction::BoxSelect => self.box_armed,
            EditAction::Bisect => self.bisect,
            EditAction::BeginKnife { .. } => self
                .gesture
                .as_ref()
                .is_some_and(input::Gesture::is_knifing),
            EditAction::Bones(action) => doc.is_some_and(|d| bones::active(d, action)),
            _ => false,
        }
    }
    pub(in crate::editor) fn transform_to_revert(
        &self,
        index: Option<usize>,
        property: TransformProperty,
    ) -> Option<Transform> {
        model_transform_revert(self.documents.get(&index?)?, property)
    }

    pub fn available(&self, action: EditAction, index: Option<usize>) -> bool {
        if let Some(gesture) = self.gesture.as_ref().filter(|g| g.is_beveling()) {
            return match action {
                EditAction::Cancel => true,
                EditAction::Bevel(control) => gesture.bevel_control_available(control),
                _ => false,
            };
        }
        if let Some(gesture) = self.gesture.as_ref().filter(|g| g.is_preview_tool()) {
            return match action {
                EditAction::Cancel => true,
                EditAction::LoopCut(control) => gesture.loop_control_available(control),
                _ => false,
            };
        }
        if matches!(action, EditAction::Menu | EditAction::Mode(Mode::Object)) {
            return true;
        }
        if action == EditAction::Wireframe {
            return index.and_then(|index| self.documents.get(&index))
                .is_some_and(|doc| doc.mode == Mode::Paint && doc.can_store_paint_preview());
        }
        let doc = index.and_then(|i| self.documents.get(&i));
        let Some(doc) = doc else {
            return false;
        };
        if let EditAction::Bones(bone) = action {
            return doc.mode == Mode::Armature && bones::available(self, doc, bone);
        }
        if doc.mode == Mode::Armature && bones::remap(action).is_none() {
            return false;
        }
        if matches!(doc.mode, Mode::Uv | Mode::Paint)
            && !matches!(
                action,
                EditAction::Menu
                    | EditAction::Mode(_)
                    | EditAction::ToggleMode
                    | EditAction::Save
                    | EditAction::Undo
                    | EditAction::Redo
                    | EditAction::SelectObject(_)
                    | EditAction::Focus
                    | EditAction::Cancel
            )
        {
            return false;
        }
        if self.saving.is_some() && matches!(action, EditAction::Save) {
            return false;
        }
        match action {
            EditAction::RevertTransform(property) => {
                model_transform_revert(doc, property).is_some()
            }
            EditAction::Bevel(_) | EditAction::LoopCut(_) => false,
            EditAction::BeginLoopCut => {
                doc.mode == Mode::Edit
                    && self.gesture.is_none()
                    && doc.active().is_some_and(|object| !object.hidden)
            }
            EditAction::AdjustLoopCut => {
                index
                    .and_then(|index| self.last_loop_cut.get(&index))
                    .is_some_and(|last| doc.mode == Mode::Edit && last.revision == doc.revision)
                    && self.gesture.is_none()
            }
            EditAction::BevelTool => self.gesture.is_none() && doc.mode == Mode::Edit,
            EditAction::BeginBevel { .. } => {
                self.gesture.is_none() && doc.mode == Mode::Edit && doc.selection_center().is_some()
            }
            EditAction::AdjustBevel => index
                .and_then(|index| self.last_bevel.get(&index))
                .is_some_and(|last| doc.mode == Mode::Edit && last.revision == doc.revision),
            EditAction::Undo => !doc.undo.is_empty() && self.gesture.is_none(),
            EditAction::Redo => !doc.redo.is_empty() && self.gesture.is_none(),
            EditAction::Save => doc.dirty() || doc.paint_busy || doc.paint_set_changed()
                || doc.model_camera_changed() || doc.source.needs_editdata(),
            EditAction::Element(_) => doc.mode == Mode::Edit,
            EditAction::CreateMaterial | EditAction::AssignMaterial { .. } => {
                doc.can_assign_material() && self.gesture.is_none() && !doc.paint_busy
            }
            EditAction::Pivot(_) | EditAction::SnapTarget(_) => {
                matches!(doc.mode, Mode::Object | Mode::Edit | Mode::Armature) && self.gesture.is_none()
            }
            EditAction::SelectEdgeLoop
            | EditAction::Operate(
                Operation::SlideEdges { .. }
                | Operation::BevelEdges
                | Operation::MarkUvSeam
                | Operation::ClearUvSeam,
            ) => {
                doc.mode == Mode::Edit
                    && doc.selection.kind == Element::Edge
                    && !doc.selection.edges.is_empty()
                    && self.gesture.is_none()
            }
            EditAction::Bisect => doc.mode == Mode::Edit,
            EditAction::BeginKnife { .. } => {
                doc.mode == Mode::Edit
                    && self.gesture.is_none()
                    && doc.active().is_some_and(|object| !object.hidden)
            }
            EditAction::ExtrudeTool => {
                self.gesture.is_none()
                    && doc.mode == Mode::Edit
                    && (self.extrude_tool || doc.active().is_some_and(|object| !object.hidden))
            }
            EditAction::BeginExtrude => {
                self.available(EditAction::Operate(Operation::Extrude), index)
            }
            EditAction::Operate(op) => match op {
                Operation::Extrude => {
                    doc.mode == Mode::Edit
                        && self.gesture.is_none()
                        && doc.active().is_some_and(|object| {
                            !object.hidden
                                && match doc.selection.kind {
                                    Element::Vertex => !doc.selection.vertices.is_empty(),
                                    Element::Edge => !doc.selection.edges.is_empty(),
                                    Element::Face => !doc.selection.faces.is_empty(),
                                }
                        })
                }
                Operation::Join | Operation::ApplyTransform | Operation::OriginToGeometry => {
                    doc.mode == Mode::Object
                }
                Operation::DeleteFaces => doc.mode == Mode::Edit,
                _ => true,
            },
            _ => true,
        }
    }
    pub(super) fn set_model_mode(&mut self, index: usize, mode: Mode, viewer: &mut Viewer) {
        self.clear_gesture(Some(index), false);
        let Some(doc) = self.documents.get_mut(&index) else {
            self.status = self.errors.get(&index).cloned()
                .unwrap_or_else(|| "Модель ещё загружается".into());
            return;
        };
        self.extrude_tool = false;
        self.bevel_tool = false;
        self.box_start = None;
        self.menu = false;
        self.bisect = false;
        self.bisect_start = None;
        viewer.gesture = None;
        doc.set_mode(mode);
        self.status.clear();
        if mode == Mode::Armature {
            self.status = "Кости · Shift+A — добавить · E — выдавить · G/R/S — двигать · X — удалить · Ctrl+P — родитель · Tab — выйти".into();
        }
    }

    pub(super) fn clear_gesture(&mut self, _doc_index: Option<usize>, cancel: bool) {
        if let Some(gesture) = self.gesture.take() {
            if gesture.is_loop_cutting() || gesture.is_knifing() {
                self.status.clear();
                return;
            }
            if let Some(doc) = self.documents.get_mut(&gesture.model) {
                if cancel || gesture.is_beveling() {
                    let model = gesture.model;
                    doc.restore(gesture.cancel_snapshot());
                    if let Some(last) = self.last_bevel.get_mut(&model)
                        && last.matches(doc)
                    {
                        last.revision = doc.revision;
                    }
                    self.status.clear();
                } else if doc.validate().is_ok() {
                    doc.checkpoint(gesture.origin());
                } else {
                    let error = doc.validate().unwrap_err();
                    doc.restore(gesture.origin());
                    self.status = if doc.mode == Mode::Armature {
                        format!("Преобразование отменено: {error}")
                    } else {
                        "Преобразование отменено: вырожденная геометрия".into()
                    };
                }
            }
        }
    }
}

pub(super) fn initialize(
    mut state: ResMut<State>,
    viewer: Res<Viewer>,
    editor: Res<Editor>,
    uv: Res<uv::UvState>,
    gltfs: Res<Assets<Gltf>>,
    server: Res<AssetServer>,
    gltf_meshes: Res<Assets<GltfMesh>>,
    gltf_materials: Res<Assets<GltfMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    prepared: Query<(), (With<Prepared>, Without<PreviewImpostor>)>,
) {
    let Some(index) = editor.viewing_model.filter(|_| viewer.fitted) else {
        return;
    };
    let Some(_) = viewer.root.filter(|root| prepared.contains(*root)) else {
        return;
    };
    if state.documents.contains_key(&index) || state.errors.contains_key(&index) {
        return;
    }
    let Some(source) = viewer.source.as_ref() else {
        return;
    };
    let ModelSource::Glb(handle) = source else {
        state.errors.insert(
            index,
            "FBX · просмотр модели. Правка сетки и UV доступна для GLB.".into(),
        );
        return;
    };
    let Some(asset) = gltfs.get(handle) else {
        return;
    };
    // Handle::default() is Bevy's pink diagnostic material. Reuse the GLTF
    // loader's fallback so unassigned primitives match their scene instances.
    state.default_material = server.load(
        bevy::asset::AssetPath::from(editor.project.catalog[index].asset.clone()).with_label(
            format!("{}/std", bevy::gltf::GltfAssetLabel::DefaultMaterial),
        ),
    );
    let path = match document::source_path(&editor.root, &editor.project.catalog[index].asset) {
        Ok(path) => path,
        Err(error) => {
            state.errors.insert(index, error);
            return;
        }
    };
    let result = (|| {
        let source = document::glb::Glb::load(&path)?;
        let editable = source.editable_data()?;
        let parsed = bevy::gltf::gltf::Gltf::from_slice(&editable).map_err(|e| e.to_string())?;
        let blob = parsed.blob.as_deref().unwrap_or_default();
        let mut objects = Vec::new();
        let mut pool = HashMap::new();
        struct Import<'a> {
            asset: &'a Gltf,
            gltf_meshes: &'a Assets<GltfMesh>,
            gltf_materials: &'a Assets<GltfMaterial>,
            materials: &'a mut Assets<StandardMaterial>,
            pool: &'a mut HashMap<bevy::asset::AssetId<GltfMaterial>, Handle<StandardMaterial>>,
            default: Handle<StandardMaterial>,
            blob: &'a [u8],
            gltf: &'a bevy::gltf::gltf::Document,
            json: &'a serde_json::Value,
            source: &'a document::glb::Glb,
            detect_udim: bool,
        }
        fn visit(
            node: bevy::gltf::gltf::Node,
            parent: Mat4,
            objects: &mut Vec<Object>,
            ctx: &mut Import,
            depth: usize,
        ) -> Result<(), String> {
            if depth > 256 {
                return Err("Слишком глубокая иерархия модели".into());
            }
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                // Skinned meshes are editable: joint weights travel with the corners.
                // Morph targets store per-vertex offsets that topology edits would scramble.
                if mesh.primitives().any(|p| p.morph_targets().len() > 0) {
                    return Err("Сетки с morph targets (shape keys) доступны только для просмотра; топология защищена от повреждения".into());
                }
                if !world.is_finite() || world.determinant().abs() < 1.0e-20 {
                    return Err("Матрица объекта содержит нулевой масштаб; примените трансформации в исходном файле".into());
                }
                let transform = Transform::from_matrix(world);
                if !world.is_finite()
                    || transform.scale.abs().min_element() < 1.0e-7
                    || transform
                        .to_matrix()
                        .to_cols_array()
                        .iter()
                        .zip(world.to_cols_array())
                        .any(|(a, b)| (*a - b).abs() > 0.001)
                {
                    return Err("Матрица объекта содержит сдвиг или нулевой масштаб; примените трансформации в исходном файле".into());
                }
                let loaded = ctx.source.runtime_mesh_index(node.index(), mesh.index())
                    .and_then(|index| ctx.asset.meshes.get(index))
                    .and_then(|h| ctx.gltf_meshes.get(h))
                    .ok_or("Геометрия ещё не загружена")?;
                let mut geometry = Geometry::default();
                let mut slots = Vec::new();
                for primitive in mesh.primitives() {
                    let i = primitive.index();
                    let reader =
                        primitive.reader(|buffer| (buffer.index() == 0).then_some(ctx.blob));
                    let positions = reader
                        .read_positions()
                        .ok_or("Координаты должны находиться во внутреннем буфере GLB")?
                        .collect::<Vec<_>>();
                    let topology = match primitive.mode() {
                        bevy::gltf::gltf::mesh::Mode::Triangles => PrimitiveTopology::TriangleList,
                        bevy::gltf::gltf::mesh::Mode::TriangleStrip => {
                            PrimitiveTopology::TriangleStrip
                        }
                        bevy::gltf::gltf::mesh::Mode::Lines => PrimitiveTopology::LineList,
                        _ => {
                            return Err(
                                "Правка поддерживает треугольные поверхности и рёбра".into()
                            );
                        }
                    };
                    let mut data = Mesh::new(topology, bevy::asset::RenderAssetUsages::MAIN_WORLD);
                    data.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
                    if let Some(v) = reader.read_normals() {
                        data.insert_attribute(Mesh::ATTRIBUTE_NORMAL, v.collect::<Vec<_>>());
                    }
                    for (channel, attribute) in
                        [(0, Mesh::ATTRIBUTE_UV_0), (1, Mesh::ATTRIBUTE_UV_1)]
                    {
                        if let Some(v) = reader.read_tex_coords(channel) {
                            data.insert_attribute(attribute, v.into_f32().collect::<Vec<_>>());
                        }
                    }
                    if let Some(joints) = reader.read_joints(0)
                        && let Some(weights) = reader.read_weights(0)
                    {
                        data.insert_attribute(
                            Mesh::ATTRIBUTE_JOINT_INDEX,
                            bevy::mesh::VertexAttributeValues::Uint16x4(joints.into_u16().collect()),
                        );
                        data.insert_attribute(
                            Mesh::ATTRIBUTE_JOINT_WEIGHT,
                            weights.into_f32().collect::<Vec<_>>(),
                        );
                    }
                    if let Some(v) = reader.read_colors(0) {
                        data.insert_attribute(
                            Mesh::ATTRIBUTE_COLOR,
                            v.into_rgba_f32().collect::<Vec<_>>(),
                        );
                    }
                    if let Some(v) = reader.read_indices() {
                        data.insert_indices(Indices::U32(v.into_u32().collect()));
                    }
                    let topology =
                        &ctx.json["meshes"][mesh.index()]["extras"]["bevy_editor_topology"];
                    let id_colors = document::glb::read_id_colors(
                        ctx.gltf, &primitive, ctx.blob, data.count_vertices(),
                    )?;
                    let source_parts = document::glb::read_source_parts(
                        ctx.gltf, &primitive, ctx.blob, data.count_vertices(),
                    )?;
                    document::from_mesh_with_topology(
                        &data,
                        &mut geometry,
                        i,
                        (topology["version"].as_u64() == Some(1))
                            .then(|| &topology["primitives"][i]),
                        id_colors.as_deref(),
                        source_parts.as_deref(),
                    )?;
                    let material = if let Some(handle) =
                        loaded.primitives.get(i).and_then(|p| p.material.as_ref())
                    {
                        if let Some(cached) = ctx.pool.get(&handle.id()) {
                            cached.clone()
                        } else {
                            let value = ctx
                                .gltf_materials
                                .get(handle)
                                .ok_or("Материал ещё не загружен")?;
                            let handle_material = ctx
                                .materials
                                .add(bevy::pbr::gltf::standard_material_from_gltf_material(value));
                            ctx.pool.insert(handle.id(), handle_material.clone());
                            handle_material
                        }
                    } else {
                        ctx.default.clone()
                    };
                    let primitive = &ctx.json["meshes"][mesh.index()]["primitives"][i];
                    slots.push(MaterialSlot {
                        authored: None,
                        paint: ctx.source.paint_surface(primitive)?,
                        bake_fixes: ctx.source.bake_fixes(primitive)?,
                        material,
                        source: primitive.clone(),
                    });
                }
                let topology = &ctx.json["meshes"][mesh.index()]["extras"]["bevy_editor_topology"];
                if topology["version"].as_u64() == Some(1) {
                    geometry.restore_uv_seams(&topology["uv_seams"])?;
                }
                geometry.validate()?;
                let mut object = Object {
                    id: node.index(),
                    source_node: Some(node.index()),
                    name: node
                        .name()
                        .or(mesh.name())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Объект {}", node.index() + 1)),
                    geometry: geometry.into(),
                    transform,
                    materials: slots,
                    hidden: false,
                };
                document::udim::import(&mut object, ctx.detect_udim);
                objects.push(object);
            }
            for child in node.children() {
                visit(child, world, objects, ctx, depth + 1)?;
            }
            Ok(())
        }
        {
            let mut ctx = Import {
                asset,
                gltf_meshes: &gltf_meshes,
                gltf_materials: &gltf_materials,
                materials: &mut materials,
                pool: &mut pool,
                default: state.default_material.clone(),
                blob,
                gltf: &parsed.document,
                json: &source.json,
                source: &source,
                detect_udim: uv.detect_udim_on_import(),
            };
            let scene = parsed
                .default_scene()
                .or_else(|| parsed.scenes().next())
                .ok_or("В модели нет сцены")?;
            for root in scene.nodes() {
                visit(root, Mat4::IDENTITY, &mut objects, &mut ctx, 0)?;
            }
        }
        let mut doc = Document::new(source, objects);
        doc.initialize_bake_defaults(uv.bake_defaults());
        doc.paint_default_size = uv.texture_size_on_import();
        doc.auto_bake_pending = uv.bake_on_load();
        doc.validate()?;
        Ok::<_, String>(doc)
    })();
    match result {
        Ok(doc) => {
            state.documents.insert(index, doc);
            state.rendered = None;
            state.status.clear();
        }
        Err(error) => {
            if error.contains("ещё")
                && viewer
                    .started
                    .is_some_and(|start| start.elapsed().as_secs() < 30)
            {
                state.status = error;
            } else {
                state.errors.insert(index, error);
            }
        }
    }
}

#[derive(Component)]
pub(super) struct OwnedModel;

pub(super) fn render(
    mut state: ResMut<State>,
    mut viewer: ResMut<Viewer>,
    editor: Res<Editor>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    owned: Query<(), With<OwnedModel>>,
    impostors: Query<(), With<PreviewImpostor>>,
    uv: Res<uv::UvState>,
) {
    let Some(index) = editor.viewing_model else {
        state.rendered = None;
        state.render_objects.clear();
        return;
    };
    let Some(doc) = state.documents.get(&index) else {
        return;
    };
    let Some(mut root) = viewer.root.filter(|root| !impostors.contains(*root)) else {
        return;
    };
    if state.rendered == Some((root, doc.revision)) {
        return;
    }
    let objects = doc.objects.clone();
    let revision = doc.revision;
    let uv_mode = doc.mode == Mode::Uv;
    if !owned.contains(root) {
        commands.entity(root).try_despawn();
        let Some(stage) = viewer.stage else {
            return;
        };
        root = commands
            .spawn((
                OwnedModel,
                Prepared,
                Transform::IDENTITY,
                Visibility::Inherited,
                ChildOf(stage),
            ))
            .id();
        viewer.root = Some(root);
        state.render_objects.clear();
    }
    let mut previous = std::mem::take(&mut state.render_objects);
    for mut object in objects {
        if uv_mode {
            object.geometry = uv.display_geometry(index, &object);
        }
        let render_materials = object.materials.iter()
            .map(|slot| (slot.material.clone(), slot.udim()))
            .collect::<Vec<_>>();
        let old = previous.remove(&object.id);
        if let Some(old) = old
            .as_ref()
            .filter(|old| old.geometry == object.geometry && old.materials == render_materials)
        {
            commands.entity(old.entity).try_insert((
                Name::new(object.name),
                object.transform,
                if object.hidden {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                },
            ));
            state.render_objects.insert(object.id, old.clone());
            continue;
        }
        let edges = old
            .as_ref()
            .filter(|old| {
                old.geometry == object.geometry
                    || (old.geometry.faces == object.geometry.faces
                        && old.geometry.loose_edges == object.geometry.loose_edges)
            })
            .map_or_else(
                || Arc::new(object.geometry.edges()),
                |old| old.edges.clone(),
            );
        if let Some(old) = old {
            commands.entity(old.entity).try_despawn();
        }
        let entity = commands
            .spawn((
                Name::new(std::mem::take(&mut object.name)),
                object.transform,
                if object.hidden {
                    Visibility::Hidden
                } else {
                    Visibility::Inherited
                },
                RenderLayers::layer(LAYER),
                ChildOf(root),
            ))
            .id();
        for (slot, mut buffers) in object.geometry.buffers() {
            if buffers.indices.is_empty() {
                continue;
            }
            buffers.localize_uv(object.uv_offset(slot));
            let handle = meshes.add(document::render_mesh(buffers));
            let material = object
                .materials
                .get(slot)
                .map_or_else(|| state.default_material.clone(), |m| m.material.clone());
            commands.spawn((
                Mesh3d(handle.clone()),
                MeshMaterial3d(material.clone()),
                xray::SourceMaterial(material),
                super::paint::sets::SetPart(object.id, slot),
                RenderLayers::layer(LAYER),
                ChildOf(entity),
            ));
        }
        if !object.geometry.loose_edges.is_empty() {
            let positions = object.geometry.line_positions();
            let mut mesh = Mesh::new(
                PrimitiveTopology::LineList,
                bevy::asset::RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; positions.len()]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            commands.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(state.default_material.clone()),
                RenderLayers::layer(LAYER),
                ChildOf(entity),
            ));
        }
        state.render_objects.insert(
            object.id,
            RenderedObject {
                entity,
                geometry: object.geometry,
                materials: render_materials,
                edges,
            },
        );
    }
    for (_, old) in previous {
        commands.entity(old.entity).try_despawn();
    }
    state.rendered = Some((root, revision));
}

pub(super) fn request_close(editor: &mut Editor, index: usize) {
    if editor.dirty_models.contains(&index) {
        editor.open_model_tab(index);
        editor.pending = Some(crate::editor::PendingAction::CloseModelTab(index));
        editor.status = "Есть несохранённые изменения модели".into();
    } else {
        editor.close_model_tab(index);
    }
}

pub(super) fn process_actions(
    actions: &[Action],
    editor: &mut Editor,
    viewer: &mut Viewer,
    state: &mut State,
    server: &AssetServer,
    previews: &mut crate::editor::thumbnails::Thumbnails,
    materials: &mut Assets<StandardMaterial>,
    shift: bool,
) {
    if let Some((index, objects, custom_bakes, bake_settings, cage_edits, armature, recovery_edits, result, reply)) = state.saving.as_mut().and_then(|job| {
        block_on(poll_once(&mut job.task)).map(|result| {
            (job.index, job.objects.clone(), job.custom_bakes.clone(), job.bake_settings.clone(), job.cage_edits.clone(), job.armature.clone(), job.recovery_edits, result, job.reply.take())
        })
    }) {
        state.saving = None;
        let completion = reply.as_ref().map(|_| result.as_ref().map(|source| source.path.clone()).map_err(Clone::clone));
        match result {
            Ok(source) => {
                if let Some(doc) = state.documents.get_mut(&index) {
                    doc.source = source;
                    doc.saved = objects;
                    doc.saved_custom_bakes = custom_bakes;
                    doc.saved_bake_settings = bake_settings;
                    doc.saved_cage_edits = cage_edits;
                    doc.saved_armature = armature;
                    doc.saved_recovery_edits = recovery_edits;
                    doc.ui_revision += 1;
                    if !doc.dirty() {
                        state.recovery.clear(&doc.source.path);
                    }
                }
                editor.status = "Модель сохранена в GLB".into();
                // Scene instances retain Scene0 after the viewer releases its
                // GLTF root, including when Save also closes the model tab.
                server.reload(format!("{}#Scene0", editor.project.catalog[index].asset));
                previews.invalidate_asset(&editor.project.catalog[index].asset);
                if let Some(
                    crate::editor::PendingAction::CloseModelTab(id)
                    | crate::editor::PendingAction::CloseModelEditor(id),
                ) = editor.pending
                {
                    if id == index {
                        let exiting = matches!(
                            editor.pending,
                            Some(crate::editor::PendingAction::CloseModelEditor(_))
                        );
                        editor.pending = None;
                        editor.close_model_tab(index);
                        if let Some(doc) = state.documents.remove(&index) {
                            state.recovery.clear(&doc.source.path);
                        }
                        editor.dirty_models.remove(&index);
                        if exiting {
                            editor.continue_exit();
                        }
                    }
                }
            }
            Err(error) => {
                editor.status = format!("Не удалось сохранить модель · {error}");
            }
        }
        if let Some((reply, completion)) = reply.zip(completion) {
            reply(completion);
        }
    }
    for &action in actions {
        if state.gesture.as_ref().is_some_and(|gesture| {
            gesture.is_preview_tool()
                && match action {
                    Action::CloseModelTab(index) => gesture.model == index,
                    Action::ViewModel(index) => gesture.model != index,
                    Action::ModelView(ModelViewAction::Close | ModelViewAction::Retry) => true,
                    _ => false,
                }
        }) {
            state.clear_gesture(None, true);
        }
        if let Some(
            crate::editor::PendingAction::CloseModelTab(index)
            | crate::editor::PendingAction::CloseModelEditor(index),
        ) = editor.pending
        {
            match action {
                Action::SaveAndContinue => state.start_save(index, editor),
                Action::DiscardAndContinue => {
                    if state.saving.is_none() {
                        let exiting = matches!(
                            editor.pending,
                            Some(crate::editor::PendingAction::CloseModelEditor(_))
                        );
                        if let Some(doc) = state.documents.remove(&index) {
                            state.recovery.clear(&doc.source.path);
                        }
                        editor.dirty_models.remove(&index);
                        editor.pending = None;
                        editor.close_model_tab(index);
                        if exiting {
                            editor.continue_exit();
                        }
                    }
                }
                Action::CancelPending => {
                    editor.pending = None;
                    editor.exit_queue.clear();
                }
                _ => {}
            }
            continue;
        }
        if editor.pending.is_some()
            || editor.viewing_image.is_some()
            || editor.browser_popup
            || editor.hdri_library_open
        {
            continue;
        }
        let action = match action {
            Action::ModelView(ModelViewAction::Edit(action)) => action,
            action => match toolbar_action(action) {
                Some(action) => action,
                None => continue,
            },
        };
        let Some(index) = editor.viewing_model else {
            continue;
        };
        if state
            .gesture
            .as_ref()
            .is_some_and(input::Gesture::is_preview_tool)
            && !matches!(
                action,
                EditAction::Cancel | EditAction::Bevel(_) | EditAction::LoopCut(_)
            )
        {
            continue;
        }
        if state.mode(Some(index)) == Mode::Uv && !state.available(action, Some(index)) {
            continue;
        }
        let action = if state.mode(Some(index)) == Mode::Armature {
            match bones::remap(action) {
                Some(action) => action,
                None => {
                    state.status = "В режиме «Кости» эта команда недоступна".into();
                    continue;
                }
            }
        } else {
            action
        };
        if state.input_error.is_some()
            && !matches!(action, EditAction::Cancel | EditAction::Wireframe)
        {
            state.status = state.input_error.clone().unwrap();
            continue;
        }
        match action {
            EditAction::LoopCut(control) => {
                if let Some(gesture) = state.gesture.as_mut().filter(|g| g.model == index) {
                    gesture.set_loop_control(control);
                }
            }
            EditAction::Bevel(control) => {
                if let Some(gesture) = state.gesture.as_mut().filter(|g| g.model == index) {
                    let slots = state.documents[&index]
                        .active()
                        .map_or(0, |o| o.materials.len());
                    gesture.set_bevel_control(control, slots);
                }
            }
            EditAction::Menu => {
                state.clear_gesture(Some(index), false);
                state.menu = !state.menu;
                state.add_menu = false;
            }
            EditAction::AddMenu => {
                state.clear_gesture(Some(index), false);
                state.add_menu = !state.add_menu;
                state.menu = false;
            }
            EditAction::Save => {
                state.clear_gesture(Some(index), false);
                state.start_save(index, editor);
            }
            EditAction::Cancel => {
                state.clear_gesture(Some(index), true);
                state.menu = false;
                state.add_menu = false;
                state.box_start = None;
                state.box_armed = false;
                state.bisect = false;
                state.bisect_start = None;
                state.extrude_tool = false;
                state.bevel_tool = false;
            }
            EditAction::ExtrudeTool => {
                if state.available(action, Some(index)) {
                    state.extrude_tool = !state.extrude_tool;
                    state.bevel_tool = false;
                    state.box_start = None;
                    state.box_armed = false;
                    state.bisect = false;
                    state.bisect_start = None;
                }
            }
            EditAction::BevelTool => {
                if state.available(action, Some(index)) {
                    state.bevel_tool = !state.bevel_tool;
                    state.extrude_tool = false;
                    state.box_start = None;
                    state.box_armed = false;
                    state.bisect = false;
                    state.bisect_start = None;
                }
            }
            EditAction::BeginExtrude => {
                if state.available(action, Some(index)) {
                    state.bevel_tool = false;
                    let doc = &state.documents[&index];
                    state.gesture = input::Gesture::extrude(doc, index, &viewer);
                    state.box_start = None;
                    viewer.gesture = None;
                } else {
                    state.status = "Выделите вершины, рёбра или грани для экструдирования".into();
                }
            }
            EditAction::BeginBevel { .. } | EditAction::AdjustBevel => {
                if !state.available(action, Some(index)) {
                    state.status = "Выделите геометрию или завершите предыдущую операцию".into();
                    continue;
                }
                let doc = &state.documents[&index];
                state.gesture = match action {
                    EditAction::BeginBevel { vertices } => {
                        input::Gesture::bevel(doc, index, vertices)
                    }
                    _ => input::Gesture::adjust_bevel(doc, index, &state.last_bevel[&index]),
                };
                if state.gesture.is_some() {
                    state.box_start = None;
                    state.box_armed = false;
                    state.bisect = false;
                    state.bisect_start = None;
                    state.menu = false;
                    state.add_menu = false;
                    state.extrude_tool = false;
                    viewer.gesture = None;
                }
            }
            EditAction::BeginLoopCut | EditAction::AdjustLoopCut => {
                if !state.available(action, Some(index)) {
                    continue;
                }
                let doc = &state.documents[&index];
                state.gesture = if action == EditAction::BeginLoopCut {
                    input::Gesture::loop_cut(doc, index)
                } else {
                    input::Gesture::adjust_loop_cut(doc, index, &state.last_loop_cut[&index])
                };
                state.box_start = None;
                state.box_armed = false;
                state.bisect = false;
                state.bisect_start = None;
                state.menu = false;
                state.add_menu = false;
                state.extrude_tool = false;
                state.bevel_tool = false;
                viewer.gesture = None;
            }
            EditAction::BeginKnife { only_selected } => {
                if !state.available(action, Some(index)) {
                    continue;
                }
                let doc = &state.documents[&index];
                state.gesture = input::Gesture::knife(doc, index, only_selected);
                state.box_start = None;
                state.box_armed = false;
                state.bisect = false;
                state.bisect_start = None;
                state.menu = false;
                state.add_menu = false;
                state.extrude_tool = false;
                state.bevel_tool = false;
                viewer.gesture = None;
            }
            EditAction::Begin(tool) => {
                state.box_start = None;
                state.box_auto = false;
                if let Some(doc) = state.documents.get(&index) {
                    if let Some(pivot) = doc.pivot() {
                        state.gesture =
                            Some(input::Gesture::new(tool, doc.snapshot(), index, pivot));
                        viewer.gesture = None;
                    }
                }
            }
            EditAction::Tool(tool) => {
                state.box_start = None;
                state.box_auto = false;
                state.tool = tool;
                state.extrude_tool = false;
                state.bevel_tool = false;
                state.clear_gesture(Some(index), true);
            }
            EditAction::Xray => state.xray = !state.xray,
            EditAction::FaceSides(sides) => state.face_sides = sides,
            EditAction::Wireframe => {
                if let Some(doc) = state.documents.get_mut(&index)
                    && doc.mode == Mode::Paint && doc.can_store_paint_preview()
                {
                    doc.paint_uv.show_wire_3d = !doc.paint_uv.show_wire_3d;
                    doc.ui_revision += 1;
                }
            }
            EditAction::Local => state.local = !state.local,
            EditAction::Snap => state.snap = !state.snap,
            EditAction::SnapTarget(target) if state.available(action, Some(index)) => {
                state.snap_target = target;
                state.snap = true;
            }
            EditAction::Pivot(mode) if state.available(action, Some(index)) => {
                let doc = state.documents.get_mut(&index).unwrap();
                doc.pivot_mode = mode;
                doc.ui_revision += 1;
            }
            EditAction::Proportional => state.proportional = !state.proportional,
            EditAction::Connected => state.connected = !state.connected,
            EditAction::BoxSelect => {
                state.box_armed = true;
                state.bisect = false;
            }
            EditAction::Bisect => {
                state.extrude_tool = false;
                state.bevel_tool = false;
                state.bisect = state.mode(Some(index)) == Mode::Edit;
                state.bisect_start = None;
                state.box_armed = false;
            }
            EditAction::Focus => {
                if let Some(doc) = state.documents.get(&index) {
                    if let Some(center) = doc.pivot() {
                        let radius = doc.active().map_or(viewer.radius, |o| {
                            o.geometry.radius() * o.transform.scale.abs().max_element() * 0.5
                        });
                        viewer.center = center;
                        viewer.distance = fit_distance(radius.max(0.001), 1.0, viewer.fov());
                        viewer.fitted = true;
                    }
                }
            }
            EditAction::Mode(mode) => state.set_model_mode(index, mode, viewer),
            EditAction::Bones(bone) => bones::act(state, index, bone, viewer, shift),
            _ => {
                state.clear_gesture(Some(index), false);
                let Some(doc) = state.documents.get_mut(&index) else {
                    state.status = state
                        .errors
                        .get(&index)
                        .cloned()
                        .unwrap_or("Модель ещё загружается".into());
                    continue;
                };
                let result: Result<(), String> = (|| {
                    match action {
                        EditAction::ToggleMode => {
                            state.extrude_tool = false;
                            state.bevel_tool = false;
                            state.box_start = None;
                            doc.set_mode(if doc.mode == Mode::Object {
                                Mode::Edit
                            } else {
                                Mode::Object
                            });
                            state.bisect = false;
                            state.bisect_start = None;
                            viewer.gesture = None;
                        }
                        EditAction::Element(kind) => {
                            if let Some(mesh) = doc.active().map(|o| o.geometry.clone()) {
                                doc.selection.convert(kind, &mesh);
                                doc.ui_revision += 1;
                            }
                        }
                        EditAction::Operate(operation) => {
                            doc.operate(operation)?;
                        }
                        EditAction::Undo => doc.undo(),
                        EditAction::Redo => doc.redo(),
                        EditAction::SelectObject(id) => doc.select_object(id, shift),
                        EditAction::SelectEdgeLoop => {
                            let mesh = &doc.active().ok_or("Выберите объект")?.geometry;
                            doc.selection.edges = mesh.edge_loops(&doc.selection.edges);
                            doc.ui_revision += 1;
                        }
                        EditAction::CreateMaterial => {
                            if !doc.can_assign_material() || doc.paint_busy {
                                return Err("Выделите грани для назначения материала".into());
                            }
                            let material = doc.material_draft.slot(materials);
                            doc.assign_material(material, &state.default_material)?;
                        }
                        EditAction::AssignMaterial { object, slot } => {
                            let material = doc
                                .objects
                                .iter()
                                .find(|o| o.id == object)
                                .and_then(|o| o.materials.get(slot))
                                .cloned()
                                .ok_or("Материал не найден")?;
                            doc.assign_material(material, &state.default_material)?;
                        }
                        EditAction::RevertTransform(property) => {
                            if let Some(reverted) = model_transform_revert(doc, property) {
                                let before = doc.snapshot();
                                doc.active_mut().unwrap().transform = reverted;
                                doc.checkpoint(before);
                            }
                        }
                        EditAction::SelectAll
                        | EditAction::Deselect
                        | EditAction::Invert
                        | EditAction::Linked
                        | EditAction::Grow
                        | EditAction::Shrink => {
                            if doc.mode == Mode::Object {
                                match action {
                                    EditAction::Deselect => doc.selected.clear(),
                                    EditAction::Invert => {
                                        doc.selected = doc
                                            .objects
                                            .iter()
                                            .filter(|o| !doc.selected.contains(&o.id))
                                            .map(|o| o.id)
                                            .collect()
                                    }
                                    _ => {
                                        doc.selected = doc
                                            .objects
                                            .iter()
                                            .filter(|o| !o.hidden)
                                            .map(|o| o.id)
                                            .collect()
                                    }
                                };
                            } else if let Some(mesh) = doc.active().map(|o| o.geometry.clone()) {
                                match action {
                                    EditAction::SelectAll => doc.selection.all(&mesh),
                                    EditAction::Deselect => doc.selection.clear(),
                                    EditAction::Invert => doc.selection.invert(&mesh),
                                    _ => doc.selection.connected(
                                        &mesh,
                                        matches!(action, EditAction::Grow),
                                        matches!(action, EditAction::Shrink),
                                    ),
                                }
                            }
                            doc.ui_revision += 1;
                        }
                        EditAction::Hide => {
                            for o in &mut doc.objects {
                                if doc.selected.contains(&o.id) {
                                    o.hidden = true;
                                }
                            }
                            doc.revision += 1;
                            doc.ui_revision += 1;
                        }
                        EditAction::Reveal => {
                            for o in &mut doc.objects {
                                o.hidden = false;
                            }
                            doc.revision += 1;
                            doc.ui_revision += 1;
                        }
                        EditAction::InsertPrimitive => {
                            let Some((_, kind, parameters, name)) = state.pending_primitive.take()
                                .filter(|(model, ..)| *model == index)
                            else {
                                return Ok(());
                            };
                            let geometry = kind.geometry(&parameters)?;
                            let before = doc.snapshot();
                            let id = doc.objects.iter().map(|o| o.id).max().unwrap_or(0) + 1;
                            let materials = doc.active().map_or(Vec::new(), |o| {
                                o.materials.first().cloned().into_iter().collect()
                            });
                            if doc.mode == Mode::Edit {
                                let o = doc.active_mut().ok_or("Нет активного объекта")?;
                                let offset = o.geometry.positions.len();
                                let m = o.transform.to_matrix().inverse()
                                    * Mat4::from_translation(viewer.center);
                                let normal_matrix = Mat3::from_mat4(m).inverse().transpose();
                                o.geometry.positions.extend(
                                    geometry
                                        .positions
                                        .into_iter()
                                        .map(|p| m.transform_point3(p)),
                                );
                                let first = o.geometry.faces.len();
                                o.geometry
                                    .faces
                                    .extend(geometry.faces.into_iter().map(|mut f| {
                                        for c in &mut f.corners {
                                            c.vertex += offset;
                                            c.source_normal = c.source_normal.map(|normal| {
                                                (normal_matrix * normal).normalize_or_zero()
                                            });
                                        }
                                        f
                                    }));
                                o.geometry.loose_edges.extend(
                                    geometry.loose_edges.into_iter()
                                        .map(|edge| Edge::new(edge.0 + offset, edge.1 + offset)),
                                );
                                doc.selection.clear();
                                doc.selection.kind = Element::Face;
                                doc.selection.faces =
                                    (first..doc.active().unwrap().geometry.faces.len()).collect();
                            } else {
                                doc.objects.push(Object {
                                    id,
                                    source_node: None,
                                    name,
                                    geometry: geometry.into(),
                                    transform: Transform::from_translation(viewer.center),
                                    materials,
                                    hidden: false,
                                });
                                doc.select_object(id, false);
                            }
                            doc.checkpoint(before);
                            state.add_menu = false;
                        }
                        _ => {}
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    state.status = error;
                } else {
                    state.status.clear();
                }
            }
        }
    }
    state
        .documents
        .retain(|index, _| editor.model_tabs.contains(index));
    state
        .errors
        .retain(|index, _| editor.model_tabs.contains(index));
    state
        .drafts
        .retain(|index| editor.model_tabs.contains(index));
    state
        .last_bevel
        .retain(|index, _| editor.model_tabs.contains(index));
    state
        .last_loop_cut
        .retain(|index, _| editor.model_tabs.contains(index));
    editor.dirty_models = state
        .documents
        .iter()
        .filter(|&(&index, doc)| state.document_dirty(index, doc))
        .map(|(&i, _)| i)
        .chain(state.drafts.iter().copied())
        .collect();
}

pub(super) fn update_recovery(
    editor: Res<Editor>,
    mut editing: ResMut<State>,
    mut exit: MessageReader<AppExit>,
    preferences: Res<recovery::Preferences>,
) {
    if let Some(event) = exit.read().last() {
        if matches!(event, AppExit::Success) {
            editing.recovery.clear_session();
        }
        return;
    }
    if editing.saving.is_none() && editing.gesture.is_none() && editing.recovery.due() {
        let state = &mut *editing;
        state.recovery.update(
            &editor.root,
            &preferences,
            state.documents.iter()
                .filter(|(index, doc)| editor.model_tabs.contains(index) || !doc.dirty())
                .map(|(_, doc)| doc),
        );
    }
}

pub(in crate::editor) fn shortcuts(
    keys: &ButtonInput<KeyCode>,
    state: Option<&State>,
    index: Option<usize>,
    paint: Option<&super::paint::PaintState>,
    actions: &mut MessageWriter<Action>,
) -> bool {
    // Modal transforms own number, axis, confirmation and cancellation keys.
    if state.is_some_and(|state| state.gesture.is_some()) {
        return true;
    }
    let mode = state.map_or(Mode::Object, |state| state.mode(index));
    if matches!(mode, Mode::Uv | Mode::Paint) {
        let control = keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]);
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        if mode == Mode::Paint && control && shift && keys.just_pressed(KeyCode::KeyS) {
            actions.write(Action::ModelView(ModelViewAction::Paint(super::paint::PaintAction::SaveCopy)));
            return true;
        }
        let edit = if control && keys.just_pressed(KeyCode::KeyS) {
            Some(EditAction::Save)
        } else if control && keys.just_pressed(KeyCode::KeyZ) {
            Some(if shift {
                EditAction::Redo
            } else {
                EditAction::Undo
            })
        } else if control && keys.just_pressed(KeyCode::KeyY) {
            Some(EditAction::Redo)
        } else if keys.just_pressed(KeyCode::Tab) {
            Some(EditAction::Mode(Mode::Object))
        } else {
            None
        };
        if let Some(action) = edit {
            if mode == Mode::Paint && matches!(action, EditAction::Undo | EditAction::Redo) {
                actions.write(Action::ModelView(ModelViewAction::Paint(
                    if action == EditAction::Undo {
                        super::paint::PaintAction::Undo
                    } else {
                        super::paint::PaintAction::Redo
                    },
                )));
            } else {
                actions.write(Action::ModelView(ModelViewAction::Edit(action)));
            }
        }
        if mode == Mode::Paint && edit.is_none() && !control && !shift
            && !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
            && let Some(action) = paint.and_then(|paint| paint.viewport_shortcut(index, keys))
        {
            actions.write(Action::ModelView(action));
        }
        if mode == Mode::Uv && keys.just_pressed(KeyCode::Escape) {
            actions.write(Action::ModelView(ModelViewAction::Uv(uv::UvAction::Cancel)));
        }
        return true;
    }
    if keys.just_pressed(KeyCode::Home) {
        actions.write(Action::ModelView(ModelViewAction::Fit));
        return true;
    }
    if mode == Mode::Armature && let Some(bone) = bones::shortcut(keys) {
        actions.write(Action::ModelView(ModelViewAction::Edit(EditAction::Bones(bone))));
        return true;
    }
    let control = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let action = if control {
        if keys.just_pressed(KeyCode::KeyS) {
            Some(EditAction::Save)
        } else if keys.just_pressed(KeyCode::KeyZ) {
            Some(if shift {
                EditAction::Redo
            } else {
                EditAction::Undo
            })
        } else if keys.just_pressed(KeyCode::KeyY) {
            Some(EditAction::Redo)
        } else if keys.just_pressed(KeyCode::KeyI) {
            Some(EditAction::Invert)
        } else if keys.just_pressed(KeyCode::KeyL) {
            Some(EditAction::Linked)
        } else if keys.just_pressed(KeyCode::KeyR) {
            Some(EditAction::BeginLoopCut)
        } else if keys.just_pressed(KeyCode::KeyT) {
            Some(EditAction::Operate(Operation::Triangulate))
        } else if keys.just_pressed(KeyCode::KeyB) && mode == Mode::Edit {
            Some(EditAction::BeginBevel { vertices: shift })
        } else if keys.just_pressed(KeyCode::KeyJ) {
            Some(EditAction::Operate(Operation::Join))
        } else {
            None
        }
    } else if keys.just_pressed(KeyCode::F9) && mode == Mode::Edit {
        let loop_cut = state
            .zip(index)
            .is_some_and(|(state, index)| state.available(EditAction::AdjustLoopCut, Some(index)));
        Some(if loop_cut {
            EditAction::AdjustLoopCut
        } else {
            EditAction::AdjustBevel
        })
    } else if keys.just_pressed(KeyCode::Tab) {
        Some(if shift {
            EditAction::Snap
        } else {
            EditAction::ToggleMode
        })
    } else if keys.just_pressed(KeyCode::Digit1) {
        Some(EditAction::Element(Element::Vertex))
    } else if keys.just_pressed(KeyCode::Digit2) {
        Some(EditAction::Element(Element::Edge))
    } else if keys.just_pressed(KeyCode::Digit3) {
        Some(EditAction::Element(Element::Face))
    } else if keys.just_pressed(KeyCode::KeyG) {
        Some(EditAction::Begin(Tool::Move))
    } else if keys.just_pressed(KeyCode::KeyR) {
        Some(EditAction::Begin(Tool::Rotate))
    } else if keys.just_pressed(KeyCode::KeyS) {
        Some(EditAction::Begin(Tool::Scale))
    } else if keys.just_pressed(KeyCode::KeyE) {
        Some(EditAction::BeginExtrude)
    } else if keys.just_pressed(KeyCode::KeyI) {
        Some(EditAction::Operate(Operation::Inset))
    } else if keys.just_pressed(KeyCode::KeyD) && shift {
        Some(EditAction::Operate(Operation::Duplicate))
    } else if keys.just_pressed(KeyCode::KeyA) {
        Some(if shift {
            EditAction::AddMenu
        } else if alt {
            EditAction::Deselect
        } else {
            EditAction::SelectAll
        })
    } else if keys.just_pressed(KeyCode::KeyJ) && alt {
        Some(EditAction::Operate(Operation::Quads))
    } else if keys.just_pressed(KeyCode::KeyF) {
        Some(if mode == Mode::Edit {
            EditAction::Operate(Operation::Fill)
        } else {
            EditAction::Focus
        })
    } else if keys.just_pressed(KeyCode::NumpadDecimal) {
        Some(EditAction::Focus)
    } else if keys.just_pressed(KeyCode::KeyQ) {
        Some(EditAction::Tool(Tool::Universal))
    } else if keys.just_pressed(KeyCode::KeyW) {
        Some(EditAction::Tool(Tool::Move))
    } else if keys.just_pressed(KeyCode::KeyM) {
        Some(EditAction::Operate(if alt {
            Operation::MergeDistance
        } else {
            Operation::MergeCenter
        }))
    } else if keys.just_pressed(KeyCode::KeyB) {
        Some(EditAction::BoxSelect)
    } else if keys.just_pressed(KeyCode::KeyK) {
        Some(EditAction::BeginKnife {
            only_selected: shift,
        })
    } else if keys.just_pressed(KeyCode::KeyO) {
        Some(if alt {
            EditAction::Connected
        } else {
            EditAction::Proportional
        })
    } else if keys.just_pressed(KeyCode::KeyZ) && alt {
        Some(EditAction::Xray)
    } else if keys.just_pressed(KeyCode::KeyH) {
        Some(if alt {
            EditAction::Reveal
        } else {
            EditAction::Hide
        })
    } else if keys.just_pressed(KeyCode::Delete) {
        Some(EditAction::Operate(Operation::Delete))
    } else if keys.just_pressed(KeyCode::Escape) {
        Some(EditAction::Cancel)
    } else {
        None
    };
    if let Some(action) = action {
        actions.write(Action::ModelView(ModelViewAction::Edit(action)));
        true
    } else {
        false
    }
}

#[cfg(test)]
#[path = "model_edit_tests.rs"]
mod tests;
