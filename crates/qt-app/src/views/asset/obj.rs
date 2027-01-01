//! Static, self-contained Wavefront geometry. Materials, groups and texture
//! paths are intentionally inert. No scene loader or path resolver is involved.
use anyhow::{Context, Result, bail, ensure};
use bevy::{
    asset::RenderAssetUsages,
    math::DVec3,
    prelude::{Mesh, Vec3},
    render::render_resource::PrimitiveTopology,
};

pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRIANGLES: usize = 65_536;

#[derive(Clone, Copy)]
struct Vertex {
    position: DVec3,
    color: Vec3,
}

fn vertex(mut fields: std::str::SplitWhitespace<'_>) -> Result<Vertex> {
    let mut next = || {
        fields
            .next()
            .context("Missing coordinate")?
            .parse::<f64>()
            .context("Invalid number")
    };
    let position = DVec3::new(next()?, next()?, next()?);
    ensure!(
        position.is_finite() && position.abs().max_element() <= 1e12,
        "Invalid coordinate"
    );
    let color = match fields.clone().count() {
        0 => Vec3::new(0.29, 0.74, 0.61),
        1 => {
            ensure!(
                fields.next().is_some_and(|s| s.parse::<f64>() == Ok(1.)),
                "Expected XYZ or XYZ RGB"
            );
            Vec3::new(0.29, 0.74, 0.61)
        }
        3 => {
            let mut number = || {
                fields
                    .next()
                    .context("Missing color")?
                    .parse::<f32>()
                    .context("Invalid color")
            };
            let rgb = Vec3::new(number()?, number()?, number()?);
            ensure!(
                rgb.is_finite() && rgb.min_element() >= 0. && rgb.max_element() <= 1.,
                "Expected RGB values from 0 to 1"
            );
            rgb
        }
        _ => bail!("Expected XYZ or XYZ RGB"),
    };
    Ok(Vertex { position, color })
}

fn index(field: &str, count: usize) -> Result<usize> {
    let mut parts = field.split('/');
    let n = parts
        .next()
        .context("Missing index")?
        .parse::<i64>()
        .context("Invalid vertex index")?;
    if let Some(texture) = parts.next() {
        let normal = parts.next();
        ensure!(
            parts.next().is_none() && (!texture.is_empty() || normal.is_some()),
            "Invalid face syntax"
        );
        for part in std::iter::once(texture)
            .filter(|s| !s.is_empty())
            .chain(normal)
        {
            ensure!(
                part.parse::<i64>().is_ok_and(|v| v != 0),
                "Invalid attribute index"
            );
        }
    }
    let resolved = if n < 0 { count as i64 + n } else { n - 1 };
    ensure!(
        (0..count as i64).contains(&resolved),
        "Vertex index out of bounds"
    );
    Ok(resolved as usize)
}

