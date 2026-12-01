//! Loading glTF files (`.glb` and `.gltf`).
//!
//! The `gltf` crate does the parsing: it reads the file's JSON description,
//! hands back the raw binary buffers and decodes the embedded images. This
//! module walks what it found and turns it into a [`Model`]:
//!
//! - **Scene and nodes.** A glTF file is a tree of "nodes". Each node can
//!   carry a mesh and a placement (move, rotate, scale) relative to its
//!   parent. A car might be one body node with four wheel nodes that all
//!   reuse the same wheel mesh. The tree is flattened here: every mesh is
//!   copied into place, so the renderer never sees nodes.
//! - **Primitives.** A glTF mesh is a list of "primitives", each a triangle
//!   list with one material. Each becomes one [`Mesh`].
//! - **Materials.** Only the base colour is used: a colour factor, and
//!   optionally a texture it multiplies.

use std::collections::HashMap;
use std::path::Path;

use gltf::image::Format;
use gltf::mesh::Mode;
use gltf::texture::WrappingMode;

use crate::math::{Mat4, Vec2, Vec3, vec2, vec3};
use crate::model::{Material, Mesh, Model, Vertex, flat_shaded};
use crate::texture::{Texture, Wrap};

/// Deeper node trees than this are treated as broken.
const MAX_DEPTH: usize = 128;

pub fn load_path(path: &Path) -> Result<Model, String> {
    let (document, buffers, images) = gltf::import(path).map_err(|e| e.to_string())?;
    build(&document, &buffers, &images)
}

/// Load a `.glb` held in memory.
pub fn load_slice(bytes: &[u8]) -> Result<Model, String> {
    let (document, buffers, images) = gltf::import_slice(bytes).map_err(|e| e.to_string())?;
    build(&document, &buffers, &images)
}

struct Builder<'a> {
    buffers: &'a [gltf::buffer::Data],
    images: &'a [gltf::image::Data],
    model: Model,
    /// Index of the material used by primitives that name none.
    default_material: usize,
    /// (image index, wrap) -> index into `model.textures`.
    textures: HashMap<(usize, Wrap, Wrap), Option<usize>>,
}

fn build(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
) -> Result<Model, String> {
    let mut b = Builder { buffers, images, model: Model::default(), default_material: 0, textures: HashMap::new() };
    for material in document.materials() {
        let m = b.material(&material);
        b.model.materials.push(m);
    }
    b.default_material = b.model.materials.len();
    b.model.materials.push(Material::default());

    // A file may hold several scenes; show the one it marks as default.
    match document.default_scene().or_else(|| document.scenes().next()) {
        Some(scene) => {
            for node in scene.nodes() {
                b.node(&node, Mat4::IDENTITY, 0);
            }
        }
        // No scene at all: show every mesh where it was modelled.
        None => {
            for mesh in document.meshes() {
                b.mesh(&mesh, Mat4::IDENTITY);
            }
        }
    }
    Ok(b.model)
}

