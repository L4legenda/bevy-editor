use super::*;

fn calm() -> FogVolumeSettings {
    FogVolumeSettings {
        wind: [0.0, 0.0],
        ..FogVolumeSettings::default()
    }
}

fn ball(position: [f32; 2], velocity: [f32; 2]) -> Footprint {
    Footprint {
        position,
        bottom: 0.0,
        radius: 0.6,
        velocity,
        strength: 1.0,
    }
}

fn nearest(sim: &FogSimulation, position: [f32; 2]) -> (usize, usize) {
    let mut best = (0, 0, f32::MAX);
    for z in 0..sim.nz {
        for x in 0..sim.nx {
            let [cx, cz] = sim.cell_center(x, z);
            let d = (cx - position[0]).powi(2) + (cz - position[1]).powi(2);
            if d < best.2 {
                best = (x, z, d);
            }
        }
    }
    (best.0, best.1)
}

#[test]
fn defaults_are_valid() {
    FogVolumeSettings::default().validate().unwrap();
    let mut bad = FogVolumeSettings::default();
    bad.height = f32::NAN;
    assert!(bad.validate().is_err());
    bad = FogVolumeSettings::default();
    bad.resolution = 4;
    assert!(bad.validate().is_err());
}

#[test]
fn grid_follows_aspect() {
    let settings = FogVolumeSettings {
        resolution: 100,
        ..default_settings()
    };
    assert_eq!(settings.grid(20.0, 10.0), (100, 50));
    assert_eq!(settings.grid(1.0, 1000.0), (8, 100));
}

fn default_settings() -> FogVolumeSettings {
    FogVolumeSettings::default()
}

#[test]
fn moving_object_clears_a_trail_that_regrows() {
    let settings = calm();
    let mut sim = FogSimulation::new(64, 64, [16.0, 3.0, 16.0]);
    let mut x = -5.0;
    for _ in 0..120 {
        sim.step(&settings, &[ball([x, 0.0], [4.0, 0.0])], 1.0 / 60.0);
        x += 4.0 / 60.0;
    }
    let (cx, cz) = nearest(&sim, [x, 0.0]);
    assert!(sim.fog(cx, cz) < 0.2, "under the ball: {}", sim.fog(cx, cz));
    let (tx, tz) = nearest(&sim, [x - 1.5, 0.0]);
    let trail = sim.fog(tx, tz);
    assert!(trail < 0.8, "fresh wake: {trail}");
    let (fx, fz) = nearest(&sim, [-6.0, 6.0]);
    assert!(sim.fog(fx, fz) > 0.95, "far away");
    // The air behind the ball follows it.
    assert!(sim.velocity(tx, tz)[0] > 0.1, "{:?}", sim.velocity(tx, tz));

    for _ in 0..(60 * 30) {
        sim.step(&settings, &[], 1.0 / 60.0);
    }
    assert!(sim.fog(tx, tz) > 0.9, "regrown: {}", sim.fog(tx, tz));
    assert!(sim.velocity(tx, tz)[0].abs() < 0.05);
}

#[test]
fn objects_above_the_layer_leave_it_alone() {
    let settings = calm();
    let mut sim = FogSimulation::new(32, 32, [8.0, 4.0, 8.0]);
    let mut high = ball([0.0, 0.0], [3.0, 0.0]);
    high.bottom = 4.0 * settings.height + 0.1;
    for _ in 0..30 {
        sim.step(&settings, &[high], 1.0 / 60.0);
    }
    let (x, z) = nearest(&sim, [0.0, 0.0]);
    assert!((sim.fog(x, z) - 1.0).abs() < 1e-4);
}

