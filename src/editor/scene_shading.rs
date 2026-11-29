//! Material overrides for the editor viewport. Scene documents keep their authored assets.
use super::{Action, Editor, Scene, scene_image_reference::ReferenceRoot, wireframe};
use crate::editor::ui::model_viewer::shading::Mode;
use bevy::{
    asset::AssetId,
    camera::visibility::RenderLayers,
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{morph::MeshMorphWeights, skinning::SkinnedMesh},
    prelude::*,
};
use std::collections::{HashMap, HashSet};

#[derive(Resource)]
pub(super) struct Shading {
    pub(super) mode: Mode,
}

impl Default for Shading {
    fn default() -> Self {
        Self {
            mode: Mode::Rendered,
        }
    }
}

struct Surface {
    original: Handle<StandardMaterial>,
    applied: Handle<StandardMaterial>,
    wire: Option<(Entity, Handle<Mesh>)>,
}

#[derive(Default)]
pub(super) struct Preview {
    surfaces: HashMap<Entity, Surface>,
    materials: HashMap<AssetId<StandardMaterial>, Handle<StandardMaterial>>,
    edges: HashMap<AssetId<Mesh>, Handle<Mesh>>,
    solid: Option<Handle<StandardMaterial>>,
    invisible: Option<Handle<StandardMaterial>>,
    wire: Option<Handle<wireframe::WireMaterial>>,
}

pub(super) fn available(editor: &Editor) -> bool {
    editor.has_scene()
        && editor.ready
        && !editor.asset_viewer_open()
        && editor.pending.is_none()
        && !editor.pilot
        && !editor.browser_popup
        && !editor.scene_object_popup
}

pub(super) fn sync(
    mut commands: Commands,
    editor: Res<Editor>,
    scene: Res<Scene>,
    mut shading: ResMut<Shading>,
    mut actions: MessageReader<Action>,
    mut preview: Local<Preview>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut wire_materials: ResMut<Assets<wireframe::WireMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut material_changes: MessageReader<AssetEvent<StandardMaterial>>,
    mut mesh_changes: MessageReader<AssetEvent<Mesh>>,
    hierarchy: (Query<&Children>, Query<(), With<ReferenceRoot>>),
    mut surfaces: Query<(
        &Mesh3d,
        &mut MeshMaterial3d<StandardMaterial>,
        Option<&RenderLayers>,
        Option<&SkinnedMesh>,
        Option<&MeshMorphWeights>,
    )>,
) {
    for action in actions.read() {
        if let Action::SceneShading(mode) = *action
            && available(&editor)
        {
            shading.mode = mode;
        }
    }
    let cache = &mut *preview;
    for event in material_changes.read() {
        if let AssetEvent::Modified { id } = event {
            cache.materials.remove(id);
        }
    }
    for event in mesh_changes.read() {
        if let AssetEvent::Modified { id } = event {
            cache.edges.remove(id);
        }
    }

    let mut visited = HashSet::new();
    if shading.mode != Mode::Rendered {
        let roots = scene
            .root
            .into_iter()
            .chain(scene.models.values().map(|(entity, _)| *entity));
        for root in roots.filter(|entity| !hierarchy.1.contains(*entity)) {
            for entity in std::iter::once(root).chain(hierarchy.0.iter_descendants(root)) {
                let Ok((mesh, mut material, layers, skin, weights)) = surfaces.get_mut(entity)
                else {
                    continue;
                };
                if !visited.insert(entity) {
                    continue;
                }
                let original = cache.surfaces.entry(entity).or_insert_with(|| Surface {
                    original: material.0.clone(),
                    applied: material.0.clone(),
                    wire: None,
                });
                if material.0 != original.applied {
                    original.original = material.0.clone();
                }
                let desired = match shading.mode {
                    Mode::Solid => Some(
                        cache
                            .solid
                            .get_or_insert_with(|| {
                                materials.add(StandardMaterial {
                                    base_color: Color::srgb(0.62, 0.63, 0.66),
                                    perceptual_roughness: 0.82,
                                    ..default()
                                })
                            })
                            .clone(),
                    ),
                    Mode::Material => {
                        if !cache.materials.contains_key(&original.original.id())
                            && let Some(mut variant) = materials.get(&original.original).cloned()
                        {
                            variant.unlit = true;
                            cache
                                .materials
                                .insert(original.original.id(), materials.add(variant));
                        }
                        cache.materials.get(&original.original.id()).cloned()
                    }
                    Mode::Wire => {
                        let mesh_id = mesh.id();
                        if !cache.edges.contains_key(&mesh_id)
                            && let Some(edges) = meshes.get(&mesh.0).and_then(wireframe::edge_mesh)
                        {
                            cache.edges.insert(mesh_id, meshes.add(edges));
                        }
                        if let Some(edges) = cache.edges.get(&mesh_id) {
                            if !original
                                .wire
                                .as_ref()
                                .is_some_and(|(_, current)| current == edges)
                            {
                                if let Some((old, _)) = original.wire.take() {
                                    commands.entity(old).try_despawn();
                                }
                                let handle = cache.wire.get_or_insert_with(|| {
                                    wire_materials.add(wireframe::WireMaterial::colored(Vec4::new(
                                        2.1, 1.35, 0.48, 1.0,
                                    )))
                                });
                                let mut wire = commands.spawn((
                                    Mesh3d(edges.clone()),
                                    MeshMaterial3d(handle.clone()),
                                    Transform::IDENTITY,
                                    Visibility::Inherited,
                                    Pickable::IGNORE,
                                    NotShadowCaster,
                                    NotShadowReceiver,
                                    ChildOf(entity),
                                ));
                                if let Some(layers) = layers {
                                    wire.insert(layers.clone());
                                }
                                if let Some(skin) = skin {
                                    wire.insert(skin.clone());
                                }
                                if let Some(weights) = weights {
                                    wire.insert(weights.clone());
                                }
                                original.wire = Some((wire.id(), edges.clone()));
                            }
                            Some(
                                cache
                                    .invisible
                                    .get_or_insert_with(|| {
                                        materials.add(StandardMaterial {
                                            base_color: Color::NONE,
                                            alpha_mode: AlphaMode::Mask(0.5),
                                            ..default()
                                        })
                                    })
                                    .clone(),
                            )
                        } else {
                            None
                        }
                    }
                    Mode::Rendered => None,
                };
                if (shading.mode != Mode::Wire || desired.is_none())
                    && let Some((wire, _)) = original.wire.take()
                {
                    commands.entity(wire).try_despawn();
                }
                let desired = desired.unwrap_or_else(|| original.original.clone());
                if material.0 != desired {
                    material.0 = desired.clone();
                }
                original.applied = desired;
            }
        }
    }
    cache.surfaces.retain(|entity, original| {
        if visited.contains(entity) {
            return true;
        }
        if let Some((wire, _)) = original.wire.take() {
            commands.entity(wire).try_despawn();
        }
        if let Ok((_, mut material, ..)) = surfaces.get_mut(*entity)
            && material.0 == original.applied
        {
            material.0 = original.original.clone();
        }
        false
    });
    if shading.mode != Mode::Wire {
        cache.edges.clear();
    }
    if shading.mode != Mode::Material {
        cache.materials.clear();
    }
}