pub(super) fn parse(text: &str) -> Result<Mesh> {
    ensure!(text.len() <= MAX_BYTES, "OBJ exceeds 4 MiB");
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = -min;
    for (line, raw) in text.lines().enumerate() {
        let mut fields = raw.split('#').next().unwrap_or_default().split_whitespace();
        match fields.next() {
            Some("v") => {
                ensure!(vertices.len() < 131_072, "Too many vertices");
                vertices.push(vertex(fields).with_context(|| format!("Line {}", line + 1))?);
            }
            Some("f") => {
                let face = fields
                    .take(33)
                    .map(|part| index(part, vertices.len()))
                    .collect::<Result<Vec<_>>>()
                    .with_context(|| format!("Line {}", line + 1))?;
                ensure!(
                    (3..=32).contains(&face.len()),
                    "Line {} needs 3–32 corners",
                    line + 1
                );
                ensure!(
                    triangles.len() + face.len() - 2 <= MAX_TRIANGLES,
                    "OBJ exceeds 65,536 triangles"
                );
                let a = face[0];
                let mut direction = None;
                for edge in face[1..].windows(2) {
                    let [b, c] = [edge[0], edge[1]];
                    let origin = vertices[a].position;
                    let normal = (vertices[b].position - origin)
                        .cross(vertices[c].position - origin)
                        .try_normalize()
                        .with_context(|| format!("Degenerate face on line {}", line + 1))?;
                    ensure!(
                        direction.is_none_or(|n: DVec3| n.dot(normal) > 0.999),
                        "Triangulate face on line {}",
                        line + 1
                    );
                    direction = Some(normal);
                    triangles.push(([a, b, c], normal.as_vec3()));
                }
                // A triangle fan also accepts some self-crossing outlines.
                // Require all other corners on the inside of every edge.
                if face.len() > 3
                    && let Some(normal) = direction
                {
                    for (i, j) in face.iter().zip(face.iter().cycle().skip(1)) {
                        let first = vertices[*i].position;
                        let inward = normal.cross(vertices[*j].position - first);
                        ensure!(
                            face.iter().all(|k| k == i
                                || k == j
                                || inward.dot(vertices[*k].position - first) > 0.),
                            "Triangulate face on line {}",
                            line + 1
                        );
                    }
                }
                for i in face {
                    min = min.min(vertices[i].position);
                    max = max.max(vertices[i].position);
                }
            }
            _ => {}
        }
    }
    ensure!(
        !triangles.is_empty(),
        "No faces. Open an OBJ with vertices and faces."
    );
    let center = (min + max) * 0.5;
    let radius = triangles
        .iter()
        .flat_map(|(ids, _)| ids.iter())
        .map(|i| (vertices[*i].position - center).length())
        .fold(0., f64::max);
    ensure!(radius.is_finite() && radius > 0., "Empty mesh bounds");
    let mut positions = Vec::with_capacity(triangles.len() * 3);
    let mut colors = Vec::with_capacity(positions.capacity());
    let mut normals = Vec::with_capacity(positions.capacity());
    let light = Vec3::new(-0.5, 0.85, 0.38).normalize();
    for (ids, normal) in triangles {
        let shade = 0.35 + 0.65 * normal.dot(light).max(0.);
        for i in ids {
            let v = vertices[i];
            positions.push(((v.position - center) / radius).as_vec3().to_array());
            normals.push(normal.to_array());
            colors.push((v.color * shade).extend(1.).to_array());
        }
    }
    Ok(Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn relative_faces_ignore_external_materials_and_fit_even_with_unused_outliers() {
        let mesh = parse("mtllib ../not-read.mtl\nv 1e11 0 0\nv 2 0 0\nv 4 0 0\nv 4 2 0\nv 2 2 0\nf -4//1 -3//2 -2//3 -1//4 # quad").unwrap();
        let Some(VertexAttributeValues::Float32x3(points)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing positions")
        };
        assert_eq!(points.len(), 6);
        assert!(
            points
                .iter()
                .all(|p| (Vec3::from_array(*p).length() - 1.).abs() < 1e-5)
        );
    }

    #[test]
    fn rejects_damaged_nonfinite_and_excessive_geometry() {
        let base = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
        for invalid in [
            "v NaN 0 0",
            "v 1e99 0 0",
            "v 0 0 0 -1 1 1",
            "f 1 2 0",
            "f 1 2 -4",
            "f 1 2 4",
            "f 1 2 1",
            "f 1/ 2 3",
            "f 1 2 3//x",
        ] {
            assert!(
                parse(&format!("{base}f 1 2 3\n{invalid}")).is_err(),
                "{invalid}"
            );
        }
        assert!(parse(&format!("{base}{}", "f 1 2 3\n".repeat(MAX_TRIANGLES + 1))).is_err());
        assert!(parse(&format!("{base}f 1 2 3\n#{}", " ".repeat(MAX_BYTES))).is_err());
    }

    #[test]
    fn headland_sample_has_complete_finite_vertex_attributes() {
        let mesh = parse(include_str!(
            "../../../../../docs/workspace-examples/headland.obj"
        ))
        .unwrap();
        assert_eq!(mesh.count_vertices(), 1004 * 3);
        for attr in [
            Mesh::ATTRIBUTE_POSITION,
            Mesh::ATTRIBUTE_NORMAL,
            Mesh::ATTRIBUTE_COLOR,
        ] {
            assert_eq!(mesh.attribute(attr).unwrap().len(), mesh.count_vertices());
        }
    }
}
