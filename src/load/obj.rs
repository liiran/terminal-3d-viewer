//! Loading Wavefront OBJ files, an old and very common text format.
//!
//! An OBJ file is a list of lines. The ones used here:
//!
//! ```text
//! v  1.0 2.0 3.0        a position
//! vt 0.5 0.25           a texture coordinate
//! vn 0.0 1.0 0.0        a normal
//! f  1/1/1 2/2/1 3/3/1  a face: position/texture/normal numbers per corner
//! mtllib shapes.mtl     the file that describes the materials
//! usemtl red_paint      use this material for the faces that follow
//! ```
//!
//! Numbers in `f` lines count from 1, and negative numbers count back from
//! the most recent entry. Faces with more than three corners are split into
//! triangles. From the material file, only the colour (`Kd`) and the colour
//! texture (`map_Kd`) are used.
//!
//! One trap: OBJ puts `vt 0 0` at the BOTTOM-left of the picture, while the
//! rest of this program (like glTF) has it at the top-left. The second
//! texture coordinate is flipped on loading.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::{MAX_TRIANGLES, linked, too_many_triangles};
use crate::math::{Vec2, Vec3, vec2, vec3};
use crate::model::{Material, Mesh, Model, Vertex, flat_shaded};
use crate::texture::{MAX_PICTURES, MAX_TOTAL_TEXELS, Texture, srgb_to_linear};

/// The colour of faces that name no material.
const DEFAULT_COLOR: [f32; 4] = [0.6, 0.6, 0.62, 1.0];
/// Materials kept from a model's material files; later ones are ignored and
/// their faces drawn in the default grey. Real models have tens or hundreds.
const MAX_MATERIALS: usize = 65_536;
/// Different material files one OBJ may name. Most name one.
const MAX_MATERIAL_FILES: usize = 64;

pub fn load_path(path: &Path) -> Result<Model, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    load_str(&text, path.parent())
}

