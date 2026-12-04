//! Interactive fog volume demo: a chrome ball rolls through a moonlit fog layer,
//! parting it and leaving a swirling wake that slowly fills back in.
//!
//!     cargo run --example fog_volume --no-default-features --features game
//!
//! WASD / arrows roll the ball; idle, it wanders. Set `FOG_SCREENSHOT=out.png`
//! to save one frame after `FOG_FRAMES` (default 300) frames and quit.
//! `FOG_STEPS` and `FOG_RES` override the raymarch steps and simulation cells;
//! `FOG_OFF=1` skips the fog for comparison.
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    light::CascadeShadowConfigBuilder,
    math::Affine2,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, save_to_disk},
    },
};
use bevy_editor::{
    FogVolumeSettings,
    runtime::{FogDisturber, FogVolume, FogVolumePlugin},
};

const RADIUS: f32 = 0.6;

#[derive(Component)]
struct Ball {
    velocity: Vec3,
    idle: f32,
}

#[derive(Component)]
struct FollowCamera;

#[derive(Component)]
struct Wisp(f32);

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Fog volume".into(),
                resolution: (1280, 800).into(),
                // Captures need a visible window: macOS skips occluded ones.
                window_level: if std::env::var_os("FOG_SCREENSHOT").is_some() {
                    bevy::window::WindowLevel::AlwaysOnTop
                } else {
                    default()
                },
                ..default()
            }),
            ..default()
        }))
        .add_plugins(FogVolumePlugin)
        .insert_resource(ClearColor(Color::srgb(0.012, 0.016, 0.03)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.45, 0.55, 0.8),
            brightness: 60.0,
            ..default()
        })
        .add_systems(Startup, setup)
        .add_systems(Update, (roll, follow, drift_wisps, screenshot).chain())
        .run();
}

fn checker() -> Image {
    let (dark, light) = ([92u8, 118, 137, 255], [124u8, 151, 173, 255]);
    let data = [dark, light, light, dark].concat();
    let mut image = Image::new(
        Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Nearest,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 60.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(images.add(checker())),
            uv_transform: Affine2::from_scale(Vec2::splat(30.0)),
            perceptual_roughness: 0.7,
            ..default()
        })),
    ));
    commands.spawn((
        Ball {
            velocity: Vec3::ZERO,
            idle: 10.0,
        },
        FogDisturber {
            radius: RADIUS,
            strength: 1.0,
        },
        Mesh3d(meshes.add(Sphere::new(RADIUS).mesh().uv(48, 24))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.9, 0.92, 0.95),
            metallic: 0.82,
            perceptual_roughness: 0.12,
            ..default()
        })),
        Transform::from_xyz(-6.0, RADIUS, 0.0),
    ));
    // A few pillars show the fog stopping at geometry and casting moon shadows.
    let pillar = meshes.add(Cylinder::new(0.35, 4.0));
    let stone = materials.add(StandardMaterial {
        base_color: Color::srgb(0.35, 0.34, 0.33),
        perceptual_roughness: 0.9,
        ..default()
    });
    for (x, z) in [(4.0, -3.0), (-3.0, 5.0), (8.0, 6.0), (-9.0, -6.0)] {
        commands.spawn((
            Mesh3d(pillar.clone()),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(x, 2.0, z),
        ));
    }
    if std::env::var_os("FOG_OFF").is_none() {
        commands.spawn((
            FogVolume(FogVolumeSettings {
                height: 0.55,
                resolution: env_or("FOG_RES", 160),
                steps: env_or("FOG_STEPS", 48),
                ..default()
            }),
            Transform::from_xyz(0.0, 1.5, 0.0).with_scale(Vec3::new(40.0, 3.0, 40.0)),
        ));
    }
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(0.7, 0.8, 1.0),
            illuminance: 1500.0,
            shadow_maps_enabled: true,
            ..default()
        },
        CascadeShadowConfigBuilder {
            maximum_distance: 60.0,
            ..default()
        }
        .build(),
        Transform::default().looking_to(Vec3::new(0.8, -0.42, 0.35), Vec3::Y),
    ));
    for (index, color) in [
        Color::srgb(1.0, 0.51, 0.18),
        Color::srgb(0.29, 0.75, 1.0),
        Color::srgb(1.0, 0.67, 0.35),
    ]
    .into_iter()
    .enumerate()
    {
        commands.spawn((
            Wisp(index as f32 * std::f32::consts::TAU / 3.0),
            PointLight {
                color,
                intensity: 650.0,
                range: 5.0,
                radius: 0.18,
                ..default()
            },
        ));
    }
    commands.spawn((
        FollowCamera,
        Camera3d::default(),
        if std::env::var_os("FOG_NO_MSAA").is_some() {
            Msaa::Off
        } else {
            Msaa::default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 45f32.to_radians(),
            ..default()
        }),
        Transform::from_xyz(-6.0, 9.0, 8.0).looking_at(Vec3::new(-6.0, 0.0, 0.0), Vec3::Y),
    ));
}

