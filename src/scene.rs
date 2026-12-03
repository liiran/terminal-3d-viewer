//! Draws one frame of a model: the piece every mode of the program shares.

use crate::camera::{self, View};
use crate::model::{Bounds, Model};
use crate::raster::{Framebuffer, Light, Renderer, Stats};

/// The colour behind the model.
pub const BACKGROUND: [u8; 3] = [16, 17, 22];

/// A loaded model together with what is needed to draw it repeatedly.
pub struct Scene {
    model: Model,
    bounds: Bounds,
    renderer: Renderer,
    pub light: Light,
}

impl Scene {
    /// Fails when the model has no triangles, since there would be nothing
    /// to aim the camera at.
    pub fn new(model: Model) -> Result<Scene, String> {
        let bounds = model.bounds().ok_or("the model contains no triangles")?;
        Ok(Scene { model, bounds, renderer: Renderer::new(), light: Light::default() })
    }

    pub fn triangle_count(&self) -> usize {
        self.model.triangle_count()
    }

    /// Clear `fb` and draw the model turned as `view` says.
    ///
    /// `pixel_aspect` is a pixel's width divided by its height (see
    /// [`camera::frame`]).
    pub fn draw(&mut self, fb: &mut Framebuffer, view: View, pixel_aspect: f32) -> Stats {
        fb.clear(BACKGROUND);
        let cam = camera::frame(self.bounds, view, fb.width, fb.height, pixel_aspect);
        self.renderer.render(fb, &self.model, &cam.object_to_world, &cam.world_to_clip, &self.light)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn count_model_pixels(fb: &Framebuffer) -> usize {
        fb.color.iter().filter(|&&c| c != BACKGROUND).count()
    }

    #[test]
    fn the_demo_cube_is_centred_and_fills_a_good_part_of_the_picture() {
        let mut scene = Scene::new(demo::cube()).unwrap();
        let mut fb = Framebuffer::new(120, 80);
        let stats = scene.draw(&mut fb, View::default(), 1.0);
        assert_eq!(stats.triangles, 12);
        assert!(fb.pixel(60, 40) != BACKGROUND, "centre pixel shows the cube");
        assert_eq!(fb.pixel(0, 0), BACKGROUND);
        assert_eq!(fb.pixel(119, 79), BACKGROUND);
        let covered = count_model_pixels(&fb);
        assert!(covered > 80 * 80 / 5, "only {covered} pixels drawn");
    }

    #[test]
    fn a_cube_never_shows_more_than_half_its_triangles() {
        // At most three faces of a cube face the viewer, so back-face
        // culling must leave no more than 6 of the 12 triangles.
        let mut scene = Scene::new(demo::cube()).unwrap();
        let mut fb = Framebuffer::new(64, 64);
        for step in 0..12 {
            let view = View { yaw: step as f32 * 0.55, pitch: 0.4, zoom: 1.0 };
            let stats = scene.draw(&mut fb, view, 1.0);
            assert!((2..=6).contains(&stats.drawn), "yaw step {step}: drew {}", stats.drawn);
        }
    }

    #[test]
    fn the_front_face_of_the_demo_cube_reads_as_an_upright_f() {
        // Straight on, the white front face fills the middle of the picture.
        // The top bar of the F is dark across the upper part of the face; at
        // the same height from the bottom the face is white on the right.
        let mut scene = Scene::new(demo::cube()).unwrap();
        scene.light = Light { direction: crate::math::vec3(0.0, 0.0, 1.0), ambient: 1.0, diffuse: 0.0 };
        let mut fb = Framebuffer::new(160, 160);
        scene.draw(&mut fb, View { yaw: 0.0, pitch: 0.0, zoom: 1.0 }, 1.0);
        let face: Vec<(usize, usize)> = (0..160)
            .flat_map(|y| (0..160).map(move |x| (x, y)))
            .filter(|&(x, y)| fb.pixel(x, y) != BACKGROUND)
            .collect();
        let (x0, x1) = (face.iter().map(|p| p.0).min().unwrap(), face.iter().map(|p| p.0).max().unwrap());
        let (y0, y1) = (face.iter().map(|p| p.1).min().unwrap(), face.iter().map(|p| p.1).max().unwrap());
        // A point given as fractions of the face, from its top-left corner.
        let at = |fx: f32, fy: f32| {
            let x = x0 as f32 + (x1 - x0) as f32 * fx;
            let y = y0 as f32 + (y1 - y0) as f32 * fy;
            fb.pixel(x as usize, y as usize)
        };
        let dark = |c: [u8; 3]| c[0] < 90;
        let light = |c: [u8; 3]| c[0] > 200;
        assert!(dark(at(0.25, 0.13)), "stem, near the top");
        assert!(dark(at(0.70, 0.13)), "top bar reaches to the right");
        assert!(dark(at(0.25, 0.85)), "stem reaches the bottom on the left");
        assert!(light(at(0.70, 0.85)), "nothing at bottom right");
        assert!(dark(at(0.60, 0.50)), "middle bar");
        assert!(light(at(0.82, 0.50)), "middle bar is shorter than the top bar");
    }

    /// A ball made of `rings` x `segments` four-sided patches, each split
    /// into two triangles that share their corners with their neighbours.
    fn ball(rings: usize, segments: usize) -> Model {
        use crate::math::{vec2, vec3};
        use crate::model::{Material, Mesh, Vertex};
        let mut vertices = Vec::new();
        for r in 0..=rings {
            let polar = std::f32::consts::PI * r as f32 / rings as f32;
            for s in 0..segments {
                let around = std::f32::consts::TAU * s as f32 / segments as f32;
                let n = vec3(polar.sin() * around.cos(), polar.cos(), polar.sin() * around.sin());
                vertices.push(Vertex { pos: n, normal: n, uv: vec2(0.0, 0.0) });
            }
        }
        let mut indices = Vec::new();
        for r in 0..rings {
            for s in 0..segments {
                let at = |r: usize, s: usize| (r * segments + s % segments) as u32;
                let (a, b, c, d) = (at(r, s), at(r, s + 1), at(r + 1, s + 1), at(r + 1, s));
                indices.extend([a, b, c, a, c, d]);
            }
        }
        Model {
            meshes: vec![Mesh { vertices, indices, material: 0 }],
            materials: vec![Material::default()],
            textures: vec![],
        }
    }

    #[test]
    fn a_closed_surface_shows_no_pinholes_from_any_angle_or_zoom() {
        // A pinhole is a background pixel with the model on all four sides:
        // what a crack between two triangles looks like. Zoom 3 pushes most
        // of the ball off the picture, so the clipped triangles are checked
        // too.
        let mut scene = Scene::new(ball(24, 48)).unwrap();
        let (w, h) = (96usize, 72usize);
        let mut fb = Framebuffer::new(w, h);
        for zoom in [1.0, 3.0] {
            for step in 0..9 {
                let view = View { yaw: step as f32 * 0.37, pitch: step as f32 * 0.31 - 1.2, zoom };
                scene.draw(&mut fb, view, 1.0);
                let drawn = |x: usize, y: usize| fb.depth[y * w + x].is_finite();
                assert!(count_model_pixels(&fb) > w * h / 4);
                for y in 1..h - 1 {
                    for x in 1..w - 1 {
                        let surrounded = drawn(x - 1, y) && drawn(x + 1, y) && drawn(x, y - 1) && drawn(x, y + 1);
                        assert!(drawn(x, y) || !surrounded, "pinhole at ({x}, {y}), zoom {zoom}, step {step}");
                    }
                }
                if zoom == 3.0 {
                    assert!(fb.depth.iter().all(|d| d.is_finite()), "zoomed in, the ball covers the whole picture");
                }
            }
        }
    }

    #[test]
    fn a_model_without_triangles_is_refused() {
        assert!(Scene::new(Model::default()).is_err());
    }
}