/// Load from text. Material and texture files are looked up in `folder`;
/// with `None`, or when they are missing, faces get a plain grey.
pub fn load_str(text: &str, folder: Option<&Path>) -> Result<Model, String> {
    let mut positions: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<Vec2> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut model =
        Model { materials: vec![Material { base_color: DEFAULT_COLOR, ..Material::default() }], ..Model::default() };
    let mut material_names: HashMap<String, usize> = HashMap::new();
    // One group of faces per material, in order of first use.
    let mut groups: Vec<Group> = Vec::new();
    // Material -> its place in `groups`.
    let mut group_of: HashMap<usize, usize> = HashMap::new();
    let mut current = 0usize;
    let mut triangles = 0usize;
    let mut pictures = Pictures { by_name: HashMap::new(), texels_left: MAX_TOTAL_TEXELS };
    // Material files already read: naming one again adds nothing.
    let mut material_files: HashSet<String> = HashSet::new();

    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else { continue };
        let bad = |what: &str| format!("line {}: {what}", number + 1);
        match keyword {
            "v" => positions.push(three(&mut words).ok_or_else(|| bad("a position needs three numbers"))?),
            "vn" => normals.push(three(&mut words).ok_or_else(|| bad("a normal needs three numbers"))?),
            "vt" => {
                let u = number_from(words.next()).ok_or_else(|| bad("a texture coordinate needs a number"))?;
                let v = number_from(words.next()).unwrap_or(0.0);
                uvs.push(vec2(u, 1.0 - v));
            }
            "f" => {
                let mut corners = Vec::new();
                for word in words {
                    let corner = parse_corner(word, positions.len(), uvs.len(), normals.len())
                        .ok_or_else(|| bad(&format!("cannot understand face corner {word:?}")))?;
                    corners.push(corner);
                }
                if corners.len() < 3 {
                    return Err(bad("a face needs at least three corners"));
                }
                triangles += corners.len() - 2;
                if triangles > MAX_TRIANGLES {
                    return Err(too_many_triangles());
                }
                let group = *group_of.entry(current).or_insert_with(|| {
                    groups.push(Group { material: current, corners: Vec::new() });
                    groups.len() - 1
                });
                // Split a many-cornered face into a fan of triangles.
                for i in 1..corners.len() - 1 {
                    groups[group].corners.extend([corners[0], corners[i], corners[i + 1]]);
                }
            }
            "mtllib" => {
                if let (Some(folder), Some(name)) = (folder, line.split_whitespace().nth(1))
                    && material_files.len() < MAX_MATERIAL_FILES
                    && material_files.insert(name.to_string())
                    && let Ok(mtl) = linked::read(folder, name)
                {
                    let mtl = String::from_utf8_lossy(&mtl);
                    read_materials(&mtl, folder, &mut model, &mut material_names, &mut pictures);
                }
            }
            "usemtl" => current = words.next().and_then(|name| material_names.get(name)).copied().unwrap_or(0),
            _ => {}
        }
    }

    for group in groups {
        let all_have_normals = group.corners.iter().all(|c| c.normal.is_some());
        let uv_of = |c: &Corner| c.uv.map(|i| uvs[i]).unwrap_or_default();
        let (vertices, indices) = if all_have_normals {
            // Corners that name the same position, texture coordinate and
            // normal become one shared vertex.
            let mut seen: HashMap<Corner, u32> = HashMap::new();
            let mut vertices = Vec::new();
            let indices = group
                .corners
                .iter()
                .map(|c| {
                    *seen.entry(*c).or_insert_with(|| {
                        vertices.push(Vertex {
                            pos: positions[c.position],
                            normal: normals[c.normal.unwrap_or(0)].normalized(),
                            uv: uv_of(c),
                        });
                        vertices.len() as u32 - 1
                    })
                })
                .collect();
            (vertices, indices)
        } else {
            let corner_positions: Vec<Vec3> = group.corners.iter().map(|c| positions[c.position]).collect();
            let corner_uvs: Vec<Vec2> = group.corners.iter().map(uv_of).collect();
            let indices: Vec<u32> = (0..corner_positions.len() as u32).collect();
            flat_shaded(&corner_positions, Some(&corner_uvs), &indices)
        };
        model.meshes.push(Mesh { vertices, indices, material: group.material });
    }
    if model.triangle_count() == 0 {
        return Err("the OBJ file contains no faces".into());
    }
    Ok(model)
}

struct Group {
    material: usize,
    corners: Vec<Corner>,
}

/// The texture files read so far.
struct Pictures {
    /// File name -> index in `model.textures`, so a picture shared by
    /// several materials is decoded once. `None` for one that could not be
    /// used.
    by_name: HashMap<String, Option<usize>>,
    /// What is left of [`MAX_TOTAL_TEXELS`].
    texels_left: usize,
}

/// One corner of a face, as positions in the three lists (counted from 0).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Corner {
    position: usize,
    uv: Option<usize>,
    normal: Option<usize>,
}

/// Parse `7`, `7/2`, `7//3` or `7/2/3`. `None` if a number is malformed or
/// points outside the lists read so far.
fn parse_corner(word: &str, positions: usize, uvs: usize, normals: usize) -> Option<Corner> {
    let mut parts = word.split('/');
    let index = |part: Option<&str>, count: usize| -> Option<Option<usize>> {
        let Some(text) = part.filter(|t| !t.is_empty()) else { return Some(None) };
        let n: i64 = text.parse().ok()?;
        // Positive numbers count from 1; negative ones back from the end.
        let i = if n > 0 { n - 1 } else { count as i64 + n };
        (n != 0 && i >= 0 && (i as usize) < count).then_some(Some(i as usize))
    };
    let position = index(parts.next(), positions)??;
    let uv = index(parts.next(), uvs)?;
    let normal = index(parts.next(), normals)?;
    Some(Corner { position, uv, normal })
}

