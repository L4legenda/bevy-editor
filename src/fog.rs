//! Interactive fog volumes: serializable settings and the renderer-free 2D air
//! simulation that lets moving objects part the fog and leave swirling wakes.
//!
//! The volume is a unit box in its local space (size comes from the transform).
//! A top-down grid over local XZ stores air velocity (m/s) and fog amount
//! (0 cleared, 1 full layer, up to `MAX_FOG` piled up by pushes). Rendering adds
//! the third dimension: the layer height follows the fog amount and procedural
//! noise supplies the detail, so the dynamics stay cheap.
use std::io;

use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "fog_tests.rs"]
mod tests;

/// File extension of fog presets in the asset browser.
pub const FOG_EXTENSION: &str = "fog";
const PRESET_VERSION: u32 = 1;

/// A `.fog` preset: how the fog looks and moves, plus the box size a volume
/// dropped from the file starts with. Volumes copy it; editing the file later
/// does not change volumes already placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FogPreset {
    pub version: u32,
    /// Box size in metres (X, Y, Z).
    pub size: [f32; 3],
    #[serde(default)]
    pub settings: FogVolumeSettings,
}

impl Default for FogPreset {
    fn default() -> Self {
        Self {
            version: PRESET_VERSION,
            size: [10.0, 2.0, 10.0],
            settings: FogVolumeSettings::default(),
        }
    }
}

impl FogPreset {
    pub fn validate(&self) -> io::Result<()> {
        if self.version != PRESET_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unsupported fog preset version {}", self.version),
            ));
        }
        if !self.size.iter().all(|s| s.is_finite() && (0.01..=1000.0).contains(s)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Fog box size must be between 0.01 and 1000 m",
            ));
        }
        self.settings.validate()
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let preset: Self = serde_json::from_slice(bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        preset.validate()?;
        Ok(preset)
    }

    pub fn to_vec(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// Fog piled up in front of a moving object may exceed a full layer.
pub const MAX_FOG: f32 = 1.6;
const PRESSURE_ITERATIONS: usize = 20;
/// Longest step the solver takes; larger frame times are subdivided.
const MAX_STEP: f32 = 1.0 / 30.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FogVolumeSettings {
    /// Scattering tint in sRGB.
    pub color: [f32; 3],
    /// Extinction per metre inside a full-density layer.
    pub density: f32,
    /// Part of the box height a full layer fills, 0..1.
    pub height: f32,
    /// Softness of the layer's top edge, as a part of the box height.
    pub softness: f32,
    /// Size of the largest noise features, in metres.
    pub noise_scale: f32,
    /// Weight of the fine noise octaves, 0..1.
    pub detail: f32,
    /// Wind along the volume's local X and Z axes, in m/s.
    pub wind: [f32; 2],
    /// Seconds for a cleared area to fill back in (time constant).
    pub regrow: f32,
    /// Seconds for stirred air to calm down (time constant).
    pub damping: f32,
    /// Vorticity confinement strength; keeps wakes curling.
    pub swirl: f32,
    /// Henyey-Greenstein anisotropy: 0 isotropic, toward 1 forward glow.
    pub anisotropy: f32,
    /// Multiplier for the scene's ambient light inside the fog.
    pub ambient: f32,
    /// Simulation cells along the volume's longer horizontal side.
    pub resolution: u32,
    /// Raymarch samples per pixel.
    pub steps: u32,
}

impl Default for FogVolumeSettings {
    fn default() -> Self {
        Self {
            color: [0.82, 0.86, 0.92],
            density: 1.6,
            height: 0.55,
            softness: 0.35,
            noise_scale: 6.0,
            detail: 0.5,
            wind: [0.6, 0.15],
            regrow: 9.0,
            damping: 1.6,
            swirl: 2.5,
            anisotropy: 0.45,
            ambient: 1.0,
            resolution: 160,
            steps: 48,
        }
    }
}

impl FogVolumeSettings {
    pub fn validate(&self) -> io::Result<()> {
        let finite = |value: f32, min: f32, max: f32| value.is_finite() && (min..=max).contains(&value);
        if !self.color.iter().all(|&c| finite(c, 0.0, 1.0))
            || !finite(self.density, 0.0, 1000.0)
            || !finite(self.height, 0.0, 1.0)
            || !finite(self.softness, 0.001, 1.0)
            || !finite(self.noise_scale, 0.01, 10000.0)
            || !finite(self.detail, 0.0, 1.0)
            || !self.wind.iter().all(|&w| finite(w, -100.0, 100.0))
            || !finite(self.regrow, 0.05, 3600.0)
            || !finite(self.damping, 0.05, 3600.0)
            || !finite(self.swirl, 0.0, 100.0)
            || !finite(self.anisotropy, -0.95, 0.95)
            || !finite(self.ambient, 0.0, 100.0)
            || !(8..=1024).contains(&self.resolution)
            || !(4..=256).contains(&self.steps)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Fog volume settings are out of range",
            ));
        }
        Ok(())
    }

    /// Grid cells along local X and Z for a volume of this horizontal size.
    pub fn grid(&self, size_x: f32, size_z: f32) -> (usize, usize) {
        let longest = size_x.max(size_z).max(1e-3);
        let cells = |side: f32| ((self.resolution as f32 * side / longest).round() as usize).max(8);
        (cells(size_x), cells(size_z))
    }
}

