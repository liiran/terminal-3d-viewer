//! Where the model is looked at from.
//!
//! The camera never moves. The model is turned in front of it, like an
//! object on a rotating display stand, and the camera is placed just far
//! enough away that the whole model fits in the picture at every angle.

use crate::math::{Mat4, vec3};
use crate::model::Bounds;

/// The full vertical viewing angle. Narrow, like a portrait lens, so the
/// model is not distorted the way a wide-angle photo is.
pub const FOV_Y_DEGREES: f32 = 35.0;

/// Empty space left around the model, as a fraction of the picture.
const MARGIN: f32 = 1.04;

/// How the model is turned and how close the camera is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Spin about the vertical axis, in radians.
    pub yaw: f32,
    /// Tilt of the top of the model towards the viewer, in radians.
    pub pitch: f32,
    /// 1 fits the whole model; 2 shows it twice as large.
    pub zoom: f32,
}

impl Default for View {
    /// Seen from slightly above.
    fn default() -> View {
        View { yaw: 0.0, pitch: 12f32.to_radians(), zoom: 1.0 }
    }
}

impl View {
    pub const MAX_PITCH: f32 = 1.55;
    pub const MIN_ZOOM: f32 = 0.2;
    pub const MAX_ZOOM: f32 = 20.0;

    /// Keep the tilt short of straight up or down, and the zoom in a range
    /// where something is still visible.
    pub fn clamped(self) -> View {
        View {
            yaw: self.yaw,
            pitch: self.pitch.clamp(-View::MAX_PITCH, View::MAX_PITCH),
            zoom: self.zoom.clamp(View::MIN_ZOOM, View::MAX_ZOOM),
        }
    }
}

/// The two matrices the renderer needs for one frame.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Moves the model's centre to the origin, then spins and tilts it.
    pub object_to_world: Mat4,
    /// Camera position and perspective.
    pub world_to_clip: Mat4,
}

