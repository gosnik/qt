use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use bevy::{
    asset::RenderAssetUsages,
    math::{DVec3, Mat4},
    prelude::{Mesh, Vec3},
    render::render_resource::PrimitiveTopology,
};
use gltf::{buffer, image::Source, mesh::Mode};

use super::{Loaded, component, decode, rgba};

const MAX_TRIANGLES: usize = 1_000_000;
const MAX_VERTICES: usize = 3_000_000;
const MAX_NODES: usize = 4096;
const MAX_MAPS: usize = 32;

struct Triangle {
    points: [DVec3; 3],
    base: [f32; 4],
}

struct Geometry<'a> {
    blob: &'a [u8],
    triangles: Vec<Triangle>,
    material_ids: BTreeSet<usize>,
}

pub(super) fn load(bytes: &[u8]) -> Result<Loaded> {
    let glb = gltf::Gltf::from_slice(bytes).context("Invalid glTF binary")?;
    let blob = glb
        .blob
        .as_deref()
        .context("GLB has no embedded geometry buffer")?;
    let mut geometry = Geometry {
        blob,
        triangles: Vec::new(),
        material_ids: BTreeSet::new(),
    };
    if let Some(scene) = glb.default_scene().or_else(|| glb.scenes().next()) {
        let mut queue = scene
            .nodes()
            .map(|node| (node, Mat4::IDENTITY))
            .collect::<Vec<_>>();
        let mut visited = 0;
        while let Some((node, parent)) = queue.pop() {
            visited += 1;
            ensure!(
                visited <= MAX_NODES,
                "GLB scene exceeds the preview node limit"
            );
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                geometry.collect(mesh, world)?;
            }
            queue.extend(node.children().map(|child| (child, world)));
        }
    } else {
        for mesh in glb.meshes() {
            geometry.collect(mesh, Mat4::IDENTITY)?;
        }
    }
    let mesh = make_mesh(geometry.triangles)?;
    let mut material_names = Vec::new();
    let mut maps = Vec::new();
    let mut thumbnails = BTreeMap::new();
    for material in glb.materials().filter(|material| {
        material
            .index()
            .is_some_and(|id| geometry.material_ids.contains(&id))
    }) {
        let index = material.index().unwrap_or_default() + 1;
        let name = material.name().map_or_else(
            || format!("Material {index}"),
            |name| format!("{index} · {name}"),
        );
        let pbr = material.pbr_metallic_roughness();
        let color = pbr.base_color_factor();
        material_names.push(format!(
            "{name} · Base [{:.2}, {:.2}, {:.2}, {:.2}] · Metallic {:.2} · Roughness {:.2}",
            color[0],
            color[1],
            color[2],
            color[3],
            pbr.metallic_factor(),
            pbr.roughness_factor(),
        ));
        let mut external = false;
        let color = pbr.base_color_texture().map(|info| info.texture());
        let mr = pbr.metallic_roughness_texture().map(|info| info.texture());
        for (label, texture, channel) in [
            ("Base color", color.clone(), None),
            ("Base alpha", color, Some(3)),
            ("Metallic", mr.clone(), Some(2)),
            ("Roughness", mr, Some(1)),
            (
                "Occlusion",
                material.occlusion_texture().map(|info| info.texture()),
                Some(0),
            ),
            (
                "Normal",
                material.normal_texture().map(|info| info.texture()),
                None,
            ),
            (
                "Emissive",
                material.emissive_texture().map(|info| info.texture()),
                None,
            ),
        ] {
            let Some(texture) = texture else { continue };
            if maps.len() >= MAX_MAPS {
                break;
            }
            let source = texture.source();
            let Source::View { view, .. } = source.source() else {
                external = true;
                continue;
            };
            let pixels = match thumbnails.entry(source.index()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                    embedded_view(view, blob)
                        .context("Invalid embedded GLB texture")
                        .and_then(decode)
                        .map_err(|error| format!("{error:#}")),
                ),
            };
            match pixels {
                Ok(pixels) => maps.push((
                    format!("{name} · {label}"),
                    channel.map_or_else(|| rgba(pixels), |i| component(pixels, i)),
                )),
                Err(error) => material_names.push(format!("{name} · {label} · {error}")),
            }
        }
        if external {
            material_names.push(format!("{name} · External texture references"));
        }
    }
    if maps.len() == MAX_MAPS {
        material_names.push(format!(
            "Showing up to {MAX_MAPS} embedded material channels"
        ));
    }
    Ok(Loaded {
        geometry: Some(Arc::new(mesh)),
        maps,
        materials: material_names,
    })
}

fn embedded_view<'a>(view: gltf::buffer::View<'_>, blob: &'a [u8]) -> Option<&'a [u8]> {
    if !matches!(view.buffer().source(), buffer::Source::Bin) {
        return None;
    }
    let end = view.offset().checked_add(view.length())?;
    blob.get(view.offset()..end)
}

