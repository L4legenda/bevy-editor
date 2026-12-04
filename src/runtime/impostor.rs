//! Camera-facing material for GLB primitives marked by the editor's impostor baker.
use bevy::{
    asset::{AssetPath, embedded_asset, embedded_path},
    camera::{primitives::Aabb, visibility::NoAutoAabb},
    gltf::GltfExtras,
    light::{NotShadowCaster, NotShadowReceiver},
    material::OpaqueRendererMethod,
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};

#[cfg(feature = "editor")]
pub(crate) const GRID: u32 = 8;
#[cfg(feature = "editor")]
pub(crate) const TILE: u32 = 256;
pub(crate) const MARKER: &str = "bevy_editor_impostor";

#[derive(Resource)]
pub(crate) struct ParallaxPreview(pub bool);

impl Default for ParallaxPreview {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Component)]
pub(crate) struct DepthImpostor;

/// Enables view-dependent rendering of impostor GLBs exported by the editor.
pub struct ImpostorPlugin;

impl Plugin for ImpostorPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "impostor.wesl");
        app.add_plugins(MaterialPlugin::<ImpostorMaterial>::default())
            .init_resource::<ParallaxPreview>()
            .add_systems(Update, (sync_preview, activate).chain());
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct ImpostorMaterial {
    #[texture(0)]
    #[sampler(1)]
    atlas: Handle<Image>,
    #[texture(2)]
    depth: Option<Handle<Image>>,
    #[uniform(3)]
    parallax: u32,
}

impl Material for ImpostorMaterial {
    fn vertex_shader() -> ShaderRef {
        Self::fragment_shader()
    }

    fn fragment_shader() -> ShaderRef {
        AssetPath::from_path_buf(embedded_path!("impostor.wesl"))
            .with_source("embedded")
            .into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.45)
    }

    fn opaque_render_method(&self) -> OpaqueRendererMethod {
        OpaqueRendererMethod::Forward
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

fn sync_preview(preview: Res<ParallaxPreview>, mut materials: ResMut<Assets<ImpostorMaterial>>) {
    if preview.is_changed() {
        for (_, material) in materials.iter_mut() {
            if material.depth.is_some() {
                material.parallax = u32::from(preview.0);
            }
        }
    }
}

pub(crate) fn metadata(extras: &GltfExtras) -> Option<(u64, f32)> {
    if !extras.value.contains(MARKER) {
        return None;
    }
    let extras = serde_json::from_str::<serde_json::Value>(&extras.value).ok()?;
    let metadata = &extras[MARKER];
    let version = metadata["version"].as_u64()?;
    let radius = metadata["radius"].as_f64()? as f32;
    let extent = radius * std::f32::consts::SQRT_2;
    (matches!(version, 1 | 2) && extent.is_finite() && extent > 0.0).then_some((version, extent))
}

fn activate(
    mut commands: Commands,
    candidates: Query<(Entity, &GltfExtras, &MeshMaterial3d<StandardMaterial>), Added<GltfExtras>>,
    standard: Res<Assets<StandardMaterial>>,
    preview: Res<ParallaxPreview>,
    mut materials: ResMut<Assets<ImpostorMaterial>>,
    mut cached: Local<
        bevy::platform::collections::HashMap<
            (AssetId<Image>, Option<AssetId<Image>>),
            Handle<ImpostorMaterial>,
        >,
    >,
) {
    cached.retain(|_, handle| matches!(handle, Handle::Strong(strong) if std::sync::Arc::strong_count(strong) > 1));
    for (entity, extras, source) in &candidates {
        let Some((version, extent)) = metadata(extras) else {
            continue;
        };
        let Some(source) = standard.get(&source.0) else {
            continue;
        };
        let Some(atlas) = source.base_color_texture.clone() else {
            continue;
        };
        let depth = (version == 2)
            .then(|| source.metallic_roughness_texture.clone())
            .flatten();
        let has_depth = depth.is_some();
        let material = cached
            .entry((atlas.id(), depth.as_ref().map(Handle::id)))
            .or_insert_with(|| {
                materials.add(ImpostorMaterial {
                    atlas,
                    parallax: u32::from(has_depth && preview.0),
                    depth,
                })
            });
        let mut entity = commands.entity(entity);
        if has_depth {
            entity.insert(DepthImpostor);
        }
        entity.remove::<MeshMaterial3d<StandardMaterial>>().insert((
            MeshMaterial3d(material.clone()),
            Aabb::from_min_max(Vec3::splat(-extent), Vec3::splat(extent)),
            NoAutoAabb,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}
