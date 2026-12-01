//! Scene MCP tools beyond basic transforms: naming, duplication, hierarchy,
//! complete light and environment settings, cameras, editor options and play.
use bevy::prelude::*;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::super::{
    Editor, Field, Selection, Tool,
    lighting::{self, LightingAction},
    scene_hierarchy::HierarchyAction,
    scene_shading::Shading,
    ui::model_viewer::shading::Mode as ShadingMode,
};
use super::{object, resolve, state};
use crate::lighting::{
    EnvironmentPreset, LightKind, LightPreset, LightingPreset, SceneLighting, ToneMap,
};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct RenameArgs {
    pub object_id: String,
    /// 1–128 printable characters.
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub(in crate::editor) enum HierarchyOperation {
    /// Convert a flat .scene document to an editable hierarchy. Object IDs change; call list_objects again.
    Enable,
    /// Add an empty folder at the top of the tree.
    AddFolder,
    /// Move object_id under parent_id (or to the root when parent_id is null), keeping its world pose.
    SetParent,
    /// Move object_id one place earlier among its siblings.
    MoveEarlier,
    /// Move object_id one place later among its siblings.
    MoveLater,
    /// Reset local overrides of an inherited scene-instance node.
    ResetOverrides,
    /// Turn a scene instance into editable local nodes.
    Unpack,
    /// Insert another native scene from list_scenes as an instance (scene_id).
    InsertScene,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct HierarchyArgs {
    pub operation: HierarchyOperation,
    pub object_id: Option<String>,
    /// New parent for set_parent; null or omitted moves the object to the root.
    pub parent_id: Option<String>,
    /// Scene ID from list_scenes for insert_scene.
    pub scene_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct EnvironmentArgs {
    /// Clear scene-specific lighting and use the editor defaults first.
    #[serde(default)]
    pub reset: bool,
    /// Replace lights and environment with a preset: daylight, warm_interior, night or studio.
    pub lighting_preset: Option<String>,
    /// Partial environment settings merged over the current ones: ambient_color [r,g,b 0–1],
    /// ambient_brightness, exposure_ev100, scene_lights, shadows, shadow_resolution,
    /// tonemapping, fog ({color,start,end} or null), hdri (preset or null), hdri_brightness,
    /// hdri_rotation (degrees), hdri_background. See list_scene_presets for allowed names.
    pub settings: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct CameraArgs {
    pub object_id: String,
    /// Field of view in degrees for perspective cameras, vertical size in metres for orthographic ones.
    pub lens: Option<f32>,
    /// Copy the current editor view position and rotation to the camera.
    #[serde(default)]
    pub align_to_view: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct OptionsArgs {
    /// universal, move, rotate or scale gizmo.
    pub tool: Option<String>,
    /// Use the object's local axes for gizmos.
    pub local_space: Option<bool>,
    pub snap: Option<bool>,
    /// Viewport shading: wire, solid, material or rendered.
    pub shading: Option<String>,
    /// Show light gizmos in the viewport.
    pub show_light_gizmos: Option<bool>,
    /// Show the scene tree sidebar.
    pub scene_tree: Option<bool>,
    /// Open or close the asset drawer.
    pub asset_drawer: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(deny_unknown_fields)]
pub(in crate::editor) struct PlayArgs {
    /// true starts the open scene in a separate game window, false stops it.
    pub running: bool,
}

fn name<T: Serialize>(value: T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn parse<T: for<'de> Deserialize<'de>>(value: &str, what: &str) -> Result<T, String> {
    serde_json::from_value(json!(value)).map_err(|_| format!("Unknown {what} '{value}'; use list_scene_presets"))
}

fn shading_name(mode: ShadingMode) -> &'static str {
    match mode {
        ShadingMode::Wire => "wire",
        ShadingMode::Solid => "solid",
        ShadingMode::Material => "material",
        ShadingMode::Rendered => "rendered",
    }
}

fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Universal => "universal",
        Tool::Move => "move",
        Tool::Rotate => "rotate",
        Tool::Scale => "scale",
    }
}

pub(in crate::editor) fn presets() -> Value {
    json!({
        "light_presets": LightPreset::ALL.map(name),
        "light_kinds": LightKind::ALL.map(name),
        "lighting_presets": LightingPreset::ALL.map(name),
        "environment_presets": EnvironmentPreset::ALL.map(name),
        "tone_maps": ToneMap::ALL.map(name),
        "shading_modes": ["wire", "solid", "material", "rendered"],
        "tools": ["universal", "move", "rotate", "scale"],
        "hierarchy_operations": ["enable", "add_folder", "set_parent", "move_earlier", "move_later",
            "reset_overrides", "unpack", "insert_scene"],
        "model_operations": super::modeling::OPERATIONS,
    })
}

pub(in crate::editor) fn options(editor: &Editor, shading: Option<&Shading>) -> Value {
    json!({
        "tool": tool_name(editor.tool),
        "local_space": editor.local_space,
        "snap": editor.snap,
        "shading": shading.map(|shading| shading_name(shading.mode)),
        "show_light_gizmos": editor.show_lights,
        "asset_drawer": editor.drawer,
        "scene_tree": !editor.sidebar.tree_collapsed(),
        "camera_preview": editor.pilot,
        "play": {"running": editor.play.running(), "error": editor.play.error},
    })
}

pub(in crate::editor) fn rename(editor: &mut Editor, args: RenameArgs) -> Result<Value, String> {
    let target = resolve(editor, &args.object_id)?;
    if matches!(target, Selection::Environment) {
        return Err("The scene environment cannot be renamed".into());
    }
    if matches!(target, Selection::Camera(_)) && editor.hierarchy_key(target).is_none() {
        return Err("Enable the scene hierarchy to rename cameras".into());
    }
    editor.rename_object(target, &args.name).map_err(str::to_owned)?;
    Ok(object(editor, target))
}

pub(in crate::editor) fn duplicate(editor: &mut Editor, id: &str) -> Result<Value, String> {
    let target = resolve(editor, id)?;
    if !matches!(target, Selection::Model(_) | Selection::Light(_) | Selection::Node(_)) {
        return Err("Only placed models, lights and hierarchy nodes can be duplicated".into());
    }
    let before = editor.edits.clone();
    editor.select(Some(target));
    editor.duplicate_targets();
    if editor.edits == before {
        return Err(editor.status.clone());
    }
    editor.finish_edit(before);
    let copies = editor.selected_targets();
    Ok(json!({ "copies": copies.into_iter().map(|copy| object(editor, copy)).collect::<Vec<_>>() }))
}

fn hierarchy_key(editor: &Editor, id: &str) -> Result<u32, String> {
    if editor.edits.hierarchy.is_none() {
        return Err("This scene has no hierarchy yet; call edit_hierarchy with operation enable".into());
    }
    let target = resolve(editor, id)?;
    editor.hierarchy_key(target).ok_or_else(|| format!("{id} is not part of the scene hierarchy"))
}

pub(in crate::editor) fn hierarchy(editor: &mut Editor, args: HierarchyArgs) -> Result<Value, String> {
    if !editor.definition().is_native() {
        return Err("Hierarchy editing is available in .scene documents".into());
    }
    let before = editor.edits.clone();
    let object_target = |editor: &Editor| {
        args.object_id
            .as_deref()
            .ok_or_else(|| "Pass object_id".to_string())
            .and_then(|id| resolve(editor, id))
    };
    match args.operation {
        HierarchyOperation::Enable => {
            if editor.edits.hierarchy.is_some() {
                return Ok(json!({"enabled": true, "changed": false}));
            }
            editor.select(None);
            editor.enable_hierarchy().map_err(|error| error.to_string())?;
            editor.finish_edit(before);
            return Ok(json!({"enabled": true, "changed": true}));
        }
        HierarchyOperation::SetParent => {
            let key = hierarchy_key(editor, args.object_id.as_deref().ok_or("Pass object_id")?)?;
            let parent = args.parent_id.as_deref().map(|id| hierarchy_key(editor, id)).transpose()?;
            editor.edit_hierarchy(|h| h.reparent(key, parent)).ok_or_else(|| editor.status.clone())?;
        }
        HierarchyOperation::InsertScene => {
            let scene = args.scene_id.as_deref().ok_or("Pass scene_id")?;
            let room = editor
                .project
                .scenes
                .iter()
                .position(|s| s.file == scene)
                .ok_or("Unknown scene ID")?;
            editor.hierarchy_action(HierarchyAction::Insert(room));
        }
        HierarchyOperation::AddFolder => editor.hierarchy_action(HierarchyAction::AddFolder),
        operation => {
            let target = object_target(editor)?;
            if editor.edits.hierarchy.is_none() {
                return Err("This scene has no hierarchy yet; call edit_hierarchy with operation enable".into());
            }
            editor.select(Some(target));
            editor.hierarchy_action(match operation {
                HierarchyOperation::MoveEarlier => HierarchyAction::SiblingEarlier,
                HierarchyOperation::MoveLater => HierarchyAction::SiblingLater,
                HierarchyOperation::ResetOverrides => HierarchyAction::ResetOverrides,
                _ => HierarchyAction::Unpack,
            });
        }
    }
    if editor.edits == before {
        return Err(format!("The hierarchy did not change · {}", editor.status));
    }
    if matches!(args.operation, HierarchyOperation::SetParent) {
        editor.finish_edit(before);
    }
    Ok(json!({
        "changed": true,
        "selection": editor.selection.map(|target| object(editor, target)),
    }))
}

pub(in crate::editor) fn environment(editor: &mut Editor, args: EnvironmentArgs) -> Result<Value, String> {
    if editor.pending.is_some() {
        return Err("Resolve the editor confirmation dialog first".into());
    }
    let before = editor.edits.clone();
    let result = (|| {
        if args.reset {
            editor.edits.lighting = None;
        }
        if let Some(preset) = &args.lighting_preset {
            let preset: LightingPreset = parse(preset, "lighting preset")?;
            if !lighting::handle(editor, LightingAction::ApplyPreset(preset)) {
                return Err("The lighting preset could not be applied".to_string());
            }
        }
        if let Some(settings) = args.settings {
            let mut current = serde_json::to_value(editor.environment()).map_err(|e| e.to_string())?;
            let fields = current.as_object_mut().ok_or("Invalid environment")?;
            for (key, value) in settings {
                if !fields.contains_key(&key) {
                    return Err(format!("Unknown environment setting '{key}'"));
                }
                fields.insert(key, value);
            }
            let settings: SceneLighting =
                serde_json::from_value(current).map_err(|error| format!("Invalid environment settings · {error}"))?;
            settings.validate().map_err(|error| format!("Invalid environment settings · {error}"))?;
            editor.edits.lighting = Some(settings);
        }
        Ok(())
    })();
    if let Err(error) = result {
        editor.edits = before;
        return Err(error);
    }
    editor.finish_edit(before);
    Ok(json!({"environment": editor.environment(), "custom": editor.edits.lighting.is_some(),
        "lights": editor.edits.lights.iter().map(|light| object(editor, Selection::Light(light.id))).collect::<Vec<_>>()}))
}

pub(in crate::editor) fn camera(editor: &mut Editor, args: CameraArgs) -> Result<Value, String> {
    let target = resolve(editor, &args.object_id)?;
    let Selection::Camera(shot) = target else {
        return Err("Object is not a camera".into());
    };
    if args.lens.is_none() && !args.align_to_view {
        return Err("Pass lens or align_to_view".into());
    }
    let before = editor.edits.clone();
    editor.pilot = false;
    if args.align_to_view {
        let view = editor.view;
        editor.set_pose(target, view);
    }
    if let Some(lens) = args.lens {
        if !lens.is_finite() || !editor.definition().cameras[shot].projection.valid_lens(lens) {
            editor.edits = before;
            return Err("Lens value is outside the camera's allowed range".into());
        }
        editor.select(Some(target));
        editor.set_field(Field::Lens, lens);
    }
    editor.finish_edit(before);
    Ok(object(editor, target))
}

pub(in crate::editor) fn set_options(
    editor: &mut Editor,
    shading: Option<&mut Shading>,
    args: OptionsArgs,
) -> Result<Value, String> {
    let tool = args.tool.as_deref().map(|tool| match tool {
        "universal" => Ok(Tool::Universal),
        "move" => Ok(Tool::Move),
        "rotate" => Ok(Tool::Rotate),
        "scale" => Ok(Tool::Scale),
        _ => Err(format!("Unknown tool '{tool}'")),
    }).transpose()?;
    let mode = args.shading.as_deref().map(|mode| match mode {
        "wire" => Ok(ShadingMode::Wire),
        "solid" => Ok(ShadingMode::Solid),
        "material" => Ok(ShadingMode::Material),
        "rendered" => Ok(ShadingMode::Rendered),
        _ => Err(format!("Unknown shading mode '{mode}'")),
    }).transpose()?;
    if mode.is_some() && shading.is_none() {
        return Err("This editor has no scene viewport shading".into());
    }
    if let Some(tool) = tool {
        editor.tool = tool;
    }
    if let Some(value) = args.local_space {
        editor.local_space = value;
    }
    if let Some(value) = args.snap {
        editor.snap = value;
    }
    if let Some(value) = args.show_light_gizmos {
        editor.show_lights = value;
    }
    if let Some(value) = args.asset_drawer {
        editor.drawer = value;
    }
    if let Some(value) = args.scene_tree
        && editor.sidebar.tree_collapsed() == value
    {
        editor.sidebar.toggle_tree();
    }
    let shading = shading.map(|shading| {
        if let Some(mode) = mode {
            shading.mode = mode;
        }
        &*shading
    });
    Ok(options(editor, shading))
}

pub(in crate::editor) fn focus(editor: &mut Editor, id: &str) -> Result<Value, String> {
    let target = resolve(editor, id)?;
    editor.select(Some(target));
    editor.pilot = false;
    editor.focus = true;
    Ok(object(editor, target))
}

pub(in crate::editor) fn play(editor: &mut Editor, args: PlayArgs, save: impl FnOnce(&mut Editor) -> bool) -> Result<Value, String> {
    if args.running == editor.play.running() {
        return Ok(json!({"running": editor.play.running(), "changed": false}));
    }
    if args.running {
        if !editor.ready || !editor.has_scene() {
            return Err("Wait for an open scene to finish loading".into());
        }
        editor.finish_camera_navigation();
        if editor.definition().play.is_some() && editor.dirty() && !save(editor) {
            return Err(editor.status.clone());
        }
        super::super::play::start(editor).map_err(|error| format!("Could not start the game · {error}"))?;
    } else {
        editor.play.stop().map_err(|error| format!("Could not stop the game · {error}"))?;
    }
    Ok(json!({"running": editor.play.running(), "changed": true, "state": state(editor)}))
}

/// Extended light fields; validated together and applied as one undo step.
pub(in crate::editor) fn apply_light_patch(
    editor: &mut Editor,
    id: u32,
    kind: Option<&str>,
    patch: Map<String, Value>,
) -> Result<(), String> {
    if let Some(kind) = kind {
        let kind: LightKind = parse(kind, "light kind")?;
        editor.select(Some(Selection::Light(id)));
        lighting::handle(editor, LightingAction::SetKind(kind));
    }
    if patch.is_empty() {
        return Ok(());
    }
    let index = editor.edits.lights.iter().position(|light| light.id == id).ok_or("Unknown light")?;
    let mut value = serde_json::to_value(&editor.edits.lights[index]).map_err(|e| e.to_string())?;
    let fields = value.as_object_mut().ok_or("Invalid light")?;
    for (key, field) in patch {
        fields.insert(key, field);
    }
    let light: crate::lighting::SceneLight =
        serde_json::from_value(value).map_err(|error| format!("Invalid light settings · {error}"))?;
    light.validate().map_err(|error| error.to_string())?;
    editor.edits.lights[index] = light;
    Ok(())
}