/// An object stirring the fog this step, in volume-local metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    /// Centre on the local XZ plane, measured from the volume centre.
    pub position: [f32; 2],
    /// Height of the object's lowest point above the volume floor, in metres.
    pub bottom: f32,
    pub radius: f32,
    /// Horizontal velocity in m/s.
    pub velocity: [f32; 2],
    /// 0..1 scale of the clearing and push.
    pub strength: f32,
}

/// Top-down air and fog grid. Cell centres span the volume's local XZ extent.
#[derive(Clone, Debug)]
pub struct FogSimulation {
    pub nx: usize,
    pub nz: usize,
    /// Cell size along X and Z, in metres.
    cell: [f32; 2],
    /// Box height in metres, so footprints can tell whether they reach the layer.
    height: f32,
    vx: Vec<f32>,
    vz: Vec<f32>,
    fog: Vec<f32>,
    scratch: [Vec<f32>; 3],
    pressure: Vec<f32>,
    divergence: Vec<f32>,
    curl: Vec<f32>,
}

impl FogSimulation {
    /// A calm, full layer for a box of `size` metres (x, y, z).
    pub fn new(nx: usize, nz: usize, size: [f32; 3]) -> Self {
        let cells = nx * nz;
        Self {
            nx,
            nz,
            cell: [size[0] / nx as f32, size[2] / nz as f32],
            height: size[1],
            vx: vec![0.0; cells],
            vz: vec![0.0; cells],
            fog: vec![1.0; cells],
            scratch: [vec![0.0; cells], vec![0.0; cells], vec![0.0; cells]],
            pressure: vec![0.0; cells],
            divergence: vec![0.0; cells],
            curl: vec![0.0; cells],
        }
    }

    /// Keep the state when only the box size changes; rebuild for a new grid.
    pub fn resize(&mut self, nx: usize, nz: usize, size: [f32; 3]) {
        if nx != self.nx || nz != self.nz {
            *self = Self::new(nx, nz, size);
        } else {
            self.cell = [size[0] / nx as f32, size[2] / nz as f32];
            self.height = size[1];
        }
    }

    pub fn fog(&self, x: usize, z: usize) -> f32 {
        self.fog[z * self.nx + x]
    }

    pub fn velocity(&self, x: usize, z: usize) -> [f32; 2] {
        let i = z * self.nx + x;
        [self.vx[i], self.vz[i]]
    }

    /// Local XZ position of a cell centre.
    pub fn cell_center(&self, x: usize, z: usize) -> [f32; 2] {
        [
            (x as f32 + 0.5 - self.nx as f32 * 0.5) * self.cell[0],
            (z as f32 + 0.5 - self.nz as f32 * 0.5) * self.cell[1],
        ]
    }

