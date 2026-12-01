//! «Кости» mode in the model viewport: joint and bone picking, drawing and
//! the skeleton commands. Moving, rotating and scaling joints reuses the
//! ordinary gizmo and G/R/S gestures through `Document::transform`.
use super::*;
use crate::editor::area_selection::Mode as AreaMode;
use crate::editor::model_document::armature::{Armature, Display, End, Pick, Point, Preset};
use input::{project, segment};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::editor) enum BoneAction {
    Add,
    Extrude,
    Delete,
    Parent { connected: bool },
    ClearParent,
    ToggleConnected,
    Mirror,
    Symmetrize,
    AutoName,
    Display(Display),
    Preset(Preset),
    Select(usize),
    SelectAll,
    Deselect,
    Invert,
}

/// Generic model actions as they apply to the skeleton; `None` for the mesh
/// tools that have no meaning on bones.
pub(super) fn remap(action: EditAction) -> Option<EditAction> {
    use EditAction as A;
    Some(match action {
        A::BeginExtrude | A::ExtrudeTool | A::Operate(Operation::Extrude) => A::Bones(BoneAction::Extrude),
        A::Operate(Operation::Delete | Operation::DeleteFaces) => A::Bones(BoneAction::Delete),
        A::SelectAll => A::Bones(BoneAction::SelectAll),
        A::Deselect => A::Bones(BoneAction::Deselect),
        A::Invert => A::Bones(BoneAction::Invert),
        A::ToggleMode => A::Mode(Mode::Object),
        A::Element(_)
        | A::Operate(_)
        | A::BevelTool
        | A::BeginBevel { .. }
        | A::BeginLoopCut
        | A::AdjustLoopCut
        | A::LoopCut(_)
        | A::AdjustBevel
        | A::Bevel(_)
        | A::BeginKnife { .. }
        | A::Bisect
        | A::Linked
        | A::Grow
        | A::Shrink
        | A::SelectEdgeLoop
        | A::CreateMaterial
        | A::AssignMaterial { .. }
        | A::AddMenu
        | A::PrimitiveDialog(_)
        | A::InsertPrimitive
        | A::Hide
        | A::Reveal
        | A::RevertTransform(_)
        | A::Proportional
        | A::Connected
        | A::Wireframe => return None,
        other => other,
    })
}

pub(super) fn shortcut(keys: &ButtonInput<KeyCode>) -> Option<BoneAction> {
    let control = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    if keys.just_pressed(KeyCode::KeyA) && shift && !control {
        Some(BoneAction::Add)
    } else if keys.just_pressed(KeyCode::KeyE) && !control && !alt {
        Some(BoneAction::Extrude)
    } else if (keys.just_pressed(KeyCode::KeyX) && !control) || keys.just_pressed(KeyCode::Delete)
        || keys.just_pressed(KeyCode::Backspace)
    {
        Some(BoneAction::Delete)
    } else if keys.just_pressed(KeyCode::KeyP) && control {
        Some(BoneAction::Parent { connected: shift })
    } else if keys.just_pressed(KeyCode::KeyP) && alt {
        Some(BoneAction::ClearParent)
    } else {
        None
    }
}

pub(super) fn available(state: &State, doc: &Document, action: BoneAction) -> bool {
    let armature = &doc.armature;
    let idle = state.gesture.is_none();
    let selected = || !armature.selected_bones(&doc.bones).is_empty();
    let active = doc.bones.active.filter(|&bone| bone < armature.bones.len());
    match action {
        BoneAction::Add | BoneAction::Preset(_) => idle,
        BoneAction::Extrude => idle && !doc.bones.is_empty(),
        BoneAction::Delete | BoneAction::Symmetrize | BoneAction::AutoName => idle && selected(),
        BoneAction::Parent { .. } => {
            idle && active.is_some() && armature.selected_bones(&doc.bones).len() >= 2
        }
        BoneAction::ClearParent => {
            idle && armature
                .selected_bones(&doc.bones)
                .iter()
                .any(|&bone| armature.bones[bone].parent.is_some())
        }
        BoneAction::ToggleConnected => idle && active.is_some_and(|bone| armature.bones[bone].parent.is_some()),
        BoneAction::Select(bone) => idle && bone < armature.bones.len(),
        BoneAction::SelectAll | BoneAction::Invert => idle && !armature.is_empty(),
        BoneAction::Deselect => idle && !doc.bones.is_empty(),
        BoneAction::Mirror | BoneAction::Display(_) => true,
    }
}

