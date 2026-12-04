//! Lossless-container GLB updates: retain textures, materials, extras and untouched nodes.
use super::Object;
use crate::editor::model_mesh::SourcePart;
use base64::{Engine, engine::general_purpose::STANDARD};
use bevy::{gltf::gltf, prelude::*};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
#[path = "model_paint_io.rs"]
mod paint_io;
#[path = "model_glb_game.rs"]
mod game_export;

const EDIT_DATA_LIMIT: usize = 512 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
struct EditData {
    version: u32,
    game_digest: [u8; 32],
    document: Value,
    editor_buffer: String,
    shared: Vec<game_export::BufferSpan>,
}

impl EditData {
    fn restore_buffer(&self, game: &[u8]) -> Result<Vec<u8>, String> {
        let invalid = || "Повреждён буфер .editdata".to_string();
        let editor = STANDARD.decode(&self.editor_buffer).map_err(|error| error.to_string())?;
        let mut output = Vec::new();
        let mut editor_offset = 0usize;
        for span in &self.shared {
            let game_end = span.game_offset.checked_add(span.len).ok_or_else(invalid)?;
            let shared = game.get(span.game_offset..game_end).ok_or_else(invalid)?;
            let gap = span.editable_offset.checked_sub(output.len()).ok_or_else(invalid)?;
            let end = editor_offset.checked_add(gap).ok_or_else(invalid)?;
            let extra = editor.get(editor_offset..end).ok_or_else(invalid)?;
            if span.editable_offset.saturating_add(shared.len()) > EDIT_DATA_LIMIT {
                return Err(invalid());
            }
            output.extend_from_slice(extra);
            output.extend_from_slice(shared);
            editor_offset = end;
        }
        let remainder = &editor[editor_offset..];
        if output.len().saturating_add(remainder.len()) > EDIT_DATA_LIMIT {
            return Err(invalid());
        }
        output.extend_from_slice(remainder);
        Ok(output)
    }
}

const ID_COLORS: &str = "bevy_editor_id_colors";
const SOURCE_PARTS: &str = "bevy_editor_source_parts";

pub(in crate::editor) fn read_source_parts(
    source: &gltf::Document,
    primitive: &gltf::Primitive,
    bin: &[u8],
    count: usize,
) -> Result<Option<Vec<Option<Arc<SourcePart>>>>, String> {
    let Some(raw) = primitive.extras().as_ref() else { return Ok(None) };
    let extras: Value = serde_json::from_str(raw.get()).map_err(|error| error.to_string())?;
    let Some(parts) = extras.get(SOURCE_PARTS) else { return Ok(None) };
    let error = "Повреждены имена частей сетки в GLB";
    let names = parts["names"].as_array().filter(|names| names.len() <= count).ok_or(error)?;
    let source_ids = parts.get("source_ids").map(|ids| {
        ids.as_array().filter(|ids| ids.len() == names.len()).ok_or(error)
    }).transpose()?;
    let names = names.iter().enumerate().map(|(index, name)| {
        let name = name.as_str().ok_or(error)?;
        let id = source_ids.and_then(|ids| ids.get(index)).filter(|id| !id.is_null())
            .map(|id| id.as_u64().and_then(|id| u32::try_from(id).ok()).ok_or(error)).transpose()?;
        if name.is_empty() && id.is_none() {
            return Err(error);
        }
        Ok(Arc::new(SourcePart { name: name.into(), id }))
    }).collect::<Result<Vec<_>, _>>()?;
    let view = parts["view"].as_u64().and_then(|index| usize::try_from(index).ok())
        .and_then(|index| source.views().nth(index)).ok_or(error)?;
    if view.buffer().index() != 0 || view.stride().is_some() || count.checked_mul(4) != Some(view.length()) {
        return Err(error.into());
    }
    let end = view.offset().checked_add(view.length()).ok_or(error)?;
    let data = bin.get(view.offset()..end).ok_or(error)?;
    let parts = data.chunks_exact(4).map(|entry| {
        let id = u32::from_le_bytes(entry.try_into().unwrap()) as usize;
        if id == 0 { Ok(None) } else { names.get(id - 1).cloned().map(Some).ok_or(error) }
    }).collect::<Result<Vec<_>, _>>()?;
    Ok(Some(parts))
}

fn write_source_parts(
    root: &mut Value, bin: &mut Vec<u8>, primitive: &mut Value, parts: &[Arc<SourcePart>], ids: &[u32],
) -> Result<(), String> {
    if parts.is_empty() {
        if let Some(extras) = primitive.get_mut("extras").and_then(Value::as_object_mut) {
            extras.remove(SOURCE_PARTS);
        }
        return Ok(());
    }
    if primitive["extras"].is_null() {
        primitive["extras"] = json!({});
    }
    let extras = primitive["extras"].as_object_mut().ok_or("Некорректные дополнительные данные GLB")?;
    align(bin, 0);
    let start = bin.len();
    for id in ids {
        bin.extend_from_slice(&id.to_le_bytes());
    }
    let views = root["bufferViews"].as_array_mut().unwrap();
    let names: Vec<_> = parts.iter().map(|part| part.as_str()).collect();
    let mut metadata = json!({"view": views.len(), "names": names});
    if parts.iter().any(|part| part.id.is_some()) {
        metadata["source_ids"] = json!(parts.iter().map(|part| part.id).collect::<Vec<_>>());
    }
    extras.insert(SOURCE_PARTS.into(), metadata);
    views.push(json!({"buffer": 0, "byteOffset": start, "byteLength": bin.len() - start}));
    Ok(())
}