    /// Advance by `dt` seconds. Long frames are split so the solver stays stable.
    pub fn step(&mut self, settings: &FogVolumeSettings, footprints: &[Footprint], dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let steps = (dt / MAX_STEP).ceil().clamp(1.0, 8.0) as usize;
        let dt = dt.min(MAX_STEP * 8.0) / steps as f32;
        for _ in 0..steps {
            self.substep(settings, footprints, dt);
        }
    }

    fn substep(&mut self, settings: &FogVolumeSettings, footprints: &[Footprint], dt: f32) {
        for footprint in footprints {
            self.stamp(settings, footprint, dt);
        }
        self.advect(settings, dt);
        let calm = (-dt / settings.damping).exp();
        let refill = 1.0 - (-dt / settings.regrow).exp();
        for i in 0..self.fog.len() {
            self.vx[i] *= calm;
            self.vz[i] *= calm;
            self.fog[i] += (1.0 - self.fog[i]) * refill;
        }
        self.confine_vorticity(settings.swirl, dt);
        self.project();
    }

    /// Clear fog under an object reaching into the layer and push air with it.
    fn stamp(&mut self, settings: &FogVolumeSettings, footprint: &Footprint, dt: f32) {
        let top = settings.height * self.height;
        let strength = footprint.strength.clamp(0.0, 1.0);
        if footprint.radius <= 0.0 || strength == 0.0 || footprint.bottom > top {
            return;
        }
        // Objects grazing the top of the layer only skim it.
        let depth = ((top - footprint.bottom) / footprint.radius.max(1e-3)).clamp(0.0, 1.0);
        let strength = strength * (0.35 + 0.65 * depth);
        let radius = footprint.radius;
        let reach = radius * 2.3;
        let [px, pz] = footprint.position;
        let [ox, oz] = [
            -(self.nx as f32) * 0.5 * self.cell[0],
            -(self.nz as f32) * 0.5 * self.cell[1],
        ];
        let x0 = (((px - reach - ox) / self.cell[0]).floor().max(0.0)) as usize;
        let z0 = (((pz - reach - oz) / self.cell[1]).floor().max(0.0)) as usize;
        let x1 = (((px + reach - ox) / self.cell[0]).ceil() as isize).clamp(0, self.nx as isize) as usize;
        let z1 = (((pz + reach - oz) / self.cell[1]).ceil() as isize).clamp(0, self.nz as isize) as usize;
        let [mx, mz] = footprint.velocity;
        let speed = (mx * mx + mz * mz).sqrt();
        // Exponential approach keeps clearing independent of the frame rate.
        let clear_rate = 1.0 - (-dt * 14.0 * strength).exp();
        let drag = 1.0 - (-dt * 10.0 * strength).exp();
        for z in z0..z1 {
            for x in x0..x1 {
                let [cx, cz] = self.cell_center(x, z);
                let (dx, dz) = (cx - px, cz - pz);
                let distance = (dx * dx + dz * dz).sqrt();
                if distance >= reach {
                    continue;
                }
                let i = z * self.nx + x;
                let inside = 1.0 - smoothstep(radius * 0.7, radius * 1.45, distance);
                self.fog[i] -= self.fog[i] * inside * clear_rate;
                // Displaced fog piles up in a ring just outside the body.
                let ring = smoothstep(radius * 1.1, radius * 1.5, distance)
                    * (1.0 - smoothstep(radius * 1.6, reach, distance));
                self.fog[i] = (self.fog[i] + ring * speed * dt * 0.35 * strength).min(MAX_FOG);
                // The body drags nearby air along and shoves it sideways.
                let pull = 1.0 - smoothstep(radius * 0.5, reach, distance);
                let (nx, nz) = if distance > 1e-4 {
                    (dx / distance, dz / distance)
                } else {
                    (0.0, 0.0)
                };
                let push = speed * 0.6 * pull;
                let target = [mx * pull + nx * push, mz * pull + nz * push];
                self.vx[i] += (target[0] - self.vx[i]) * drag * pull;
                self.vz[i] += (target[1] - self.vz[i]) * drag * pull;
            }
        }
    }

