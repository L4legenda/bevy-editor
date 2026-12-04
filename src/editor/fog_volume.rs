//! Inspector numbers and colour of fog volume nodes. A fog volume is a
//! hierarchy node, so every change goes through `edit_hierarchy` and undo.
use super::*;
use crate::FogVolumeSettings;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FogField {
    Density,
    Height,
    Softness,
    NoiseScale,
    Detail,
    WindX,
    WindZ,
    Regrow,
    Damping,
    Swirl,
    Anisotropy,
    Ambient,
    Resolution,
    Steps,
}

impl FogField {
    pub(super) fn get(self, s: &FogVolumeSettings) -> f32 {
        match self {
            Self::Density => s.density,
            Self::Height => s.height,
            Self::Softness => s.softness,
            Self::NoiseScale => s.noise_scale,
            Self::Detail => s.detail,
            Self::WindX => s.wind[0],
            Self::WindZ => s.wind[1],
            Self::Regrow => s.regrow,
            Self::Damping => s.damping,
            Self::Swirl => s.swirl,
            Self::Anisotropy => s.anisotropy,
            Self::Ambient => s.ambient,
            Self::Resolution => s.resolution as f32,
            Self::Steps => s.steps as f32,
        }
    }

    pub(super) fn set(self, s: &mut FogVolumeSettings, value: f32) {
        let count = |value: f32| value.round().clamp(0.0, u32::MAX as f32) as u32;
        match self {
            Self::Density => s.density = value,
            Self::Height => s.height = value,
            Self::Softness => s.softness = value,
            Self::NoiseScale => s.noise_scale = value,
            Self::Detail => s.detail = value,
            Self::WindX => s.wind[0] = value,
            Self::WindZ => s.wind[1] = value,
            Self::Regrow => s.regrow = value,
            Self::Damping => s.damping = value,
            Self::Swirl => s.swirl = value,
            Self::Anisotropy => s.anisotropy = value,
            Self::Ambient => s.ambient = value,
            Self::Resolution => s.resolution = count(value),
            Self::Steps => s.steps = count(value),
        }
    }

    /// Slider range and whether it is logarithmic; typed values may go further
    /// within what [`FogVolumeSettings::validate`] accepts.
    pub(super) fn limits(self) -> (f32, f32, bool) {
        match self {
            Self::Density => (0.0, 20.0, true),
            Self::Height | Self::Detail => (0.0, 1.0, false),
            Self::Softness => (0.01, 1.0, false),
            Self::NoiseScale => (0.1, 100.0, true),
            Self::WindX | Self::WindZ => (-10.0, 10.0, false),
            Self::Regrow => (0.1, 120.0, true),
            Self::Damping => (0.05, 60.0, true),
            Self::Swirl => (0.0, 20.0, false),
            Self::Anisotropy => (-0.95, 0.95, false),
            Self::Ambient => (0.0, 10.0, false),
            Self::Resolution => (8.0, 1024.0, true),
            Self::Steps => (4.0, 256.0, true),
        }
    }

    fn error(self) -> &'static str {
        match self {
            Self::Height | Self::Detail => "Значение: от 0 до 1",
            Self::Softness => "Мягкость: от 0,001 до 1",
            Self::Anisotropy => "Направленность: от −0,95 до 0,95",
            Self::Resolution => "Разрешение: от 8 до 1024 клеток",
            Self::Steps => "Шаги: от 4 до 256",
            _ => "Значение тумана вне допустимого диапазона",
        }
    }
}

impl Editor {
    /// The selected fog volume node and its settings.
    pub(super) fn selected_fog(&self) -> Option<(u32, FogVolumeSettings)> {
        let Some(Selection::Node(key)) = self.selection else {
            return None;
        };
        Some((key, self.edits.hierarchy.as_ref()?.fog_volume(key)?))
    }

    pub(super) fn fog_value(&self, target: Selection, field: FogField) -> Option<f32> {
        let Selection::Node(key) = target else {
            return None;
        };
        Some(field.get(&self.edits.hierarchy.as_ref()?.fog_volume(key)?))
    }