/// Work out the matrices for a picture of `width` x `height` pixels.
///
/// `pixel_aspect` is the width of one pixel divided by its height: 1 for a
/// PNG, and also about 1 for half a terminal character cell, since cells are
/// usually about twice as tall as they are wide.
pub fn frame(bounds: Bounds, view: View, width: usize, height: usize, pixel_aspect: f32) -> Camera {
    let view = view.clamped();
    // A model that is a single point still needs a sensible distance.
    let radius = if bounds.radius > 0.0 && bounds.radius.is_finite() { bounds.radius } else { 1.0 };
    let aspect = (width.max(1) as f32 * pixel_aspect) / height.max(1) as f32;

    // The ball around the model must fit both top-to-bottom and
    // side-to-side, so use whichever viewing angle is narrower.
    let half_y = FOV_Y_DEGREES.to_radians() * 0.5;
    let half_x = (half_y.tan() * aspect).atan();
    let distance = radius * MARGIN / half_y.min(half_x).sin() / view.zoom;

    // Near and far planes hug the ball, which keeps depth values precise.
    // When zoomed in past the ball's surface the near plane stays a little
    // in front of the camera and cuts the model open.
    let near = ((distance - radius) * 0.9).max(radius * 0.02);
    let far = distance + radius * 1.1;

    let object_to_world = Mat4::rotation_x(view.pitch)
        * Mat4::rotation_y(view.yaw)
        * Mat4::translation(vec3(-bounds.center.x, -bounds.center.y, -bounds.center.z));
    let world_to_clip =
        Mat4::perspective(half_y * 2.0, aspect, near, far) * Mat4::translation(vec3(0.0, 0.0, -distance));
    Camera { object_to_world, world_to_clip }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{Vec3, vec4};

    const BOUNDS: Bounds = Bounds { center: vec3(10.0, -3.0, 40.0), radius: 2.5 };

    /// Where a model-space point lands: x and y in -1..1 across the picture,
    /// z in -1..1 between the near and far planes.
    fn project(camera: &Camera, p: Vec3) -> Vec3 {
        let c = (camera.world_to_clip * camera.object_to_world).transform(vec4(p.x, p.y, p.z, 1.0));
        vec3(c.x / c.w, c.y / c.w, c.z / c.w)
    }

    /// Points spread over the surface of the bounding ball.
    fn ball_surface() -> Vec<Vec3> {
        let mut points = Vec::new();
        for i in 0..24 {
            for j in 0..=12 {
                let (a, b) = (i as f32 * 0.2618, j as f32 * 0.2618);
                let dir = vec3(b.sin() * a.cos(), b.cos(), b.sin() * a.sin());
                points.push(BOUNDS.center + dir * BOUNDS.radius);
            }
        }
        points
    }

    #[test]
    fn whole_model_is_in_view_for_any_picture_shape_and_any_turn() {
        for (w, h) in [(200, 120), (120, 200), (80, 80), (300, 40), (3, 1)] {
            for (yaw, pitch) in [(0.0, 0.0), (1.0, 0.5), (4.0, -1.5), (-2.0, 1.55)] {
                let camera = frame(BOUNDS, View { yaw, pitch, zoom: 1.0 }, w, h, 1.0);
                for p in ball_surface() {
                    let s = project(&camera, p);
                    assert!(s.x.abs() <= 1.0 && s.y.abs() <= 1.0 && s.z.abs() <= 1.0, "{w}x{h} yaw {yaw}: {s:?}");
                }
            }
        }
    }

    #[test]
    fn model_fills_most_of_the_shorter_side_of_the_picture() {
        for (w, h) in [(200, 120), (120, 200)] {
            let camera = frame(BOUNDS, View { yaw: 0.0, pitch: 0.0, zoom: 1.0 }, w, h, 1.0);
            let reach = ball_surface()
                .iter()
                .map(|&p| project(&camera, p))
                .fold((0f32, 0f32), |m, s| (m.0.max(s.x.abs()), m.1.max(s.y.abs())));
            let shorter = if w < h { reach.0 } else { reach.1 };
            assert!(shorter > 0.9, "{w}x{h}: reaches only {shorter} of the way to the edge");
        }
    }

    #[test]
    fn centre_of_the_model_is_the_centre_of_the_picture_at_every_angle() {
        for yaw in [0.0, 0.7, 3.0] {
            let camera = frame(BOUNDS, View { yaw, pitch: 0.4, zoom: 1.0 }, 100, 60, 1.0);
            let s = project(&camera, BOUNDS.center);
            assert!(s.x.abs() < 1e-4 && s.y.abs() < 1e-4, "{s:?}");
        }
    }

    #[test]
    fn zoom_two_shows_the_model_about_twice_as_large() {
        let size = |zoom: f32| {
            let camera = frame(BOUNDS, View { yaw: 0.0, pitch: 0.0, zoom }, 100, 100, 1.0);
            // A point slightly above the centre: how high does it appear?
            project(&camera, BOUNDS.center + vec3(0.0, 0.05, 0.0)).y
        };
        let ratio = size(2.0) / size(1.0);
        assert!((ratio - 2.0).abs() < 0.01, "ratio {ratio}");
    }

    #[test]
    fn wide_pixels_squash_the_picture_so_the_model_keeps_its_shape() {
        // With pixels twice as wide as tall, a 50x100 picture is square on
        // screen, so a point as far right as another is up must land at the
        // same fraction of the picture in each direction.
        let camera = frame(BOUNDS, View { yaw: 0.0, pitch: 0.0, zoom: 1.0 }, 50, 100, 2.0);
        let right = project(&camera, BOUNDS.center + vec3(1.0, 0.0, 0.0)).x;
        let up = project(&camera, BOUNDS.center + vec3(0.0, 1.0, 0.0)).y;
        assert!((right - up).abs() < 1e-4, "right {right}, up {up}");
    }

    #[test]
    fn positive_pitch_shows_the_top_of_the_model() {
        // The top of the ball moves towards the viewer, so it ends up nearer
        // (smaller depth) than the bottom.
        let camera = frame(BOUNDS, View { yaw: 0.0, pitch: 0.5, zoom: 1.0 }, 100, 100, 1.0);
        let top = project(&camera, BOUNDS.center + vec3(0.0, BOUNDS.radius, 0.0));
        let bottom = project(&camera, BOUNDS.center - vec3(0.0, BOUNDS.radius, 0.0));
        assert!(top.z < bottom.z);
    }

    #[test]
    fn extreme_requests_are_clamped_to_something_viewable() {
        let v = View { yaw: 0.0, pitch: 9.0, zoom: 1e9 }.clamped();
        assert_eq!((v.pitch, v.zoom), (View::MAX_PITCH, View::MAX_ZOOM));
        let v = View { yaw: 0.0, pitch: -9.0, zoom: 0.0 }.clamped();
        assert_eq!((v.pitch, v.zoom), (-View::MAX_PITCH, View::MIN_ZOOM));
    }

    #[test]
    fn a_single_point_model_still_gets_a_usable_camera() {
        let camera = frame(Bounds { center: vec3(1.0, 2.0, 3.0), radius: 0.0 }, View::default(), 80, 40, 1.0);
        let s = project(&camera, vec3(1.0, 2.0, 3.0));
        assert!(s.x.abs() < 1e-4 && s.y.abs() < 1e-4 && s.z.abs() < 1.0);
    }
}
