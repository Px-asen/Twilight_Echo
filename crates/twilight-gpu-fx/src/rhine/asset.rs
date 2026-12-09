use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct CaseMaterial {
    pub name: String,
    pub base_color: [f32; 4],
    pub roughness: f32,
    pub transmission: f32,
    pub thickness: f32,
    pub ior: f32,
    pub clearcoat: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub material: usize,
}

#[derive(Clone, Debug)]
pub struct CaseAsset {
    pub materials: Vec<CaseMaterial>,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub(super) meshes: Vec<Mesh>,
}

impl CaseAsset {
    /// Only an explicitly supplied, installed package is consulted. Missing or
    /// unsupported assets are errors so the host can offer repair/reinstall.
    pub fn load(package_root: &Path) -> Result<Self> {
        let path = package_root.join("dist/assets/music-case-v043.glb");
        let bytes = std::fs::read(&path)
            .with_context(|| format!("读取莱茵 CD 模型：{}", path.display()))?;
        Self::from_glb(&bytes)
    }

    pub fn from_glb(bytes: &[u8]) -> Result<Self> {
        let gltf = gltf::Gltf::from_slice(bytes).context("解析莱茵 GLB")?;
        let blob = gltf.blob.as_deref().context("莱茵 GLB 缺少二进制数据")?;
        ensure!(gltf.images().len() == 0, "莱茵 GLB 包含未支持的外部贴图");
        let materials = gltf
            .materials()
            .map(|m| {
                let pbr = m.pbr_metallic_roughness();
                CaseMaterial {
                    name: m.name().unwrap_or("Frosted_Polymer").to_owned(),
                    base_color: pbr.base_color_factor(),
                    roughness: pbr.roughness_factor(),
                    transmission: m.transmission().map_or(0., |t| t.transmission_factor()),
                    thickness: m.volume().map_or(0., |v| v.thickness_factor()),
                    ior: m.ior().unwrap_or(1.46),
                    clearcoat: m
                        .extension_value("KHR_materials_clearcoat")
                        .and_then(|v| v.get("clearcoatFactor"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.08) as f32,
                }
            })
            .collect::<Vec<_>>();
        let mut meshes = Vec::new();
        let scene = gltf
            .default_scene()
            .or_else(|| gltf.scenes().next())
            .context("莱茵模型没有场景")?;
        for node in scene.nodes() {
            read_node(node, Mat4::IDENTITY, blob, &mut meshes)?;
        }
        ensure!(
            !meshes.is_empty() && !materials.is_empty(),
            "莱茵模型没有可渲染几何"
        );
        let vertex_count = meshes.iter().map(|m| m.vertices.len()).sum();
        let triangle_count = meshes.iter().map(|m| m.indices.len() / 3).sum();
        Ok(Self {
            materials,
            meshes,
            vertex_count,
            triangle_count,
        })
    }
}

fn read_node(
    node: gltf::Node<'_>,
    parent: Mat4,
    blob: &[u8],
    output: &mut Vec<Mesh>,
) -> Result<()> {
    let transform = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    let normal_transform = transform.inverse().transpose();
    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            ensure!(
                primitive.mode() == gltf::mesh::Mode::Triangles,
                "莱茵模型只支持三角形几何"
            );
            let reader = primitive.reader(|buffer| match buffer.source() {
                gltf::buffer::Source::Bin => Some(blob),
                _ => None,
            });
            let positions = reader
                .read_positions()
                .context("CD 几何缺少坐标")?
                .collect::<Vec<_>>();
            let normals = reader
                .read_normals()
                .context("CD 几何缺少法线")?
                .collect::<Vec<_>>();
            let uvs = reader
                .read_tex_coords(0)
                .map(|u| u.into_f32().collect::<Vec<_>>())
                .unwrap_or_else(|| vec![[0.; 2]; positions.len()]);
            ensure!(
                positions.len() == normals.len() && positions.len() == uvs.len(),
                "CD 顶点属性长度不一致"
            );
            let vertices = positions
                .iter()
                .zip(normals)
                .zip(uvs)
                .map(|((p, n), uv)| Vertex {
                    position: transform.transform_point3(Vec3::from_array(*p)).to_array(),
                    normal: normal_transform
                        .transform_vector3(Vec3::from_array(n))
                        .normalize_or_zero()
                        .to_array(),
                    uv,
                })
                .collect::<Vec<_>>();
            let indices = reader
                .read_indices()
                .context("CD 几何缺少索引")?
                .into_u32()
                .collect::<Vec<_>>();
            ensure!(
                indices.len() % 3 == 0 && indices.iter().all(|&i| (i as usize) < vertices.len()),
                "CD 几何索引越界"
            );
            output.push(Mesh {
                vertices,
                indices,
                material: primitive.material().index().context("CD 材质缺失")?,
            });
        }
    }
    for child in node.children() {
        read_node(child, transform, blob, output)?;
    }
    Ok(())
}
