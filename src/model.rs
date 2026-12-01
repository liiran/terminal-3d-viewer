//! The in-memory form of a 3D model, whatever file it came from.

use crate::math::{Vec2, Vec3};
use crate::texture::Texture;

/// One corner of a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Where the corner is in space.
    pub pos: Vec3,
    /// Which way the surface faces at this corner (unit length). Used for
    /// lighting.
    pub normal: Vec3,
    /// Which point of the texture this corner shows.
    pub uv: Vec2,
}

/// How a surface is coloured.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Linear red, green, blue and alpha. Multiplies the texture colour, or
    /// is the whole colour when there is no texture.
    pub base_color: [f32; 4],
    /// Index into [`Model::textures`].
    pub texture: Option<usize>,
    /// Draw both sides of each triangle instead of only the front.
    pub double_sided: bool,
    /// If set, pixels whose alpha is below this are not drawn at all
    /// (glTF's "MASK" mode, used for leaves, fences and the like).
    pub alpha_cutoff: Option<f32>,
}

impl Default for Material {
    fn default() -> Material {
        Material { base_color: [1.0; 4], texture: None, double_sided: false, alpha_cutoff: None }
    }
}

/// A list of triangles that share one material.
///
/// `indices` holds three entries per triangle, each pointing into
/// `vertices`. Corners are listed anticlockwise when seen from the front.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Index into [`Model::materials`].
    pub material: usize,
}

/// A whole model. All positions are already in one shared space: loaders
/// apply each part's placement (its "node transform") while loading.
#[derive(Default)]
pub struct Model {
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
}

/// The smallest ball around the middle of a model's bounding box that holds
/// every vertex. A ball stays the same when the model spins about its
/// centre, so a camera fitted to it never cuts the model off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub center: Vec3,
    pub radius: f32,
}

impl Model {
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.indices.len() / 3).sum()
    }

    /// `None` when the model has no vertices that a triangle uses.
    pub fn bounds(&self) -> Option<Bounds> {
        let used = || {
            self.meshes
                .iter()
                .flat_map(|m| m.indices.iter().filter_map(|&i| m.vertices.get(i as usize)))
                .map(|v| v.pos)
        };
        let first = used().next()?;
        let (lo, hi) = used().fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let center = (lo + hi) * 0.5;
        let radius = used().map(|p| (p - center).length()).fold(0.0, f32::max);
        Some(Bounds { center, radius })
    }
}

/// Give every triangle its own three vertices with a normal that points
/// straight out of the triangle ("flat shading"). Used when a file has no
/// normals of its own.
pub fn flat_shaded(positions: &[Vec3], uvs: Option<&[Vec2]>, indices: &[u32]) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(indices.len());
    let mut out_indices = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        let corner = |i: u32| positions.get(i as usize).copied();
        let (Some(a), Some(b), Some(c)) = (corner(tri[0]), corner(tri[1]), corner(tri[2])) else {
            continue;
        };
        // Anticlockwise corners: the cross product points out of the front.
        let normal = (b - a).cross(c - a).normalized();
        for (&i, pos) in tri.iter().zip([a, b, c]) {
            let uv = uvs.and_then(|u| u.get(i as usize)).copied().unwrap_or_default();
            out_indices.push(vertices.len() as u32);
            vertices.push(Vertex { pos, normal, uv });
        }
    }
    (vertices, out_indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::vec3;

    #[test]
    fn flat_normal_points_out_of_the_anticlockwise_side() {
        // Anticlockwise when seen from +Z.
        let positions = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)];
        let (vertices, indices) = flat_shaded(&positions, None, &[0, 1, 2]);
        assert_eq!(indices, [0, 1, 2]);
        for v in &vertices {
            assert_eq!(v.normal, vec3(0.0, 0.0, 1.0));
        }
    }

    #[test]
    fn flat_shading_splits_a_shared_corner_so_each_face_keeps_its_own_normal() {
        // Two triangles folded along the Y axis share vertices 0 and 1.
        let positions =
            [vec3(0.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(-1.0, 0.0, 0.0), vec3(0.0, 0.0, -1.0)];
        let (vertices, indices) = flat_shaded(&positions, None, &[0, 1, 2, 0, 3, 1]);
        assert_eq!(vertices.len(), 6);
        assert_eq!(indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(vertices[0].normal, vec3(0.0, 0.0, 1.0));
        assert_eq!(vertices[3].normal, vec3(1.0, 0.0, 0.0));
    }

    #[test]
    fn flat_shading_skips_triangles_that_point_outside_the_vertex_list() {
        let positions = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)];
        let (vertices, indices) = flat_shaded(&positions, None, &[0, 1, 9, 0, 1, 2]);
        assert_eq!((vertices.len(), indices.len()), (3, 3));
    }

    #[test]
    fn bounds_ignore_vertices_no_triangle_uses() {
        let v = |x: f32, y: f32| Vertex { pos: vec3(x, y, 0.0), normal: vec3(0.0, 0.0, 1.0), uv: Vec2::default() };
        let mesh = Mesh {
            vertices: vec![v(0.0, 0.0), v(2.0, 0.0), v(0.0, 2.0), v(500.0, 500.0)],
            indices: vec![0, 1, 2],
            material: 0,
        };
        let model = Model { meshes: vec![mesh], ..Model::default() };
        let b = model.bounds().unwrap();
        assert_eq!(b.center, vec3(1.0, 1.0, 0.0));
        assert!((b.radius - 2.0f32.sqrt()).abs() < 1e-6);
        assert_eq!(model.triangle_count(), 1);
    }

    #[test]
    fn empty_model_has_no_bounds() {
        assert_eq!(Model::default().bounds(), None);
    }
}
