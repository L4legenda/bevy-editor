//! Runtime rendering budgets shared by standalone games and built-in Play.

use bevy::{
    camera::{CameraMainTextureUsages, CameraOutputMode, NormalizedRenderTarget},
    pbr::ContactShadows,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        camera::ExtractedCamera,
        extract_component::ExtractComponentPlugin,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
        view::{ExtractedView, Msaa},
    },
};

/// Marks a full-window 3D camera whose 3D output can be upscaled.
/// Put native-resolution UI on its own camera.
#[derive(Component, Clone, Copy, bevy::render::extract_component::ExtractComponent)]
#[extract_app(RenderApp)]
pub struct ScalableGameCamera;

/// Runtime budget. The scale affects physical pixels in each dimension.
/// A contact-shadow cap of `None` keeps the authored budget, while `Some(0)` disables the effect.
#[derive(Resource, Clone, Copy, Debug, PartialEq, ExtractResource)]
#[extract_app(RenderApp)]
pub struct RenderPerformance {
    pub scale: f32,
    pub contact_shadow_steps: Option<u32>,
}

impl RenderPerformance {
    pub const QUALITY: Self = Self {
        scale: 1.0,
        contact_shadow_steps: None,
    };
    pub const BALANCED: Self = Self {
        scale: 0.75,
        contact_shadow_steps: Some(0),
    };
    pub const PERFORMANCE: Self = Self {
        scale: 0.5,
        contact_shadow_steps: Some(0),
    };
}

impl Default for RenderPerformance {
    fn default() -> Self {
        match std::env::var("BEVY_RENDER_PROFILE").as_deref() {
            Ok("quality") => Self::QUALITY,
            Ok("balanced") => Self::BALANCED,
            Ok("performance") => Self::PERFORMANCE,
            _ if cfg!(target_os = "macos") => Self::BALANCED,
            _ => Self::QUALITY,
        }
    }
}

/// Add after `DefaultPlugins` in games with their own level loader.
pub struct RenderPerformancePlugin;

impl Plugin for RenderPerformancePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RenderPerformance>();
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }

        app.add_plugins((
            ExtractComponentPlugin::<ScalableGameCamera>::default(),
            ExtractResourcePlugin::<RenderPerformance>::default(),
        ));
        app.sub_app_mut(RenderApp).add_systems(
            Render,
            apply_budget
                .after(RenderSystems::ExtractCommands)
                .before(RenderSystems::PrepareAssets),
        );
    }
}

fn apply_budget(
    settings: Res<RenderPerformance>,
    mut views: ParamSet<(
        Query<(
            &ExtractedCamera,
            &ExtractedView,
            &CameraMainTextureUsages,
            &Msaa,
            Has<Camera3d>,
        )>,
        Query<
            (
                &mut ExtractedCamera,
                &mut ExtractedView,
                &CameraMainTextureUsages,
                &Msaa,
            ),
            (With<ScalableGameCamera>, With<Camera3d>),
        >,
    )>,
    mut shadows: Query<&mut ContactShadows, With<Camera3d>>,
) {
    if let Some(cap) = settings.contact_shadow_steps {
        for mut contact in &mut shadows {
            // Zero steps skips the raymarch without changing the PBR bind group layout.
            if contact.linear_steps > cap {
                contact.linear_steps = cap;
            }
        }
    }

    let scale = settings.scale;
    if !(0.0..1.0).contains(&scale) || scale == 0.0 {
        return;
    }

    // Bevy shares color allocations by texture configuration and 3D depth
    // allocations by output. A separate 2D overlay can keep its native size.
    let mut allocation_counts = std::collections::HashMap::new();
    let mut depth_counts = std::collections::HashMap::new();
    for (camera, view, usage, msaa, is_3d) in &views.p0() {
        if let Some(NormalizedRenderTarget::Window(window)) = camera.target {
            let key = (window, usage.0, view.target_format, *msaa);
            *allocation_counts.entry(key).or_insert(0) += 1;
            if is_3d {
                *depth_counts.entry(window).or_insert(0) += 1;
            }
        }
    }

    for (mut camera, mut view, usage, msaa) in &mut views.p1() {
        let Some(NormalizedRenderTarget::Window(window)) = camera.target else {
            continue;
        };
        let Some(size) = camera.physical_target_size else {
            continue;
        };
        let key = (window, usage.0, view.target_format, *msaa);
        if depth_counts.get(&window) != Some(&1)
            || allocation_counts.get(&key) != Some(&1)
            || camera.viewport.is_some()
            || !matches!(camera.output_mode, CameraOutputMode::Write { .. })
        {
            continue;
        }

        let scaled = (size.as_vec2() * scale).round().as_uvec2().max(UVec2::ONE);
        camera.physical_target_size = Some(scaled);
        camera.physical_viewport_size = Some(scaled);
        view.viewport = UVec4::new(0, 0, scaled.x, scaled.y);
    }
}
