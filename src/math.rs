//! The small amount of vector and matrix maths the renderer needs.
//!
//! Conventions (the same ones glTF and OpenGL use):
//! - right-handed coordinates, +Y is up, the camera looks down -Z;
//! - matrices are stored column by column and multiply column vectors,
//!   so `a * b` means "apply `b` first, then `a`".

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

pub const fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

pub const fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

pub const fn vec4(x: f32, y: f32, z: f32, w: f32) -> Vec4 {
    Vec4 { x, y, z, w }
}

impl Vec3 {
    pub const ZERO: Vec3 = vec3(0.0, 0.0, 0.0);

    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Vec3) -> Vec3 {
        vec3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// Unit-length copy. A zero vector stays zero instead of becoming NaN.
    pub fn normalized(self) -> Vec3 {
        let len = self.length();
        if len > 0.0 { self * (1.0 / len) } else { self }
    }

    pub fn min(self, o: Vec3) -> Vec3 {
        vec3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    pub fn max(self, o: Vec3) -> Vec3 {
        vec3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        vec3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        vec3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f32) -> Vec3 {
        vec3(self.x * s, self.y * s, self.z * s)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        vec3(-self.x, -self.y, -self.z)
    }
}

/// A 4x4 matrix. `cols[c][r]` is the entry in column `c`, row `r`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    pub fn translation(t: Vec3) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.cols[3] = [t.x, t.y, t.z, 1.0];
        m
    }

    pub fn scale(s: Vec3) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.cols[0][0] = s.x;
        m.cols[1][1] = s.y;
        m.cols[2][2] = s.z;
        m
    }

    /// Rotation about the X axis (tilts the model towards or away from you).
    pub fn rotation_x(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        let mut m = Mat4::IDENTITY;
        m.cols[1] = [0.0, c, s, 0.0];
        m.cols[2] = [0.0, -s, c, 0.0];
        m
    }

    /// Rotation about the Y axis (the slow spin of the model on display).
    pub fn rotation_y(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        let mut m = Mat4::IDENTITY;
        m.cols[0] = [c, 0.0, -s, 0.0];
        m.cols[2] = [s, 0.0, c, 0.0];
        m
    }

    /// Rotation from a unit quaternion `[x, y, z, w]`, the form glTF stores.
    pub fn from_quaternion(q: [f32; 4]) -> Mat4 {
        let [x, y, z, w] = q;
        let mut m = Mat4::IDENTITY;
        m.cols[0] = [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
        ];
        m.cols[1] = [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
        ];
        m.cols[2] = [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ];
        m
    }

    /// Perspective projection. After dividing by `w`, visible points have
    /// x, y and z all between -1 and 1; z = -1 is the near plane.
    ///
    /// `fov_y` is the full vertical viewing angle in radians and `aspect` is
    /// width divided by height.
    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fov_y * 0.5).tan();
        let mut m = Mat4 { cols: [[0.0; 4]; 4] };
        m.cols[0][0] = f / aspect;
        m.cols[1][1] = f;
        m.cols[2][2] = (far + near) / (near - far);
        m.cols[2][3] = -1.0;
        m.cols[3][2] = 2.0 * far * near / (near - far);
        m
    }

    pub fn transform(&self, v: Vec4) -> Vec4 {
        let c = &self.cols;
        vec4(
            c[0][0] * v.x + c[1][0] * v.y + c[2][0] * v.z + c[3][0] * v.w,
            c[0][1] * v.x + c[1][1] * v.y + c[2][1] * v.z + c[3][1] * v.w,
            c[0][2] * v.x + c[1][2] * v.y + c[2][2] * v.z + c[3][2] * v.w,
            c[0][3] * v.x + c[1][3] * v.y + c[2][3] * v.z + c[3][3] * v.w,
        )
    }

    /// Transform a position (w = 1) by a matrix with no perspective part.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let v = self.transform(vec4(p.x, p.y, p.z, 1.0));
        vec3(v.x, v.y, v.z)
    }

    /// Transform a direction (w = 0): rotation and scale apply, translation
    /// does not.
    pub fn transform_dir(&self, d: Vec3) -> Vec3 {
        let v = self.transform(vec4(d.x, d.y, d.z, 0.0));
        vec3(v.x, v.y, v.z)
    }

    pub fn transposed(&self) -> Mat4 {
        let mut m = Mat4 { cols: [[0.0; 4]; 4] };
        for c in 0..4 {
            for r in 0..4 {
                m.cols[c][r] = self.cols[r][c];
            }
        }
        m
    }

    /// Determinant of the upper-left 3x3 part. Negative means the matrix
    /// mirrors, which turns every triangle inside out.
    pub fn determinant3(&self) -> f32 {
        let c = &self.cols;
        let x = vec3(c[0][0], c[0][1], c[0][2]);
        let y = vec3(c[1][0], c[1][1], c[1][2]);
        let z = vec3(c[2][0], c[2][1], c[2][2]);
        x.cross(y).dot(z)
    }

    /// The matrix that transforms surface normals when `self` transforms
    /// positions: the inverse transpose of the upper-left 3x3 part.
    ///
    /// A plain copy of the 3x3 part is only right for rotations. With a
    /// stretch (say 4x along X) it would tilt normals the wrong way.
    /// Returns `None` when the matrix squashes space flat.
    pub fn normal_matrix(&self) -> Option<Mat4> {
        let c = &self.cols;
        let x = vec3(c[0][0], c[0][1], c[0][2]);
        let y = vec3(c[1][0], c[1][1], c[1][2]);
        let z = vec3(c[2][0], c[2][1], c[2][2]);
        let det = x.cross(y).dot(z);
        if det.abs() < 1e-20 {
            return None;
        }
        // The columns of the inverse transpose are the cross products of the
        // other two columns, divided by the determinant.
        let inv = 1.0 / det;
        let nx = y.cross(z) * inv;
        let ny = z.cross(x) * inv;
        let nz = x.cross(y) * inv;
        let mut m = Mat4::IDENTITY;
        m.cols[0] = [nx.x, nx.y, nx.z, 0.0];
        m.cols[1] = [ny.x, ny.y, ny.z, 0.0];
        m.cols[2] = [nz.x, nz.y, nz.z, 0.0];
        Some(m)
    }
}