pub(super) fn active(doc: &Document, action: BoneAction) -> bool {
    match action {
        BoneAction::Mirror => doc.bone_mirror,
        BoneAction::Display(display) => doc.armature.display == display,
        BoneAction::Select(bone) => {
            bone < doc.armature.bones.len() && doc.armature.bone_selected(&doc.bones, bone)
        }
        BoneAction::ToggleConnected => doc
            .bones
            .active
            .and_then(|bone| doc.armature.bones.get(bone))
            .is_some_and(|bone| bone.connected),
        _ => false,
    }
}

/// World-space bounds of the selected model (or every visible object).
pub(in crate::editor) fn model_bounds(doc: &Document) -> Option<(Vec3, Vec3)> {
    let chosen: Vec<&Object> = doc
        .objects
        .iter()
        .filter(|o| !o.hidden && doc.selected.contains(&o.id))
        .collect();
    let objects: Vec<&Object> = if chosen.is_empty() {
        doc.objects.iter().filter(|o| !o.hidden).collect()
    } else {
        chosen
    };
    let mut points = objects.iter().flat_map(|object| {
        object.geometry.positions.iter().map(|&p| object.transform.transform_point(p))
    });
    let first = points.next()?;
    Some(points.fold((first, first), |(min, max), p| (min.min(p), max.max(p))))
}

fn edit(
    doc: &mut Document,
    change: impl FnOnce(&mut Armature, &mut crate::editor::model_document::armature::Selection, bool) -> Result<String, String>,
) -> Result<String, String> {
    let before = doc.snapshot();
    let mirror = doc.bone_mirror;
    let mut armature = (*doc.armature).clone();
    let mut selection = doc.bones.clone();
    let message = change(&mut armature, &mut selection, mirror)?;
    armature.validate()?;
    doc.armature = Arc::new(armature);
    doc.bones = selection;
    doc.checkpoint(before);
    doc.ui_revision += 1;
    Ok(message)
}