impl Geometry<'_> {
    fn collect(&mut self, mesh: gltf::Mesh<'_>, world: Mat4) -> Result<()> {
        ensure!(world.is_finite(), "Invalid GLB node transform");
        for primitive in mesh.primitives() {
            if !matches!(
                primitive.mode(),
                Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
            ) {
                continue;
            }
            let positions = primitive
                .get(&gltf::Semantic::Positions)
                .context("GLB primitive is missing positions")?;
            ensure!(
                positions.count() <= MAX_VERTICES,
                "GLB exceeds the preview vertex limit"
            );
            let indices = primitive
                .indices()
                .map_or(positions.count(), |accessor| accessor.count());
            ensure!(
                indices <= MAX_VERTICES,
                "GLB exceeds the preview index limit"
            );
            let reader = primitive.reader(|buffer| {
                matches!(buffer.source(), buffer::Source::Bin).then_some(self.blob)
            });
            let positions = reader
                .read_positions()
                .context("GLB mesh coordinates must be embedded")?
                .map(|point| world.transform_point3(Vec3::from_array(point)).as_dvec3())
                .collect::<Vec<_>>();
            ensure!(
                positions.iter().all(|point| point.is_finite()),
                "GLB contains non-finite positions"
            );
            let indices = if primitive.indices().is_some() {
                reader
                    .read_indices()
                    .context("GLB mesh indices must be embedded")?
                    .into_u32()
                    .collect()
            } else {
                (0..positions.len() as u32).collect::<Vec<_>>()
            };
            let material = primitive.material();
            let base = material.pbr_metallic_roughness().base_color_factor();
            if let Some(id) = material.index() {
                self.material_ids.insert(id);
            }
            let mut add = |[a, b, c]: [u32; 3]| -> Result<()> {
                ensure!(
                    self.triangles.len() < MAX_TRIANGLES,
                    "GLB exceeds the 1,000,000 triangle preview limit"
                );
                let point = |index| {
                    positions
                        .get(index as usize)
                        .copied()
                        .context("GLB triangle index is out of range")
                };
                let points = [point(a)?, point(b)?, point(c)?];
                if points[0] != points[1] && points[1] != points[2] && points[0] != points[2] {
                    self.triangles.push(Triangle { points, base });
                }
                Ok(())
            };
            match primitive.mode() {
                Mode::Triangles => {
                    let (triangles, remainder) = indices.as_chunks::<3>();
                    ensure!(
                        remainder.is_empty(),
                        "GLB triangle index count is incomplete"
                    );
                    for triangle in triangles {
                        add(*triangle)?;
                    }
                }
                Mode::TriangleStrip => {
                    for (i, triangle) in indices.windows(3).enumerate() {
                        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
                        add(if i % 2 == 0 { [a, b, c] } else { [b, a, c] })?;
                    }
                }
                Mode::TriangleFan => {
                    if let Some((first, rest)) = indices.split_first() {
                        for edge in rest.windows(2) {
                            add([*first, edge[0], edge[1]])?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn make_mesh(triangles: Vec<Triangle>) -> Result<Mesh> {
    let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for point in triangles.iter().flat_map(|triangle| triangle.points) {
        min = min.min(point);
        max = max.max(point);
    }
    let center = (max + min) * 0.5;
    let radius = triangles
        .iter()
        .flat_map(|triangle| triangle.points)
        .map(|point| (point - center).length())
        .fold(0.0, f64::max);
    ensure!(
        radius.is_finite() && radius > 0.0,
        "GLB has no visible triangles"
    );
    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    let mut colors = Vec::with_capacity(vertices.capacity());
    let light = DVec3::new(0.48, 0.78, 0.40).normalize();
    for Triangle {
        points: [a, b, c],
        base,
    } in triangles
    {
        let Some(normal) = (b - a).cross(c - a).try_normalize() else {
            continue;
        };
        let shade = (0.32 + 0.68 * normal.dot(light).abs()) as f32;
        vertices.extend([a, b, c].map(|point| ((point - center) / radius).as_vec3().to_array()));
        colors.extend([[base[0] * shade, base[1] * shade, base[2] * shade, 1.0]; 3]);
    }
    ensure!(!vertices.is_empty(), "GLB has no visible triangles");
    Ok(Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vertices)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    fn fixture() -> Vec<u8> {
        let mut chunk = vec![];
        for point in [[-1.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for component in point {
                chunk.extend(component.to_le_bytes());
            }
        }
        let mut packed = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([5, 63, 192, 255]))
            .write_to(&mut packed, image::ImageFormat::Png)
            .unwrap();
        let map = packed.into_inner();
        chunk.extend_from_slice(&map);
        let mut json = serde_json::to_vec(&json!({
            "asset":{"version":"2.0"},
            "scene":0, "scenes":[{"nodes":[0,1]}],
            "nodes":[{"mesh":0},{"mesh":0,"translation":[10,0,0]}],
            "buffers":[{"byteLength":chunk.len()}],
            "bufferViews":[
                {"buffer":0,"byteLength":36,"target":34962},
                {"buffer":0,"byteOffset":36,"byteLength":map.len()}
            ],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
                "min":[-1,0,0],"max":[1,1,0]}],
            "images":[{"bufferView":1,"mimeType":"image/png"}],
            "textures":[{"source":0}],
            "materials":[{"name":"Enamel","pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}}}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}]
        })).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        chunk.resize(chunk.len().next_multiple_of(4), 0);
        let mut glb = b"glTF".to_vec();
        glb.extend(2_u32.to_le_bytes());
        glb.extend(((28 + json.len() + chunk.len()) as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend((chunk.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(chunk);
        glb
    }

    #[test]
    fn glb_preview_uses_scene_transforms_and_named_material_channels() {
        let preview = load(&fixture()).unwrap();
        let mesh = preview.geometry.unwrap();
        let vertices = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        assert_eq!(vertices.len(), 6);
        assert_eq!(vertices.iter().filter(|point| point[0] < -0.6).count(), 3);
        assert_eq!(vertices.iter().filter(|point| point[0] > 0.6).count(), 3);
        assert_eq!(preview.maps.len(), 2);
        assert_eq!(preview.maps[0].0, "1 · Enamel · Metallic");
        assert_eq!(preview.maps[0].1.pixels[0].r(), 192);
        assert_eq!(preview.maps[1].0, "1 · Enamel · Roughness");
        assert_eq!(preview.maps[1].1.pixels[0].r(), 63);
    }
}