impl Builder<'_> {
    fn material(&mut self, material: &gltf::Material) -> Material {
        let pbr = material.pbr_metallic_roughness();
        let texture = pbr.base_color_texture().and_then(|info| {
            let texture = info.texture();
            let sampler = texture.sampler();
            self.texture(texture.source().index(), wrap(sampler.wrap_s()), wrap(sampler.wrap_t()))
        });
        Material {
            base_color: pbr.base_color_factor(),
            texture,
            double_sided: material.double_sided(),
            alpha_cutoff: match material.alpha_mode() {
                gltf::material::AlphaMode::Mask => Some(material.alpha_cutoff().unwrap_or(0.5)),
                _ => None,
            },
        }
    }

    /// Convert an image to a texture the first time it is needed.
    fn texture(&mut self, image: usize, wrap_u: Wrap, wrap_v: Wrap) -> Option<usize> {
        if let Some(&known) = self.textures.get(&(image, wrap_u, wrap_v)) {
            return known;
        }
        let index = self.images.get(image).and_then(rgba8).map(|(width, height, texels)| {
            let mut texture = Texture::from_rgba8(width, height, texels);
            texture.wrap_u = wrap_u;
            texture.wrap_v = wrap_v;
            self.model.textures.push(texture);
            self.model.textures.len() - 1
        });
        self.textures.insert((image, wrap_u, wrap_v), index);
        index
    }

    fn node(&mut self, node: &gltf::Node, parent: Mat4, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        // A child's placement is relative to its parent, so the parent's
        // matrix goes on the left: child first, then parent.
        let local = Mat4 { cols: node.transform().matrix() };
        let world = parent * local;
        if let Some(mesh) = node.mesh() {
            self.mesh(&mesh, world);
        }
        for child in node.children() {
            self.node(&child, world, depth + 1);
        }
    }

    fn mesh(&mut self, mesh: &gltf::Mesh, world: Mat4) {
        // A matrix that squashes the mesh flat leaves nothing to draw.
        let Some(normal_matrix) = world.normal_matrix() else { return };
        let mirrored = world.determinant3() < 0.0;

        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| self.buffers.get(buffer.index()).map(|d| &d.0[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<Vec3> =
                positions.map(|p| world.transform_point(vec3(p[0], p[1], p[2]))).collect();

            let listed: Vec<u32> = match reader.read_indices() {
                Some(indices) => indices.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            let Some(mut indices) = triangle_list(primitive.mode(), &listed) else { continue };
            indices.retain_triangles_within(positions.len());
            if mirrored {
                // A mirror image has its corners in the opposite order. Swap
                // two corners of each triangle so the front stays the front.
                for tri in indices.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }

            let material = primitive.material();
            // A material may ask for a second set of texture coordinates.
            let uv_set = material.pbr_metallic_roughness().base_color_texture().map_or(0, |info| info.tex_coord());
            let uvs: Option<Vec<Vec2>> =
                reader.read_tex_coords(uv_set).map(|t| t.into_f32().map(|uv| vec2(uv[0], uv[1])).collect());
            let normals: Option<Vec<Vec3>> = reader
                .read_normals()
                .map(|n| n.map(|n| normal_matrix.transform_dir(vec3(n[0], n[1], n[2])).normalized()).collect());

            let (vertices, indices) = match normals {
                Some(normals) if normals.len() == positions.len() => {
                    let vertices = positions
                        .iter()
                        .zip(&normals)
                        .enumerate()
                        .map(|(i, (&pos, &normal))| Vertex {
                            pos,
                            normal,
                            uv: uvs.as_ref().and_then(|u| u.get(i)).copied().unwrap_or_default(),
                        })
                        .collect();
                    (vertices, indices)
                }
                _ => flat_shaded(&positions, uvs.as_deref(), &indices),
            };
            if indices.is_empty() {
                continue;
            }
            let material = material.index().unwrap_or(self.default_material);
            self.model.meshes.push(Mesh { vertices, indices, material });
        }
    }
}

trait RetainTriangles {
    fn retain_triangles_within(&mut self, vertex_count: usize);
}

impl RetainTriangles for Vec<u32> {
    /// Drop triangles that refer to vertices the file does not have.
    fn retain_triangles_within(&mut self, vertex_count: usize) {
        let kept: Vec<u32> = self
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| tri.iter().all(|&i| (i as usize) < vertex_count))
            .flatten()
            .copied()
            .collect();
        *self = kept;
    }
}

/// Rewrite strips and fans as a plain list of triangles. `None` for points
/// and lines, which are not drawn.
fn triangle_list(mode: Mode, indices: &[u32]) -> Option<Vec<u32>> {
    match mode {
        Mode::Triangles => Some(indices[..indices.len() / 3 * 3].to_vec()),
        Mode::TriangleStrip => Some(
            indices
                .windows(3)
                .enumerate()
                // Every other triangle of a strip is listed backwards.
                .flat_map(|(i, w)| if i % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] })
                .collect(),
        ),
        Mode::TriangleFan => Some(indices.windows(2).skip(1).flat_map(|w| [indices[0], w[0], w[1]]).collect()),
        _ => None,
    }
}