pub(super) fn act(state: &mut State, index: usize, action: BoneAction, viewer: &mut Viewer, shift: bool) {
    if !matches!(action, BoneAction::Mirror | BoneAction::Display(_)) {
        state.clear_gesture(Some(index), false);
    }
    let Some(doc) = state.documents.get_mut(&index) else {
        return;
    };
    if doc.mode != Mode::Armature {
        return;
    }
    let result: Result<String, String> = match action {
        BoneAction::Add => {
            let length = (viewer.distance * 0.2).clamp(0.01, 100.0);
            let head = viewer.center;
            edit(doc, |armature, selection, _| {
                let bone = armature.add_bone(selection, "Bone", head, head + Vec3::Y * length)?;
                Ok(format!("Добавлена кость «{}» · G/R/S — изменить, E — выдавить", armature.bones[bone].name))
            })
        }
        BoneAction::Extrude => {
            let before = doc.snapshot();
            let mut armature = (*doc.armature).clone();
            let mut selection = doc.bones.clone();
            match armature.extrude(&mut selection, doc.bone_mirror) {
                Ok(created) => {
                    doc.armature = Arc::new(armature);
                    doc.bones = selection;
                    doc.revision += 1;
                    doc.ui_revision += 1;
                    let pivot = doc.pivot().unwrap_or(viewer.center);
                    state.gesture = Some(
                        input::Gesture::new(Tool::Move, doc.snapshot(), index, pivot).with_origin(before),
                    );
                    viewer.gesture = None;
                    state.box_start = None;
                    Ok(format!(
                        "Выдавлено костей: {} · двигайте мышь, ЛКМ/Enter — применить, Esc — отменить",
                        created.len()
                    ))
                }
                Err(error) => Err(error),
            }
        }
        BoneAction::Delete => edit(doc, |armature, selection, mirror| {
            armature.delete(selection, mirror).map(|count| format!("Удалено костей: {count}"))
        }),
        BoneAction::Parent { connected } => edit(doc, |armature, selection, mirror| {
            armature.set_parent(selection, connected, mirror).map(|count| {
                format!(
                    "Родитель назначен ({}) · костей: {count}",
                    if connected { "подключены" } else { "со смещением" }
                )
            })
        }),
        BoneAction::ClearParent => edit(doc, |armature, selection, mirror| {
            armature.clear_parent(selection, mirror).map(|count| format!("Родитель снят · костей: {count}"))
        }),
        BoneAction::ToggleConnected => edit(doc, |armature, selection, mirror| {
            let bone = selection.active.ok_or("Нет активной кости")?;
            let connected = !armature.bones[bone].connected;
            armature.set_connected(bone, connected, mirror)?;
            Ok(if connected { "Кость подключена к родителю" } else { "Кость отсоединена от родителя" }.into())
        }),
        BoneAction::Symmetrize => edit(doc, |armature, selection, _| {
            armature.symmetrize(selection).map(|count| format!("Симметризовано костей: {count}"))
        }),
        BoneAction::AutoName => edit(doc, |armature, selection, _| {
            armature.auto_name(selection).map(|count| format!("Переименовано по стороне: {count}"))
        }),
        BoneAction::Display(display) => edit(doc, |armature, _, _| {
            armature.display = display;
            Ok(String::new())
        }),
        BoneAction::Preset(preset) => {
            let bounds = model_bounds(doc);
            edit(doc, |armature, selection, _| {
                *armature = preset.fitted(bounds);
                selection.points.clear();
                selection.active = None;
                Ok(format!(
                    "Пресет «{}»: {} костей{} · Ctrl+Z — вернуть прежний скелет",
                    preset.label(),
                    armature.bones.len(),
                    if bounds.is_some() { " по габаритам модели" } else { " в начале координат" }
                ))
            })
        }
        BoneAction::Mirror => {
            doc.bone_mirror = !doc.bone_mirror;
            doc.ui_revision += 1;
            Ok(if doc.bone_mirror {
                "Зеркало X включено: кости .L/.R редактируются вместе"
            } else {
                "Зеркало X выключено"
            }
            .into())
        }
        BoneAction::Select(bone) => {
            if bone < doc.armature.bones.len() {
                doc.armature.select(&mut doc.bones, Some(Pick::Body(bone)), shift);
                doc.ui_revision += 1;
            }
            Ok(String::new())
        }
        BoneAction::SelectAll | BoneAction::Deselect | BoneAction::Invert => {
            let armature = doc.armature.clone();
            match action {
                BoneAction::SelectAll => armature.select_all(&mut doc.bones),
                BoneAction::Invert => armature.invert(&mut doc.bones),
                _ => doc.bones = Default::default(),
            }
            doc.ui_revision += 1;
            Ok(String::new())
        }
    };
    match result {
        Ok(message) => state.status = message,
        Err(error) => state.status = error,
    }
}

pub(super) fn pick(doc: &Document, viewer: &Viewer, rect: Rect, cursor: Vec2) -> Option<Pick> {
    let armature = &doc.armature;
    let nearest_point = armature
        .points()
        .into_iter()
        .filter_map(|point| {
            let distance = project(viewer, rect, armature.position(point))?.distance(cursor);
            (distance < 9.0).then_some((distance, point))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, point)) = nearest_point {
        return Some(Pick::Point(point));
    }
    armature
        .bones
        .iter()
        .enumerate()
        .filter_map(|(index, bone)| {
            let distance = segment(cursor, project(viewer, rect, bone.head)?, project(viewer, rect, bone.tail)?);
            (distance < 8.0).then_some((distance, index))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, bone)| Pick::Body(bone))
}

pub(super) fn click(doc: &mut Document, viewer: &Viewer, rect: Rect, cursor: Vec2, mode: AreaMode) {
    let hit = pick(doc, viewer, rect, cursor);
    let armature = doc.armature.clone();
    match mode {
        AreaMode::Subtract => {
            if let Some(hit) = hit {
                let points = match hit {
                    Pick::Point(point) => vec![armature.canonical(point)],
                    Pick::Body(bone) => armature.ends(bone).to_vec(),
                };
                for point in points {
                    doc.bones.points.remove(&point);
                }
            }
        }
        AreaMode::Add => armature.select(&mut doc.bones, hit, true),
        _ => armature.select(&mut doc.bones, hit, false),
    }
    fix_active(&armature, &mut doc.bones);
    doc.ui_revision += 1;
}