pub(in crate::editor) fn read_id_colors(
    source: &gltf::Document,
    primitive: &gltf::Primitive,
    bin: &[u8],
    count: usize,
) -> Result<Option<Vec<Option<Vec3>>>, String> {
    let Some(raw) = primitive.extras().as_ref() else { return Ok(None) };
    let extras: Value = serde_json::from_str(raw.get()).map_err(|error| error.to_string())?;
    let Some(index) = extras.get(ID_COLORS) else { return Ok(None) };
    let error = "Повреждены цвета карты ID в GLB";
    let view = index.as_u64().and_then(|index| usize::try_from(index).ok())
        .and_then(|index| source.views().nth(index)).ok_or(error)?;
    if view.buffer().index() != 0 || view.stride().is_some()
        || count.checked_mul(16) != Some(view.length())
    {
        return Err(error.into());
    }
    let end = view.offset().checked_add(view.length()).ok_or(error)?;
    let colors = bin.get(view.offset()..end).ok_or(error)?.chunks_exact(16).map(|entry| {
        let component = |i| f32::from_le_bytes(entry[i..i + 4].try_into().unwrap());
        match component(12) {
            0. => Ok(None),
            1. => {
                let rgb = Vec3::new(component(0), component(4), component(8));
                rgb.is_finite().then_some(Some(rgb)).ok_or(error)
            }
            _ => Err(error),
        }
    }).collect::<Result<Vec<_>, _>>()?;
    Ok(Some(colors))
}

fn write_id_colors(root: &mut Value, bin: &mut Vec<u8>, primitive: &mut Value, colors: &[Option<Vec3>]) -> Result<(), String> {
    if colors.iter().all(Option::is_none) {
        if let Some(extras) = primitive.get_mut("extras").and_then(Value::as_object_mut) {
            extras.remove(ID_COLORS);
        }
        return Ok(());
    }
    if primitive["extras"].is_null() {
        primitive["extras"] = json!({});
    }
    let extras = primitive["extras"].as_object_mut().ok_or("Некорректные дополнительные данные GLB")?;
    align(bin, 0);
    let start = bin.len();
    for color in colors {
        let rgba = color.map_or([0.; 4], |rgb| rgb.extend(1.).to_array());
        for value in rgba {
            bin.extend_from_slice(&value.to_le_bytes());
        }
    }
    let views = root["bufferViews"].as_array_mut().unwrap();
    extras.insert(ID_COLORS.into(), json!(views.len()));
    views.push(json!({"buffer":0,"byteOffset":start,"byteLength":bin.len() - start}));
    Ok(())
}

