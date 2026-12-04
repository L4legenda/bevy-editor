//! Motion and shading for the animation panel: the panel slides out from under the canvas
//! edge, new frames pop in, a glowing marker glides to the current frame and the film strip
//! runs while frames play. Interaction stays on the plain UI nodes underneath.
use super::*;
use bevy::{
    asset::{AssetPath, embedded_asset, embedded_path},
    reflect::TypePath,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub(in crate::editor) struct PanelMaterial {
    /// Kind (0 panel, 1 film strip), time, pixel density, opacity.
    #[uniform(0)]
    state: Vec4,
    #[uniform(1)]
    accent: Vec4,
    /// Eased playback, film travel, emphasis, unused.
    #[uniform(2)]
    extra: Vec4,
}

impl UiMaterial for PanelMaterial {
    fn fragment_shader() -> ShaderRef {
        AssetPath::from_path_buf(embedded_path!("image_animation_fx.wesl"))
            .with_source("embedded")
            .into()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Surface {
    Panel,
    Film,
}

/// A node shaded by [`PanelMaterial`].
#[derive(Component)]
pub(super) struct Shaded(pub Surface);

/// Eased values the panel animates between frames.
#[derive(Default)]
pub(super) struct Motion {
    reveal: f32,
    menu: f32,
    playing: f32,
    travel: f32,
    marker: Option<f32>,
}

impl Motion {
    /// The marker jumps rather than glides after the strip changes tabs.
    pub(super) fn forget_marker(&mut self) {
        self.marker = None;
    }
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Overshoots a little before settling, for frames popping into the strip.
fn back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + t * t * (2.7 * t + 1.7)
}

fn approach(value: f32, target: f32, rate: f32, dt: f32) -> f32 {
    value + (target - value) * (1.0 - (-rate * dt).exp())
}

fn linear(color: Color) -> Vec4 {
    let c = color.to_linear();
    Vec4::new(c.red, c.green, c.blue, 1.0)
}

fn animate(
    time: Res<Time>,
    interface: Option<ResMut<Interface>>,
    mut nodes: Query<&mut Node>,
    mut transforms: Query<&mut UiTransform>,
    mut shadows: Query<&mut BoxShadow>,
    layout: Query<(&ComputedNode, &UiGlobalTransform)>,
    hovered: Query<&Hovered>,
    mut shaded: Query<(&Shaded, &mut MaterialNode<PanelMaterial>, &ComputedNode)>,
    mut materials: ResMut<Assets<PanelMaterial>>,
) {
    let Some(mut ui) = interface else { return };
    let ui = &mut *ui;
    let dt = time.delta_secs().min(0.05);
    let view = ui.view;
    let motion = &mut ui.motion;
    let step = |value: f32, open: bool, seconds: f32| {
        (value + if open { dt / seconds } else { -dt / seconds }).clamp(0.0, 1.0)
    };
    motion.reveal = step(motion.reveal, view.shown, 0.26);
    motion.menu = step(motion.menu, view.shown && view.menu, 0.16);
    motion.playing = approach(motion.playing, if view.playing { 1.0 } else { 0.0 }, 8.0, dt);
    if view.playing {
        // One sprocket period per frame shown keeps the film in step with the frame rate.
        motion.travel = (motion.travel + dt * view.fps as f32 * 15.0) % 15_000.0;
    }
    let reveal = ease(motion.reveal);
    if let Ok(mut bar) = nodes.get_mut(ui.bar) {
        let display = if motion.reveal > 0.0 {
            Display::Flex
        } else {
            Display::None
        };
        if bar.display != display {
            bar.display = display;
        }
    }
    if let Ok(mut transform) = transforms.get_mut(ui.bar) {
        // The canvas clips the panel, so it slides out from under the canvas edge.
        transform.translation = Val2::new(px(0), percent(135.0 * (1.0 - reveal)));
        transform.scale = Vec2::splat(0.97 + 0.03 * reveal);
    }
    if let Ok(mut shadow) = shadows.get_mut(ui.panel) {
        for style in &mut shadow.0 {
            style.color = Color::srgba(0.0, 0.0, 0.0, 0.55 * reveal);
        }
    }
    let menu = ease(motion.menu);
    if let Ok(mut node) = nodes.get_mut(ui.menu) {
        let display = if motion.menu > 0.0 {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let Ok(mut transform) = transforms.get_mut(ui.menu) {
        transform.translation = Val2::new(px(0), px(10.0 * (1.0 - menu)));
        transform.scale = Vec2::splat(0.9 + 0.1 * menu);
    }
    if let Ok(mut transform) = transforms.get_mut(ui.play_icon) {
        let pulse = (time.elapsed_secs() * view.fps.max(1) as f32 * std::f32::consts::TAU / 4.0).sin();
        transform.scale = Vec2::splat(1.0 + 0.12 * motion.playing * pulse.max(0.0));
    }
    // Frames: pop in when added, lift on hover, the current one rises and glows.
    for (index, tile) in ui.tiles.iter_mut().enumerate() {
        tile.born = (tile.born + dt / 0.32).min(1.0);
        let current = index == view.current;
        let hover = hovered.get(tile.button).is_ok_and(|h| h.0);
        let target = if current {
            1.07
        } else if hover {
            1.04
        } else {
            1.0
        };
        tile.scale = approach(tile.scale, target, 16.0, dt);
        tile.glow = approach(tile.glow, if current { 1.0 } else { 0.0 }, 10.0, dt);
        if let Ok(mut transform) = transforms.get_mut(tile.button) {
            let pop = back(tile.born);
            transform.scale = Vec2::splat(tile.scale * (0.55 + 0.45 * pop));
            transform.translation = Val2::new(px(0), px(-2.0 * (tile.scale - 1.0) / 0.07));
        }
        if let Ok(mut shadow) = shadows.get_mut(tile.button) {
            for style in &mut shadow.0 {
                style.color = ACCENT.with_alpha(0.5 * tile.glow);
            }
        }
    }
    // The marker glides under the current frame.
    if let (Some(tile), Ok((strip, strip_at)), Ok(mut marker)) = (
        ui.tiles.get(view.current),
        layout.get(ui.strip),
        nodes.get_mut(ui.marker),
    ) && let Ok((node, at)) = layout.get(tile.button)
        && !node.is_empty()
    {
        let scale = strip.inverse_scale_factor();
        let left_edge = strip_at.translation.x - strip.size().x * 0.5;
        let target = (at.translation.x - left_edge) * scale - MARKER_WIDTH * 0.5;
        let x = match motion.marker {
            Some(x) if motion.reveal > 0.0 => approach(x, target, 18.0, dt),
            _ => target,
        };
        motion.marker = Some(x);
        marker.left = px(x);
    }
    if motion.reveal <= 0.0 {
        return;
    }
    let density = |node: &ComputedNode| node.inverse_scale_factor().recip();
    let accent = linear(ACCENT);
    for (shaded, mut material, node) in &mut shaded {
        let kind = if shaded.0 == Surface::Panel { 0.0 } else { 1.0 };
        let state = Vec4::new(kind, time.elapsed_secs_wrapped(), density(node), 1.0);
        let extra = Vec4::new(motion.playing, motion.travel, 0.0, 0.0);
        if let Some(existing) = materials.get(&material.0) {
            if existing.state != state || existing.extra != extra {
                if let Some(mut existing) = materials.get_mut(&material.0) {
                    existing.state = state;
                    existing.extra = extra;
                }
            }
        } else {
            material.0 = materials.add(PanelMaterial {
                state,
                accent,
                extra,
            });
        }
    }
}

/// Attaches the panel shader to `entity`; the material is created on the first update.
pub(super) fn shade(commands: &mut Commands, entity: Entity, surface: Surface) {
    commands.entity(entity).insert((
        Shaded(surface),
        MaterialNode::<PanelMaterial>(Handle::default()),
    ));
}

pub(super) fn install(app: &mut App) {
    embedded_asset!(app, "image_animation_fx.wesl");
    app.add_plugins(UiMaterialPlugin::<PanelMaterial>::default())
        .add_systems(
            Update,
            animate
                .after(super::refresh)
                .before(super::super::super::refresh),
        );
}
