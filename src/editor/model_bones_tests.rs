//! «Кости» mode through the real window: menu, presets, picking, extrusion,
//! mirrored moves and undo, with screenshots in `target/model-bones-qa`.
use super::*;
use crate::editor::model_document::armature::{End, Pick, Point, Preset};
use bones::BoneAction;

fn screen(app: &mut App, point: Vec3) -> Vec2 {
    let rect = canvas_rect(app);
    let world = app.world();
    input::project(world.resource::<Viewer>(), rect, point).expect("joint must be in front of the camera")
}

fn doc(app: &App) -> &Document {
    &app.world().resource::<State>().documents[&0]
}

fn click_at(app: &mut App, window: Entity, position: Vec2) {
    move_pointer(app, window, position);
    warm(app, 2);
    mouse(app, window, ButtonState::Pressed);
    mouse(app, window, ButtonState::Released);
    warm(app, 2);
}

#[test]
#[ignore = "requires GPU; drives the bones mode and captures screenshots"]
fn gpu_bones_mode_presets_extrude_mirror_and_undo() {
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/model-bones-qa");
    std::fs::create_dir_all(&output).unwrap();
    let (mut app, window, target) = crate::editor::tests::lighting_ui_render::fixture();
    app.world_mut().write_message(Action::ViewModel(0));
    model_ready(&mut app, 0);
    {
        let mut viewer = app.world_mut().resource_mut::<Viewer>();
        viewer.yaw = 0.35;
        viewer.pitch = -0.15;
        viewer.distance *= 0.4;
    }
    // The mode menu offers «Кости» next to the other modes.
    send(&mut app, EditAction::Menu);
    click_control(&mut app, window, |action| {
        matches!(action, Action::ModelView(ModelViewAction::Edit(EditAction::Mode(Mode::Armature))))
    });
    warm(&mut app, 3);
    assert_eq!(doc(&app).mode, Mode::Armature);
    assert!(doc(&app).armature.is_empty());

    // A preset from the inspector, fitted to the model, as one undo step.
    let undo = doc(&app).undo.len();
    click_control(&mut app, window, |action| {
        matches!(
            action,
            Action::ModelView(ModelViewAction::Edit(EditAction::Bones(BoneAction::Preset(Preset::Human))))
        )
    });
    warm(&mut app, 3);
    let expected = Preset::Human.bones().bones.len();
    assert_eq!(doc(&app).armature.bones.len(), expected, "{}", app.world().resource::<State>().status);
    assert_eq!(doc(&app).undo.len(), undo + 1);
    capture_when(&mut app, &target, &output.join("01-human-preset.png"), |_| true);

    // Hovering a bone highlights it; clicking selects the whole bone.
    let forearm = doc(&app).armature.find("forearm.L").unwrap();
    let middle = {
        let bone = &doc(&app).armature.bones[forearm];
        bone.head.lerp(bone.tail, 0.5)
    };
    let position = screen(&mut app, middle);
    move_pointer(&mut app, window, position);
    warm(&mut app, 3);
    assert_eq!(app.world().resource::<State>().bone_hover, Some(Pick::Body(forearm)));
    click_at(&mut app, window, position);
    assert!(doc(&app).armature.bone_selected(&doc(&app).bones, forearm));
    assert_eq!(doc(&app).bones.active, Some(forearm));
    move_pointer(&mut app, window, position + Vec2::new(0.0, 60.0));
    warm(&mut app, 3);
    capture_when(&mut app, &target, &output.join("02-selected-forearm.png"), |_| true);

    // G with X-mirror moves the forearm and its right twin symmetrically.
    send(&mut app, EditAction::Bones(BoneAction::Mirror));
    assert!(doc(&app).bone_mirror);
    let right = doc(&app).armature.find("forearm.R").unwrap();
    let undo = doc(&app).undo.len();
    key(&mut app, window, KeyCode::KeyG, Key::Character("g".into()));
    assert!(app.world().resource::<State>().gesture.is_some());
    move_pointer(&mut app, window, position + Vec2::new(0.0, 30.0));
    warm(&mut app, 3);
    key(&mut app, window, KeyCode::Enter, Key::Enter);
    assert!(app.world().resource::<State>().gesture.is_none());
    {
        let armature = &doc(&app).armature;
        let (l, r) = (armature.bones[forearm].tail, armature.bones[right].tail);
        assert!(l.abs_diff_eq(Vec3::new(-r.x, r.y, r.z), 1e-4), "{l} {r}");
        assert!(l.y < middle.y + 0.5, "the forearm moved down");
    }
    assert_eq!(doc(&app).undo.len(), undo + 1);

    // Select the tip of the head and extrude a new bone with E.
    let head = doc(&app).armature.find("head").unwrap();
    let tip = doc(&app).armature.bones[head].tail;
    let tip = screen(&mut app, tip);
    click_at(&mut app, window, tip);
    assert_eq!(doc(&app).bones.points, [Point { bone: head, end: End::Tail }].into());
    let (count, undo) = (doc(&app).armature.bones.len(), doc(&app).undo.len());
    key(&mut app, window, KeyCode::KeyE, Key::Character("e".into()));
    assert!(app.world().resource::<State>().gesture.is_some(), "E starts the extrusion move");
    move_pointer(&mut app, window, tip + Vec2::new(25.0, -45.0));
    warm(&mut app, 3);
    capture_when(&mut app, &target, &output.join("03-extruding.png"), |_| true);
    mouse(&mut app, window, ButtonState::Pressed);
    mouse(&mut app, window, ButtonState::Released);
    warm(&mut app, 3);
    {
        let doc = doc(&app);
        assert_eq!(doc.armature.bones.len(), count + 1);
        let grown = doc.armature.bones.last().unwrap();
        assert_eq!(grown.parent, Some(head));
        assert!(grown.connected && grown.length() > 0.01);
        assert_eq!(doc.undo.len(), undo + 1);
    }
    move_pointer(&mut app, window, tip + Vec2::new(120.0, 120.0));
    warm(&mut app, 3);
    capture_when(&mut app, &target, &output.join("04-extruded.png"), |_| true);

    // Undo removes the extrusion, then the move, then the preset.
    send(&mut app, EditAction::Undo);
    assert_eq!(doc(&app).armature.bones.len(), count);
    send(&mut app, EditAction::Undo);
    send(&mut app, EditAction::Undo);
    assert!(doc(&app).armature.is_empty());
    send(&mut app, EditAction::Redo);
    assert_eq!(doc(&app).armature.bones.len(), expected);

    // Stick display and the quadruped preset for a second look.
    send(&mut app, EditAction::Bones(BoneAction::Preset(Preset::Quadruped)));
    send(&mut app, EditAction::Bones(BoneAction::SelectAll));
    capture_when(&mut app, &target, &output.join("05-quadruped-selected.png"), |_| true);
    send(&mut app, EditAction::Bones(BoneAction::Display(crate::editor::model_document::armature::Display::Stick)));
    send(&mut app, EditAction::Bones(BoneAction::Deselect));
    capture_when(&mut app, &target, &output.join("06-quadruped-stick.png"), |_| true);
    // Leaving the mode keeps the skeleton (and marks the model as edited).
    send(&mut app, EditAction::Mode(Mode::Object));
    assert!(!doc(&app).armature.is_empty());
    assert!(app.world().resource::<Editor>().dirty_models.contains(&0));
}