#[derive(Clone)]
pub(in crate::editor) struct Glb {
    pub path: PathBuf,
    pub json: Value,
    bin: Arc<Vec<u8>>,
    extra: Arc<Vec<(u32, Vec<u8>)>>,
    expected: Arc<Vec<u8>>,
    edit_revision: bevy_scene_format::Revision,
    runtime_meshes: Option<Arc<Vec<Option<usize>>>>,
}
fn word(bytes: &[u8], offset: usize) -> Result<u32, String> {
    bytes
        .get(offset..offset + 4)
        .and_then(|v| v.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or("Повреждённый GLB: неполный заголовок".into())
}
impl Glb {
    pub fn new_asset(objects: &[Object]) -> Result<Vec<u8>, String> {
        Self::new_asset_with_pngs(objects, &[])
    }

    pub(in crate::editor) fn new_asset_with_pngs(objects: &[Object], pngs: &[Vec<u8>]) -> Result<Vec<u8>, String> {
        Self::new_asset_configured(objects, pngs, |_| Ok(()), None)
    }

    pub(in crate::editor) fn new_asset_configured(
        objects: &[Object],
        pngs: &[Vec<u8>],
        configure: impl FnOnce(&mut Value) -> Result<(), String>,
        cage: Option<&crate::editor::model_cage_data::Edits>,
    ) -> Result<Vec<u8>, String> {
        let mut source = Self {
            path: PathBuf::new(),
            json: json!({
                "asset": {"version": "2.0", "generator": "Bevy Editor"},
                "scene": 0,
                "scenes": [{"nodes": []}],
                "nodes": [],
                "meshes": [],
                "materials": [{
                    "name": "Материал", "doubleSided": true,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [0.72, 0.74, 0.78, 1.0],
                        "metallicFactor": 0.0, "roughnessFactor": 0.75
                    }
                }],
                "buffers": [{"byteLength": 0}]
            }),
            bin: Arc::default(),
            extra: Arc::default(),
            expected: Arc::default(),
            edit_revision: bevy_scene_format::Revision::Missing,
            runtime_meshes: None,
        };
        if !pngs.is_empty() {
            let bin = Arc::make_mut(&mut source.bin);
            source.json["bufferViews"] = json!([]);
            let mut images = Vec::with_capacity(pngs.len());
            for png in pngs {
                align(bin, 0);
                let start = bin.len();
                bin.extend_from_slice(png);
                let view = source.json["bufferViews"].as_array_mut().unwrap();
                images.push(json!({"bufferView":view.len(), "mimeType":"image/png"}));
                view.push(json!({"buffer":0, "byteOffset":start, "byteLength":png.len()}));
            }
            source.json["textures"] = json!((0..images.len()).map(|i| json!({"source":i})).collect::<Vec<_>>());
            source.json["images"] = json!(images);
        }
        configure(&mut source.json)?;
        source.encode_with_cage(objects, &[], cage)
    }

    pub fn data(&self) -> &[u8] {
        &self.expected
    }
    pub fn paint_surface(&self, primitive: &Value) -> Result<Option<std::sync::Arc<crate::editor::model_paint_data::Surface>>, String> {
        paint_io::decode(&self.json, &self.bin, primitive)
    }

    pub(in crate::editor) fn bake_fixes(&self, primitive: &Value) -> Result<std::sync::Arc<crate::editor::model_paint_data::map_fixes::Fixes>, String> {
        paint_io::decode_fixes(&self.json, &self.bin, primitive).map(std::sync::Arc::new)
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("glb"))
        {
            return Err("Правка геометрии поддерживает файлы GLB 2.0".into());
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let mut source = Self::parse(path.to_owned(), bytes)?;
        let edit_path = path.with_extension("editdata");
        let bytes = match bevy_scene_format::read_limited(&edit_path, EDIT_DATA_LIMIT) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(source),
            Err(error) => return Err(format!("{}: {error}", edit_path.display())),
        };
        let data: EditData = serde_json::from_slice(&bytes)
            .map_err(|error| format!("{}: {error}", edit_path.display()))?;
        if data.version != 1 || data.game_digest != bevy_scene_format::content_digest(source.data()) {
            return Err(format!("{} не соответствует текущему GLB", edit_path.display()));
        }
        // Compaction remaps mesh slots in the game file while node indices stay stable.
        source.runtime_meshes = Some(Arc::new(source.json["nodes"].as_array().into_iter()
            .flatten()
            .map(|node| node["mesh"].as_u64().and_then(|index| usize::try_from(index).ok()))
            .collect()));
        source.bin = Arc::new(data.restore_buffer(&source.bin)?);
        source.json = data.document;
        source.edit_revision = bevy_scene_format::Revision::of(&bytes);
        Ok(source)
    }

    pub(in crate::editor) fn runtime_mesh_index(&self, node: usize, editable_mesh: usize) -> Option<usize> {
        match &self.runtime_meshes {
            Some(meshes) => meshes.get(node).copied().flatten(),
            None => Some(editable_mesh),
        }
    }

    pub(in crate::editor) fn needs_editdata(&self) -> bool {
        self.edit_revision == bevy_scene_format::Revision::Missing
    }

    pub(in crate::editor) fn editable_data(&self) -> Result<std::borrow::Cow<'_, [u8]>, String> {
        if self.needs_editdata() {
            return Ok(std::borrow::Cow::Borrowed(self.data()));
        }
        serialize_glb(&self.json, self.bin.as_ref().clone(), &self.extra)
            .map(std::borrow::Cow::Owned)
    }
    fn parse(path: PathBuf, bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > 512 * 1024 * 1024 {
            return Err("Для редактирования поддерживаются GLB до 512 МБ".into());
        }
        if word(&bytes, 0)? != 0x46546c67
            || word(&bytes, 4)? != 2
            || word(&bytes, 8)? as usize != bytes.len()
        {
            return Err("Ожидается корректный GLB версии 2".into());
        }
        let mut json = None;
        let mut bin = None;
        let mut extra = Vec::new();
        let mut at = 12;
        while at < bytes.len() {
            let length = word(&bytes, at)? as usize;
            let kind = word(&bytes, at + 4)?;
            let end = at
                .checked_add(8)
                .and_then(|n| n.checked_add(length))
                .ok_or("Слишком большой GLB-блок")?;
            let data = bytes
                .get(at + 8..end)
                .ok_or("Повреждённая длина GLB-блока")?;
            match kind {
                0x4e4f534a => {
                    if json.is_some() {
                        return Err("Повторный JSON-блок".into());
                    }
                    json = Some(serde_json::from_slice(data).map_err(|e| e.to_string())?);
                }
                0x004e4942 => {
                    if bin.is_some() {
                        return Err("Повторный BIN-блок".into());
                    }
                    bin = Some(data.to_vec());
                }
                _ => extra.push((kind, data.to_vec())),
            }
            at = end;
        }
        let json: Value = json.ok_or("GLB не содержит JSON")?;
        if json["buffers"]
            .as_array()
            .and_then(|v| v.first())
            .is_some_and(|b| !b["uri"].is_null())
        {
            return Err("Буфер 0 должен находиться внутри GLB".into());
        }
        Ok(Self {
            path,
            json,
            bin: Arc::new(bin.unwrap_or_default()),
            extra: Arc::new(extra),
            expected: Arc::new(bytes),
            edit_revision: bevy_scene_format::Revision::Missing,
            runtime_meshes: None,
        })
    }
    #[cfg(test)]
    pub fn encode(&self, objects: &[Object], original: &[Object]) -> Result<Vec<u8>, String> {
        self.encode_with_cage(objects, original, None)
    }

    pub(in crate::editor) fn encode_with_cage(
        &self,
        objects: &[Object],
        original: &[Object],
        cage_edits: Option<&crate::editor::model_cage_data::Edits>,
    ) -> Result<Vec<u8>, String> {
        self.encode_model(objects, original, cage_edits, false)
    }

    #[cfg(test)]
    pub(in crate::editor) fn game_export_to(&self, folder: &Path) -> Result<Vec<u8>, String> {
        self.check_game_export_folder(folder)?;
        self.game_export_bytes()
    }

    #[cfg(test)]
    fn game_export_bytes(&self) -> Result<Vec<u8>, String> {
        self.serialize_game(self.json.clone(), &self.bin)
    }

    #[cfg(test)]
    pub(super) fn game_export_saved_to(&self, folder: &Path) -> Result<Vec<u8>, String> {
        // After a save, expected is the published GLB; json and bin still describe
        // the document's original geometry and material slots.
        let published = Self::parse(self.path.clone(), self.expected.as_ref().clone())?;
        published.game_export_to(folder)
    }

    #[cfg(test)]
    pub(super) fn encode_game(
        &self,
        objects: &[Object],
        original: &[Object],
        folder: &Path,
    ) -> Result<Vec<u8>, String> {
        self.check_game_export_folder(folder)?;
        self.encode_model(objects, original, None, true)
    }

    #[cfg(test)]
    fn check_game_export_folder(&self, folder: &Path) -> Result<(), String> {
        let external = ["buffers", "images"].into_iter().any(|key| {
            self.json[key].as_array().into_iter().flatten().any(|item| {
                item["uri"].as_str().is_some_and(|uri| {
                    !uri.as_bytes().get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"data:"))
                })
            })
        });
        if external {
            let source_folder = self.path.parent().ok_or("У исходной модели нет папки")?;
            let source_folder = source_folder.canonicalize().map_err(|error| error.to_string())?;
            if folder != source_folder {
                return Err("GLB с внешними ресурсами нужно экспортировать в папку исходной модели".into());
            }
        }
        Ok(())
    }

    fn serialize_game(&self, root: Value, bin: &[u8]) -> Result<Vec<u8>, String> {
        self.game_files(root, bin).map(|(game, _)| game)
    }

    fn game_files(
        &self,
        mut root: Value,
        bin: &[u8],
    ) -> Result<(Vec<u8>, Vec<game_export::BufferSpan>), String> {
        let (bin, spans) = if self.extra.is_empty() {
            game_export::compact_with_spans(&mut root, bin)?
        } else {
            // Opaque chunks can reference the original offsets and table indices.
            game_export::strip_editor_extras(&mut root);
            (bin.to_vec(), game_export::BufferSpan::whole(bin))
        };
        Ok((serialize_glb(&root, bin, &self.extra)?, spans))
    }

    fn encode_model(
        &self,
        objects: &[Object],
        original: &[Object],
        cage_edits: Option<&crate::editor::model_cage_data::Edits>,
        game: bool,
    ) -> Result<Vec<u8>, String> {
        let mut root = self.json.clone();
        let mut bin = self.bin.as_ref().clone();
        for name in ["nodes", "meshes", "bufferViews", "accessors"] {
            if root[name].is_null() {
                root[name] = json!([]);
            }
            if !root[name].is_array() {
                return Err(format!("Некорректная таблица {name}"));
            }
        }
        let node_count = root["nodes"].as_array().unwrap().len();
        let mut parents = vec![None; node_count];
        for (i, node) in self.json["nodes"].as_array().unwrap().iter().enumerate() {
            if let Some(children) = node["children"].as_array() {
                for child in children {
                    if let Some(child) = child
                        .as_u64()
                        .map(|v| v as usize)
                        .filter(|&n| n < node_count)
                    {
                        parents[child] = Some(i);
                    }
                }
            }
        }
        let desired: HashMap<_, _> = objects
            .iter()
            .filter_map(|o| o.source_node.map(|node| (node, o.transform.to_matrix())))
            .collect();
        fn world(
            index: usize,
            parents: &[Option<usize>],
            nodes: &Value,
            desired: &HashMap<usize, Mat4>,
            depth: usize,
        ) -> Result<Mat4, String> {
            if depth > 256 {
                return Err("Слишком глубокая иерархия GLB".into());
            }
            if let Some(m) = desired.get(&index) {
                return Ok(*m);
            }
            let local = node_matrix(&nodes[index])?;
            Ok(if let Some(parent) = parents[index] {
                world(parent, parents, nodes, desired, depth + 1)? * local
            } else {
                local
            })
        }
        for old in original {
            if let Some(node) = old.source_node {
                if !objects.iter().any(|o| o.source_node == Some(node)) {
                    if game && deformed_mesh(&root, node) {
                        return Err("Нельзя удалять анимированную сетку при игровом экспорте".into());
                    }
                    root["nodes"][node].as_object_mut().unwrap().remove("mesh");
                }
            }
        }
        for object in objects {
            let previous = object.source_node.and_then(|node| {
                original.iter().find(|old| old.source_node == Some(node))
            });
            let node = if let Some(node) = object.source_node {
                node
            } else {
                let node = root["nodes"].as_array().unwrap().len();
                root["nodes"].as_array_mut().unwrap().push(json!({}));
                if root["scenes"].as_array().is_none_or(|v| v.is_empty()) {
                    root["scenes"] = json!([{"nodes":[]}]);
                    root["scene"] = json!(0);
                }
                let scene = root["scene"].as_u64().unwrap_or(0) as usize;
                if root["scenes"][scene]["nodes"].is_null() {
                    root["scenes"][scene]["nodes"] = json!([]);
                }
                root["scenes"][scene]["nodes"]
                    .as_array_mut()
                    .ok_or("Некорректный список узлов сцены")?
                    .push(json!(node));
                node
            };
            let parent = object
                .source_node
                .and_then(|n| parents[n])
                .map(|p| world(p, &parents, &self.json["nodes"], &desired, 0))
                .transpose()?
                .unwrap_or(Mat4::IDENTITY);
            let local = parent.inverse() * object.transform.to_matrix();
            if !local.is_finite() {
                return Err("Невозможно сохранить вырожденную матрицу родителя".into());
            }
            let transform = Transform::from_matrix(local);
            let uses_trs = matrix_difference(transform.to_matrix(), local) < 0.0001;
            let update_transform = !game || object.source_node.is_none()
                || matrix_difference(local, node_matrix(&self.json["nodes"][node])?) >= 0.0001;
            if update_transform && !uses_trs && targets_node(&root, node) {
                return Err("Преобразование анимированного узла нельзя сохранить без потери анимации".into());
            }
            // Skin weights are carried by the geometry, so only a skin without them is at risk.
            let skin_lost = !root["nodes"][node]["skin"].is_null()
                && object.geometry.vertex_skins().is_none()
                && !object.geometry.faces.is_empty();
            let protected = game && (morphed_mesh(&root, node) || skin_lost);
            let node_value = &mut root["nodes"][node];
            let map = node_value.as_object_mut().ok_or("Некорректный узел GLB")?;
            if let Some(edits) = cage_edits {
                crate::editor::model_cage_data::write(map, object, edits.get(&object.id))?;
            }
            if !game || previous.is_none_or(|old| old.name != object.name) {
                map.insert("name".into(), json!(object.name));
            }
            if update_transform {
                map.remove("matrix");
                map.remove("translation");
                map.remove("rotation");
                map.remove("scale");
                if uses_trs {
                    map.insert("translation".into(), json!(transform.translation.to_array()));
                    map.insert("rotation".into(), json!(transform.rotation.to_array()));
                    map.insert("scale".into(), json!(transform.scale.to_array()));
                } else {
                    map.insert("matrix".into(), json!(local.to_cols_array()));
                }
            }
            if object.geometry.faces.is_empty() && object.geometry.loose_edges.is_empty() {
                if protected {
                    return Err("Нельзя заменить деформируемую сетку пустой геометрией".into());
                }
                map.remove("mesh");
                continue;
            }
            if previous.is_some_and(|old| old.geometry == object.geometry && old.materials == object.materials) {
                continue;
            }
            if game && let Some(old) = previous.filter(|old| old.geometry == object.geometry) {
                let source_mesh = self.json["nodes"][node]["mesh"].as_u64()
                    .and_then(|index| self.json["meshes"].get(index as usize));
                if let Some(mesh) = source_mesh
                    && let Some(updated) = game_materials(&mut root, &mut bin, mesh, object, old)?
                {
                    set_mesh(&mut root, node, updated);
                    continue;
                }
            }
            if protected {
                return Err("Правки этой сетки несовместимы с сохранением скелета или морф-целей".into());
            }
            if skin_lost && let Some(map) = root["nodes"][node].as_object_mut() {
                map.remove("skin");
            }
            let mut primitives = Vec::new();
            let mut topology = Vec::new();
            for (slot, mut buffers) in object.geometry.buffers() {
                if buffers.indices.is_empty() {
                    continue;
                }
                buffers.localize_uv(object.uv_offset(slot));
                let position =
                    append_vec::<3>(&mut root, &mut bin, &buffers.positions, "VEC3", true);
                let normal = append_vec::<3>(&mut root, &mut bin, &buffers.normals, "VEC3", false);
                let uv = append_vec::<2>(&mut root, &mut bin, &buffers.uv, "VEC2", false);
                let uv1 = append_vec::<2>(&mut root, &mut bin, &buffers.uv1, "VEC2", false);
                let colors = append_vec::<4>(&mut root, &mut bin, &buffers.colors, "VEC4", false);
                align(&mut bin, 0);
                let start = bin.len();
                for index in &buffers.indices {
                    bin.extend_from_slice(&index.to_le_bytes());
                }
                let view = append_view(&mut root, start, bin.len() - start, 34963);
                let indices = append_accessor(
                    &mut root,
                    json!({"bufferView":view,"componentType":5125,"count":buffers.indices.len(),"type":"SCALAR"}),
                );
                let mut primitive = object
                    .materials
                    .get(slot)
                    .map_or_else(|| json!({}), |slot| slot.source.clone());
                write_material(&mut root, &mut bin, &mut primitive, object, slot, game)?;
                if !game {
                    if let Some(material) = object.materials.get(slot) {
                        paint_io::encode_fixes(&mut root, &mut bin, &mut primitive, &material.bake_fixes)?;
                    }
                    write_id_colors(&mut root, &mut bin, &mut primitive, &buffers.id_colors)?;
                    write_source_parts(&mut root, &mut bin, &mut primitive, &buffers.source_parts, &buffers.source_part_ids)?;
                }
                let map = primitive
                    .as_object_mut()
                    .ok_or("Некорректный примитив GLB")?;
                map.remove("targets");
                if let Some(extensions) = map.get_mut("extensions").and_then(Value::as_object_mut) {
                    extensions.remove("KHR_draco_mesh_compression");
                }
                map.insert("attributes".into(),json!({"POSITION":position,"NORMAL":normal,"TEXCOORD_0":uv,"TEXCOORD_1":uv1,"COLOR_0":colors}));
                if !buffers.skins.is_empty() && !root["nodes"][node]["skin"].is_null() {
                    let (joints, weights) = append_skin(&mut root, &mut bin, &buffers.skins);
                    map.get_mut("attributes").unwrap()["JOINTS_0"] = json!(joints);
                    map.get_mut("attributes").unwrap()["WEIGHTS_0"] = json!(weights);
                }
                map.insert("indices".into(), json!(indices));
                map.insert("mode".into(), json!(4));
                primitives.push(primitive);
                if !game {
                    topology.push(buffers.polygons);
                }
            }
            if !object.geometry.loose_edges.is_empty() {
                let lines = object.geometry.line_positions();
                let position = append_vec::<3>(&mut root, &mut bin, &lines, "VEC3", true);
                primitives.push(json!({"attributes":{"POSITION":position},"mode":1}));
                if !game {
                    topology.push(Vec::new());
                }
            }
            if primitives.is_empty() {
                root["nodes"][node].as_object_mut().unwrap().remove("mesh");
                continue;
            }
            let mut mesh_value = json!({"name": object.name, "primitives": primitives});
            if !game {
                let mut saved_topology = json!({"version":1,"primitives":topology});
                if !object.geometry.uv_seams.is_empty() {
                    saved_topology["uv_seams"] = json!(object.geometry.uv_seam_positions());
                }
                mesh_value["extras"] = json!({"bevy_editor_topology": saved_topology});
            }
            set_mesh(&mut root, node, mesh_value);
        }
        if root["buffers"].as_array().is_none_or(|v| v.is_empty()) {
            root["buffers"] = json!([{}]);
        }
        root["buffers"][0]["byteLength"] = json!(bin.len());
        if game {
            self.serialize_game(root, &bin)
        } else {
            serialize_glb(&root, bin, &self.extra)
        }
    }
    #[cfg(test)]
    pub fn save(&mut self, objects: &[Object], original: &[Object]) -> Result<(), String> {
        self.save_with_cage(objects, original, None)
    }

    pub fn save_with_cage(
        &mut self,
        objects: &[Object],
        original: &[Object],
        cage_edits: Option<&crate::editor::model_cage_data::Edits>,
    ) -> Result<(), String> {
        use bevy_scene_format::{Revision, atomic_write};

        let expected = Revision::of(self.data());
        if Revision::read(&self.path).map_err(|error| error.to_string())? != expected {
            return Err("GLB изменён другой программой. Сохранение отменено; ваши правки остались в памяти.".into());
        }
        let (game, edit_data) = self.save_files(objects, original, cage_edits)?;
        let edit_path = self.path.with_extension("editdata");
        let previous = match bevy_scene_format::read_limited(&edit_path, EDIT_DATA_LIMIT) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        let edit_revision = atomic_write(&edit_path, &edit_data, self.edit_revision)
            .map_err(|error| format!("Не удалось записать .editdata: {error}"))?;
        if let Err(error) = atomic_write(&self.path, &game, expected)
            && !Revision::read(&self.path).is_ok_and(|revision| revision == Revision::of(&game))
        {
            let restored = match previous {
                Some(bytes) => atomic_write(&edit_path, &bytes, edit_revision).map(|_| ()),
                None => fs::remove_file(&edit_path),
            };
            return match restored {
                Ok(()) => Err(error.to_string()),
                Err(rollback) => Err(format!("{error} · Не удалось восстановить .editdata: {rollback}")),
            };
        }
        self.expected = Arc::new(game);
        self.edit_revision = edit_revision;
        Ok(())
    }

    pub(in crate::editor) fn save_files(
        &self,
        objects: &[Object],
        original: &[Object],
        cage_edits: Option<&crate::editor::model_cage_data::Edits>,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        let editable = self.encode_with_cage(objects, original, cage_edits)?;
        Self::split_editable(&self.path, editable)
    }

    pub(in crate::editor) fn split_editable(path: &Path, editable: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>), String> {
        let source = Self::parse(path.to_owned(), editable)?;
        let (game, shared) = source.game_files(source.json.clone(), &source.bin)?;
        // Store only bytes removed from the game file, such as paint layers.
        let mut editor_buffer = Vec::new();
        let mut offset = 0;
        for span in &shared {
            editor_buffer.extend_from_slice(&source.bin[offset..span.editable_offset]);
            offset = span.editable_offset + span.len;
        }
        editor_buffer.extend_from_slice(&source.bin[offset..]);
        let edit_data = serde_json::to_vec(&EditData {
            version: 1,
            game_digest: bevy_scene_format::content_digest(&game),
            document: source.json,
            editor_buffer: STANDARD.encode(editor_buffer),
            shared,
        }).map_err(|error| error.to_string())?;
        if edit_data.len() > EDIT_DATA_LIMIT {
            return Err("Данные редактирования превышают 512 МБ".into());
        }
        Ok((game, edit_data))
    }

    pub(in crate::editor) fn publish_new(destination: &Path, game: &[u8], edit_data: &[u8]) -> io::Result<()> {
        let edit_path = destination.with_extension("editdata");
        Self::publish(&edit_path, edit_data)?;
        if let Err(error) = Self::publish(destination, game) {
            if let Err(rollback) = fs::remove_file(edit_path) {
                return Err(io::Error::other(format!("{error} · Не удалось удалить .editdata: {rollback}")));
            }
            return Err(error);
        }
        Ok(())
    }

    fn publish(destination: &Path, bytes: &[u8]) -> io::Result<()> {
        let staged = destination.with_file_name(format!(
            ".bevy-editor-model-{}.tmp",
            bevy::asset::uuid::Uuid::new_v4()
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)?;
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| crate::editor::file_moves::move_no_replace(&staged, destination));
        if result.is_err() {
            let _ = fs::remove_file(staged);
        }
        result
    }
}

