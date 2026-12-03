//! Loading glTF files (`.glb` and `.gltf`).
//!
//! The `gltf` crate reads the file's JSON description and finds the binary
//! part of a `.glb`. This module fetches the data that description points
//! to, decodes the pictures it needs and turns the whole into a [`Model`]:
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
//!
//! The `gltf` crate is used only to understand the file. The `.bin` files
//! and pictures a `.gltf` names are read here, through [`linked::read`],
//! which refuses names that point at network shares or devices. Only the
//! pictures used as base colours are decoded.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use gltf::mesh::Mode;
use gltf::texture::WrappingMode;

use super::{MAX_TRIANGLES, MAX_VERTICES, linked, too_many_triangles};
use crate::math::{Mat4, Vec2, Vec3, vec2, vec3};
use crate::model::{Material, Mesh, Model, Vertex, flat_shaded};
use crate::texture::{MAX_PICTURES, MAX_TOTAL_TEXELS, Texture, Wrap};

/// Deeper node trees than this are treated as broken.
const MAX_DEPTH: usize = 128;
/// Node visits allowed, counting every copy. A node that lists itself as
/// its own child would otherwise be visited 2^128 times.
const MAX_NODE_VISITS: usize = 1_000_000;
/// Mesh parts ("primitives") placed, counting every copy, including points
/// and lines that are skipped. A looping node whose mesh has thousands of
/// parts would otherwise take minutes while staying under the node limit.
const MAX_PRIMITIVE_PLACEMENTS: usize = 1_000_000;

/// Load a `.glb` or `.gltf` file. Files it names are looked for beside it.
pub fn load_path(path: &Path) -> Result<Model, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    load(&bytes, path.parent())
}

/// Load a `.glb` held in memory. Any other file it names is refused.
pub fn load_slice(bytes: &[u8]) -> Result<Model, String> {
    load(bytes, None)
}

fn load(bytes: &[u8], folder: Option<&Path>) -> Result<Model, String> {
    // The gltf crate panics on some malformed files instead of returning an
    // error (an index past the end of a list, a buffer shorter than an
    // accessor claims). Treat that as the broken file it is.
    match quietly(|| read_and_build(bytes, folder)) {
        Ok(result) => result,
        Err(_) => Err("the file is malformed (the glTF reader gave up on it)".into()),
    }
}

/// Run `f`, turning a panic into `Err` without the usual panic message.
fn quietly<T>(f: impl FnOnce() -> T) -> std::thread::Result<T> {
    use std::cell::Cell;
    thread_local!(static QUIET: Cell<bool> = const { Cell::new(false) });
    // The panic hook is shared by all threads, so it is set once and asks
    // the panicking thread whether it is inside `quietly`.
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.get() {
                default(info);
            }
        }));
    });
    let was_quiet = QUIET.replace(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    QUIET.set(was_quiet);
    result
}

fn read_and_build(bytes: &[u8], folder: Option<&Path>) -> Result<Model, String> {
    let gltf::Gltf { document, mut blob } = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut buffers = Vec::new();
    for buffer in document.buffers() {
        let mut data = match buffer.source() {
            gltf::buffer::Source::Bin => blob.take().ok_or("the .glb file has no binary chunk")?,
            gltf::buffer::Source::Uri(uri) => {
                read_uri(uri, folder).map_err(|e| format!("buffer {}: {e}", buffer.index()))?
            }
        };
        if data.len() < buffer.length() {
            return Err(format!("buffer {} is shorter than the file says", buffer.index()));
        }
        // Padded like the gltf crate's own loader does.
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
        buffers.push(data);
    }
    build(&document, &buffers, folder)
}

/// The bytes a glTF `uri` stands for: data written into the URI itself
/// (`data:...;base64,...`), or a file beside the model.
fn read_uri(uri: &str, folder: Option<&Path>) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (_, encoded) = data.split_once(";base64,").ok_or("only base64 data URIs are understood")?;
        return base64(encoded).ok_or_else(|| "bad base64 data".into());
    }
    let folder = folder.ok_or("names another file, which a model held in memory cannot do")?;
    // URIs write some characters in code: a space is %20.
    let name = percent_decode(uri).ok_or_else(|| format!("{uri:?} is not a valid file name"))?;
    linked::read(folder, &name)
}

