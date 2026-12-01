//! A built-in test model: a cube with the letter "F" on every face.
//!
//! "F" looks different under every flip and rotation, so one glance at a
//! picture of this cube shows whether textures are mirrored or upside down.
//! Each face has its own tint, so swapped faces show too.

use crate::math::{Vec3, vec2, vec3};
use crate::model::{Material, Mesh, Model, Vertex};
use crate::texture::{Texture, Wrap};

const GLYPH: [&str; 7] = ["#####", "#....", "#....", "####.", "#....", "#....", "#...."];
const SIZE: usize = 16;

/// A 16x16 picture: a dark "F" on white with a grey frame.
pub fn letter_f_texture() -> Texture {
    let mut texels = vec![[255u8, 255, 255, 255]; SIZE * SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let on_frame = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            // The glyph is drawn at twice its size, starting at (3, 1).
            let in_glyph = x >= 3
                && y >= 1
                && GLYPH.get((y - 1) / 2).and_then(|row| row.as_bytes().get((x - 3) / 2)) == Some(&b'#');
            if in_glyph {
                texels[y * SIZE + x] = [20, 20, 20, 255];
            } else if on_frame {
                texels[y * SIZE + x] = [128, 128, 128, 255];
            }
        }
    }
    let mut texture = Texture::from_rgba8(SIZE, SIZE, texels);
    texture.wrap_u = Wrap::Clamp;
    texture.wrap_v = Wrap::Clamp;
    texture
}

/// The cube, 1 unit on a side, centred on the origin.
///
/// Tints: +X red, -X cyan, +Y green, -Y magenta, +Z (front) white,
/// -Z (back) yellow.
pub fn cube() -> Model {
    const X: Vec3 = vec3(1.0, 0.0, 0.0);
    const Y: Vec3 = vec3(0.0, 1.0, 0.0);
    const Z: Vec3 = vec3(0.0, 0.0, 1.0);
    // (outward normal, "right" on the face, "up" on the face, tint).
    // Right x up = normal, so the corners below run anticlockwise when seen
    // from outside.
    let faces = [
        (Z, X, Y, [1.0, 1.0, 1.0]),
        (-Z, -X, Y, [1.0, 0.9, 0.2]),
        (X, -Z, Y, [1.0, 0.25, 0.2]),
        (-X, Z, Y, [0.2, 0.9, 1.0]),
        (Y, X, -Z, [0.3, 1.0, 0.3]),
        (-Y, X, Z, [1.0, 0.3, 1.0]),
    ];
    let mut model = Model { textures: vec![letter_f_texture()], ..Model::default() };
    for (i, (normal, right, up, tint)) in faces.into_iter().enumerate() {
        let corner = |r: f32, u: f32, tu: f32, tv: f32| Vertex {
            pos: (normal + right * r + up * u) * 0.5,
            normal,
            uv: vec2(tu, tv),
        };
        model.meshes.push(Mesh {
            vertices: vec![
                corner(-1.0, -1.0, 0.0, 1.0),
                corner(1.0, -1.0, 1.0, 1.0),
                corner(1.0, 1.0, 1.0, 0.0),
                corner(-1.0, 1.0, 0.0, 0.0),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: i,
        });
        model.materials.push(Material {
            base_color: [tint[0], tint[1], tint[2], 1.0],
            texture: Some(0),
            ..Material::default()
        });
    }
    model
}