    pub(super) fn validate_fog_field(&self, field: FogField, value: f32) -> Result<(), &'static str> {
        let (_, mut settings) = self.selected_fog().ok_or("Выберите туман")?;
        field.set(&mut settings, value);
        settings.validate().map_err(|_| field.error())
    }

    pub(super) fn set_fog(&mut self, settings: FogVolumeSettings) {
        let Some((key, current)) = self.selected_fog() else {
            return;
        };
        if current != settings {
            self.edit_hierarchy(|h| h.set_fog_volume(key, &settings));
        }
    }

    pub(super) fn set_fog_field(&mut self, field: FogField, value: f32) {
        if !value.is_finite() || self.validate_fog_field(field, value).is_err() {
            return;
        }
        if let Some((_, mut settings)) = self.selected_fog() {
            field.set(&mut settings, value);
            self.set_fog(settings);
        }
    }
}

impl Editor {
    /// Adds a fog volume whose box rests on `floor` and selects it. The caller
    /// has enabled the hierarchy and owns the undo snapshot.
    pub(super) fn place_fog(
        &mut self,
        name: &str,
        preset: &crate::FogPreset,
        floor: Vec3,
    ) -> Option<u32> {
        let size = Vec3::from_array(preset.size);
        let pose = Pose::from(
            Transform::from_translation(floor + Vec3::Y * size.y * 0.5).with_scale(size),
        );
        let key = self.edit_hierarchy(|h| h.add_fog_volume(None, name, pose, &preset.settings))?;
        self.select(Some(Selection::Node(key)));
        Some(key)
    }

    /// Drops a `.fog` preset from the asset folder at `floor`, as one undo step.
    pub(super) fn drop_fog_preset(&mut self, path: &Path, floor: Vec3) -> bool {
        let preset = file_moves::checked_path(&self.root, path)
            .and_then(std::fs::read)
            .and_then(|bytes| crate::FogPreset::from_slice(&bytes));
        let preset = match preset {
            Ok(preset) => preset,
            Err(error) => {
                self.status = format!("Не удалось прочитать туман · {error}");
                return false;
            }
        };
        let before = self.edits.clone();
        if let Err(error) = self.enable_hierarchy() {
            self.status = error.to_string();
            return false;
        }
        let name = path
            .file_stem()
            .map_or_else(|| "Туман".into(), |s| s.to_string_lossy().into_owned());
        if self.place_fog(&name, &preset, floor).is_some() {
            self.finish_edit(before);
            self.status = format!("Добавлен туман · {name}");
            true
        } else {
            if before.hierarchy.is_none() {
                self.edits = before;
                self.sync_hierarchy_metadata();
            }
            false
        }
    }
}

/// Whether a browser file is a fog preset.
pub(super) fn is_preset(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(crate::fog::FOG_EXTENSION))
}

/// Writes `preset` to a new `<base>.fog` (or `<base> 2.fog`, …) in `parent`,
/// never overwriting an existing file. Returns the path relative to `root`.
pub(super) fn create_preset(
    root: &Path,
    parent: &Path,
    base: &str,
    preset: &crate::FogPreset,
) -> Result<PathBuf, String> {
    use std::io::Write;
    let bytes = preset.to_vec().map_err(|e| e.to_string())?;
    let directory = file_moves::checked_path(root, parent).map_err(|e| e.to_string())?;
    let redirects = crate::asset_paths::Redirects::read(root).map_err(|e| e.to_string())?;
    for i in 1..10_000 {
        let stem = if i == 1 { base.to_owned() } else { format!("{base} {i}") };
        let filename = format!("{stem}.{}", crate::fog::FOG_EXTENSION);
        let path = parent.join(&filename);
        if redirects.resolve(&path).map_err(|e| e.to_string())? != path {
            continue;
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(&filename))
        {
            Ok(mut file) => {
                file.write_all(&bytes)
                    .and_then(|_| file.sync_all())
                    .map_err(|e| e.to_string())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Не удалось подобрать имя файла".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_get_unique_names_and_never_overwrite() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("fx")).unwrap();
        let mut preset = crate::FogPreset::default();
        let first = create_preset(root.path(), Path::new("fx"), "Туман", &preset).unwrap();
        preset.size = [3.0, 1.0, 3.0];
        let second = create_preset(root.path(), Path::new("fx"), "Туман", &preset).unwrap();
        assert_eq!(first, Path::new("fx/Туман.fog"));
        assert_eq!(second, Path::new("fx/Туман 2.fog"));
        let read = |p: &Path| {
            crate::FogPreset::from_slice(&std::fs::read(root.path().join(p)).unwrap()).unwrap()
        };
        assert_eq!(read(&first), crate::FogPreset::default());
        assert_eq!(read(&second), preset);
        assert!(is_preset(&second) && !is_preset(Path::new("a.fogg")));
        assert!(create_preset(root.path(), Path::new("../x"), "Туман", &preset).is_err());
    }
}