impl Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        let mut m = Mat4 { cols: [[0.0; 4]; 4] };
        for c in 0..4 {
            let col = o.cols[c];
            let v = self.transform(vec4(col[0], col[1], col[2], col[3]));
            m.cols[c] = [v.x, v.y, v.z, v.w];
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn product_applies_the_right_hand_matrix_first() {
        // Move right by 1, then turn a quarter turn about Y.
        let m = Mat4::rotation_y(std::f32::consts::FRAC_PI_2) * Mat4::translation(vec3(1.0, 0.0, 0.0));
        // (0,0,0) -> (1,0,0) -> a quarter turn takes +X to -Z.
        assert!(close(m.transform_point(Vec3::ZERO), vec3(0.0, 0.0, -1.0)));
    }

    #[test]
    fn rotation_x_tilts_the_top_towards_the_viewer() {
        let m = Mat4::rotation_x(std::f32::consts::FRAC_PI_2);
        assert!(close(m.transform_point(vec3(0.0, 1.0, 0.0)), vec3(0.0, 0.0, 1.0)));
    }

    #[test]
    fn quaternion_quarter_turn_about_y_matches_rotation_y() {
        let half = std::f32::consts::FRAC_PI_4;
        let q = Mat4::from_quaternion([0.0, half.sin(), 0.0, half.cos()]);
        let r = Mat4::rotation_y(std::f32::consts::FRAC_PI_2);
        for p in [vec3(1.0, 0.0, 0.0), vec3(0.0, 2.0, 0.0), vec3(0.3, -0.4, 5.0)] {
            assert!(close(q.transform_point(p), r.transform_point(p)));
        }
    }

    #[test]
    fn perspective_maps_near_and_far_planes_to_minus_one_and_one() {
        let p = Mat4::perspective(1.0, 2.0, 0.5, 10.0);
        let near = p.transform(vec4(0.0, 0.0, -0.5, 1.0));
        let far = p.transform(vec4(0.0, 0.0, -10.0, 1.0));
        assert!((near.z / near.w + 1.0).abs() < 1e-5);
        assert!((far.z / far.w - 1.0).abs() < 1e-5);
        // w carries the distance in front of the camera.
        assert!((near.w - 0.5).abs() < 1e-6);
    }

    #[test]
    fn perspective_puts_the_edge_of_the_view_at_one() {
        // A 90 degree vertical view: a point as high as it is far away sits
        // exactly on the top edge.
        let p = Mat4::perspective(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 100.0);
        let v = p.transform(vec4(0.0, 3.0, -3.0, 1.0));
        assert!((v.y / v.w - 1.0).abs() < 1e-5);
    }

    #[test]
    fn normal_matrix_keeps_normals_perpendicular_under_stretch() {
        // A surface tilted 45 degrees, stretched 4x along X.
        let m = Mat4::scale(vec3(4.0, 1.0, 1.0));
        let along_surface = vec3(1.0, -1.0, 0.0);
        let normal = vec3(1.0, 1.0, 0.0);
        let n = m.normal_matrix().unwrap().transform_dir(normal);
        let t = m.transform_dir(along_surface);
        assert!(n.dot(t).abs() < 1e-5);
    }

    #[test]
    fn mirror_has_negative_determinant() {
        assert!(Mat4::scale(vec3(-1.0, 1.0, 1.0)).determinant3() < 0.0);
        assert!(Mat4::rotation_y(1.0).determinant3() > 0.0);
    }

    #[test]
    fn flat_matrix_has_no_normal_matrix() {
        assert!(Mat4::scale(vec3(1.0, 0.0, 1.0)).normal_matrix().is_none());
    }
}