/// Undo %XX codes. `None` if they spell something that is not UTF-8.
fn percent_decode(uri: &str) -> Option<String> {
    let mut out = Vec::with_capacity(uri.len());
    let mut rest = uri.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let code = tail.get(..2).and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match (first, code) {
            (b'%', Some(byte)) => {
                out.push(byte);
                rest = &tail[2..];
            }
            // A lone % is kept as it is.
            _ => {
                out.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Decode standard base64 (`A-Z a-z 0-9 + /`, `=` padding).
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        // Each character carries 6 bits; every 8 collected make a byte.
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

struct Builder<'a> {
    document: &'a gltf::Document,
    buffers: &'a [Vec<u8>],
    /// Where files named by pictures are looked for.
    folder: Option<&'a Path>,
    model: Model,
    /// Index of the material used by primitives that name none.
    default_material: usize,
    /// (image index, wrap) -> index into `model.textures`, or `None` for a
    /// picture left out because the model's pictures were already too large.
    textures: HashMap<(usize, Wrap, Wrap), Option<usize>>,
    /// What is left of the limits on the whole model.
    triangles_left: usize,
    vertices_left: usize,
    nodes_left: usize,
    primitives_left: usize,
    texels_left: usize,
}

fn build(document: &gltf::Document, buffers: &[Vec<u8>], folder: Option<&Path>) -> Result<Model, String> {
    let mut b = Builder {
        document,
        buffers,
        folder,
        model: Model::default(),
        default_material: 0,
        textures: HashMap::new(),
        triangles_left: MAX_TRIANGLES,
        vertices_left: MAX_VERTICES,
        nodes_left: MAX_NODE_VISITS,
        primitives_left: MAX_PRIMITIVE_PLACEMENTS,
        texels_left: MAX_TOTAL_TEXELS,
    };
    for material in document.materials() {
        let m = b.material(&material)?;
        b.model.materials.push(m);
    }
    b.default_material = b.model.materials.len();
    b.model.materials.push(Material::default());

    // A file may hold several scenes; show the one it marks as default.
    match document.default_scene().or_else(|| document.scenes().next()) {
        Some(scene) => {
            for node in scene.nodes() {
                b.node(&node, Mat4::IDENTITY, 0)?;
            }
        }
        // No scene at all: show every mesh where it was modelled.
        None => {
            for mesh in document.meshes() {
                b.mesh(&mesh, Mat4::IDENTITY)?;
            }
        }
    }
    Ok(b.model)
}

impl Builder<'_> {
    fn material(&mut self, material: &gltf::Material) -> Result<Material, String> {
        let pbr = material.pbr_metallic_roughness();
        let texture = match pbr.base_color_texture() {
            Some(info) => {
                let texture = info.texture();
                let sampler = texture.sampler();
                self.texture(texture.source().index(), wrap(sampler.wrap_s()), wrap(sampler.wrap_t()))?
            }
            None => None,
        };
        Ok(Material {
            base_color: pbr.base_color_factor(),
            texture,
            double_sided: material.double_sided(),
            alpha_cutoff: match material.alpha_mode() {
                gltf::material::AlphaMode::Mask => Some(material.alpha_cutoff().unwrap_or(0.5)),
                _ => None,
            },
        })
    }

    /// Decode a picture into a texture the first time it is needed. `None`
    /// when the model's pictures together are too large to take this one too,
    /// or when [`MAX_PICTURES`] others came first.
    fn texture(&mut self, image: usize, wrap_u: Wrap, wrap_v: Wrap) -> Result<Option<usize>, String> {
        if let Some(&known) = self.textures.get(&(image, wrap_u, wrap_v)) {
            return Ok(known);
        }
        if self.textures.len() >= MAX_PICTURES {
            return Ok(None);
        }
        let bad = |e: String| format!("image {image}: {e}");
        let source = self.document.images().nth(image).ok_or_else(|| bad("missing".into()))?.source();
        let bytes: Cow<[u8]> = match source {
            gltf::image::Source::View { view, .. } => {
                let range = view.offset()..view.offset().saturating_add(view.length());
                let bytes = self.buffers.get(view.buffer().index()).and_then(|b| b.get(range));
                Cow::Borrowed(bytes.ok_or_else(|| bad("its data lies outside its buffer".into()))?)
            }
            gltf::image::Source::Uri { uri, .. } => Cow::Owned(read_uri(uri, self.folder).map_err(bad)?),
        };
        let index = Texture::decode(&bytes, &mut self.texels_left).map_err(bad)?.map(|mut texture| {
            texture.wrap_u = wrap_u;
            texture.wrap_v = wrap_v;
            self.model.textures.push(texture);
            self.model.textures.len() - 1
        });
        self.textures.insert((image, wrap_u, wrap_v), index);
        Ok(index)
    }

    fn node(&mut self, node: &gltf::Node, parent: Mat4, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        self.nodes_left = self.nodes_left.checked_sub(1).ok_or_else(|| {
            format!("the scene places more than {MAX_NODE_VISITS} nodes (its node tree may loop back on itself)")
        })?;
        // A child's placement is relative to its parent, so the parent's
        // matrix goes on the left: child first, then parent.
        let local = Mat4 { cols: node.transform().matrix() };
        let world = parent * local;
        if let Some(mesh) = node.mesh() {
            self.mesh(&mesh, world)?;
        }
        for child in node.children() {
            self.node(&child, world, depth + 1)?;
        }
        Ok(())
    }

    fn mesh(&mut self, mesh: &gltf::Mesh, world: Mat4) -> Result<(), String> {
        // A matrix that squashes the mesh flat leaves nothing to draw.
        let Some(normal_matrix) = world.normal_matrix() else { return Ok(()) };
        let mirrored = world.determinant3() < 0.0;

        for primitive in mesh.primitives() {
            self.primitives_left = self.primitives_left.checked_sub(1).ok_or_else(|| {
                format!(
                    "the scene places more than {MAX_PRIMITIVE_PLACEMENTS} mesh parts \
                     (its node tree may loop back on itself)"
                )
            })?;
            // Check the sizes the file states before reading anything: a
            // file of a few hundred bytes can claim billions of vertices.
            let vertices = primitive.attributes().map(|(_, a)| a.count()).max().unwrap_or(0);
            let corners = primitive.indices().map_or(vertices, |a| a.count());
            let triangles = match primitive.mode() {
                Mode::Triangles => corners / 3,
                Mode::TriangleStrip | Mode::TriangleFan => corners.saturating_sub(2),
                _ => continue,
            };
            self.vertices_left = self
                .vertices_left
                .checked_sub(vertices)
                .ok_or_else(|| format!("the model has more than {MAX_VERTICES} vertices"))?;
            self.triangles_left = self.triangles_left.checked_sub(triangles).ok_or_else(too_many_triangles)?;

            let reader = primitive.reader(|buffer| self.buffers.get(buffer.index()).map(|d| &d[..]));
            let Some(positions) = reader.read_positions() else { continue };
            let positions: Vec<Vec3> = positions.map(|p| world.transform_point(vec3(p[0], p[1], p[2]))).collect();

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
        Ok(())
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
        image::write_buffer_with_format(&mut out, &pixels, 2, 2, image::ColorType::Rgb8, image::ImageFormat::Png)
            .unwrap();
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
    fn pictures_past_the_limit_are_left_out() {
        let png = four_colour_png();
        let mut bin = floats(&TRIANGLE);
        bin.extend(&png);
        let count = MAX_PICTURES + 2;
        let list = |item: &dyn Fn(usize) -> String| (0..count).map(item).collect::<Vec<_>>().join(",");
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":{}}}]}}],
            "materials":[{}],"textures":[{}],"images":[{}],
            "accessors":[{POSITIONS}],
            "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":{}}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            count - 1,
            list(&|i| format!(r#"{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":{i}}}}}}}"#)),
            list(&|i| format!(r#"{{"source":{i}}}"#)),
            list(&|_| r#"{"bufferView":1,"mimeType":"image/png"}"#.to_string()),
            png.len(),
            bin.len()
        );
        let model = load_slice(&glb(&json, &bin)).unwrap();
        assert_eq!(model.textures.len(), MAX_PICTURES);
        assert_eq!(model.materials[MAX_PICTURES - 1].texture, Some(MAX_PICTURES - 1));
        assert_eq!(model.materials[MAX_PICTURES].texture, None);
        // The model still loads and is drawn, in plain colour where needed.
        assert_eq!(model.triangle_count(), 1);
    }

    #[test]
    fn strips_and_fans_become_the_same_triangles_as_a_list() {
        // A square as corners 0-1-2-3 going round.
        assert_eq!(triangle_list(Mode::TriangleFan, &[0, 1, 2, 3]), Some(vec![0, 1, 2, 0, 2, 3]));
        // A strip zig-zags: 0-1-3-2 covers the same square, and its second
        // triangle is flipped back to anticlockwise.
        assert_eq!(triangle_list(Mode::TriangleStrip, &[0, 1, 3, 2]), Some(vec![0, 1, 3, 3, 1, 2]));
        assert_eq!(triangle_list(Mode::Lines, &[0, 1, 2, 3]), None);
        assert_eq!(
            triangle_list(Mode::Triangles, &[0, 1, 2, 3]),
            Some(vec![0, 1, 2]),
            "a trailing partial triangle is dropped"
        );
    }

    /// A .glb with one triangle whose primitive and accessors are given as
    /// JSON fragments; buffer view 0 holds `TRIANGLE`.
    fn custom_glb(nodes: &str, primitive: &str, accessors: &str, view_extra: &str) -> Vec<u8> {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{nodes}],
            "meshes":[{{"primitives":[{primitive}]}}],"accessors":[{accessors}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36{view_extra}}}],"buffers":[{{"byteLength":36}}]}}"#
        );
        glb(&json, &floats(&TRIANGLE))
    }

    const POSITIONS: &str =
        r#"{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}"#;

    #[test]
    fn a_node_that_is_its_own_child_is_refused_instead_of_filling_memory() {
        // 464 bytes that used to take 3.5 GB in 5 seconds and then crash.
        let bytes = custom_glb(r#"{"mesh":0,"children":[0,0]}"#, r#"{"attributes":{"POSITION":0}}"#, POSITIONS, "");
        let err = load_slice(&bytes).err().expect("refused");
        assert!(err.contains("loop back"), "{err}");
    }

    #[test]
    fn a_looping_node_whose_mesh_has_many_skipped_parts_is_refused_early() {
        // Point primitives are not drawn, so they used to cost nothing
        // against the limits: 5,000 of them under a looping node took 38 s.
        let points = vec![r#"{"attributes":{"POSITION":0},"mode":0}"#; 50].join(",");
        let bytes = custom_glb(r#"{"mesh":0,"children":[0,0]}"#, &points, POSITIONS, "");
        let err = load_slice(&bytes).err().expect("refused");
        assert!(err.contains("mesh parts"), "{err}");
        // Without the loop, the same parts load (as nothing to draw).
        let once = custom_glb(r#"{"mesh":0}"#, &points, POSITIONS, "");
        assert_eq!(load_slice(&once).unwrap().triangle_count(), 0);
    }

    #[test]
    fn counts_far_beyond_the_limits_are_refused_before_anything_is_read() {
        // A sparse accessor may claim any count while storing almost nothing.
        let huge = |count: u64, kind: &str| {
            format!(
                r#"{{"componentType":{},"count":{count},"type":"{kind}","min":[0,0,0],"max":[1,1,0],
                "sparse":{{"count":1,"indices":{{"bufferView":0,"componentType":5125}},"values":{{"bufferView":0}}}}}}"#,
                if kind == "SCALAR" { 5125 } else { 5126 }
            )
        };
        let vertices =
            custom_glb(r#"{"mesh":0}"#, r#"{"attributes":{"POSITION":0}}"#, &huge(4_000_000_000, "VEC3"), "");
        let err = load_slice(&vertices).err().expect("refused");
        assert!(err.contains("vertices"), "{err}");
        // Three corners but 200 million triangles listed as a fan.
        let fan = custom_glb(
            r#"{"mesh":0}"#,
            r#"{"attributes":{"POSITION":0},"indices":1,"mode":6}"#,
            &format!("{POSITIONS},{}", huge(200_000_000, "SCALAR")),
            "",
        );
        let err = load_slice(&fan).err().expect("refused");
        assert!(err.contains("triangles"), "{err}");
    }

    #[test]
    fn a_file_the_gltf_library_panics_on_is_an_ordinary_error() {
        // Positions packed 4 bytes apart when each needs 12: the gltf crate
        // stops with an assertion instead of returning an error.
        let bytes = custom_glb(r#"{"mesh":0}"#, r#"{"attributes":{"POSITION":0}}"#, POSITIONS, r#","byteStride":4"#);
        let err = load_slice(&bytes).err().expect("refused");
        assert!(err.contains("malformed"), "{err}");
    }

    #[test]
    fn a_glb_header_claiming_four_gigabytes_is_an_error_not_an_allocation() {
        let mut bytes = triangle_glb(r#"{"mesh":0}"#, "0", "{}", "");
        bytes[8..12].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        assert!(load_slice(&bytes).is_err());
    }

    /// A folder of its own for a test that writes files.
    fn scratch_folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-{name}-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("data")).unwrap();
        folder
    }

    #[test]
    fn files_named_by_a_gltf_are_read_from_beside_it_including_subfolders() {
        let folder = scratch_folder("gltf-split");
        std::fs::write(folder.join("data").join("tri one.bin"), floats(&TRIANGLE)).unwrap();
        std::fs::write(folder.join("data").join("paint.png"), four_colour_png()).unwrap();
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],
            "textures":[{{"source":0}}],"images":[{{"uri":"data/paint.png"}}],
            "accessors":[{POSITIONS}],"bufferViews":[{{"buffer":0,"byteLength":36}}],
            "buffers":[{{"byteLength":36,"uri":"data/tri%20one.bin"}}]}}"#
        );
        std::fs::write(folder.join("model.gltf"), json).unwrap();
        let model = load_path(&folder.join("model.gltf"));
        std::fs::remove_dir_all(&folder).unwrap();
        let model = model.unwrap();
        assert_eq!(model.triangle_count(), 1);
        assert_eq!(model.textures.len(), 1);
        assert_eq!(model.textures[0].width(), 2);
    }

    #[test]
    fn a_gltf_naming_a_network_share_is_refused() {
        let folder = scratch_folder("gltf-unc");
        let with = |buffer_uri: &str, image_uri: &str| {
            format!(
                r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
                "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
                "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],
                "textures":[{{"source":0}}],"images":[{{"uri":"{image_uri}"}}],
                "accessors":[{POSITIONS}],"bufferViews":[{{"buffer":0,"byteLength":36}}],
                "buffers":[{{"byteLength":36,"uri":"{buffer_uri}"}}]}}"#
            )
        };
        std::fs::write(folder.join("tri.bin"), floats(&TRIANGLE)).unwrap();
        let mut errors = Vec::new();
        for (buffer, image) in [
            (r"\\\\127.0.0.1\\share\\tri.bin", "x.png"),
            ("//127.0.0.1/share/tri.bin", "x.png"),
            ("%5C%5C127.0.0.1%5Cshare%5Ctri.bin", "x.png"),
            ("file:////127.0.0.1/share/tri.bin", "x.png"),
            ("tri.bin", r"\\\\127.0.0.1\\share\\x.png"),
            ("tri.bin", "%2F%2F127.0.0.1%2Fshare%2Fx.png"),
        ] {
            std::fs::write(folder.join("model.gltf"), with(buffer, image)).unwrap();
            errors.push(load_path(&folder.join("model.gltf")).err().expect("refused"));
        }
        std::fs::remove_dir_all(&folder).unwrap();
        for err in errors {
            // Refused by name, not "network name not found" from Windows.
            assert!(err.contains("refusing to open"), "{err}");
        }
    }

    #[test]
    fn base64_and_percent_codes_are_decoded() {
        assert_eq!(base64("aGVsbG8gd29ybGQ="), Some(b"hello world".to_vec()));
        assert_eq!(base64("AAEC/w"), Some(vec![0, 1, 2, 255]));
        assert_eq!(base64("a b"), None);
        assert_eq!(percent_decode("my%20file%2B1.bin").as_deref(), Some("my file+1.bin"));
        assert_eq!(percent_decode("100%.bin").as_deref(), Some("100%.bin"));
        assert_eq!(percent_decode("%FF.bin"), None, "not UTF-8: used to panic inside the gltf crate");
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