fn set_mesh(root: &mut Value, node: usize, mesh: Value) {
    let meshes = root["meshes"].as_array_mut().unwrap();
    let index = meshes.len();
    meshes.push(mesh);
    root["nodes"][node]["mesh"] = json!(index);
}

fn matrix_difference(left: Mat4, right: Mat4) -> f32 {
    left.to_cols_array().into_iter().zip(right.to_cols_array())
        .map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

fn targets_node(root: &Value, node: usize) -> bool {
    root["animations"].as_array().into_iter().flatten()
        .flat_map(|animation| animation["channels"].as_array().into_iter().flatten())
        .any(|channel| channel["target"]["node"].as_u64() == Some(node as u64))
}

fn morphed_mesh(root: &Value, node: usize) -> bool {
    root["nodes"][node]["mesh"].as_u64().is_some_and(|mesh| {
        root["meshes"][mesh as usize]["primitives"].as_array().into_iter().flatten()
            .any(|primitive| !primitive["targets"].is_null())
    })
}

/// Writes `JOINTS_0` (unsigned short) and `WEIGHTS_0` accessors for one primitive.
fn append_skin(
    root: &mut Value,
    bin: &mut Vec<u8>,
    skins: &[crate::editor::model_mesh::SkinWeights],
) -> (usize, usize) {
    align(bin, 0);
    let start = bin.len();
    for skin in skins {
        for joint in skin.joints {
            bin.extend_from_slice(&joint.to_le_bytes());
        }
    }
    let view = append_view(root, start, bin.len() - start, 34962);
    let joints = append_accessor(
        root,
        json!({"bufferView":view,"componentType":5123,"count":skins.len(),"type":"VEC4"}),
    );
    let weights: Vec<[f32; 4]> = skins.iter().map(|skin| skin.weights).collect();
    let weights = append_vec::<4>(root, bin, &weights, "VEC4", false);
    (joints, weights)
}

fn deformed_mesh(root: &Value, node: usize) -> bool {
    let node = &root["nodes"][node];
    !node["skin"].is_null()
        || node["mesh"].as_u64().is_some_and(|mesh| {
            root["meshes"][mesh as usize]["primitives"].as_array().into_iter().flatten()
                .any(|primitive| !primitive["targets"].is_null())
        })
}

fn game_materials(
    root: &mut Value,
    bin: &mut Vec<u8>,
    mesh: &Value,
    object: &Object,
    old: &Object,
) -> Result<Option<Value>, String> {
    let Some(primitives) = mesh["primitives"].as_array() else { return Ok(None) };
    if primitives.len() != object.materials.len() || primitives.len() != old.materials.len()
        || primitives.iter().zip(&object.materials).any(|(primitive, material)| {
            // Newly detected UDIM layouts must normalize UVs while rebuilding.
            primitive["extras"]["bevy_editor_udim"] != material.source["extras"]["bevy_editor_udim"]
        })
    {
        return Ok(None);
    }
    let mut mesh = mesh.clone();
    for (slot, primitive) in mesh["primitives"].as_array_mut().unwrap().iter_mut().enumerate() {
        let material = &object.materials[slot];
        if material == &old.materials[slot] {
            continue;
        }
        if let Some(value) = material.source.get("material") {
            primitive["material"] = value.clone();
        } else if let Some(properties) = primitive.as_object_mut() {
            properties.remove("material");
        }
        write_material(root, bin, primitive, object, slot, true)?;
    }
    Ok(Some(mesh))
}

fn write_material(
    root: &mut Value,
    bin: &mut Vec<u8>,
    primitive: &mut Value,
    object: &Object,
    slot: usize,
    game: bool,
) -> Result<(), String> {
    let Some(material) = object.materials.get(slot) else { return Ok(()) };
    if let Some(definition) = material.authored.as_deref() {
        if root["materials"].is_null() {
            root["materials"] = json!([]);
        }
        let materials = root["materials"].as_array_mut().ok_or("Некорректная таблица материалов GLB")?;
        let index = materials.iter().position(|material| material == definition).unwrap_or_else(|| {
            materials.push(definition.clone());
            materials.len() - 1
        });
        primitive["material"] = json!(index);
    }
    if let Some(surface) = material.paint.as_deref() {
        let mut surface = surface.clone();
        let offset = object.uv_offset(slot);
        surface.bind_texture_fills(&object.geometry, slot, offset, object.transform);
        surface.bind_generators(&object.geometry, slot, offset, object.transform);
        if game {
            paint_io::encode_material(root, bin, primitive, &surface)?;
        } else {
            paint_io::encode(root, bin, primitive, &surface)?;
        }
    }
    Ok(())
}

pub(in crate::editor) fn serialize_glb(root: &Value, mut bin: Vec<u8>, extra: &[(u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut json = serde_json::to_vec(root).map_err(|error| error.to_string())?;
    align(&mut json, b' ');
    align(&mut bin, 0);
    let bin_length = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let length = 12 + 8 + json.len() + bin_length
        + extra.iter().map(|(_, bytes)| 8 + bytes.len()).sum::<usize>();
    if length > u32::MAX as usize {
        return Err("GLB превышает 4 ГБ".into());
    }
    let mut output = Vec::with_capacity(length);
    for word in [0x46546c67, 2, length as u32] {
        output.extend_from_slice(&word.to_le_bytes());
    }
    chunk(&mut output, 0x4e4f534a, &json);
    if !bin.is_empty() {
        chunk(&mut output, 0x004e4942, &bin);
    }
    for (kind, bytes) in extra {
        chunk(&mut output, *kind, bytes);
    }
    Ok(output)
}
pub(in crate::editor) fn node_matrix(value: &Value) -> Result<Mat4, String> {
    fn array<const N: usize>(v: &Value, default: [f32; N]) -> Result<[f32; N], String> {
        if v.is_null() {
            return Ok(default);
        }
        let values = v
            .as_array()
            .filter(|v| v.len() == N)
            .ok_or("Некорректная матрица или TRS GLB")?;
        let mut result = default;
        for (i, v) in values.iter().enumerate() {
            result[i] = v.as_f64().ok_or("Недопустимое значение TRS")? as f32;
        }
        Ok(result)
    }
    if !value["matrix"].is_null() {
        return Ok(Mat4::from_cols_array(&array(
            &value["matrix"],
            Mat4::IDENTITY.to_cols_array(),
        )?));
    }
    let p = Vec3::from_array(array(&value["translation"], [0.0; 3])?);
    let q = Quat::from_array(array(&value["rotation"], [0.0, 0.0, 0.0, 1.0])?);
    let s = Vec3::from_array(array(&value["scale"], [1.0; 3])?);
    Ok(Mat4::from_scale_rotation_translation(s, q, p))
}
fn align(bytes: &mut Vec<u8>, padding: u8) {
    while bytes.len() % 4 != 0 {
        bytes.push(padding);
    }
}
fn chunk(out: &mut Vec<u8>, kind: u32, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(bytes);
}
fn append_view(root: &mut Value, offset: usize, length: usize, target: u32) -> usize {
    let views = root["bufferViews"].as_array_mut().unwrap();
    let index = views.len();
    views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":length,"target":target}));
    index
}
fn append_accessor(root: &mut Value, value: Value) -> usize {
    let accessors = root["accessors"].as_array_mut().unwrap();
    let index = accessors.len();
    accessors.push(value);
    index
}
fn append_vec<const N: usize>(
    root: &mut Value,
    bin: &mut Vec<u8>,
    values: &[[f32; N]],
    kind: &str,
    bounds: bool,
) -> usize {
    align(bin, 0);
    let start = bin.len();
    for value in values {
        for v in value {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let view = append_view(root, start, bin.len() - start, 34962);
    let mut value =
        json!({"bufferView":view,"componentType":5126,"count":values.len(),"type":kind});
    if bounds {
        let mut min = [f32::INFINITY; N];
        let mut max = [f32::NEG_INFINITY; N];
        for p in values {
            for i in 0..N {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        value["min"] = json!(min.to_vec());
        value["max"] = json!(max.to_vec());
    }
    append_accessor(root, value)
}

#[cfg(test)]
#[path = "model_glb_tests.rs"]
mod tests;
#[cfg(test)]
pub(in crate::editor) use tests::import_geometry;