pub(super) fn select_rect(doc: &mut Document, viewer: &Viewer, rect: Rect, area: Rect, mode: AreaMode) {
    let armature = doc.armature.clone();
    let inside: Vec<Point> = armature
        .points()
        .into_iter()
        .filter(|&point| project(viewer, rect, armature.position(point)).is_some_and(|p| area.contains(p)))
        .collect();
    match mode {
        AreaMode::Subtract => {
            for point in &inside {
                doc.bones.points.remove(point);
            }
        }
        AreaMode::Add => doc.bones.points.extend(inside),
        _ => doc.bones.points = inside.into_iter().collect(),
    }
    fix_active(&armature, &mut doc.bones);
    doc.ui_revision += 1;
}

fn fix_active(armature: &Armature, selection: &mut crate::editor::model_document::armature::Selection) {
    let touches = |bone: usize| armature.ends(bone).iter().any(|p| selection.points.contains(p));
    if selection.active.is_none_or(|bone| bone >= armature.bones.len() || !touches(bone)) {
        selection.active = (0..armature.bones.len()).find(|&bone| armature.bone_selected(selection, bone))
            .or_else(|| selection.points.iter().next().map(|point| point.bone));
    }
}

pub(in crate::editor) const BONE: Color = Color::srgb(0.72, 0.74, 0.8);
const LEFT: Color = Color::srgb(0.45, 0.66, 1.0);
const RIGHT: Color = Color::srgb(1.0, 0.5, 0.5);
const ACTIVE: Color = Color::srgb(1.0, 0.89, 0.64);
const HOVER: Color = Color::srgb(1.0, 1.0, 1.0);

fn side_color(armature: &Armature, bone: usize) -> Color {
    match armature.side(bone) {
        crate::editor::image_reference::rig::Side::Left => LEFT,
        crate::editor::image_reference::rig::Side::Right => RIGHT,
        crate::editor::image_reference::rig::Side::Center => BONE,
    }
}

fn perpendicular(direction: Vec3) -> (Vec3, Vec3) {
    let reference = if direction.dot(Vec3::Y).abs() > 0.9 { Vec3::Z } else { Vec3::Y };
    let u = direction.cross(reference).normalize_or(Vec3::X);
    let v = direction.cross(u).normalize_or(Vec3::Z);
    (u, v)
}

