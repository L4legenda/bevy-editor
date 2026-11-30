//! Armature (skeleton) authoring for model documents, modelled on Blender's
//! armature Edit Mode. Bones are head → tail segments in model space; a
//! connected bone shares its head with the parent's tail. Selection works on
//! joints (heads and tails), so selecting a whole bone selects both ends and
//! the ordinary G/R/S gestures move exactly the selected joints.
//!
//! The skeleton is stored in the GLB `extras` next to the other editor data.
//! When a file has no editor skeleton but carries a glTF skin, its joints are
//! imported as bones so an existing rig can be adjusted.
use crate::editor::image_reference::rig::{Side, joint_label, joint_part, joint_side, mirror_name};
use bevy::prelude::*;
use std::collections::{BTreeSet, HashMap};

pub(in crate::editor) const EXTRA: &str = "bevy_editor_armature";
const MAX_BONES: usize = 1024;
const MAX_NAME: usize = 64;
/// Bones shorter than this cannot be confirmed (Blender removes them too).
pub(in crate::editor) const MIN_LENGTH: f32 = 1.0e-5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::editor) enum Display {
    #[default]
    Octahedral,
    Stick,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) struct Bone {
    pub name: String,
    pub head: Vec3,
    pub tail: Vec3,
    pub parent: Option<usize>,
    pub connected: bool,
}

