//! Animation frames inside one `.pcraft` bundle.
//!
//! The bundle's own `manifest.json` is the first frame, so readers that know nothing of
//! animation open it unchanged. Every further frame adds only its manifest
//! (`animation/frame-N.json`) and the tiles and blobs the bundle does not hold yet: objects
//! are named by the BLAKE3 hash of their content, so layers and 256×256 tile regions that
//! repeat between frames are stored once.
//!
//! The other frames' new objects are concatenated into packs (`animation/pack-N.bin`, listed
//! by `animation/pack-N.json`) rather than stored one ZIP entry each, so a long animation on
//! a large canvas stays far below ZIP's 65,535 entries.
use super::*;
use photocraft_format::{
    ByteSource, FormatError, LoadOptions, PcraftWriter, Reuse, SaveOptions, TileShare,
    zip::{ZipReader, ZipWriter},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

const INDEX: &str = "animation/frames.json";
const MANIFEST: &str = "manifest.json";
const VERSION: u32 = 1;
/// More frames than this are refused as a damaged or hostile bundle.
const MAX_FRAMES: usize = 4096;
/// More packs than this are refused as a damaged or hostile bundle.
const MAX_PACKS: usize = 16384;
/// A pack index larger than this is refused.
const MAX_PACK_INDEX: usize = 8 << 20;

fn frame_manifest(index: usize) -> String {
    format!("animation/frame-{}.json", index + 1)
}
fn pack_data(index: usize) -> String {
    format!("animation/pack-{}.bin", index + 1)
}
fn pack_index(index: usize) -> String {
    format!("animation/pack-{}.json", index + 1)
}

/// Playback settings stored with the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) struct Timing {
    pub fps: u32,
    pub current: usize,
}

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    frames: usize,
    fps: u32,
    current: usize,
    #[serde(default)]
    packs: usize,
}

/// One object inside a pack: its bundle path and byte range.
#[derive(Serialize, Deserialize)]
struct Packed {
    name: String,
    offset: u64,
    len: u64,
}

/// When a pack is closed: by size, or by object count (which bounds its index).
#[derive(Clone, Copy)]
pub(super) struct PackLimits {
    pub bytes: usize,
    pub objects: usize,
}

const PACK_LIMITS: PackLimits = PackLimits {
    bytes: 64 << 20,
    objects: 16384,
};

/// The pack being filled while frames are written.
#[derive(Default)]
struct Packer {
    data: Vec<u8>,
    objects: Vec<Packed>,
    written: usize,
}

impl Packer {
    fn push(
        &mut self,
        out: &mut ZipWriter,
        limits: PackLimits,
        name: String,
        bytes: &[u8],
    ) -> Result<(), String> {
        if !self.objects.is_empty()
            && (self.data.len() + bytes.len() > limits.bytes || self.objects.len() >= limits.objects)
        {
            self.flush(out)?;
        }
        self.objects.push(Packed {
            name,
            offset: self.data.len() as u64,
            len: bytes.len() as u64,
        });
        self.data.extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&mut self, out: &mut ZipWriter) -> Result<(), String> {
        if self.objects.is_empty() {
            return Ok(());
        }
        if self.written >= MAX_PACKS {
            return Err("Слишком много данных анимации для одного файла".into());
        }
        let index = serde_json::to_vec(&self.objects).map_err(|e| e.to_string())?;
        out.add(&pack_data(self.written), &self.data)
            .map_err(|e| e.to_string())?;
        out.add(&pack_index(self.written), &index)
            .map_err(|e| e.to_string())?;
        self.written += 1;
        self.data.clear();
        self.objects.clear();
        Ok(())
    }
}

/// The frames after the first, as read from a bundle.
pub(in crate::editor) struct LoadedFrames {
    pub extra: Vec<Document>,
    pub timing: Timing,
}

/// Encodes `first` as the bundle and appends `rest` as animation frames. Objects still held by
/// `previous` (the bundle's last save) are copied from it instead of being compressed again.
pub(super) fn pack(
    first: &Document,
    rest: &[Document],
    timing: Option<Timing>,
    options: SaveOptions,
    previous: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    pack_with(first, rest, timing, options, previous, PACK_LIMITS)
}