    /// Semi-Lagrangian transport by the air plus the wind. Fog blown in from
    /// outside the box arrives as a full layer of calm air.
    fn advect(&mut self, settings: &FogVolumeSettings, dt: f32) {
        let [wx, wz] = settings.wind;
        let [hx, hz] = self.cell;
        let [ax, az, af] = &mut self.scratch;
        for z in 0..self.nz {
            for x in 0..self.nx {
                let i = z * self.nx + x;
                let bx = x as f32 - (self.vx[i] + wx) * dt / hx;
                let bz = z as f32 - (self.vz[i] + wz) * dt / hz;
                ax[i] = sample(&self.vx, self.nx, self.nz, bx, bz, 0.0);
                az[i] = sample(&self.vz, self.nx, self.nz, bx, bz, 0.0);
                af[i] = sample(&self.fog, self.nx, self.nz, bx, bz, 1.0);
            }
        }
        std::mem::swap(&mut self.vx, ax);
        std::mem::swap(&mut self.vz, az);
        std::mem::swap(&mut self.fog, af);
    }

    fn confine_vorticity(&mut self, strength: f32, dt: f32) {
        if strength <= 0.0 {
            return;
        }
        let (nx, nz) = (self.nx, self.nz);
        let [hx, hz] = self.cell;
        let at = |field: &[f32], x: usize, z: usize| field[z * nx + x];
        for z in 0..nz {
            for x in 0..nx {
                let (l, r) = (x.saturating_sub(1), (x + 1).min(nx - 1));
                let (d, u) = (z.saturating_sub(1), (z + 1).min(nz - 1));
                let dvz_dx = (at(&self.vz, r, z) - at(&self.vz, l, z)) / ((r - l).max(1) as f32 * hx);
                let dvx_dz = (at(&self.vx, x, u) - at(&self.vx, x, d)) / ((u - d).max(1) as f32 * hz);
                self.curl[z * nx + x] = dvz_dx - dvx_dz;
            }
        }
        for z in 1..nz.saturating_sub(1) {
            for x in 1..nx.saturating_sub(1) {
                let gx = (at(&self.curl, x + 1, z).abs() - at(&self.curl, x - 1, z).abs()) / (2.0 * hx);
                let gz = (at(&self.curl, x, z + 1).abs() - at(&self.curl, x, z - 1).abs()) / (2.0 * hz);
                let length = (gx * gx + gz * gz).sqrt() + 1e-5;
                let (gx, gz) = (gx / length, gz / length);
                let w = at(&self.curl, x, z);
                // f = ε h (N × ω ŷ) on the XZ plane.
                let scale = strength * hx.min(hz) * dt;
                let i = z * nx + x;
                self.vx[i] += scale * gz * w;
                self.vz[i] -= scale * gx * w;
            }
        }
    }

