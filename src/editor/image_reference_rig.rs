use std::collections::{BTreeMap, HashMap, HashSet};

use bevy::{math::Affine3A, mesh::skinning::SkinnedMesh, prelude::*};

#[path = "image_reference_ik.rs"]
mod ik;
pub(in crate::editor) use ik::{Effector, Reach};
#[path = "image_reference_pose.rs"]
mod pose;
pub(in crate::editor) use pose::{Part, Preset, Side, clamp_offset};
/// Naming helpers shared with the 3D armature editor.
pub(in crate::editor) use pose::{label as joint_label, mirror_name, part as joint_part, side as joint_side};
#[path = "image_reference_trunk.rs"]
mod trunk;
pub(in crate::editor) use trunk::{Bend, Trunk};

/// Sparse local rotation offsets keyed by a path through the imported scene.
pub(in crate::editor) type Rotations = BTreeMap<String, [f32; 4]>;

pub(super) fn valid(rotations: &Rotations) -> bool {
    rotations.len() <= 4096
        && rotations.iter().all(|(path, rotation)| {
            !path.is_empty() && path.len() <= 4096 && Quat::from_array(*rotation).is_normalized()
        })
}

#[derive(bevy::ecs::system::SystemParam)]
pub(in crate::editor) struct Source<'w, 's> {
    nodes: Query<'w, 's, (&'static Transform, Option<&'static Name>)>,
    skins: Query<'w, 's, &'static SkinnedMesh>,
}

struct Node {
    entity: Entity,
    parent: Option<usize>,
    rest: Transform,
    key: String,
    name: String,
    joint: bool,
}

#[derive(Default)]
pub(in crate::editor) struct Rig {
    nodes: Vec<Node>,
    limbs: Vec<ik::Limb>,
    chains: Vec<trunk::Chain>,
}

pub(in crate::editor) struct Joint<'a> {
    pub key: &'a str,
    pub name: &'a str,
    /// Readable Russian name such as «Левый локоть».
    pub label: String,
    pub part: Part,
    pub side: Side,
    /// Index of the nearest displayed ancestor in the returned list.
    pub parent: Option<usize>,
    pub position: Vec3,
    pub effector: Option<Effector>,
    /// Torso or head control carried by this joint.
    pub trunk: Option<Trunk>,
    /// Converts the saved rotation offset from rest into model space.
    pub basis: Quat,
}

struct JointTransform {
    affine: Affine3A,
    rotation: Quat,
}

impl Source<'_, '_> {
    pub(super) fn read(&self, root: Entity, children: &Query<&Children>) -> Rig {
        let joints: HashSet<_> = children
            .iter_descendants(root)
            .filter_map(|entity| self.skins.get(entity).ok())
            .flat_map(|skin| skin.joints.iter().copied())
            .collect();
        let mut nodes: Vec<Node> = Vec::new();
        let mut pending = Vec::new();
        if !joints.is_empty()
            && let Ok(children) = children.get(root)
        {
            pending.extend(
                children
                    .into_iter()
                    .copied()
                    .enumerate()
                    .rev()
                    .map(|(i, child)| (child, None, i)),
            );
        }
        while let Some((entity, parent, sibling)) = pending.pop() {
            let Ok((rest, name)) = self.nodes.get(entity) else {
                continue;
            };
            let name = name.map(Name::as_str).unwrap_or("Сустав");
            let prefix = parent.map_or("", |index: usize| nodes[index].key.as_str());
            let key = format!("{prefix}/{sibling}:{}:{name}", name.len());
            let index = nodes.len();
            nodes.push(Node {
                entity,
                parent,
                rest: *rest,
                key,
                name: name.into(),
                joint: joints.contains(&entity),
            });
            if let Ok(children) = children.get(entity) {
                pending.extend(
                    children
                        .into_iter()
                        .copied()
                        .enumerate()
                        .rev()
                        .map(|(i, child)| (child, Some(index), i)),
                );
            }
        }
        Rig::from_nodes(nodes)
    }
}

impl Rig {
    fn from_nodes(nodes: Vec<Node>) -> Self {
        let limbs = ik::Limb::find(&nodes);
        let chains = trunk::Chain::find(&nodes);
        Self {
            nodes,
            limbs,
            chains,
        }
    }