fn wrap(mode: WrappingMode) -> Wrap {
    match mode {
        WrappingMode::Repeat => Wrap::Repeat,
        WrappingMode::MirroredRepeat => Wrap::Mirror,
        WrappingMode::ClampToEdge => Wrap::Clamp,
    }
}

/// Convert a decoded image to RGBA bytes. `None` for the floating-point
/// formats, which base-colour textures do not use.
fn rgba8(image: &gltf::image::Data) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    let (width, height) = (image.width as usize, image.height as usize);
    let p = &image.pixels;
    // 16-bit channels are stored low byte first; keep the high byte.
    let texels: Vec<[u8; 4]> = match image.format {
        Format::R8 => p.iter().map(|&g| [g, g, g, 255]).collect(),
        Format::R8G8 => p.as_chunks::<2>().0.iter().map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        Format::R8G8B8 => p.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
        Format::R8G8B8A8 => p.as_chunks::<4>().0.to_vec(),
        Format::R16 => p.as_chunks::<2>().0.iter().map(|c| [c[1], c[1], c[1], 255]).collect(),
        Format::R16G16 => p.as_chunks::<4>().0.iter().map(|c| [c[1], c[1], c[1], c[3]]).collect(),
        Format::R16G16B16 => p.as_chunks::<6>().0.iter().map(|c| [c[1], c[3], c[5], 255]).collect(),
        Format::R16G16B16A16 => p.as_chunks::<8>().0.iter().map(|c| [c[1], c[3], c[5], c[7]]).collect(),
        _ => return None,
    };
    (width > 0 && height > 0 && texels.len() == width * height).then_some((width, height, texels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::linear_to_srgb;

    /// Wrap a JSON description and a binary buffer in the .glb container:
    /// a 12-byte header, then two chunks, each padded to a multiple of 4.
    fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json = json.as_bytes().to_vec();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bin = bin.to_vec();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend((total as u32).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        out
    }

    fn floats(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// One triangle in the z = 0 plane, anticlockwise seen from +Z.
    const TRIANGLE: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    /// A .glb holding `TRIANGLE` with positions only. `nodes` and
    /// `materials` are JSON fragments; `primitive_extra` is added to the
    /// primitive (for example `,"material":0`).
    fn triangle_glb(nodes: &str, scene_nodes: &str, materials: &str, primitive_extra: &str) -> Vec<u8> {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{scene_nodes}]}}],
            "nodes":[{nodes}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}{primitive_extra}}}]}}],
            "materials":[{materials}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}}],
            "buffers":[{{"byteLength":36}}]}}"#
        );
        glb(&json, &floats(&TRIANGLE))
    }

    fn positions(mesh: &Mesh) -> Vec<Vec3> {
        mesh.indices.iter().map(|&i| mesh.vertices[i as usize].pos).collect()
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    /// The direction a triangle faces according to the order of its corners.
    fn winding_normal(mesh: &Mesh) -> Vec3 {
        let p = positions(mesh);
        (p[1] - p[0]).cross(p[2] - p[0]).normalized()
    }

    #[test]
    fn node_scale_and_translation_are_applied_to_the_positions() {
        let bytes = triangle_glb(
            r#"{"mesh":0,"translation":[10,0,0],"scale":[2,2,2]}"#,
            "0",
            r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]},"doubleSided":true}"#,
            r#","material":0"#,
        );
        let model = load_slice(&bytes).unwrap();
        assert_eq!(model.triangle_count(), 1);
        let mesh = &model.meshes[0];
        // Scale happens first, then the move: (1,0,0) -> (2,0,0) -> (12,0,0).
        assert_eq!(positions(mesh), [vec3(10.0, 0.0, 0.0), vec3(12.0, 0.0, 0.0), vec3(10.0, 2.0, 0.0)]);
        let material = &model.materials[mesh.material];
        assert_eq!(material.base_color, [1.0, 0.0, 0.0, 1.0]);
        assert!(material.double_sided);
        assert_eq!(material.texture, None);
    }

    #[test]
    fn missing_normals_are_replaced_by_the_triangle_s_own_direction() {
        let bytes = triangle_glb(r#"{"mesh":0}"#, "0", "{}", "");
        let model = load_slice(&bytes).unwrap();
        for v in &model.meshes[0].vertices {
            assert_eq!(v.normal, vec3(0.0, 0.0, 1.0));
        }
    }

    #[test]
    fn a_child_node_is_placed_relative_to_its_parent() {
        // Parent: quarter turn about Y. Child: move 5 along its own X.
        // The child's X axis points along world -Z after the parent's turn,
        // so the triangle's first corner must land at (0, 0, -5).
        let half = std::f32::consts::FRAC_PI_4;
        let nodes = format!(
            r#"{{"children":[1],"rotation":[0,{},0,{}]}},{{"mesh":0,"translation":[5,0,0]}}"#,
            half.sin(),
            half.cos()
        );
        let model = load_slice(&triangle_glb(&nodes, "0", "{}", "")).unwrap();
        let p = positions(&model.meshes[0]);
        assert!(close(p[0], vec3(0.0, 0.0, -5.0)), "{:?}", p[0]);
        assert!(close(p[1], vec3(0.0, 0.0, -6.0)), "{:?}", p[1]);
        assert!(close(p[2], vec3(0.0, 1.0, -5.0)), "{:?}", p[2]);
        // The flat normal turns with it: +Z becomes +X.
        assert!(close(model.meshes[0].vertices[0].normal, vec3(1.0, 0.0, 0.0)));
    }

    #[test]
    fn a_mesh_used_by_two_nodes_appears_twice() {
        let nodes = r#"{"mesh":0},{"mesh":0,"translation":[0,0,7]}"#;
        let model = load_slice(&triangle_glb(nodes, "0,1", "{}", "")).unwrap();
        assert_eq!(model.triangle_count(), 2);
        assert_eq!(positions(&model.meshes[1])[0], vec3(0.0, 0.0, 7.0));
    }

    #[test]
    fn nodes_outside_the_scene_are_not_loaded() {
        let nodes = r#"{"mesh":0},{"mesh":0,"translation":[0,0,7]}"#;
        let model = load_slice(&triangle_glb(nodes, "1", "{}", "")).unwrap();
        assert_eq!(model.triangle_count(), 1);
        assert_eq!(positions(&model.meshes[0])[0], vec3(0.0, 0.0, 7.0));
    }

    #[test]
    fn a_mirrored_node_keeps_the_front_of_the_triangle_at_the_front() {
        // Mirroring in X does not change which way a triangle in the z = 0
        // plane should face (+Z), but it reverses the order of its corners.
        let bytes = triangle_glb(r#"{"mesh":0,"scale":[-1,1,1]}"#, "0", "{}", "");
        let model = load_slice(&bytes).unwrap();
        let mesh = &model.meshes[0];
        assert!(positions(mesh).contains(&vec3(-1.0, 0.0, 0.0)), "the mirror itself was applied");
        assert!(close(winding_normal(mesh), vec3(0.0, 0.0, 1.0)), "{:?}", winding_normal(mesh));
        assert!(close(mesh.vertices[0].normal, vec3(0.0, 0.0, 1.0)));
    }

    /// Two triangles forming a unit square, with normals, texture
    /// coordinates, 16-bit indices and an embedded PNG texture.
    fn textured_square_glb(png: &[u8], sampler: &str) -> Vec<u8> {
        let mut bin = Vec::new();
        // Corners: bottom-left, bottom-right, top-right, top-left.
        bin.extend(floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0])); // 0..48
        bin.extend(floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0])); // 48..96
        bin.extend(floats(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0])); // 96..128
        bin.extend([0u16, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes())); // 128..140
        let png_at = bin.len();
        bin.extend(png);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"baseColorFactor":[1,1,1,1]}},
                          "alphaMode":"MASK","alphaCutoff":0.25}}],
            "textures":[{{"source":0,"sampler":0}}],
            "samplers":[{sampler}],
            "images":[{{"bufferView":4,"mimeType":"image/png"}}],
            "accessors":[
              {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
              {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
              {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
              {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}],
            "bufferViews":[
              {{"buffer":0,"byteOffset":0,"byteLength":48}},
              {{"buffer":0,"byteOffset":48,"byteLength":48}},
              {{"buffer":0,"byteOffset":96,"byteLength":32}},
              {{"buffer":0,"byteOffset":128,"byteLength":12}},
              {{"buffer":0,"byteOffset":{png_at},"byteLength":{}}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            png.len(),
            bin.len()
        );
        glb(&json, &bin)
    }

    /// A 2x2 PNG: red, green on the top row; blue, white on the bottom.
    fn four_colour_png() -> Vec<u8> {
        let pixels = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let mut out = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(&mut out, &pixels, 2, 2, image::ColorType::Rgb8, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn an_embedded_texture_is_decoded_and_attached_to_its_material() {
        let model = load_slice(&textured_square_glb(&four_colour_png(), r#"{"wrapS":33071,"wrapT":33648}"#)).unwrap();
        assert_eq!(model.triangle_count(), 2);
        let mesh = &model.meshes[0];
        assert_eq!(mesh.vertices.len(), 4, "shared corners stay shared when the file has normals");
        let material = &model.materials[mesh.material];
        assert_eq!(material.alpha_cutoff, Some(0.25));
        let texture = &model.textures[material.texture.expect("material has a texture")];
        assert_eq!((texture.wrap_u, texture.wrap_v), (Wrap::Clamp, Wrap::Mirror));
        let rgb = |u: f32, v: f32| {
            let c = texture.sample(u, v, 0);
            [linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2])]
        };
        assert_eq!(rgb(0.25, 0.25), [255, 0, 0], "top-left of the picture");
        assert_eq!(rgb(0.75, 0.25), [0, 255, 0], "top-right");
        assert_eq!(rgb(0.25, 0.75), [0, 0, 255], "bottom-left");
        // The top-left corner of the square (vertex 3) shows the top-left of
        // the picture.
        assert_eq!(mesh.vertices[3].uv, vec2(0.0, 0.0));
        assert_eq!(mesh.vertices[1].uv, vec2(1.0, 1.0));
    }

    #[test]
    fn strips_and_fans_become_the_same_triangles_as_a_list() {
        // A square as corners 0-1-2-3 going round.
        assert_eq!(triangle_list(Mode::TriangleFan, &[0, 1, 2, 3]), Some(vec![0, 1, 2, 0, 2, 3]));
        // A strip zig-zags: 0-1-3-2 covers the same square, and its second
        // triangle is flipped back to anticlockwise.
        assert_eq!(triangle_list(Mode::TriangleStrip, &[0, 1, 3, 2]), Some(vec![0, 1, 3, 3, 1, 2]));
        assert_eq!(triangle_list(Mode::Lines, &[0, 1, 2, 3]), None);
        assert_eq!(triangle_list(Mode::Triangles, &[0, 1, 2, 3]), Some(vec![0, 1, 2]), "a trailing partial triangle is dropped");
    }

    #[test]
    fn a_file_that_is_not_gltf_is_an_error_not_a_crash() {
        assert!(load_slice(b"<html>404 not found</html>").is_err());
        assert!(load_slice(b"").is_err());
        let mut truncated = triangle_glb(r#"{"mesh":0}"#, "0", "{}", "");
        truncated.truncate(truncated.len() - 20);
        assert!(load_slice(&truncated).is_err());
    }
}