#[test]
fn projection_keeps_the_air_nearly_incompressible() {
    let settings = calm();
    let mut sim = FogSimulation::new(48, 48, [12.0, 3.0, 12.0]);
    let mut x = -3.0;
    for _ in 0..90 {
        sim.step(&settings, &[ball([x, 0.5], [5.0, 1.0])], 1.0 / 60.0);
        x += 5.0 / 60.0;
    }
    let speed = (0..sim.nz)
        .flat_map(|z| (0..sim.nx).map(move |x| (x, z)))
        .map(|(x, z)| {
            let [vx, vz] = sim.velocity(x, z);
            (vx * vx + vz * vz).sqrt()
        })
        .fold(0.0f32, f32::max);
    assert!(speed > 1.0);
    // Divergence relative to the shear scale (speed / cell) stays small.
    let cell = 12.0 / 48.0;
    assert!(sim.max_divergence() < 0.35 * speed / cell, "{}", sim.max_divergence());
}

#[test]
fn wind_carries_a_hole_downwind() {
    let settings = FogVolumeSettings {
        wind: [2.0, 0.0],
        regrow: 60.0,
        ..calm()
    };
    let mut sim = FogSimulation::new(64, 16, [16.0, 2.0, 4.0]);
    for _ in 0..30 {
        sim.step(&settings, &[ball([-4.0, 0.0], [0.0, 0.0])], 1.0 / 60.0);
    }
    for _ in 0..60 {
        sim.step(&settings, &[], 1.0 / 60.0);
    }
    let (start, z) = nearest(&sim, [-4.0, 0.0]);
    let (later, _) = nearest(&sim, [-2.0, 0.0]);
    assert!(sim.fog(later, z) < sim.fog(start, z), "{} vs {}", sim.fog(later, z), sim.fog(start, z));
    // Upwind fog flows in from outside as a full layer.
    assert!(sim.fog(0, z) > 0.95);
}

#[test]
fn long_and_invalid_frames_stay_finite() {
    let settings = FogVolumeSettings::default();
    let mut sim = FogSimulation::new(24, 24, [6.0, 2.0, 6.0]);
    sim.step(&settings, &[ball([0.0, 0.0], [40.0, -30.0])], 2.0);
    sim.step(&settings, &[], f32::NAN);
    sim.step(&settings, &[], -1.0);
    for z in 0..sim.nz {
        for x in 0..sim.nx {
            let f = sim.fog(x, z);
            assert!(f.is_finite() && (0.0..=MAX_FOG).contains(&f));
            assert!(sim.velocity(x, z).iter().all(|v| v.is_finite()));
        }
    }
}

#[test]
fn texels_encode_half_floats() {
    assert_eq!(f16_bits(1.0), 0x3c00);
    assert_eq!(f16_bits(-2.0), 0xc000);
    assert_eq!(f16_bits(0.5), 0x3800);
    assert_eq!(f16_bits(65504.0), 0x7bff);
    assert_eq!(f16_bits(1e9), 0x7c00);
    assert_eq!(f16_bits(0.0), 0);
    assert_eq!(f16_bits(6.0e-8), 0x0001);
    let sim = FogSimulation::new(8, 8, [1.0, 1.0, 1.0]);
    let mut texels = Vec::new();
    sim.write_texels(&mut texels);
    assert_eq!(texels.len(), 8 * 8 * 8);
    assert_eq!(&texels[4..8], &[0x00, 0x3c, 0x00, 0x3c]);
}

#[test]
fn presets_round_trip_and_reject_bad_files() {
    let mut preset = FogPreset::default();
    preset.size = [24.0, 3.0, 12.0];
    preset.settings.density = 0.4;
    let bytes = preset.to_vec().unwrap();
    assert_eq!(FogPreset::from_slice(&bytes).unwrap(), preset);
    // Missing settings fall back to defaults; size and version are required.
    let minimal = FogPreset::from_slice(br#"{"version":1,"size":[5,1,5]}"#).unwrap();
    assert_eq!(minimal.settings, FogVolumeSettings::default());
    for bad in [
        &br#"{"version":2,"size":[5,1,5]}"#[..],
        br#"{"version":1,"size":[0,1,5]}"#,
        br#"{"version":1,"size":[5,1,5],"settings":{"steps":1}}"#,
        br#"{"version":1,"size":[5,1,5],"extra":true}"#,
        b"not json",
    ] {
        assert!(FogPreset::from_slice(bad).is_err());
    }
}