/// Draws the skeleton on top of the mesh, like Blender's «In Front».
pub(super) fn draw(
    doc: &Document,
    hover: Option<Pick>,
    gesture: bool,
    viewer: &Viewer,
    rect: Rect,
    overlay: &mut Gizmos<input::XrayGizmos>,
) {
    let armature = &doc.armature;
    let pose = view_pose(viewer);
    let pixel = |point: Vec3| {
        let depth = (point - pose.translation).dot(*pose.forward()).max(0.001);
        view_height(viewer, depth) / rect.height()
    };
    let hover = hover.filter(|_| !gesture);
    let ring = |overlay: &mut Gizmos<input::XrayGizmos>, center: Vec3, radius: f32, color: Color| {
        let (right, up) = (*pose.right(), *pose.up());
        let mut previous = center + right * radius;
        for i in 1..=16 {
            let angle = i as f32 * std::f32::consts::TAU / 16.0;
            let next = center + (right * angle.cos() + up * angle.sin()) * radius;
            overlay.line(previous, next, color);
            previous = next;
        }
    };
    for (index, bone) in armature.bones.iter().enumerate() {
        let selected = armature.bone_selected(&doc.bones, index);
        let hovered = hover == Some(Pick::Body(index));
        let color = if hovered {
            HOVER
        } else if selected && doc.bones.active == Some(index) {
            ACTIVE
        } else if selected {
            selection::SELECTED
        } else {
            side_color(armature, index)
        };
        let direction = bone.tail - bone.head;
        let length = direction.length();
        if length < 1.0e-6 {
            continue;
        }
        match armature.display {
            Display::Octahedral => {
                let (u, v) = perpendicular(direction / length);
                let middle = bone.head + direction * 0.1;
                let width = length * 0.1;
                let corners = [middle + u * width, middle + v * width, middle - u * width, middle - v * width];
                for (i, &corner) in corners.iter().enumerate() {
                    overlay.line(bone.head, corner, color);
                    overlay.line(corner, bone.tail, color);
                    overlay.line(corner, corners[(i + 1) % 4], color);
                }
            }
            Display::Stick => {
                let offset = *pose.up() * pixel(bone.head) * 1.0;
                overlay.line(bone.head, bone.tail, color);
                overlay.line(bone.head + offset, bone.tail + offset, color);
                overlay.line(bone.head - offset, bone.tail - offset, color);
            }
        }
        // Relationship line from a free child to its parent's tail.
        if let Some(parent) = bone.parent.filter(|_| !bone.connected) {
            let from = armature.bones[parent].tail;
            let span = bone.head - from;
            let dashes = ((span.length() / (pixel(from) * 6.0)).ceil() as usize).clamp(1, 64);
            for i in (0..dashes).step_by(2) {
                let a = from + span * (i as f32 / dashes as f32);
                let b = from + span * ((i + 1) as f32 / dashes as f32);
                overlay.line(a, b, Color::srgba(0.85, 0.85, 0.9, 0.55));
            }
        }
    }
    for point in armature.points() {
        let position = armature.position(point);
        let chosen = doc.bones.points.contains(&point);
        let hovered = hover == Some(Pick::Point(point))
            || hover.is_some_and(|pick| matches!(pick, Pick::Body(b) if armature.ends(b).contains(&point)));
        let color = if hovered && hover.is_some_and(|pick| matches!(pick, Pick::Point(_))) {
            HOVER
        } else if chosen {
            selection::SELECTED
        } else {
            side_color(armature, point.bone)
        };
        let size = pixel(position) * if point.end == End::Head { 4.5 } else { 3.5 };
        ring(overlay, position, size, color);
        if chosen {
            ring(overlay, position, size * 0.5, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::model_document::{armature::Selection, glb::Glb};

    fn document() -> (Document, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("bevy-bones-{}", bevy::asset::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("block.glb");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy/assets/models/block.glb"),
            &path,
        )
        .unwrap();
        let mut doc = Document::new(
            Glb::load(&path).unwrap(),
            vec![Object {
                id: 0,
                source_node: None,
                name: "Куб".into(),
                geometry: crate::editor::model_mesh::tests::cube().into(),
                transform: Transform::from_scale(Vec3::new(1.0, 2.0, 1.0)),
                materials: Vec::new(),
                hidden: false,
            }],
        );
        doc.set_mode(Mode::Armature);
        (doc, folder)
    }

    fn state_with(doc: Document) -> State {
        let mut state = State::default();
        state.documents.insert(0, doc);
        state
    }

    #[test]
    fn bone_commands_are_single_undo_steps_and_gestures_move_joints() {
        let (doc, folder) = document();
        let mut state = state_with(doc);
        let mut viewer = Viewer::default();
        act(&mut state, 0, BoneAction::Add, &mut viewer, false);
        let doc = &state.documents[&0];
        assert_eq!(doc.armature.bones.len(), 1);
        assert_eq!(doc.undo.len(), 1);
        assert!(doc.dirty());

        // E grows a bone and starts a move; confirming records one step that
        // undo removes completely.
        let tail = doc.armature.bones[0].tail;
        state.documents.get_mut(&0).unwrap().bones = Selection {
            points: [Point { bone: 0, end: End::Tail }].into(),
            active: Some(0),
        };
        act(&mut state, 0, BoneAction::Extrude, &mut viewer, false);
        let gesture = state.gesture.take().expect("extrusion starts a move");
        let doc = state.documents.get_mut(&0).unwrap();
        assert_eq!(doc.armature.bones.len(), 2);
        assert_eq!(doc.pivot(), Some(tail));
        doc.transform(&gesture.base, Mat4::from_translation(Vec3::X), None);
        assert_eq!(doc.armature.bones[1].tail, tail + Vec3::X);
        doc.validate().unwrap();
        doc.checkpoint(gesture.origin());
        assert_eq!(doc.undo.len(), 2);
        doc.undo();
        assert_eq!(doc.armature.bones.len(), 1, "undo removes the extruded bone");
        doc.redo();
        assert_eq!(doc.armature.bones.len(), 2);

        // Confirming an extrusion that never moved leaves nothing behind.
        act(&mut state, 0, BoneAction::Extrude, &mut viewer, false);
        state.clear_gesture(Some(0), false);
        let doc = &state.documents[&0];
        assert_eq!(doc.armature.bones.len(), 2);
        assert_eq!(doc.undo.len(), 2);
        assert!(state.status.contains("нулевой длины"), "{}", state.status);

        // A preset replaces the skeleton in one step and fits the cube (4 m tall).
        act(&mut state, 0, BoneAction::Preset(Preset::BasicHuman), &mut viewer, false);
        let doc = &state.documents[&0];
        let (min, max) = doc.armature.bounds().unwrap();
        assert!((max.y - min.y - 4.0).abs() < 1e-3 && (min.y + 2.0).abs() < 1e-4, "{min} {max}");
        assert_eq!(doc.undo.len(), 3);

        // Mirror editing through the real transform path.
        let doc = state.documents.get_mut(&0).unwrap();
        doc.bone_mirror = true;
        let left = doc.armature.find("hand.L").unwrap();
        let right = doc.armature.find("hand.R").unwrap();
        doc.bones = Selection { points: [Point { bone: left, end: End::Tail }].into(), active: Some(left) };
        let base = doc.snapshot();
        doc.transform(&base, Mat4::from_translation(Vec3::new(0.1, 0.1, 0.0)), None);
        let (l, r) = (doc.armature.bones[left].tail, doc.armature.bones[right].tail);
        assert!(l.abs_diff_eq(Vec3::new(-r.x, r.y, r.z), 1e-5));
        doc.checkpoint(base);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_skeleton_is_saved_with_the_model_and_reopened() {
        let (mut doc, folder) = document();
        let mut state_selection = Selection::default();
        let mut armature = Preset::Quadruped.fitted(super::model_bounds(&doc));
        armature.display = Display::Stick;
        armature.add_bone(&mut state_selection, "extra", Vec3::ZERO, Vec3::Y).unwrap();
        let before = doc.snapshot();
        doc.armature = Arc::new(armature.clone());
        doc.checkpoint(before);
        assert!(doc.dirty());
        doc.save().unwrap();
        assert!(!doc.dirty());
        let reopened = Document::new(Glb::load(&doc.source.path).unwrap(), doc.objects.clone());
        assert_eq!(*reopened.armature, armature);
        assert!(!reopened.dirty());

        // Deleting every bone is saved too.
        let mut doc = reopened;
        let before = doc.snapshot();
        doc.armature = Arc::new(Armature::default());
        doc.checkpoint(before);
        doc.save().unwrap();
        let reopened = Document::new(Glb::load(&doc.source.path).unwrap(), doc.objects.clone());
        assert!(reopened.armature.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn mesh_tools_are_unavailable_and_remapped_in_bones_mode() {
        let (doc, folder) = document();
        let state = state_with(doc);
        assert_eq!(remap(EditAction::BeginExtrude), Some(EditAction::Bones(BoneAction::Extrude)));
        assert_eq!(remap(EditAction::Operate(Operation::Delete)), Some(EditAction::Bones(BoneAction::Delete)));
        assert_eq!(remap(EditAction::ToggleMode), Some(EditAction::Mode(Mode::Object)));
        assert_eq!(remap(EditAction::Operate(Operation::Inset)), None);
        assert!(!state.available(EditAction::Operate(Operation::Inset), Some(0)));
        assert!(!state.available(EditAction::BeginKnife { only_selected: false }, Some(0)));
        assert!(state.available(EditAction::Bones(BoneAction::Add), Some(0)));
        assert!(!state.available(EditAction::Bones(BoneAction::Delete), Some(0)));
        assert!(state.available(EditAction::Begin(Tool::Move), Some(0)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