pub(super) fn pack_with(
    first: &Document,
    rest: &[Document],
    timing: Option<Timing>,
    options: SaveOptions,
    previous: Option<&[u8]>,
    limits: PackLimits,
) -> Result<Vec<u8>, String> {
    if rest.len() + 1 > MAX_FRAMES {
        return Err(format!("Не больше {MAX_FRAMES} кадров"));
    }
    let error = |e: FormatError| e.to_string();
    let previous = previous.and_then(Bundle::open);
    let lookup = |path: &str| previous.as_ref().and_then(|bundle| bundle.object(path));
    let reuse: Option<Reuse<'_>> = previous.is_some().then_some(&lookup);
    let mut writer = PcraftWriter::new();
    let (main, _) = match reuse {
        Some(reuse) => writer.save_zip_reusing(first, &options, reuse),
        None => writer.save_zip(first, &options),
    }
    .map_err(error)?;
    if rest.is_empty() {
        return Ok(main);
    }
    let bundle = ZipReader::new(&main).map_err(error)?;
    let mut out = ZipWriter::new();
    let mut names = HashSet::new();
    let mut packer = Packer::default();
    for entry in &bundle.entries {
        if names.insert(entry.name.clone()) {
            out.add(&entry.name, &bundle.read(entry, usize::MAX).map_err(error)?)
                .map_err(error)?;
        }
    }
    for (offset, frame) in rest.iter().enumerate() {
        let mut frame = frame.clone();
        frame.name = first.name.clone();
        frame.id = first.id;
        // Objects already in the bundle are skipped before compression.
        let parts = writer
            .save_objects(&frame, &|path| names.contains(path), reuse)
            .map_err(error)?;
        out.add(&frame_manifest(offset + 1), &parts.manifest)
            .map_err(error)?;
        for (path, data) in parts.objects {
            if names.insert(path.clone()) {
                packer.push(&mut out, limits, path, &data)?;
            }
        }
    }
    packer.flush(&mut out)?;
    let timing = timing.unwrap_or(Timing { fps: 12, current: 0 });
    let index = serde_json::to_vec_pretty(&Index {
        version: VERSION,
        frames: rest.len() + 1,
        fps: timing.fps,
        current: timing.current.min(rest.len()),
        packs: packer.written,
    })
    .map_err(|e| e.to_string())?;
    out.add(INDEX, &index).map_err(error)?;
    out.finish().map_err(error)
}

/// Where a packed object lives: its pack and byte range.
type PackMap = HashMap<String, (usize, usize, usize)>;

/// A bundle's packs. Only their indexes are read up front; a pack's data is read the first
/// time one of its objects is asked for and then kept.
struct Packs {
    map: PackMap,
    loaded: Mutex<HashMap<usize, Arc<Vec<u8>>>>,
}

impl Packs {
    fn read(zip: &ZipReader<'_>, count: usize) -> Result<Self, String> {
        if count > MAX_PACKS {
            return Err(format!("некорректное число пачек: {count}"));
        }
        let mut map = PackMap::new();
        for pack in 0..count {
            let objects: Vec<Packed> = serde_json::from_slice(
                &zip.read_by_name(&pack_index(pack), MAX_PACK_INDEX)
                    .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            for object in objects {
                let (Ok(offset), Ok(len)) =
                    (usize::try_from(object.offset), usize::try_from(object.len))
                else {
                    return Err("повреждённая пачка".into());
                };
                if offset.checked_add(len).is_none() {
                    return Err("повреждённая пачка".into());
                }
                map.insert(object.name, (pack, offset, len));
            }
        }
        Ok(Self {
            map,
            loaded: Mutex::default(),
        })
    }
    fn get(
        &self,
        zip: &ZipReader<'_>,
        path: &str,
        max: usize,
    ) -> Option<photocraft_format::Result<Vec<u8>>> {
        let &(pack, offset, len) = self.map.get(path)?;
        if len > max {
            return Some(Err(FormatError::LimitExceeded(format!(
                "`{path}` превышает лимит"
            ))));
        }
        let cached = self.loaded.lock().ok()?.get(&pack).cloned();
        let data = match cached {
            Some(data) => data,
            None => match zip.read_by_name(&pack_data(pack), usize::MAX) {
                Ok(data) => {
                    let data = Arc::new(data);
                    self.loaded.lock().ok()?.insert(pack, Arc::clone(&data));
                    data
                }
                Err(error) => return Some(Err(error)),
            },
        };
        Some(
            data.get(offset..offset + len)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| FormatError::Corrupt(format!("`{path}` за пределами пачки"))),
        )
    }
}

