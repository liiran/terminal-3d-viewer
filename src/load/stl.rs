//! Loading STL files, the format 3D printers use.
//!
//! An STL file is just a list of triangles: no colours, no textures, no
//! shared corners. There are two spellings of the same content:
//!
//! - **binary:** an 80-byte header, a 4-byte triangle count, then 50 bytes
//!   per triangle (a normal, three corners, two spare bytes);
//! - **text:** lines such as `vertex 1.0 2.0 3.0` between `facet` and
//!   `endfacet`.
//!
//! Two decisions made here:
//!
//! - **Z is up.** 3D-printing tools treat Z as the vertical axis, while the
//!   rest of this program (like glTF) uses Y. The model is turned so that
//!   its Z axis becomes Y. A file that was made Y-up will lie on its back.
//! - **The file's normals are ignored.** Many tools write zeros there.
//!   The direction each triangle faces is worked out from its corners.

use crate::math::{Vec3, vec3};
use crate::model::{Material, Mesh, Model, flat_shaded};

const HEADER: usize = 84;
const PER_TRIANGLE: usize = 50;

/// Light grey, since the file has no colour of its own.
const COLOR: [f32; 4] = [0.6, 0.6, 0.62, 1.0];

pub fn load_bytes(bytes: &[u8]) -> Result<Model, String> {
    let corners = match binary_triangle_count(bytes) {
        Some(count) => binary_corners(bytes, count),
        None => text_corners(bytes)?,
    };
    if corners.is_empty() {
        return Err("the STL file contains no triangles".into());
    }
    let indices: Vec<u32> = (0..corners.len() as u32).collect();
    let (vertices, indices) = flat_shaded(&corners, None, &indices);
    Ok(Model {
        meshes: vec![Mesh { vertices, indices, material: 0 }],
        materials: vec![Material { base_color: COLOR, ..Material::default() }],
        textures: vec![],
    })
}

/// A binary file is recognised by its length matching its own triangle
/// count exactly. (Starting with the word "solid" is not a safe test: some
/// binary files do too.)
fn binary_triangle_count(bytes: &[u8]) -> Option<usize> {
    let count = u32::from_le_bytes(bytes.get(80..84)?.try_into().ok()?) as usize;
    (bytes.len() == HEADER + count.checked_mul(PER_TRIANGLE)?).then_some(count)
}

/// Z-up to Y-up: a quarter turn about the X axis.
fn y_up(x: f32, y: f32, z: f32) -> Vec3 {
    vec3(x, z, -y)
}

fn binary_corners(bytes: &[u8], count: usize) -> Vec<Vec3> {
    let mut corners = Vec::with_capacity(count * 3);
    for triangle in bytes[HEADER..].as_chunks::<PER_TRIANGLE>().0 {
        // Skip the 12-byte normal; then three corners of three floats each.
        for corner in triangle[12..48].as_chunks::<12>().0 {
            let number = |i: usize| f32::from_le_bytes([corner[i], corner[i + 1], corner[i + 2], corner[i + 3]]);
            corners.push(y_up(number(0), number(4), number(8)));
        }
    }
    corners
}

fn text_corners(bytes: &[u8]) -> Result<Vec<Vec3>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not a binary STL of the right length, and not text")?;
    if !text.trim_start().starts_with("solid") {
        return Err("not an STL file (no \"solid\" line, and not a binary STL of the right length)".into());
    }
    let mut corners = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        if words.next() != Some("vertex") {
            continue;
        }
        let mut coordinate = || words.next().and_then(|w| w.parse::<f32>().ok());
        match (coordinate(), coordinate(), coordinate()) {
            (Some(x), Some(y), Some(z)) => corners.push(y_up(x, y, z)),
            _ => return Err(format!("line {}: a vertex needs three numbers", number + 1)),
        }
    }
    if corners.len() % 3 != 0 {
        return Err(format!("{} vertices do not make whole triangles", corners.len()));
    }
    Ok(corners)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One triangle lying flat on the printer bed (z = 0), anticlockwise
    /// seen from above, so it faces up.
    const TEXT: &str = "solid test
  facet normal 0 0 0
    outer loop
      vertex 0 0 0
      vertex 2 0 0
      vertex 0 3 0
    endloop
  endfacet
endsolid test
";

    fn binary(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
        let mut out = vec![0u8; 80];
        out.extend((triangles.len() as u32).to_le_bytes());
        for triangle in triangles {
            out.extend([0u8; 12]);
            for corner in triangle {
                for value in corner {
                    out.extend(value.to_le_bytes());
                }
            }
            out.extend([0u8; 2]);
        }
        out
    }

    #[test]
    fn text_stl_loads_with_the_printer_s_up_axis_turned_to_ours() {
        let model = load_bytes(TEXT.as_bytes()).unwrap();
        assert_eq!(model.triangle_count(), 1);
        let v = &model.meshes[0].vertices;
        // Printer "back" (+Y) becomes "away from the viewer" (-Z).
        assert_eq!([v[0].pos, v[1].pos, v[2].pos], [vec3(0.0, 0.0, 0.0), vec3(2.0, 0.0, 0.0), vec3(0.0, 0.0, -3.0)]);
        // Facing up on the printer bed means facing +Y here, even though the
        // file's own normal was all zeros.
        assert_eq!(v[0].normal, vec3(0.0, 1.0, 0.0));
    }

    #[test]
    fn binary_stl_gives_the_same_model_as_the_text_form() {
        let from_binary = load_bytes(&binary(&[[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]]])).unwrap();
        let from_text = load_bytes(TEXT.as_bytes()).unwrap();
        assert_eq!(from_binary.meshes[0].vertices, from_text.meshes[0].vertices);
        assert_eq!(from_binary.meshes[0].indices, from_text.meshes[0].indices);
    }

    #[test]
    fn a_binary_file_whose_header_starts_with_solid_is_still_read_as_binary() {
        let mut bytes = binary(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]; 2]);
        bytes[..5].copy_from_slice(b"solid");
        assert_eq!(load_bytes(&bytes).unwrap().triangle_count(), 2);
    }

    #[test]
    fn damaged_files_are_errors() {
        assert!(load_bytes(b"").is_err());
        assert!(load_bytes(b"hello, this is not a model").is_err());
        assert!(load_bytes(b"solid empty\nendsolid empty\n").is_err());
        assert!(load_bytes(b"solid x\nvertex 1 2\n").is_err(), "vertex with two numbers");
        assert!(load_bytes(b"solid x\nvertex 1 2 3\nvertex 1 2 3\n").is_err(), "two vertices are not a triangle");
        let mut cut_short = binary(&[[[0.0; 3]; 3]; 3]);
        cut_short.truncate(cut_short.len() - 7);
        assert!(load_bytes(&cut_short).is_err());
    }
}
