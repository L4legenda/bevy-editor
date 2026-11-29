//! Depth-tested line overlay without optional polygon-mode GPU features.
use bevy::{
    asset::{AssetPath, RenderAssetUsages, embedded_asset, embedded_path},
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    reflect::TypePath,
    render::render_resource::{
        AsBindGroup, CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub(super) struct WireMaterial {
    #[uniform(0)]
    tint: Vec4,
    sorting_bias: f32,
}

impl Default for WireMaterial {
    fn default() -> Self {
        Self {
            tint: Vec4::new(0.035, 0.027, 0.016, 1.0),
            sorting_bias: 0.0,
        }
    }
}

impl WireMaterial {
    pub(super) fn colored(tint: Vec4) -> Self {
        Self {
            tint,
            sorting_bias: 0.0,
        }
    }

    pub(super) fn after_other_lines(mut self) -> Self {
        // Transparent meshes are sorted back to front. The depth test still uses the mesh's clip position.
        self.sorting_bias = f32::INFINITY;
        self
    }
}

impl Material for WireMaterial {
    fn vertex_shader() -> ShaderRef {
        Self::fragment_shader()
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("wireframe.wesl")).with_source("embedded"),
        )
    }

    fn alpha_mode(&self) -> AlphaMode {
        // Queue after the opaque surface so its depth test can hide rear edges.
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn depth_bias(&self) -> f32 {
        self.sorting_bias
    }
    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = &mut descriptor.depth_stencil {
            depth.depth_write_enabled = Some(false);
            depth.depth_compare = Some(CompareFunction::GreaterEqual);
        }
        Ok(())
    }
}

pub(super) fn register(app: &mut App) {
    embedded_asset!(app, "wireframe.wesl");
    app.add_plugins(MaterialPlugin::<WireMaterial>::default());
}

pub(super) fn edge_mesh(source: &Mesh) -> Option<Mesh> {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        source.try_attribute_option(Mesh::ATTRIBUTE_POSITION).ok()?
    else {
        return None;
    };
    let indices: Vec<u32> = source.try_indices_option().ok()?.map_or_else(
        || (0..positions.len() as u32).collect(),
        |indices| indices.iter().map(|index| index as u32).collect(),
    );
    let mut edges = Vec::<[u32; 2]>::new();
    let mut edge = |a: u32, b: u32| {
        if a != b && (a as usize) < positions.len() && (b as usize) < positions.len() {
            edges.push([a.min(b), a.max(b)]);
        }
    };
    match source.primitive_topology() {
        PrimitiveTopology::TriangleList => {
            for face in indices.chunks_exact(3) {
                edge(face[0], face[1]);
                edge(face[1], face[2]);
                edge(face[2], face[0]);
            }
        }
        PrimitiveTopology::TriangleStrip => {
            for face in indices.windows(3) {
                if face[0] != face[1] && face[1] != face[2] && face[2] != face[0] {
                    edge(face[0], face[1]);
                    edge(face[1], face[2]);
                    edge(face[2], face[0]);
                }
            }
        }
        PrimitiveTopology::LineList => {
            for pair in indices.chunks_exact(2) {
                edge(pair[0], pair[1]);
            }
        }
        PrimitiveTopology::LineStrip => {
            for pair in indices.windows(2) {
                edge(pair[0], pair[1]);
            }
        }
        _ => return None,
    }
    edges.sort_unstable();
    edges.dedup();
    let mut mesh = Mesh::new(PrimitiveTopology::LineList, RenderAssetUsages::default());
    // Keep the original vertex order, joints and morph target indices.
    for (attribute, values) in source.try_attributes().ok()? {
        mesh.insert_attribute(attribute.clone(), values.clone());
    }
    mesh.insert_indices(Indices::U32(edges.into_iter().flatten().collect()));
    if let Some(targets) = source.morph_targets() {
        mesh.set_morph_targets(targets.clone());
    }
    Some(mesh)
}