/// An open bundle: its archive, animation index and packs.
struct Bundle<'a> {
    zip: ZipReader<'a>,
    index: Option<Index>,
    packs: Packs,
}

impl<'a> Bundle<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, String> {
        let zip = ZipReader::new(bytes).map_err(|e| e.to_string())?;
        let index = match zip.find(INDEX) {
            Some(entry) => Some(
                serde_json::from_slice::<Index>(
                    &zip.read(entry, 1 << 20).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let packs = Packs::read(&zip, index.as_ref().map_or(0, |i| i.packs))?;
        Ok(Self { zip, index, packs })
    }
    /// A previous save, or nothing when it cannot be read: then every object is compressed.
    fn open(bytes: &'a [u8]) -> Option<Self> {
        Self::read(bytes).ok()
    }
    /// A stored object's compressed bytes, from its own entry or from a pack.
    fn object(&self, path: &str) -> Option<Vec<u8>> {
        match self.zip.find(path) {
            Some(entry) => self.zip.read(entry, usize::MAX).ok(),
            None => self.packs.get(&self.zip, path, usize::MAX)?.ok(),
        }
    }
}

/// Serves one frame's manifest under the bundle's manifest name, and its objects from
/// the bundle or its packs.
struct FrameSource<'a> {
    bundle: &'a Bundle<'a>,
    manifest: String,
}

impl ByteSource for FrameSource<'_> {
    fn get(&self, path: &str, max: usize) -> photocraft_format::Result<Vec<u8>> {
        let zip = &self.bundle.zip;
        if path == MANIFEST {
            return zip.read_by_name(&self.manifest, max);
        }
        if zip.find(path).is_none()
            && let Some(result) = self.bundle.packs.get(zip, path, max)
        {
            return result;
        }
        zip.read_by_name(path, max)
    }
}

/// Loads a bundle's first frame and, when it is animated, the other frames. Every frame
/// shares one decoded copy of each tile, so layers repeated between frames take memory once.
pub(super) fn load(
    native: &Path,
    limits: &LoadOptions,
) -> Result<(Document, Option<LoadedFrames>), String> {
    let main_error = |e: String| format!("Не удалось открыть {}: {e}", native.display());
    if !native.is_file() {
        let document = photocraft_format::load_path_with(native, limits)
            .map_err(|e| main_error(e.to_string()))?;
        return Ok((document, None));
    }
    let bytes = photocraft_format::read_file(native).map_err(|e| main_error(e.to_string()))?;
    let bundle = Bundle::read(&bytes).map_err(main_error)?;
    let mut share = TileShare::default();
    let source = |manifest: String| FrameSource {
        bundle: &bundle,
        manifest,
    };
    let first = photocraft_format::load_bytes_source_shared(
        &source(MANIFEST.into()),
        limits,
        &mut share,
    )
    .map_err(|e| main_error(e.to_string()))?;
    let Some(index) = &bundle.index else {
        return Ok((first, None));
    };
    let frame_error = |e: String| format!("Не удалось открыть кадры анимации: {e}");
    if index.version != VERSION {
        return Err(frame_error(format!(
            "неизвестная версия анимации {}",
            index.version
        )));
    }
    if index.frames == 0 || index.frames > MAX_FRAMES {
        return Err(frame_error(format!(
            "некорректное число кадров: {}",
            index.frames
        )));
    }
    let mut extra = Vec::with_capacity(index.frames - 1);
    for frame in 1..index.frames {
        let document = photocraft_format::load_bytes_source_shared(
            &source(frame_manifest(frame)),
            limits,
            &mut share,
        )
        .map_err(|e| frame_error(format!("кадр {}: {e}", frame + 1)))?;
        validate(&document).map_err(frame_error)?;
        if document.size != first.size {
            return Err(frame_error(format!("кадр {} другого размера", frame + 1)));
        }
        extra.push(document);
    }
    let timing = Timing {
        fps: index.fps.clamp(1, 60),
        current: index.current.min(index.frames - 1),
    };
    Ok((first, Some(LoadedFrames { extra, timing })))
}