impl Bone {
    pub fn length(&self) -> f32 {
        self.head.distance(self.tail)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::editor) struct Armature {
    pub bones: Vec<Bone>,
    pub display: Display,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::editor) enum End {
    Head,
    Tail,
}

/// One joint of a bone. Always stored canonically: the head of a connected
/// bone is its parent's tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::editor) struct Point {
    pub bone: usize,
    pub end: End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum Pick {
    Point(Point),
    Body(usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::editor) struct Selection {
    pub points: BTreeSet<Point>,
    pub active: Option<usize>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

fn reflect(v: Vec3) -> Vec3 {
    Vec3::new(-v.x, v.y, v.z)
}

fn strip_number(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((base, digits))
            if !base.is_empty() && digits.len() == 3 && digits.chars().all(|c| c.is_ascii_digit()) =>
        {
            base
        }
        _ => name,
    }
}

fn strip_side(name: &str) -> &str {
    for suffix in [".L", ".R", "_L", "_R", ".l", ".r", "_l", "_r"] {
        if let Some(base) = name.strip_suffix(suffix).filter(|base| !base.is_empty()) {
            return base;
        }
    }
    name
}

impl Armature {
    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn canonical(&self, point: Point) -> Point {
        let bone = &self.bones[point.bone];
        match (point.end, bone.parent) {
            (End::Head, Some(parent)) if bone.connected => Point { bone: parent, end: End::Tail },
            _ => point,
        }
    }

    pub fn position(&self, point: Point) -> Vec3 {
        let bone = &self.bones[point.bone];
        match point.end {
            End::Head => bone.head,
            End::Tail => bone.tail,
        }
    }

    fn set_position(&mut self, point: Point, value: Vec3) {
        let bone = &mut self.bones[point.bone];
        match point.end {
            End::Head => bone.head = value,
            End::Tail => bone.tail = value,
        }
    }

    /// Every distinct joint once, in canonical form.
    pub fn points(&self) -> Vec<Point> {
        let mut points = Vec::with_capacity(self.bones.len() * 2);
        for (bone, data) in self.bones.iter().enumerate() {
            if !(data.connected && data.parent.is_some()) {
                points.push(Point { bone, end: End::Head });
            }
            points.push(Point { bone, end: End::Tail });
        }
        points
    }

    pub fn ends(&self, bone: usize) -> [Point; 2] {
        [
            self.canonical(Point { bone, end: End::Head }),
            Point { bone, end: End::Tail },
        ]
    }

    pub fn bone_selected(&self, selection: &Selection, bone: usize) -> bool {
        self.ends(bone).iter().all(|point| selection.points.contains(point))
    }

    pub fn selected_bones(&self, selection: &Selection) -> Vec<usize> {
        (0..self.bones.len()).filter(|&bone| self.bone_selected(selection, bone)).collect()
    }

    pub fn select(&self, selection: &mut Selection, pick: Option<Pick>, extend: bool) {
        let points = match pick {
            Some(Pick::Point(point)) => vec![self.canonical(point)],
            Some(Pick::Body(bone)) => self.ends(bone).to_vec(),
            None => Vec::new(),
        };
        let bone = match pick {
            Some(Pick::Point(point)) => Some(point.bone),
            Some(Pick::Body(bone)) => Some(bone),
            None => None,
        };
        if extend {
            if !points.is_empty() && points.iter().all(|p| selection.points.contains(p))
                && selection.active == bone
            {
                for point in &points {
                    selection.points.remove(point);
                }
                selection.active = None;
                return;
            }
        } else {
            selection.points.clear();
        }
        selection.points.extend(points);
        if bone.is_some() {
            selection.active = bone;
        } else if !extend {
            selection.active = None;
        }
    }

    pub fn select_all(&self, selection: &mut Selection) {
        selection.points = self.points().into_iter().collect();
        if selection.active.is_none() {
            selection.active = (!self.bones.is_empty()).then_some(0);
        }
    }

    pub fn invert(&self, selection: &mut Selection) {
        selection.points = self
            .points()
            .into_iter()
            .filter(|point| !selection.points.contains(point))
            .collect();
        if selection.active.is_some_and(|bone| !self.bone_selected(selection, bone)) {
            selection.active = None;
        }
    }

    pub fn selected_positions<'a>(&'a self, selection: &'a Selection) -> impl Iterator<Item = Vec3> + 'a {
        selection
            .points
            .iter()
            .filter(|point| point.bone < self.bones.len())
            .map(|&point| self.position(point))
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }

    pub fn mirror_index(&self, bone: usize) -> Option<usize> {
        let name = mirror_name(&self.bones[bone].name)?;
        self.find(&name).filter(|&other| other != bone)
    }

    pub fn unique_name(&self, wanted: &str, ignore: Option<usize>) -> String {
        let taken = |name: &str| {
            self.bones
                .iter()
                .enumerate()
                .any(|(index, bone)| Some(index) != ignore && bone.name == name)
        };
        if !taken(wanted) {
            return wanted.to_string();
        }
        let base = strip_number(wanted);
        (1..)
            .map(|n| format!("{base}.{n:03}"))
            .find(|name| !taken(name))
            .unwrap()
    }

    /// Keeps connected heads glued to their parents' tails.
    pub fn sync_connected(&mut self) {
        for index in 0..self.bones.len() {
            if let Some(parent) = self.bones[index].parent.filter(|_| self.bones[index].connected) {
                self.bones[index].head = self.bones[parent].tail;
            }
        }
    }

    pub fn is_descendant(&self, bone: usize, ancestor: usize) -> bool {
        let mut current = self.bones[bone].parent;
        let mut steps = 0;
        while let Some(parent) = current {
            if parent == ancestor {
                return true;
            }
            steps += 1;
            if steps > self.bones.len() {
                return false;
            }
            current = self.bones[parent].parent;
        }
        false
    }

    /// The base armature with every selected joint moved by `matrix`. With X
    /// mirroring, the joints of the bones named for the other side follow.
    pub fn transformed(&self, selection: &Selection, matrix: Mat4, mirror: bool) -> Self {
        let mut result = self.clone();
        let moved: Vec<Point> = selection
            .points
            .iter()
            .copied()
            .filter(|point| point.bone < self.bones.len())
            .collect();
        for &point in &moved {
            result.set_position(point, matrix.transform_point3(self.position(point)));
        }
        if mirror {
            for &point in &moved {
                if let Some(other) = self.mirror_index(point.bone) {
                    let target = self.canonical(Point { bone: other, end: point.end });
                    if !selection.points.contains(&target) {
                        let value = reflect(result.position(point));
                        result.set_position(target, value);
                    }
                }
            }
        }
        result.sync_connected();
        result
    }

    /// Sets one joint exactly (inspector input), mirroring when asked.
    pub fn set_point(&mut self, point: Point, value: Vec3, mirror: bool) {
        let point = self.canonical(point);
        self.set_position(point, value);
        if mirror && let Some(other) = self.mirror_index(point.bone) {
            let target = self.canonical(Point { bone: other, end: point.end });
            self.set_position(target, reflect(value));
        }
        self.sync_connected();
    }

    pub fn add_bone(&mut self, selection: &mut Selection, name: &str, head: Vec3, tail: Vec3) -> Result<usize, String> {
        if self.bones.len() >= MAX_BONES {
            return Err(format!("В скелете не больше {MAX_BONES} костей"));
        }
        let name = self.unique_name(name, None);
        self.bones.push(Bone { name, head, tail, parent: None, connected: false });
        let bone = self.bones.len() - 1;
        selection.points = self.ends(bone).into_iter().collect();
        selection.active = Some(bone);
        Ok(bone)
    }

    /// Blender's E: a new connected child grows from every selected tail; a
    /// selected free head grows a sibling. Only the new tails stay selected so
    /// the following move gesture shapes the new bones.
    pub fn extrude(&mut self, selection: &mut Selection, mirror: bool) -> Result<Vec<usize>, String> {
        let mut sources: Vec<Point> = selection
            .points
            .iter()
            .copied()
            .filter(|point| point.bone < self.bones.len())
            .collect();
        if sources.is_empty() {
            return Err("Выделите конец кости для выдавливания".into());
        }
        if mirror {
            let extra: Vec<Point> = sources
                .iter()
                .filter_map(|point| {
                    let other = self.mirror_index(point.bone)?;
                    let target = self.canonical(Point { bone: other, end: point.end });
                    (!selection.points.contains(&target)).then_some(target)
                })
                .collect();
            sources.extend(extra);
            sources.sort();
            sources.dedup();
        }
        if self.bones.len() + sources.len() > MAX_BONES {
            return Err(format!("В скелете не больше {MAX_BONES} костей"));
        }
        let mut created = Vec::new();
        for source in sources {
            let from = &self.bones[source.bone];
            let (parent, connected, at) = match source.end {
                End::Tail => (Some(source.bone), true, from.tail),
                End::Head => (from.parent, false, from.head),
            };
            let name = self.unique_name(&from.name.clone(), None);
            self.bones.push(Bone { name, head: at, tail: at, parent, connected });
            created.push(self.bones.len() - 1);
        }
        selection.points = created
            .iter()
            .map(|&bone| Point { bone, end: End::Tail })
            .collect();
        selection.active = created.last().copied();
        Ok(created)
    }

    pub fn delete(&mut self, selection: &mut Selection, mirror: bool) -> Result<usize, String> {
        let mut doomed: BTreeSet<usize> = self.selected_bones(selection).into_iter().collect();
        if doomed.is_empty() {
            return Err("Выделите кости для удаления".into());
        }
        if mirror {
            let extra: Vec<usize> = doomed.iter().filter_map(|&bone| self.mirror_index(bone)).collect();
            doomed.extend(extra);
        }
        let mut remap = vec![None; self.bones.len()];
        let mut next = 0;
        for (index, slot) in remap.iter_mut().enumerate() {
            if !doomed.contains(&index) {
                *slot = Some(next);
                next += 1;
            }
        }
        let bones = std::mem::take(&mut self.bones);
        let original = Armature { bones: bones.clone(), display: self.display };
        for (index, mut bone) in bones.into_iter().enumerate() {
            if doomed.contains(&index) {
                continue;
            }
            let parent = {
                let mut current = bone.parent;
                while let Some(p) = current.filter(|p| doomed.contains(p)) {
                    current = original.bones[p].parent;
                }
                current
            };
            if parent != bone.parent {
                bone.connected = false;
            }
            bone.parent = parent.and_then(|p| remap[p]);
            self.bones.push(bone);
        }
        selection.points.clear();
        selection.active = None;
        Ok(doomed.len())
    }

    /// Ctrl+P: the selected bones become children of the active bone.
    pub fn set_parent(&mut self, selection: &Selection, connected: bool, mirror: bool) -> Result<usize, String> {
        let parent = selection.active.filter(|&bone| bone < self.bones.len())
            .ok_or("Сделайте активной кость-родителя (выберите её последней)")?;
        let children: Vec<usize> = self
            .selected_bones(selection)
            .into_iter()
            .filter(|&bone| bone != parent)
            .collect();
        if children.is_empty() {
            return Err("Выделите дочерние кости и последней — родителя".into());
        }
        let mut pairs: Vec<(usize, usize)> = children.iter().map(|&child| (child, parent)).collect();
        if mirror && let Some(other_parent) = self.mirror_index(parent) {
            for &child in &children {
                if let Some(other) = self.mirror_index(child)
                    && !children.contains(&other)
                {
                    pairs.push((other, other_parent));
                }
            }
        }
        let mut count = 0;
        for (child, parent) in pairs {
            if child == parent || self.is_descendant(parent, child) {
                continue;
            }
            self.bones[child].parent = Some(parent);
            self.bones[child].connected = connected;
            count += 1;
        }
        if count == 0 {
            return Err("Нельзя сделать кость родителем собственного предка".into());
        }
        self.sync_connected();
        Ok(count)
    }

    /// Alt+P: the selected bones become roots.
    pub fn clear_parent(&mut self, selection: &Selection, mirror: bool) -> Result<usize, String> {
        let mut bones = self.selected_bones(selection);
        if mirror {
            let extra: Vec<usize> = bones.iter().filter_map(|&bone| self.mirror_index(bone)).collect();
            bones.extend(extra);
        }
        let mut count = 0;
        for bone in bones {
            if self.bones[bone].parent.take().is_some() {
                count += 1;
            }
            self.bones[bone].connected = false;
        }
        if count == 0 {
            return Err("У выделенных костей нет родителя".into());
        }
        Ok(count)
    }

    pub fn set_connected(&mut self, bone: usize, connected: bool, mirror: bool) -> Result<(), String> {
        let mut bones = vec![bone];
        if mirror && let Some(other) = self.mirror_index(bone) {
            bones.push(other);
        }
        for bone in bones {
            if self.bones[bone].parent.is_none() && connected {
                return Err("Сначала назначьте кости родителя".into());
            }
            self.bones[bone].connected = connected;
        }
        self.sync_connected();
        Ok(())
    }

    pub fn rename(&mut self, bone: usize, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(format!("Имя кости — от 1 до {MAX_NAME} символов"));
        }
        let name = self.unique_name(name, Some(bone));
        self.bones[bone].name = name;
        Ok(())
    }

    /// Symmetrize: copies every selected side bone onto the other side,
    /// creating the counterpart when missing (named with the opposite suffix).
    pub fn symmetrize(&mut self, selection: &Selection) -> Result<usize, String> {
        let sources: Vec<usize> = self
            .selected_bones(selection)
            .into_iter()
            .filter(|&bone| mirror_name(&self.bones[bone].name).is_some())
            .collect();
        if sources.is_empty() {
            return Err("Выделите кости с суффиксом .L или .R".into());
        }
        let mut targets = Vec::new();
        for &source in &sources {
            let name = mirror_name(&self.bones[source].name).unwrap();
            let target = match self.find(&name) {
                Some(target) if sources.contains(&target) => continue,
                Some(target) => target,
                None => {
                    if self.bones.len() >= MAX_BONES {
                        return Err(format!("В скелете не больше {MAX_BONES} костей"));
                    }
                    let copy = self.bones[source].clone();
                    self.bones.push(Bone { name, ..copy });
                    self.bones.len() - 1
                }
            };
            targets.push((source, target));
        }
        for &(source, target) in &targets {
            let data = self.bones[source].clone();
            let parent = data.parent.map(|parent| self.mirror_index(parent).unwrap_or(parent));
            let parent = parent.filter(|&parent| parent != target && !self.is_descendant(parent, target));
            let bone = &mut self.bones[target];
            bone.head = reflect(data.head);
            bone.tail = reflect(data.tail);
            bone.parent = parent;
            bone.connected = data.connected && parent.is_some();
        }
        self.sync_connected();
        Ok(targets.len())
    }

    /// Adds .L/.R from the side of the model a selected bone lies on.
    pub fn auto_name(&mut self, selection: &Selection) -> Result<usize, String> {
        let bones = self.selected_bones(selection);
        if bones.is_empty() {
            return Err("Выделите кости для переименования".into());
        }
        let mut count = 0;
        for bone in bones {
            let data = &self.bones[bone];
            let x = (data.head.x + data.tail.x) * 0.5;
            let threshold = data.length().max(1.0e-4) * 0.05;
            let base = strip_side(&data.name).to_string();
            let name = if x > threshold {
                format!("{base}.L")
            } else if x < -threshold {
                format!("{base}.R")
            } else {
                base
            };
            if name != self.bones[bone].name {
                self.bones[bone].name = self.unique_name(&name, Some(bone));
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.bones.len() > MAX_BONES {
            return Err(format!("В скелете не больше {MAX_BONES} костей"));
        }
        let mut names = BTreeSet::new();
        for (index, bone) in self.bones.iter().enumerate() {
            if !bone.head.is_finite() || !bone.tail.is_finite() {
                return Err("Недопустимое положение кости".into());
            }
            if bone.length() < MIN_LENGTH {
                return Err(format!("Кость «{}» нулевой длины", bone.name));
            }
            if bone.name.is_empty() || !names.insert(bone.name.as_str()) {
                return Err(format!("Повторяющееся имя кости «{}»", bone.name));
            }
            if let Some(parent) = bone.parent {
                if parent >= self.bones.len() || parent == index || self.is_descendant(parent, index) {
                    return Err(format!("Неверный родитель кости «{}»", bone.name));
                }
            } else if bone.connected {
                return Err(format!("Кость «{}» подключена без родителя", bone.name));
            }
        }
        Ok(())
    }

    /// Bones in outliner order: roots first, children right after parents.
    pub fn hierarchy(&self) -> Vec<(usize, usize)> {
        let mut children: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
        for (index, bone) in self.bones.iter().enumerate() {
            let parent = bone.parent.filter(|&p| p < self.bones.len());
            children.entry(parent).or_default().push(index);
        }
        let mut order = Vec::with_capacity(self.bones.len());
        let mut stack: Vec<(usize, usize)> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|&bone| (bone, 0))
            .collect();
        let mut seen = BTreeSet::new();
        while let Some((bone, depth)) = stack.pop() {
            if !seen.insert(bone) {
                continue;
            }
            order.push((bone, depth));
            for &child in children.get(&Some(bone)).into_iter().flatten().rev() {
                stack.push((child, depth + 1));
            }
        }
        order
    }

    /// Readable Russian role of a bone, shared with the 2D pose editor.
    pub fn label(&self, bone: usize) -> String {
        let name = &self.bones[bone].name;
        let part = joint_part(name);
        let mut ordinal = 0;
        let mut current = self.bones[bone].parent;
        let mut steps = 0;
        while let Some(parent) = current.filter(|_| steps <= self.bones.len()) {
            if joint_part(&self.bones[parent].name) == part {
                ordinal += 1;
            }
            current = self.bones[parent].parent;
            steps += 1;
        }
        joint_label(name, part, joint_side(name), ordinal)
    }

    pub fn side(&self, bone: usize) -> Side {
        joint_side(&self.bones[bone].name)
    }

    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut points = self.bones.iter().flat_map(|bone| [bone.head, bone.tail]);
        let first = points.next()?;
        Some(points.fold((first, first), |(min, max), p| (min.min(p), max.max(p))))
    }

    // ---- persistence -------------------------------------------------------

    pub fn to_json(&self) -> serde_json::Value {
        let bones: Vec<_> = self
            .bones
            .iter()
            .map(|bone| {
                let mut value = serde_json::json!({
                    "name": bone.name,
                    "head": bone.head.to_array(),
                    "tail": bone.tail.to_array(),
                });
                if let Some(parent) = bone.parent {
                    value["parent"] = serde_json::json!(parent);
                    value["connected"] = serde_json::json!(bone.connected);
                }
                value
            })
            .collect();
        serde_json::json!({
            "version": 1,
            "display": match self.display { Display::Octahedral => "octahedral", Display::Stick => "stick" },
            "bones": bones,
        })
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        let vector = |v: &serde_json::Value| -> Option<Vec3> {
            let a = v.as_array().filter(|a| a.len() == 3)?;
            Some(Vec3::new(a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32))
        };
        let bones = value["bones"]
            .as_array()?
            .iter()
            .map(|bone| {
                Some(Bone {
                    name: bone["name"].as_str()?.to_string(),
                    head: vector(&bone["head"])?,
                    tail: vector(&bone["tail"])?,
                    parent: bone["parent"].as_u64().map(|p| p as usize),
                    connected: bone["connected"].as_bool().unwrap_or(false),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let armature = Self {
            bones,
            display: match value["display"].as_str() {
                Some("stick") => Display::Stick,
                _ => Display::Octahedral,
            },
        };
        armature.validate().ok().map(|_| armature)
    }

    /// The document's skeleton: the editor's own, else the first glTF skin.
    pub fn read(root: &serde_json::Value) -> Self {
        root["extras"]
            .get(EXTRA)
            .and_then(Self::from_json)
            .or_else(|| Self::from_skin(root))
            .unwrap_or_default()
    }

    /// Imports the joints of the first glTF skin. Each joint becomes a bone
    /// from its origin to its only (or average) child joint; leaves extend
    /// their parent's direction.
    pub fn from_skin(root: &serde_json::Value) -> Option<Self> {
        let joints: Vec<usize> = root["skins"][0]["joints"]
            .as_array()?
            .iter()
            .filter_map(|j| j.as_u64().map(|j| j as usize))
            .collect();
        let nodes = root["nodes"].as_array()?;
        if joints.is_empty() || joints.len() > MAX_BONES {
            return None;
        }
        let mut parents = vec![None; nodes.len()];
        for (index, node) in nodes.iter().enumerate() {
            for child in node["children"].as_array().into_iter().flatten() {
                if let Some(child) = child.as_u64().map(|c| c as usize).filter(|&c| c < nodes.len()) {
                    parents[child] = Some(index);
                }
            }
        }
        let mut world = vec![None::<Mat4>; nodes.len()];
        fn resolve(
            index: usize,
            nodes: &[serde_json::Value],
            parents: &[Option<usize>],
            world: &mut [Option<Mat4>],
            depth: usize,
        ) -> Option<Mat4> {
            if let Some(matrix) = world[index] {
                return Some(matrix);
            }
            if depth > 256 {
                return None;
            }
            let local = crate::editor::model_document::glb::node_matrix(&nodes[index]).ok()?;
            let matrix = match parents[index] {
                Some(parent) => resolve(parent, nodes, parents, world, depth + 1)? * local,
                None => local,
            };
            world[index] = Some(matrix);
            Some(matrix)
        }
        let heads: Vec<Vec3> = joints
            .iter()
            .map(|&node| {
                (node < nodes.len())
                    .then(|| resolve(node, nodes, &parents, &mut world, 0))
                    .flatten()
                    .map(|m| m.transform_point3(Vec3::ZERO))
            })
            .collect::<Option<_>>()?;
        let position_of: HashMap<usize, usize> = joints.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let joint_parent: Vec<Option<usize>> = joints
            .iter()
            .map(|&node| {
                let mut current = parents[node];
                while let Some(p) = current {
                    if let Some(&index) = position_of.get(&p) {
                        return Some(index);
                    }
                    current = parents[p];
                }
                None
            })
            .collect();
        let mut armature = Armature::default();
        let mut names = BTreeSet::new();
        for (index, &node) in joints.iter().enumerate() {
            let children: Vec<Vec3> = (0..joints.len())
                .filter(|&other| joint_parent[other] == Some(index))
                .map(|other| heads[other])
                .filter(|p| p.distance(heads[index]) > MIN_LENGTH)
                .collect();
            let head = heads[index];
            let tail = if !children.is_empty() {
                children.iter().copied().sum::<Vec3>() / children.len() as f32
            } else if let Some(parent) = joint_parent[index] {
                let direction = head - heads[parent];
                head + direction.normalize_or(Vec3::Y) * direction.length().max(0.01) * 0.5
            } else {
                head + Vec3::Y * 0.1
            };
            let tail = if tail.distance(head) < MIN_LENGTH { head + Vec3::Y * 0.05 } else { tail };
            let wanted = nodes[node]["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("joint.{index:03}"));
            let wanted: String = wanted.chars().take(MAX_NAME).collect();
            let mut name = wanted.clone();
            let mut n = 1;
            while !names.insert(name.clone()) {
                name = format!("{wanted}.{n:03}");
                n += 1;
            }
            let parent = joint_parent[index];
            let connected = parent.is_some_and(|p| {
                let parent_children = (0..joints.len()).filter(|&o| joint_parent[o] == Some(p)).count();
                parent_children == 1 && heads[p].distance(head) > MIN_LENGTH
            });
            armature.bones.push(Bone { name, head, tail, parent, connected });
        }
        armature.sync_connected();
        armature.validate().ok().map(|_| armature)
    }
}

// ---- presets ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum Preset {
    Human,
    BasicHuman,
    Quadruped,
    Bird,
    Hand,
}

struct Builder(Armature);

impl Builder {
    fn bone(&mut self, name: &str, head: [f32; 3], tail: [f32; 3], parent: Option<&str>, connected: bool) {
        let parent = parent.map(|p| self.0.find(p).unwrap_or_else(|| panic!("preset parent {p}")));
        self.0.bones.push(Bone {
            name: name.into(),
            head: Vec3::from_array(head),
            tail: Vec3::from_array(tail),
            parent,
            connected: connected && parent.is_some(),
        });
    }

    /// A connected chain through `points` (one more point than names).
    fn chain(&mut self, names: &[&str], points: &[[f32; 3]], parent: Option<&str>, connected: bool) {
        for (index, name) in names.iter().enumerate() {
            let parent = if index == 0 { parent } else { Some(names[index - 1]) };
            self.bone(name, points[index], points[index + 1], parent, index > 0 || connected);
        }
    }

    /// Fingers fanned across the end of the hand bone, three segments each.
    fn fingers(&mut self, hand: &str, side: &str) {
        let bone = self.0.bones[self.0.find(hand).unwrap()].clone();
        let along = (bone.tail - bone.head).normalize();
        let size = bone.length();
        let across = along.cross(Vec3::Y).normalize_or(Vec3::Z);
        let across = if across.dot(Vec3::Z) < 0.0 { -across } else { across };
        let fingers = [
            ("f_index", 0.36, 1.0),
            ("f_middle", 0.12, 1.08),
            ("f_ring", -0.12, 1.0),
            ("f_pinky", -0.36, 0.8),
        ];
        for (finger, offset, length) in fingers {
            let start = bone.tail + across * offset * size;
            let step = along * size * length;
            let points = [
                start,
                start + step * 0.45,
                start + step * 0.75,
                start + step,
            ]
            .map(|p| p.to_array());
            let names = ["01", "02", "03"].map(|n| format!("{finger}.{n}.{side}"));
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.chain(&names, &points, Some(hand), false);
        }
        let start = bone.head + along * size * 0.3 + across * size * 0.45;
        let direction = (along + across * 0.9).normalize() * size;
        let points = [start, start + direction * 0.4, start + direction * 0.75, start + direction]
            .map(|p| p.to_array());
        let names = ["01", "02", "03"].map(|n| format!("thumb.{n}.{side}"));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.chain(&names, &points, Some(hand), false);
    }

    /// Copies every `.L` bone to the right side.
    fn mirror(mut self) -> Armature {
        let left: Vec<usize> = (0..self.0.bones.len())
            .filter(|&b| self.0.bones[b].name.ends_with(".L"))
            .collect();
        let selection = Selection {
            points: left.iter().flat_map(|&b| self.0.ends(b)).collect(),
            active: None,
        };
        self.0.symmetrize(&selection).expect("preset has side bones");
        self.0
    }
}

impl Preset {
    pub(in crate::editor) const ALL: [Self; 5] =
        [Self::Human, Self::BasicHuman, Self::Quadruped, Self::Bird, Self::Hand];

    pub(in crate::editor) fn label(self) -> &'static str {
        match self {
            Self::Human => "Человек",
            Self::BasicHuman => "Базовый человек",
            Self::Quadruped => "Четвероногое",
            Self::Bird => "Птица",
            Self::Hand => "Рука и кисть",
        }
    }

    /// Bones in a 1.8 m (or natural-size) frame: Y up, facing +Z, the
    /// character's left side along +X, like a glTF export of a Rigify metarig.
    pub(in crate::editor) fn bones(self) -> Armature {
        let mut b = Builder(Armature::default());
        match self {
            Self::Human | Self::BasicHuman => {
                b.chain(
                    &["spine", "spine.001", "spine.002", "spine.003", "neck", "head"],
                    &[
                        [0.0, 0.95, 0.02],
                        [0.0, 1.07, 0.0],
                        [0.0, 1.20, -0.01],
                        [0.0, 1.33, -0.01],
                        [0.0, 1.47, 0.0],
                        [0.0, 1.58, 0.02],
                        [0.0, 1.80, 0.02],
                    ],
                    None,
                    false,
                );
                b.bone("shoulder.L", [0.02, 1.45, 0.04], [0.17, 1.46, -0.02], Some("spine.003"), false);
                b.chain(
                    &["upper_arm.L", "forearm.L", "hand.L"],
                    &[[0.19, 1.44, -0.03], [0.45, 1.25, -0.04], [0.68, 1.06, 0.0], [0.77, 0.99, 0.01]],
                    Some("shoulder.L"),
                    false,
                );
                if self == Self::Human {
                    b.fingers("hand.L", "L");
                }
                b.chain(
                    &["thigh.L", "shin.L", "foot.L", "toe.L"],
                    &[[0.10, 0.96, 0.02], [0.11, 0.52, 0.04], [0.11, 0.10, -0.01], [0.11, 0.03, 0.12], [0.11, 0.02, 0.20]],
                    Some("spine"),
                    false,
                );
                if self == Self::Human {
                    b.bone("heel.L", [0.08, 0.03, -0.04], [0.14, 0.03, -0.04], Some("shin.L"), false);
                }
            }
            Self::Quadruped => {
                b.chain(
                    &["spine", "spine.001", "spine.002", "neck", "head"],
                    &[[0.0, 0.64, -0.36], [0.0, 0.67, -0.15], [0.0, 0.69, 0.05], [0.0, 0.70, 0.24], [0.0, 0.86, 0.42], [0.0, 0.84, 0.64]],
                    None,
                    false,
                );
                b.chain(&["tail", "tail.001", "tail.002"], &[[0.0, 0.64, -0.38], [0.0, 0.62, -0.56], [0.0, 0.55, -0.72], [0.0, 0.46, -0.84]], Some("spine"), false);
                b.bone("shoulder.L", [0.03, 0.68, 0.22], [0.11, 0.60, 0.24], Some("spine.002"), false);
                b.chain(
                    &["upper_arm.L", "forearm.L", "hand.L", "f_toe.L"],
                    &[[0.12, 0.58, 0.24], [0.12, 0.36, 0.19], [0.12, 0.10, 0.22], [0.12, 0.03, 0.25], [0.12, 0.01, 0.31]],
                    Some("shoulder.L"),
                    false,
                );
                b.chain(
                    &["thigh.L", "shin.L", "foot.L", "r_toe.L"],
                    &[[0.11, 0.62, -0.32], [0.12, 0.38, -0.22], [0.12, 0.17, -0.36], [0.12, 0.03, -0.30], [0.12, 0.01, -0.23]],
                    Some("spine"),
                    false,
                );
                b.bone("ear.L", [0.04, 0.90, 0.48], [0.07, 1.0, 0.44], Some("head"), false);
            }
            Self::Bird => {
                b.chain(
                    &["spine", "spine.001", "neck", "head", "beak"],
                    &[[0.0, 0.25, -0.10], [0.0, 0.28, 0.02], [0.0, 0.32, 0.10], [0.0, 0.42, 0.14], [0.0, 0.48, 0.20], [0.0, 0.46, 0.28]],
                    None,
                    false,
                );
                b.chain(&["tail", "tail.001"], &[[0.0, 0.26, -0.11], [0.0, 0.25, -0.20], [0.0, 0.24, -0.30]], Some("spine"), false);
                b.chain(
                    &["upper_arm.L", "forearm.L", "hand.L"],
                    &[[0.05, 0.32, 0.06], [0.20, 0.33, 0.02], [0.36, 0.32, -0.03], [0.50, 0.30, -0.09]],
                    Some("spine.001"),
                    false,
                );
                b.chain(
                    &["thigh.L", "shin.L", "foot.L", "toe.L"],
                    &[[0.04, 0.24, 0.0], [0.05, 0.15, 0.04], [0.05, 0.05, -0.01], [0.05, 0.01, 0.04], [0.05, 0.0, 0.09]],
                    Some("spine"),
                    false,
                );
            }
            Self::Hand => {
                b.bone("shoulder.L", [0.0, 0.0, 0.0], [0.15, 0.01, -0.02], None, false);
                b.chain(
                    &["upper_arm.L", "forearm.L", "hand.L"],
                    &[[0.17, 0.0, -0.02], [0.45, -0.01, -0.03], [0.71, -0.01, 0.0], [0.80, -0.01, 0.0]],
                    Some("shoulder.L"),
                    false,
                );
                b.fingers("hand.L", "L");
                return b.0;
            }
        }
        b.mirror()
    }

    /// The preset scaled to the model bounds: its long axis matches the
    /// model's along the same axis, the base sits on the model's base (a
    /// lone arm is centred). Without a model it stands at the origin.
    pub(in crate::editor) fn fitted(self, model: Option<(Vec3, Vec3)>) -> Armature {
        let mut armature = self.bones();
        let (min, max) = armature.bounds().unwrap();
        let size = max - min;
        let axis = if size.x >= size.y && size.x >= size.z {
            0
        } else if size.y >= size.z {
            1
        } else {
            2
        };
        let anchor = |min: Vec3, max: Vec3| {
            let center = (min + max) * 0.5;
            if self == Self::Hand { center } else { Vec3::new(center.x, min.y, center.z) }
        };
        let from = anchor(min, max);
        let (scale, to) = match model.filter(|(a, b)| a.is_finite() && b.is_finite()) {
            Some((model_min, model_max)) => {
                let model_size = model_max - model_min;
                let target = if model_size[axis] > 1.0e-4 { model_size[axis] } else { model_size.max_element() };
                let scale = if target > 1.0e-4 { target / size[axis] } else { 1.0 };
                let mut to = anchor(model_min, model_max);
                if self != Self::Hand {
                    // Symmetric rigs stay on the X = 0 mirror plane when the
                    // model straddles it, so X-mirror editing keeps working.
                    if model_min.x < 0.0 && model_max.x > 0.0 {
                        to.x = 0.0;
                    }
                }
                (scale, to)
            }
            None => (1.0, if self == Self::Hand { Vec3::new(size.x * 0.5, 0.0, 0.0) } else { Vec3::ZERO }),
        };
        for bone in &mut armature.bones {
            bone.head = to + (bone.head - from) * scale;
            bone.tail = to + (bone.tail - from) * scale;
        }
        armature.sync_connected();
        armature
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> (Armature, Selection) {
        let mut armature = Armature::default();
        let mut selection = Selection::default();
        armature.add_bone(&mut selection, "Bone", Vec3::ZERO, Vec3::Y).unwrap();
        (armature, selection)
    }

    #[test]
    fn adding_a_bone_selects_it_and_names_stay_unique() {
        let (mut armature, mut selection) = chain();
        assert_eq!(armature.bones.len(), 1);
        assert!(armature.bone_selected(&selection, 0));
        assert_eq!(selection.active, Some(0));
        let second = armature.add_bone(&mut selection, "Bone", Vec3::X, Vec3::X + Vec3::Y).unwrap();
        assert_eq!(armature.bones[second].name, "Bone.001");
        assert!(!armature.bone_selected(&selection, 0));
        assert!(armature.bone_selected(&selection, second));
        armature.validate().unwrap();
    }

    #[test]
    fn extruding_grows_a_connected_child_from_the_selected_tail() {
        let (mut armature, mut selection) = chain();
        armature.select(&mut selection, Some(Pick::Point(Point { bone: 0, end: End::Tail })), false);
        let created = armature.extrude(&mut selection, false).unwrap();
        assert_eq!(created, vec![1]);
        let child = &armature.bones[1];
        assert_eq!(child.parent, Some(0));
        assert!(child.connected);
        assert_eq!(child.head, Vec3::Y);
        assert_eq!(child.name, "Bone.001");
        // Only the new tail is selected, so a move shapes the new bone.
        assert_eq!(selection.points, [Point { bone: 1, end: End::Tail }].into());
        assert!(armature.validate().is_err(), "a zero-length bone cannot be confirmed");
        let moved = armature.transformed(&selection, Mat4::from_translation(Vec3::Y), false);
        assert_eq!(moved.bones[1].tail, Vec3::Y * 2.0);
        assert_eq!(moved.bones[1].head, Vec3::Y);
        moved.validate().unwrap();
        // Moving the parent's tail drags the connected child's head along.
        let mut parent_tail = Selection::default();
        moved.select(&mut parent_tail, Some(Pick::Point(Point { bone: 1, end: End::Head })), false);
        assert_eq!(parent_tail.points, [Point { bone: 0, end: End::Tail }].into());
        let bent = moved.transformed(&parent_tail, Mat4::from_translation(Vec3::X), false);
        assert_eq!(bent.bones[0].tail, Vec3::new(1.0, 1.0, 0.0));
        assert_eq!(bent.bones[1].head, bent.bones[0].tail);
    }

    #[test]
    fn extruding_from_a_free_head_adds_an_unconnected_sibling() {
        let (mut armature, mut selection) = chain();
        armature.select(&mut selection, Some(Pick::Point(Point { bone: 0, end: End::Head })), false);
        armature.extrude(&mut selection, false).unwrap();
        assert_eq!(armature.bones[1].parent, None);
        assert!(!armature.bones[1].connected);
        assert_eq!(armature.bones[1].head, Vec3::ZERO);
        assert!(armature.extrude(&mut Selection::default(), false).is_err());
    }

    #[test]
    fn deleting_reparents_children_to_the_nearest_survivor() {
        let (mut armature, mut selection) = chain();
        armature.select(&mut selection, Some(Pick::Point(Point { bone: 0, end: End::Tail })), false);
        for _ in 0..2 {
            armature.extrude(&mut selection, false).unwrap();
            armature = armature.transformed(&selection, Mat4::from_translation(Vec3::Y), false);
        }
        assert_eq!(armature.bones[2].parent, Some(1));
        armature.select(&mut selection, Some(Pick::Body(1)), false);
        assert_eq!(armature.delete(&mut selection, false).unwrap(), 1);
        assert_eq!(armature.bones.len(), 2);
        assert_eq!(armature.bones[1].name, "Bone.002");
        assert_eq!(armature.bones[1].parent, Some(0));
        assert!(!armature.bones[1].connected, "the gap keeps the child where it was");
        assert_eq!(armature.bones[1].head, Vec3::Y * 2.0);
        armature.validate().unwrap();
        assert!(armature.delete(&mut selection, false).is_err());
    }

    #[test]
    fn parenting_connects_rejects_cycles_and_clears() {
        let mut armature = Armature::default();
        let mut selection = Selection::default();
        armature.add_bone(&mut selection, "a", Vec3::ZERO, Vec3::Y).unwrap();
        armature.add_bone(&mut selection, "b", Vec3::new(1.0, 2.0, 0.0), Vec3::new(1.0, 3.0, 0.0)).unwrap();
        // Select b, then a last: a becomes the parent.
        armature.select(&mut selection, Some(Pick::Body(1)), false);
        armature.select(&mut selection, Some(Pick::Body(0)), true);
        assert_eq!(selection.active, Some(0));
        armature.set_parent(&selection, false, false).unwrap();
        assert_eq!(armature.bones[1].parent, Some(0));
        assert!(!armature.bones[1].connected);
        assert_eq!(armature.bones[1].head, Vec3::new(1.0, 2.0, 0.0), "keep offset");
        armature.set_connected(1, true, false).unwrap();
        assert_eq!(armature.bones[1].head, Vec3::Y, "connecting snaps the head to the parent tail");
        // b cannot become the parent of its own parent.
        armature.select(&mut selection, Some(Pick::Body(0)), false);
        armature.select(&mut selection, Some(Pick::Body(1)), true);
        assert!(armature.set_parent(&selection, false, false).is_err());
        armature.select(&mut selection, Some(Pick::Body(1)), false);
        armature.clear_parent(&selection, false).unwrap();
        assert_eq!(armature.bones[1].parent, None);
        assert!(!armature.bones[1].connected);
        armature.validate().unwrap();
        assert!(armature.set_connected(1, true, false).is_err());
    }

    #[test]
    fn hierarchy_lists_children_after_their_parent() {
        let armature = Preset::BasicHuman.bones();
        let order = armature.hierarchy();
        assert_eq!(order.len(), armature.bones.len());
        let position: HashMap<usize, usize> = order.iter().enumerate().map(|(i, &(b, _))| (b, i)).collect();
        for (bone, data) in armature.bones.iter().enumerate() {
            if let Some(parent) = data.parent {
                assert!(position[&parent] < position[&bone]);
                assert_eq!(order[position[&bone]].1, order[position[&parent]].1 + 1);
            }
        }
        assert_eq!(armature.label(armature.find("forearm.L").unwrap()), "Левый локоть");
        assert_eq!(armature.label(armature.find("thigh.R").unwrap()), "Правое бедро");
    }

    #[test]
    fn x_mirror_moves_extrudes_and_deletes_the_other_side() {
        let mut armature = Armature::default();
        let mut selection = Selection::default();
        armature.add_bone(&mut selection, "arm.L", Vec3::new(0.2, 1.0, 0.0), Vec3::new(0.5, 1.0, 0.0)).unwrap();
        armature.add_bone(&mut selection, "arm.R", Vec3::new(-0.2, 1.0, 0.0), Vec3::new(-0.5, 1.0, 0.0)).unwrap();
        assert_eq!(armature.mirror_index(0), Some(1));
        armature.select(&mut selection, Some(Pick::Point(Point { bone: 0, end: End::Tail })), false);
        let moved = armature.transformed(&selection, Mat4::from_translation(Vec3::new(0.1, 0.2, 0.3)), true);
        assert_eq!(moved.bones[0].tail, Vec3::new(0.6, 1.2, 0.3));
        assert!(moved.bones[1].tail.abs_diff_eq(Vec3::new(-0.6, 1.2, 0.3), 1e-6));
        let untouched = armature.transformed(&selection, Mat4::from_translation(Vec3::X), false);
        assert_eq!(untouched.bones[1], armature.bones[1]);

        let created = armature.extrude(&mut selection, true).unwrap();
        assert_eq!(created.len(), 2);
        assert_eq!(armature.bones[created[0]].name, "arm.L.001");
        assert_eq!(armature.bones[created[1]].name, "arm.R.001");
        assert_eq!(armature.mirror_index(created[0]), Some(created[1]));
        assert_eq!(armature.bones[created[1]].parent, Some(1));
        let grown = armature.transformed(&Selection {
            points: [Point { bone: created[0], end: End::Tail }].into(),
            active: None,
        }, Mat4::from_translation(Vec3::X * 0.3), true);
        assert!(grown.bones[created[1]].tail.abs_diff_eq(Vec3::new(-0.8, 1.0, 0.0), 1e-6));
        grown.validate().unwrap();

        let mut armature = grown;
        let mut selection = Selection::default();
        armature.select(&mut selection, Some(Pick::Body(created[0])), false);
        assert_eq!(armature.delete(&mut selection, true).unwrap(), 2);
        assert_eq!(armature.bones.len(), 2);
    }

    #[test]
    fn symmetrize_creates_and_updates_the_opposite_side() {
        let mut armature = Armature::default();
        let mut selection = Selection::default();
        armature.add_bone(&mut selection, "spine", Vec3::ZERO, Vec3::Y).unwrap();
        armature.add_bone(&mut selection, "arm.L", Vec3::new(0.1, 1.0, 0.0), Vec3::new(0.6, 0.8, 0.1)).unwrap();
        armature.select(&mut selection, Some(Pick::Body(1)), false);
        armature.select(&mut selection, Some(Pick::Body(0)), true);
        armature.set_parent(&selection, false, false).unwrap();
        armature.select(&mut selection, Some(Pick::Body(1)), false);
        assert_eq!(armature.symmetrize(&selection).unwrap(), 1);
        let right = armature.find("arm.R").unwrap();
        assert_eq!(armature.bones[right].head, Vec3::new(-0.1, 1.0, 0.0));
        assert_eq!(armature.bones[right].tail, Vec3::new(-0.6, 0.8, 0.1));
        assert_eq!(armature.bones[right].parent, Some(0), "centre parents are shared");
        // Running again updates the existing bone instead of adding one.
        armature.set_point(Point { bone: 1, end: End::Tail }, Vec3::new(0.7, 0.7, 0.0), false);
        armature.symmetrize(&selection).unwrap();
        assert_eq!(armature.bones.len(), 3);
        assert_eq!(armature.bones[right].tail, Vec3::new(-0.7, 0.7, 0.0));
        // Exact input mirrors too.
        armature.set_point(Point { bone: right, end: End::Head }, Vec3::new(-0.2, 1.1, 0.0), true);
        assert_eq!(armature.bones[1].head, Vec3::new(0.2, 1.1, 0.0));
        armature.validate().unwrap();
    }

    #[test]
    fn auto_name_and_rename_follow_the_side_and_stay_unique() {
        let mut armature = Armature::default();
        let mut selection = Selection::default();
        armature.add_bone(&mut selection, "arm", Vec3::new(0.2, 1.0, 0.0), Vec3::new(0.5, 1.0, 0.0)).unwrap();
        armature.add_bone(&mut selection, "arm", Vec3::new(-0.2, 1.0, 0.0), Vec3::new(-0.5, 1.0, 0.0)).unwrap();
        armature.select_all(&mut selection);
        armature.auto_name(&selection).unwrap();
        assert_eq!(armature.bones[0].name, "arm.L");
        assert_eq!(armature.bones[1].name, "arm.001.R");
        armature.rename(1, "arm.L").unwrap();
        assert_eq!(armature.bones[1].name, "arm.L.001");
        assert!(armature.rename(1, "   ").is_err());
    }

    #[test]
    fn presets_are_valid_symmetric_and_fit_the_model() {
        for preset in Preset::ALL {
            let armature = preset.bones();
            armature.validate().unwrap_or_else(|e| panic!("{preset:?}: {e}"));
            for (bone, data) in armature.bones.iter().enumerate() {
                if let Some(other) = armature.mirror_index(bone) {
                    let twin = &armature.bones[other];
                    assert!(twin.head.abs_diff_eq(reflect(data.head), 1e-5), "{preset:?} {}", data.name);
                    assert!(twin.tail.abs_diff_eq(reflect(data.tail), 1e-5));
                } else if preset != Preset::Hand {
                    assert_eq!(armature.side(bone), Side::Center, "{preset:?} {}", data.name);
                }
            }
        }
        let human = Preset::Human.bones();
        assert!(human.find("f_index.03.R").is_some() && human.find("thumb.01.L").is_some());
        assert!(Preset::BasicHuman.bones().find("f_index.01.L").is_none());
        assert!(Preset::Hand.bones().find("upper_arm.R").is_none());

        // A 3.6 m tall model standing at (5, 1, 0) gets a 3.6 m tall rig on its base.
        let model = (Vec3::new(4.0, 1.0, -0.5), Vec3::new(6.0, 4.6, 0.5));
        let fitted = Preset::BasicHuman.fitted(Some(model));
        let (min, max) = fitted.bounds().unwrap();
        assert!((max.y - min.y - 3.6).abs() < 1e-3, "{min} {max}");
        assert!((min.y - 1.0).abs() < 1e-4);
        assert!(((min.x + max.x) * 0.5 - 5.0).abs() < 1e-3);
        fitted.validate().unwrap();
        // A quadruped matches the model's length (Z), not its height.
        let dog = Preset::Quadruped.fitted(Some((Vec3::new(-0.5, 0.0, -2.0), Vec3::new(0.5, 1.0, 2.0))));
        let (min, max) = dog.bounds().unwrap();
        assert!((max.z - min.z - 4.0).abs() < 1e-3);
        assert!(min.x < 0.0 && max.x > 0.0 && (min.x + max.x).abs() < 1e-4, "stays on the mirror plane");
        // Without a model the rig stands on the origin at natural size.
        let origin = Preset::Bird.fitted(None);
        let (min, _) = origin.bounds().unwrap();
        assert!(min.y.abs() < 1e-5);
    }

    #[test]
    fn json_round_trip_and_skin_import() {
        let armature = Preset::Quadruped.fitted(None);
        let value = armature.to_json();
        assert_eq!(Armature::from_json(&value), Some(armature.clone()));
        let root = serde_json::json!({ "extras": { EXTRA: value } });
        assert_eq!(Armature::read(&root), armature);
        assert!(Armature::read(&serde_json::json!({})).is_empty());

        let skinned = serde_json::json!({
            "nodes": [
                { "name": "Armature", "children": [1], "scale": [2.0, 2.0, 2.0] },
                { "name": "hips", "translation": [0.0, 1.0, 0.0], "children": [2] },
                { "name": "chest", "translation": [0.0, 0.5, 0.0], "children": [3, 4] },
                { "name": "arm.L", "translation": [0.3, 0.0, 0.0] },
                { "name": "arm.R", "translation": [-0.3, 0.0, 0.0] }
            ],
            "skins": [{ "joints": [1, 2, 3, 4] }]
        });
        let imported = Armature::read(&skinned);
        assert_eq!(imported.bones.len(), 4);
        assert_eq!(imported.bones[0].head, Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(imported.bones[0].tail, Vec3::new(0.0, 3.0, 0.0));
        assert!(imported.bones[1].connected);
        assert_eq!(imported.bones[2].parent, Some(1));
        assert!(!imported.bones[2].connected);
        assert_eq!(imported.mirror_index(2), Some(3));
    }
}