    /// Remove divergence so the air swirls instead of compressing.
    fn project(&mut self) {
        let (nx, nz) = (self.nx, self.nz);
        let [hx, hz] = self.cell;
        let at = |field: &[f32], x: usize, z: usize| field[z * nx + x];
        for z in 0..nz {
            for x in 0..nx {
                let (l, r) = (x.saturating_sub(1), (x + 1).min(nx - 1));
                let (d, u) = (z.saturating_sub(1), (z + 1).min(nz - 1));
                // Walls block normal flow: neighbours outside mirror the cell.
                let vl = if x == 0 { -at(&self.vx, x, z) } else { at(&self.vx, l, z) };
                let vr = if x + 1 == nx { -at(&self.vx, x, z) } else { at(&self.vx, r, z) };
                let vd = if z == 0 { -at(&self.vz, x, z) } else { at(&self.vz, x, d) };
                let vu = if z + 1 == nz { -at(&self.vz, x, z) } else { at(&self.vz, x, u) };
                self.divergence[z * nx + x] = (vr - vl) / (2.0 * hx) + (vu - vd) / (2.0 * hz);
            }
        }
        // Warm-starting from the last frame's pressure converges much faster.
        let (ax, az) = (1.0 / (hx * hx), 1.0 / (hz * hz));
        let diagonal = 2.0 * (ax + az);
        let next = &mut self.scratch[0];
        for _ in 0..PRESSURE_ITERATIONS {
            for z in 0..nz {
                for x in 0..nx {
                    let p = |xx: usize, zz: usize| self.pressure[zz * nx + xx];
                    let l = p(x.saturating_sub(1), z);
                    let r = p((x + 1).min(nx - 1), z);
                    let d = p(x, z.saturating_sub(1));
                    let u = p(x, (z + 1).min(nz - 1));
                    next[z * nx + x] =
                        ((l + r) * ax + (d + u) * az - self.divergence[z * nx + x]) / diagonal;
                }
            }
            std::mem::swap(&mut self.pressure, next);
        }
        for z in 0..nz {
            for x in 0..nx {
                let p = |xx: usize, zz: usize| self.pressure[zz * nx + xx];
                let (l, r) = (x.saturating_sub(1), (x + 1).min(nx - 1));
                let (d, u) = (z.saturating_sub(1), (z + 1).min(nz - 1));
                let i = z * nx + x;
                self.vx[i] -= (p(r, z) - p(l, z)) / (2.0 * hx);
                self.vz[i] -= (p(x, u) - p(x, d)) / (2.0 * hz);
            }
        }
    }

    /// Largest absolute divergence, in 1/s. Exposed for tests and diagnostics.
    pub fn max_divergence(&self) -> f32 {
        let (nx, nz) = (self.nx, self.nz);
        let [hx, hz] = self.cell;
        let mut max = 0.0f32;
        for z in 1..nz - 1 {
            for x in 1..nx - 1 {
                let i = z * nx + x;
                let div = (self.vx[i + 1] - self.vx[i - 1]) / (2.0 * hx)
                    + (self.vz[i + nx] - self.vz[i - nx]) / (2.0 * hz);
                max = max.max(div.abs());
            }
        }
        max
    }

    /// RGBA16F texels: R, G = velocity (m/s, local X/Z), B = fog amount, A = 1.
    pub fn write_texels(&self, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(self.fog.len() * 8);
        for i in 0..self.fog.len() {
            for value in [self.vx[i], self.vz[i], self.fog[i], 1.0] {
                out.extend_from_slice(&f16_bits(value).to_le_bytes());
            }
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bilinear sample at fractional cell coordinates; outside reads `outside`.
fn sample(field: &[f32], nx: usize, nz: usize, x: f32, z: f32, outside: f32) -> f32 {
    let read = |xi: isize, zi: isize| {
        if xi < 0 || zi < 0 || xi >= nx as isize || zi >= nz as isize {
            outside
        } else {
            field[zi as usize * nx + xi as usize]
        }
    };
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (xi, zi) = (x0 as isize, z0 as isize);
    let top = read(xi, zi) * (1.0 - fx) + read(xi + 1, zi) * fx;
    let bottom = read(xi, zi + 1) * (1.0 - fx) + read(xi + 1, zi + 1) * fx;
    top * (1.0 - fz) + bottom * fz
}

/// IEEE 754 half precision with round-to-nearest-even; enough for map texels.
pub(crate) fn f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa != 0 { 0x200 } else { 0 };
    }
    let exponent = exponent - 127 + 15;
    if exponent >= 0x1f {
        return sign | 0x7c00;
    }
    if exponent <= 0 {
        if exponent < -10 {
            return sign;
        }
        let mantissa = mantissa | 0x80_0000;
        let shift = (14 - exponent) as u32;
        let half = mantissa >> shift;
        let rest = mantissa & ((1 << shift) - 1);
        let midpoint = 1 << (shift - 1);
        let round = (rest > midpoint || (rest == midpoint && half & 1 == 1)) as u32;
        return sign | (half + round) as u16;
    }
    let half = ((exponent as u32) << 10) | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    let round = (rest > 0x1000 || (rest == 0x1000 && half & 1 == 1)) as u32;
    sign | (half + round) as u16
}