fn roll(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut ball: Single<(&mut Transform, &mut Ball)>,
) {
    let dt = time.delta_secs().min(0.05);
    let (transform, ball) = &mut *ball;
    let axis = |positive: [KeyCode; 2], negative: [KeyCode; 2]| {
        keys.any_pressed(positive) as i32 as f32 - keys.any_pressed(negative) as i32 as f32
    };
    let input = Vec3::new(
        axis(
            [KeyCode::KeyD, KeyCode::ArrowRight],
            [KeyCode::KeyA, KeyCode::ArrowLeft],
        ),
        0.0,
        axis(
            [KeyCode::KeyS, KeyCode::ArrowDown],
            [KeyCode::KeyW, KeyCode::ArrowUp],
        ),
    );
    let target = if input != Vec3::ZERO {
        ball.idle = 0.0;
        input.normalize() * 5.0
    } else {
        ball.idle += dt;
        if ball.idle > 2.0 {
            // Wander along a slow figure eight.
            let t = time.elapsed_secs() * 0.35;
            let goal = Vec3::new(9.0 * t.sin(), 0.0, 6.0 * (2.0 * t).sin());
            let to_goal = goal - transform.translation.with_y(0.0);
            to_goal.clamp_length_max(4.0)
        } else {
            Vec3::ZERO
        }
    };
    ball.velocity = ball.velocity.lerp(target, 1.0 - (-dt * 3.0).exp());
    let step = ball.velocity * dt;
    transform.translation += step;
    transform.translation.x = transform.translation.x.clamp(-18.0, 18.0);
    transform.translation.z = transform.translation.z.clamp(-18.0, 18.0);
    let distance = step.length();
    if distance > 1e-5 {
        let axis = Vec3::Y.cross(step / distance);
        transform.rotate(Quat::from_axis_angle(axis, distance / RADIUS));
    }
}

fn follow(
    time: Res<Time>,
    ball: Single<&Transform, (With<Ball>, Without<FollowCamera>)>,
    mut camera: Single<&mut Transform, With<FollowCamera>>,
) {
    let pitch = 46f32.to_radians();
    let goal = ball.translation.with_y(0.0) + Vec3::new(0.0, pitch.sin(), pitch.cos()) * 12.0;
    let blend = 1.0 - (-time.delta_secs() * 2.5).exp();
    camera.translation = camera.translation.lerp(goal, blend);
    let focus = camera.translation - Vec3::new(0.0, pitch.sin(), pitch.cos()) * 12.0;
    camera.look_at(focus, Vec3::Y);
}

fn drift_wisps(
    time: Res<Time>,
    ball: Single<&Transform, (With<Ball>, Without<Wisp>)>,
    mut wisps: Query<(&Wisp, &mut Transform, &mut PointLight)>,
) {
    for (wisp, mut transform, mut light) in &mut wisps {
        let t = time.elapsed_secs() * 0.35 + wisp.0;
        transform.translation = ball.translation
            + Vec3::new(3.6 * t.cos(), 0.25 + 0.2 * (t * 2.0).sin(), 3.0 * t.sin());
        light.intensity = 650.0 + 110.0 * (t * 5.0).sin();
    }
}

fn screenshot(
    mut commands: Commands,
    mut frame: Local<u32>,
    mut exit: MessageWriter<AppExit>,
    probe: Query<(&Transform, Has<Ball>), Or<(With<Ball>, With<FollowCamera>)>>,
) {
    let Ok(path) = std::env::var("FOG_SCREENSHOT") else {
        return;
    };
    let frames = std::env::var("FOG_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300u32);
    *frame += 1;
    if *frame % 50 == 0 {
        let poses: Vec<_> = probe
            .iter()
            .map(|(t, ball)| (ball, t.translation, t.rotation))
            .collect();
        info!(
            "frame {} at {:?} {:?}",
            *frame,
            std::time::SystemTime::now(),
            poses
        );
    }
    if *frame == frames {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    } else if *frame == frames + 10 {
        exit.write(AppExit::Success);
    }
}

fn env_or(name: &str, fallback: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(fallback)
}