    pub(super) fn contains_pose(&self, rotations: &Rotations) -> bool {
        rotations
            .keys()
            .all(|key| self.nodes.iter().any(|node| node.joint && &node.key == key))
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.nodes.iter().any(|node| node.joint)
    }

    fn local(node: &Node, rotations: &Rotations) -> Transform {
        let mut local = node.rest;
        if node.joint
            && let Some(rotation) = rotations.get(&node.key)
        {
            local.rotation *= Quat::from_array(*rotation);
        }
        local
    }

    pub(super) fn apply(&self, rotations: &Rotations, commands: &mut Commands) {
        for node in self.nodes.iter().filter(|node| node.joint) {
            commands
                .entity(node.entity)
                .try_insert(Self::local(node, rotations));
        }
    }

    fn transforms(&self, rotations: &Rotations) -> Vec<JointTransform> {
        let mut transforms: Vec<JointTransform> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let local = Self::local(node, rotations);
            let transform = if let Some(parent) = node.parent {
                JointTransform {
                    affine: transforms[parent].affine * local.compute_affine(),
                    rotation: transforms[parent].rotation * local.rotation,
                }
            } else {
                JointTransform {
                    affine: local.compute_affine(),
                    rotation: local.rotation,
                }
            };
            transforms.push(transform);
        }
        transforms
    }

    pub(super) fn matrices(&self, rotations: &Rotations) -> HashMap<Entity, Affine3A> {
        self.nodes
            .iter()
            .zip(self.transforms(rotations))
            .filter_map(|(node, transform)| node.joint.then_some((node.entity, transform.affine)))
            .collect()
    }

    pub(super) fn positions(&self, rotations: &Rotations) -> Vec<Vec3> {
        if rotations.is_empty() {
            return Vec::new();
        }
        self.nodes
            .iter()
            .zip(self.transforms(rotations))
            .filter_map(|(node, transform)| node.joint.then(|| transform.affine.translation.into()))
            .collect()
    }

    pub(in crate::editor) fn joints(&self, rotations: &Rotations) -> Vec<Joint<'_>> {
        let transforms = self.transforms(rotations);
        let mut shown: Vec<Option<usize>> = vec![None; self.nodes.len()];
        let mut joints: Vec<Joint<'_>> = Vec::new();
        let mut spine = 0;
        for (index, (node, transform)) in self.nodes.iter().zip(&transforms).enumerate() {
            let part = pose::part(&node.name);
            // Leaves only mark bone ends, and the floor root duplicates the
            // model's own transform tools.
            if !node.joint
                || part == Part::Root
                || node.name.ends_with("_leaf")
                || node.name.ends_with("_leaf_l")
                || node.name.ends_with("_leaf_r")
            {
                continue;
            }
            let side = pose::side(&node.name);
            let ordinal = if part == Part::Spine {
                spine += 1;
                spine - 1
            } else {
                0
            };
            shown[index] = Some(joints.len());
            joints.push(Joint {
                key: &node.key,
                name: &node.name,
                label: pose::label(&node.name, part, side, ordinal),
                part,
                side,
                parent: std::iter::successors(node.parent, |i| self.nodes[*i].parent)
                    .find_map(|i| shown[i]),
                // The head handle is drawn where it is dragged.
                position: self
                    .chains
                    .iter()
                    .find(|c| c.handle == index && c.kind == Trunk::Head)
                    .and_then(|c| self.head_point(c.handle, &transforms))
                    .unwrap_or(transform.affine.translation.into()),
                effector: self
                    .limbs
                    .iter()
                    .find(|limb| limb.tip == index)
                    .map(|limb| limb.kind),
                trunk: self
                    .chains
                    .iter()
                    .find(|chain| chain.handle == index)
                    .map(|chain| chain.kind)
                    .or((part == Part::Pelvis).then_some(Trunk::Hips)),
                basis: node
                    .parent
                    .map_or(Quat::IDENTITY, |index| transforms[index].rotation)
                    * node.rest.rotation,
            });
        }
        joints
    }
}