fn number_from(word: Option<&str>) -> Option<f32> {
    word?.parse().ok()
}

fn three<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<Vec3> {
    Some(vec3(number_from(words.next())?, number_from(words.next())?, number_from(words.next())?))
}

/// Read a `.mtl` file: `newmtl name` starts a material, `Kd r g b` is its
/// colour, `map_Kd file` its texture. A texture that cannot be read, is
/// refused (see [`linked`]), or comes after [`MAX_PICTURES`] other picture
/// names, leaves the plain colour.
fn read_materials(
    text: &str,
    folder: &Path,
    model: &mut Model,
    names: &mut HashMap<String, usize>,
    pictures: &mut Pictures,
) {
    let mut current: Option<usize> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        match (words.next(), current) {
            // Material 0 is the default, so there is room for MAX_MATERIALS more.
            (Some("newmtl"), _) if model.materials.len() > MAX_MATERIALS => current = None,
            (Some("newmtl"), _) => {
                model.materials.push(Material::default());
                current = Some(model.materials.len() - 1);
                names.insert(words.next().unwrap_or("").to_string(), model.materials.len() - 1);
            }
            (Some("Kd"), Some(i)) => {
                if let Some(c) = three(&mut words) {
                    // Colours in material files are written the way they
                    // look on screen (sRGB), like picture files.
                    let linear = |v: f32| srgb_to_linear((v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    model.materials[i].base_color = [linear(c.x), linear(c.y), linear(c.z), 1.0];
                }
            }
            (Some("map_Kd"), Some(i)) => {
                // The file name is the last word; options may come before it.
                if let Some(name) = words.last() {
                    model.materials[i].texture = match pictures.by_name.get(name) {
                        Some(&known) => known,
                        // `a.png`, `./a.png`, `x/../a.png`... can all name one
                        // file, so the names are counted, not the files.
                        None if pictures.by_name.len() >= MAX_PICTURES => None,
                        None => {
                            let texels_left = &mut pictures.texels_left;
                            let texture =
                                linked::read(folder, name).and_then(|bytes| Texture::decode(&bytes, texels_left));
                            let index = texture.ok().flatten().map(|t| {
                                model.textures.push(t);
                                model.textures.len() - 1
                            });
                            pictures.by_name.insert(name.to_string(), index);
                            index
                        }
                    };
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::linear_to_srgb;

    /// A unit square in the z = 0 plane made of one four-cornered face.
    const SQUARE: &str = "
# a comment
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
vt 0 0
vt 1 0
vt 1 1
vt 0 1
vn 0 0 1
f 1/1/1 2/2/1 3/3/1 4/4/1
";

    #[test]
    fn a_four_cornered_face_becomes_two_triangles_sharing_corners() {
        let model = load_str(SQUARE, None).unwrap();
        assert_eq!(model.triangle_count(), 2);
        let mesh = &model.meshes[0];
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(mesh.vertices[2].pos, vec3(1.0, 1.0, 0.0));
        assert_eq!(mesh.vertices[2].normal, vec3(0.0, 0.0, 1.0));
    }

    #[test]
    fn texture_coordinates_are_flipped_so_zero_is_the_top_of_the_picture() {
        let model = load_str(SQUARE, None).unwrap();
        let v = &model.meshes[0].vertices;
        // The bottom-left corner of the square has `vt 0 0`, which in OBJ
        // means the bottom-left of the picture: (0, 1) for us.
        assert_eq!(v[0].uv, vec2(0.0, 1.0));
        assert_eq!(v[3].uv, vec2(0.0, 0.0), "top-left corner shows the top-left of the picture");
    }

    #[test]
    fn faces_without_normals_get_flat_ones_and_negative_numbers_count_back() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\n";
        let model = load_str(text, None).unwrap();
        let v = &model.meshes[0].vertices;
        assert_eq!([v[0].pos, v[1].pos, v[2].pos], [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)]);
        assert_eq!(v[0].normal, vec3(0.0, 0.0, 1.0));
    }

    #[test]
    fn position_and_normal_without_texture_coordinate_is_understood() {
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 0 -1\nf 1//1 2//1 3//1\n";
        let model = load_str(text, None).unwrap();
        assert_eq!(model.meshes[0].vertices[0].normal, vec3(0.0, 0.0, -1.0));
    }

    #[test]
    fn broken_files_are_errors() {
        for text in [
            "",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\n",
            "v 0 0\n",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 0\n",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2\n",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 three\n",
        ] {
            assert!(load_str(text, None).is_err(), "accepted {text:?}");
        }
    }

    #[test]
    fn material_file_supplies_colours_and_a_texture() {
        // Written to a scratch folder: an OBJ's materials live in files
        // beside it.
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-obj-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // 1x2 picture: red on top, blue below.
        image::save_buffer(folder.join("paint.png"), &[255, 0, 0, 0, 0, 255], 1, 2, image::ColorType::Rgb8).unwrap();
        std::fs::write(
            folder.join("shapes.mtl"),
            "newmtl plain\nKd 0 1 0\nnewmtl painted\nKd 1 1 1\nmap_Kd paint.png\n",
        )
        .unwrap();
        let obj = format!(
            "mtllib shapes.mtl\n{SQUARE}usemtl plain\nf 1 2 3\nusemtl painted\nf 1/1 2/2 3/3\nusemtl unknown\nf 1 2 3\n"
        );
        std::fs::write(folder.join("shapes.obj"), obj).unwrap();
        let model = load_path(&folder.join("shapes.obj"));
        std::fs::remove_dir_all(&folder).unwrap();
        let model = model.unwrap();

        let by_material = |name_index: usize| model.meshes.iter().find(|m| m.material == name_index).unwrap();
        // Material 0 is the default grey; 1 is "plain", 2 is "painted".
        assert_eq!(model.materials[1].base_color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(by_material(1).indices.len(), 3);
        let texture = &model.textures[model.materials[2].texture.expect("painted has a texture")];
        let top = texture.sample(0.5, 0.25, 0);
        assert_eq!([linear_to_srgb(top[0]), linear_to_srgb(top[2])], [255, 0], "top of the picture is red");
        // The square before any usemtl, and the face with an unknown
        // material, both fall back to the default.
        assert_eq!(by_material(0).indices.len(), 6 + 3);
        assert_eq!(model.materials[0].base_color, DEFAULT_COLOR);
    }

    #[test]
    fn material_files_and_textures_may_sit_in_other_folders_but_not_on_a_network_share() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-obj-paths-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("model")).unwrap();
        std::fs::create_dir_all(folder.join("maps")).unwrap();
        image::save_buffer(folder.join("maps").join("paint.png"), &[255, 0, 0], 1, 1, image::ColorType::Rgb8).unwrap();
        // Three materials share one picture; one names a network share.
        std::fs::write(
            folder.join("maps").join("shapes.mtl"),
            "newmtl a\nmap_Kd ../maps/paint.png\nnewmtl b\nmap_Kd paint.png\nnewmtl c\nmap_Kd -bm 1 ../maps/paint.png\n\
             newmtl d\nmap_Kd \\\\127.0.0.1\\share\\paint.png\n",
        )
        .unwrap();
        let obj = format!("mtllib ../maps/shapes.mtl\n{SQUARE}");
        std::fs::write(folder.join("model").join("shapes.obj"), obj).unwrap();
        let model = load_path(&folder.join("model").join("shapes.obj"));
        std::fs::remove_dir_all(&folder).unwrap();
        let model = model.unwrap();

        // Materials 1..=4 are a, b, c, d. Names are taken relative to the
        // model's folder, so "paint.png" alone is not found.
        let textures: Vec<Option<usize>> = model.materials[1..].iter().map(|m| m.texture).collect();
        assert_eq!(textures, [Some(0), None, Some(0), None]);
        assert_eq!(model.textures.len(), 1, "the shared picture is decoded once");
    }

    #[test]
    fn a_material_file_named_many_times_is_read_once_and_materials_are_capped() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-obj-mtllib-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("two.mtl"), "newmtl a\nKd 1 0 0\nnewmtl b\nKd 0 0 1\n").unwrap();
        let many: String = (0..=MAX_MATERIALS).map(|i| format!("newmtl m{i}\nKd 0 1 0\n")).collect();
        std::fs::write(folder.join("many.mtl"), many).unwrap();
        // Used to add two materials per line: 2,000 here.
        let repeated = format!("{}{SQUARE}usemtl b\nf 1 2 3\n", "mtllib two.mtl\n".repeat(1000));
        let last = MAX_MATERIALS;
        let crowded = format!("mtllib many.mtl\n{SQUARE}usemtl m{last}\nf 1 2 3\n");
        let repeated = load_str(&repeated, Some(&folder));
        let crowded = load_str(&crowded, Some(&folder));
        std::fs::remove_dir_all(&folder).unwrap();

        let repeated = repeated.unwrap();
        assert_eq!(repeated.materials.len(), 3, "the default grey, a and b");
        assert_eq!(repeated.materials[repeated.meshes[1].material].base_color, [0.0, 0.0, 1.0, 1.0]);
        let crowded = crowded.unwrap();
        assert_eq!(crowded.materials.len(), 1 + MAX_MATERIALS);
        assert!(crowded.meshes.iter().all(|m| m.material == 0), "the material past the limit falls back to grey");
    }

    #[test]
    fn faces_are_gathered_by_material_however_often_it_changes() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-obj-groups-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("m.mtl"), "newmtl a\nnewmtl b\nnewmtl c\n").unwrap();
        let faces: String = (0..3000).map(|i| format!("usemtl {}\nf 1 2 3\n", ["b", "a", "c"][i % 3])).collect();
        let model = load_str(&format!("mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\n{faces}"), Some(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        let model = model.unwrap();
        // One mesh per material, in order of first use: b, a, c.
        let meshes: Vec<(usize, usize)> = model.meshes.iter().map(|m| (m.material, m.indices.len())).collect();
        assert_eq!(meshes, [(2, 3000), (1, 3000), (3, 3000)]);
    }

    #[test]
    fn pictures_past_the_limit_are_left_out() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-obj-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let count = MAX_PICTURES + 3;
        let mut mtl = String::new();
        for i in 0..count {
            image::save_buffer(folder.join(format!("p{i}.png")), &[255, 0, 0], 1, 1, image::ColorType::Rgb8).unwrap();
            mtl += &format!("newmtl m{i}\nmap_Kd p{i}.png\n");
        }
        // The first picture named again: already read, so still shown.
        mtl += "newmtl again\nmap_Kd p0.png\n";
        std::fs::write(folder.join("m.mtl"), mtl).unwrap();
        let model = load_str(&format!("mtllib m.mtl\n{SQUARE}"), Some(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        let model = model.unwrap();

        assert_eq!(model.textures.len(), MAX_PICTURES);
        let textured: Vec<bool> = model.materials[1..].iter().map(|m| m.texture.is_some()).collect();
        assert!(textured[..MAX_PICTURES].iter().all(|&t| t));
        assert_eq!(textured[MAX_PICTURES..], [false, false, false, true]);
    }

    #[test]
    fn a_face_with_more_triangles_than_the_limit_is_refused() {
        let text = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nf{}\n", " 1 2 3".repeat(MAX_TRIANGLES / 3 + 2));
        let err = load_str(&text, None).err().expect("refused");
        assert!(err.contains("too large"), "{err}");
    }
}
