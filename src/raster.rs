//! The software rasterizer: turns triangles into coloured pixels.
//!
//! For every triangle of the model, in order:
//! 1. **Transform** each corner from model space to "clip space" with one
//!    matrix multiply (spin, camera position and perspective combined).
//! 2. **Clip** away the parts outside the view, most importantly anything
//!    behind the camera, where the perspective divide would give nonsense.
//! 3. **Project**: divide by `w` (the distance in front of the camera) so far
//!    things get smaller, then scale to pixel coordinates.
//! 4. **Cull** triangles that face away from the camera.
//! 5. **Fill**: visit each pixel whose centre is inside the triangle.
//! 6. **Depth test**: keep the pixel only if nothing nearer was drawn there.
//! 7. **Shade**: look up the texture colour and multiply by the light.

use crate::math::{Mat4, Vec2, Vec3, Vec4, vec4};
use crate::model::{Material, Model};
use crate::texture::{Texture, linear_to_srgb};

/// The picture being drawn, plus how far away the surface at each pixel is.
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    /// sRGB red, green, blue per pixel, row by row from the top.
    pub color: Vec<[u8; 3]>,
    /// Depth per pixel: -1 at the near plane, 1 at the far plane, infinity
    /// where nothing has been drawn.
    pub depth: Vec<f32>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Framebuffer {
        Framebuffer {
            width,
            height,
            color: vec![[0, 0, 0]; width * height],
            depth: vec![f32::INFINITY; width * height],
        }
    }

    /// Fill with one colour and forget all depths.
    pub fn clear(&mut self, background: [u8; 3]) {
        self.color.fill(background);
        self.depth.fill(f32::INFINITY);
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        self.color[y * self.width + x]
    }
}

/// One light infinitely far away (like the sun) plus an even "ambient" glow
/// so that surfaces facing away from the light are not pure black.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Unit vector pointing from the surface towards the light.
    pub direction: Vec3,
    /// Brightness everywhere, 0..1.
    pub ambient: f32,
    /// Extra brightness of a surface facing the light head on.
    pub diffuse: f32,
}

impl Default for Light {
    /// Above, to the left of and behind the viewer.
    fn default() -> Light {
        Light { direction: Vec3 { x: -0.45, y: 0.65, z: 0.6 }.normalized(), ambient: 0.22, diffuse: 0.78 }
    }
}

/// What one call to [`Renderer::render`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Triangles in the model.
    pub triangles: usize,
    /// Triangles left after removing those outside the view, facing away, or
    /// too thin to have any area on screen.
    pub drawn: usize,
}

/// A triangle corner on its way through the pipeline.
#[derive(Clone, Copy, Default)]
struct Varying {
    clip: Vec4,
    uv: Vec2,
    /// Cosine of the angle between the surface normal and the light.
    n_dot_l: f32,
}

impl Varying {
    fn lerp(a: &Varying, b: &Varying, t: f32) -> Varying {
        let mix = |x: f32, y: f32| x + (y - x) * t;
        Varying {
            clip: vec4(
                mix(a.clip.x, b.clip.x),
                mix(a.clip.y, b.clip.y),
                mix(a.clip.z, b.clip.z),
                mix(a.clip.w, b.clip.w),
            ),
            uv: Vec2 { x: mix(a.uv.x, b.uv.x), y: mix(a.uv.y, b.uv.y) },
            n_dot_l: mix(a.n_dot_l, b.n_dot_l),
        }
    }
}

/// The six sides of the view volume. A point is inside a side when its
/// distance is not negative.
const PLANES: [fn(Vec4) -> f32; 6] = [
    |v| v.w + v.z, // near
    |v| v.w - v.z, // far
    |v| v.w + v.x, // left
    |v| v.w - v.x, // right
    |v| v.w + v.y, // bottom
    |v| v.w - v.y, // top
];

/// One bit per plane the point is outside of, in the order of [`PLANES`].
fn outcode(v: Vec4) -> u8 {
    // Each test is written as "not inside" so that NaN counts as outside.
    let outside = |inside: bool, bit: u8| if inside { 0 } else { bit };
    outside(v.w + v.z >= 0.0, 1)
        | outside(v.w - v.z >= 0.0, 2)
        | outside(v.w + v.x >= 0.0, 4)
        | outside(v.w - v.x >= 0.0, 8)
        | outside(v.w + v.y >= 0.0, 16)
        | outside(v.w - v.y >= 0.0, 32)
}

/// A triangle cut by six planes has at most nine corners.
const MAX_CLIPPED: usize = 9;

/// Cut a triangle down to the part inside the planes named in `planes`
/// (Sutherland-Hodgman clipping). Returns the corners of the remaining
/// polygon and how many there are; fewer than three means nothing is left.
fn clip_polygon(tri: [Varying; 3], planes: u8) -> ([Varying; MAX_CLIPPED], usize) {
    let mut poly = [Varying::default(); MAX_CLIPPED];
    poly[..3].copy_from_slice(&tri);
    let mut n = 3;
    for (i, plane) in PLANES.iter().enumerate() {
        if planes & (1 << i) == 0 {
            continue;
        }
        let mut out = [Varying::default(); MAX_CLIPPED];
        let mut m = 0;
        for k in 0..n {
            let (a, b) = (&poly[k], &poly[(k + 1) % n]);
            let (da, db) = (plane(a.clip), plane(b.clip));
            let (a_in, b_in) = (da >= 0.0, db >= 0.0);
            if a_in && m < MAX_CLIPPED {
                out[m] = *a;
                m += 1;
            }
            if a_in != b_in && m < MAX_CLIPPED {
                // Always walk from the inside corner to the outside one, so
                // two triangles sharing this edge compute the very same
                // crossing point and leave no crack between them.
                out[m] = if a_in { Varying::lerp(a, b, da / (da - db)) } else { Varying::lerp(b, a, db / (db - da)) };
                m += 1;
            }
        }
        poly = out;
        n = m;
        if n < 3 {
            return (poly, 0);
        }
    }
    (poly, n)
}

/// Pixel coordinates are snapped to 1/256 of a pixel and handled as whole
/// numbers from then on. Whole-number arithmetic is exact, so two triangles
/// that share an edge always agree on which of them owns a pixel on it.
pub const SUBPIXEL: i64 = 256;

/// Snap a pixel coordinate to the sub-pixel grid.
pub fn snap(v: f32) -> i64 {
    round_half_away(v * SUBPIXEL as f32)
}

/// `x` to the nearest whole number, halves away from zero: what
/// `x.round() as i64` means. Written out because on plain x86-64 `round` is a
/// call into the C library, and on Windows that call was three quarters of
/// the time spent drawing a large model.
#[inline(always)]
fn round_half_away(x: f32) -> i64 {
    // From 2^23 up every f32 is already whole; NaN and infinities land here
    // too, and `as` turns them into 0 and the largest or smallest i64.
    if x.is_nan() || x.abs() >= 8_388_608.0 {
        return x as i64;
    }
    let whole = x as i64; // rounds towards zero; exact in this range
    let frac = x - whole as f32; // exact in this range
    whole + (frac >= 0.5) as i64 - (frac <= -0.5) as i64
}

/// Twice the signed area of triangle `a`, `b`, `p`. Positive when `p` is on
/// the inside of edge `a -> b` for a triangle that turns clockwise on screen
/// (y pointing down).
fn edge(ax: i64, ay: i64, bx: i64, by: i64, px: i64, py: i64) -> i64 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

/// Call `plot(x, y, weights)` once for every pixel whose centre is inside the
/// triangle with corners `(xs[i], ys[i])`, given in sub-pixel units (see
/// [`snap`]) with y pointing down.
///
/// `weights` says how close the pixel is to each corner: three numbers that
/// add up to 1, with `[1, 0, 0]` exactly at corner 0. Any value known at the
/// corners can be found at the pixel by weighting it with these.
///
/// A pixel centre lying exactly on an edge shared by two triangles is given
/// to exactly one of them (the "top-left rule"), so meshes show neither gaps
/// nor doubly drawn pixels along their seams.
#[inline(always)]
pub fn fill_triangle(
    xs: [i64; 3],
    ys: [i64; 3],
    width: usize,
    height: usize,
    mut plot: impl FnMut(usize, usize, [f32; 3]),
) {
    let area = edge(xs[0], ys[0], xs[1], ys[1], xs[2], ys[2]);
    if area == 0 || width == 0 || height == 0 {
        return;
    }
    // Work on a copy that turns clockwise on screen, remembering which
    // corner went where.
    let (i1, i2) = if area > 0 { (1, 2) } else { (2, 1) };
    let (ax, ay, bx, by, cx, cy) = (xs[0], ys[0], xs[i1], ys[i1], xs[i2], ys[i2]);
    let inv_area = 1.0 / area.abs() as f32;

    // The pixels whose centres could be inside: centres are at half-pixels.
    let half = SUBPIXEL / 2;
    let first = |lo: i64| (lo - half + SUBPIXEL - 1).div_euclid(SUBPIXEL).max(0);
    let last = |hi: i64, size: usize| (hi - half).div_euclid(SUBPIXEL).min(size as i64 - 1);
    let (x0, x1) = (first(ax.min(bx).min(cx)), last(ax.max(bx).max(cx), width));
    let (y0, y1) = (first(ay.min(by).min(cy)), last(ay.max(by).max(cy), height));
    if x0 > x1 || y0 > y1 {
        return;
    }

    // Top-left rule: a centre exactly on an edge counts as inside only for a
    // top edge (flat, running left to right) or a left edge (running up).
    let bias = |x0: i64, y0: i64, x1: i64, y1: i64| {
        let (dx, dy) = (x1 - x0, y1 - y0);
        if (dy == 0 && dx > 0) || dy < 0 { 0 } else { -1 }
    };
    let (bias_a, bias_b, bias_c) = (bias(bx, by, cx, cy), bias(cx, cy, ax, ay), bias(ax, ay, bx, by));

    // Edge values at the first pixel centre, then how they change per pixel.
    let (px, py) = (x0 * SUBPIXEL + half, y0 * SUBPIXEL + half);
    let mut row_a = edge(bx, by, cx, cy, px, py);
    let mut row_b = edge(cx, cy, ax, ay, px, py);
    let mut row_c = edge(ax, ay, bx, by, px, py);
    let (step_x_a, step_y_a) = (-(cy - by) * SUBPIXEL, (cx - bx) * SUBPIXEL);
    let (step_x_b, step_y_b) = (-(ay - cy) * SUBPIXEL, (ax - cx) * SUBPIXEL);
    let (step_x_c, step_y_c) = (-(by - ay) * SUBPIXEL, (bx - ax) * SUBPIXEL);

    for y in y0..=y1 {
        let (mut wa, mut wb, mut wc) = (row_a, row_b, row_c);
        let mut entered = false;
        for x in x0..=x1 {
            // All three non-negative: the sign bit of the OR is clear.
            if ((wa + bias_a) | (wb + bias_b) | (wc + bias_c)) >= 0 {
                entered = true;
                let mut weights = [0.0; 3];
                weights[0] = wa as f32 * inv_area;
                weights[i1] = wb as f32 * inv_area;
                weights[i2] = wc as f32 * inv_area;
                plot(x as usize, y as usize, weights);
            } else if entered {
                // A triangle is convex: once out of it, the row is done.
                break;
            }
            wa += step_x_a;
            wb += step_x_b;
            wc += step_x_c;
        }
        row_a += step_y_a;
        row_b += step_y_b;
        row_c += step_y_c;
    }
}

/// Holds scratch memory between frames so that drawing does not allocate.
#[derive(Default)]
pub struct Renderer {
    /// Per vertex: clip-space position, light cosine, outcode.
    transformed: Vec<(Vec4, f32, u8)>,
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer::default()
    }

    /// Draw `model` into `fb` on top of whatever is already there.
    ///
    /// `object_to_world` places the model (its spin and tilt);
    /// `world_to_clip` is the camera and its perspective. The light direction
    /// is in world space, so it stays put while the model turns.
    pub fn render(
        &mut self,
        fb: &mut Framebuffer,
        model: &Model,
        object_to_world: &Mat4,
        world_to_clip: &Mat4,
        light: &Light,
    ) -> Stats {
        let mut stats = Stats { triangles: model.triangle_count(), drawn: 0 };
        if fb.width == 0 || fb.height == 0 {
            return stats;
        }
        let object_to_clip = *world_to_clip * *object_to_world;
        let normal_matrix = object_to_world.normal_matrix().unwrap_or(Mat4::IDENTITY);
        let fallback = Material::default();

        for mesh in &model.meshes {
            let material = model.materials.get(mesh.material).unwrap_or(&fallback);
            let texture = material.texture.and_then(|i| model.textures.get(i));

            // Step 1 for every vertex of the mesh, once, however many
            // triangles share it.
            self.transformed.clear();
            self.transformed.extend(mesh.vertices.iter().map(|v| {
                let clip = object_to_clip.transform(vec4(v.pos.x, v.pos.y, v.pos.z, 1.0));
                let normal = normal_matrix.transform_dir(v.normal).normalized();
                (clip, normal.dot(light.direction), outcode(clip))
            }));

            for tri in mesh.indices.as_chunks::<3>().0 {
                let corner = |i: u32| {
                    let i = i as usize;
                    let (clip, n_dot_l, code) = *self.transformed.get(i)?;
                    Some((Varying { clip, uv: mesh.vertices[i].uv, n_dot_l }, code))
                };
                let (Some((a, ca)), Some((b, cb)), Some((c, cc))) = (corner(tri[0]), corner(tri[1]), corner(tri[2]))
                else {
                    continue;
                };

                // Step 2. Most triangles are entirely inside the view (no
                // bits set) or entirely outside one side of it.
                if ca & cb & cc != 0 {
                    continue;
                }
                let crossed = ca | cb | cc;
                if crossed == 0 {
                    stats.drawn += draw_triangle(fb, [a, b, c], material, texture, light) as usize;
                } else {
                    let (poly, n) = clip_polygon([a, b, c], crossed);
                    let mut any = false;
                    for k in 1..n.saturating_sub(1) {
                        any |= draw_triangle(fb, [poly[0], poly[k], poly[k + 1]], material, texture, light);
                    }
                    stats.drawn += any as usize;
                }
            }
        }
        stats
    }
}

/// Steps 3 to 7 for one triangle that is already inside the view volume.
/// Returns false if it was culled.
fn draw_triangle(
    fb: &mut Framebuffer,
    v: [Varying; 3],
    material: &Material,
    texture: Option<&Texture>,
    light: &Light,
) -> bool {
    let (width, height) = (fb.width, fb.height);

    // Step 3: perspective divide, then stretch -1..1 to the pixel grid.
    // Clip space has y pointing up, the screen has y pointing down.
    let mut inv_w = [0.0f32; 3];
    let mut z = [0.0f32; 3];
    let mut xs = [0i64; 3];
    let mut ys = [0i64; 3];
    for i in 0..3 {
        let iw = 1.0 / v[i].clip.w;
        inv_w[i] = iw;
        z[i] = v[i].clip.z * iw;
        xs[i] = snap((v[i].clip.x * iw * 0.5 + 0.5) * width as f32);
        ys[i] = snap((0.5 - v[i].clip.y * iw * 0.5) * height as f32);
    }

    // Step 4. Corners listed anticlockwise mark the front of a triangle.
    // Flipping y for the screen turns that into a negative area here.
    let area = edge(xs[0], ys[0], xs[1], ys[1], xs[2], ys[2]);
    if area == 0 {
        return false;
    }
    let front = area < 0;
    if !front && !material.double_sided {
        return false;
    }

    // Lighting is worked out at the corners and blended across the triangle
    // (Gouraud shading). Seen from behind, the surface faces the other way.
    let facing = if front { 1.0 } else { -1.0 };
    let lit = |n_dot_l: f32| (light.ambient + light.diffuse * (facing * n_dot_l).max(0.0)).min(1.0);
    // Everything that varies across the triangle is divided by w here and
    // multiplied back per pixel. See the comment in the loop below.
    let light_w = [lit(v[0].n_dot_l) * inv_w[0], lit(v[1].n_dot_l) * inv_w[1], lit(v[2].n_dot_l) * inv_w[2]];
    let u_w = [v[0].uv.x * inv_w[0], v[1].uv.x * inv_w[1], v[2].uv.x * inv_w[2]];
    let v_w = [v[0].uv.y * inv_w[0], v[1].uv.y * inv_w[1], v[2].uv.y * inv_w[2]];

    // Pick the texture size that roughly matches the triangle's size on
    // screen: how many texels does it span, per pixel it covers?
    let level = texture.map_or(0, |t| {
        let (du1, dv1) = (v[1].uv.x - v[0].uv.x, v[1].uv.y - v[0].uv.y);
        let (du2, dv2) = (v[2].uv.x - v[0].uv.x, v[2].uv.y - v[0].uv.y);
        let texels = (du1 * dv2 - du2 * dv1).abs() * (t.width() * t.height()) as f32;
        let pixels = area.abs() as f32 / (SUBPIXEL * SUBPIXEL) as f32;
        t.level_for(texels / pixels)
    });

    let base = material.base_color;
    let cutoff = material.alpha_cutoff;
    let (color, depth) = (&mut fb.color, &mut fb.depth);

    // Step 5.
    fill_triangle(xs, ys, width, height, |x, y, k| {
        // Step 6. Depth after the divide changes evenly across the screen,
        // so plain weighting is right for it.
        let i = y * width + x;
        let depth_here = k[0] * z[0] + k[1] * z[1] + k[2] * z[2];
        // NaN is not "less than" anything, so broken depths are dropped too.
        let nearer = depth_here < depth[i];
        if !nearer {
            return;
        }

        // Step 7. Texture coordinates do NOT change evenly across the screen:
        // the far half of a floor takes up fewer pixels than the near half.
        // What does change evenly is "value / w" and "1 / w", so blend those
        // and divide. This is perspective-correct interpolation.
        let w = 1.0 / (k[0] * inv_w[0] + k[1] * inv_w[1] + k[2] * inv_w[2]);
        let brightness = (k[0] * light_w[0] + k[1] * light_w[1] + k[2] * light_w[2]) * w;
        let mut c = base;
        if let Some(t) = texture {
            let tu = (k[0] * u_w[0] + k[1] * u_w[1] + k[2] * u_w[2]) * w;
            let tv = (k[0] * v_w[0] + k[1] * v_w[1] + k[2] * v_w[2]) * w;
            let texel = t.sample(tu, tv, level);
            c = [c[0] * texel[0], c[1] * texel[1], c[2] * texel[2], c[3] * texel[3]];
        }
        if let Some(cutoff) = cutoff
            && c[3] < cutoff
        {
            return;
        }
        depth[i] = depth_here;
        color[i] =
            [linear_to_srgb(c[0] * brightness), linear_to_srgb(c[1] * brightness), linear_to_srgb(c[2] * brightness)];
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{vec2, vec3};
    use crate::model::{Mesh, Vertex};

    /// Collect the pixels a triangle given in pixel coordinates covers.
    fn covered(points: [(f32, f32); 3], width: usize, height: usize) -> Vec<(usize, usize)> {
        let xs = points.map(|p| snap(p.0));
        let ys = points.map(|p| snap(p.1));
        let mut out = Vec::new();
        fill_triangle(xs, ys, width, height, |x, y, _| out.push((x, y)));
        out.sort();
        out
    }

    /// The right answer, worked out in double precision without any library
    /// `round`: an optimised build turns `(x as f64).round()` back into the
    /// f32 `round` call, and MinGW's version of that rounds 0.49999997 up to 1.
    fn exact_round(x: f32) -> i64 {
        let d = x as f64;
        if !d.is_finite() || d.abs() >= 8_388_608.0 {
            return d as i64; // already whole, or saturates like `x.round() as i64`
        }
        ((d.abs() + 0.5).floor() * d.signum()) as i64 // `+ 0.5` is exact here
    }

    /// Check snapping's rounding against `exact_round` for every `step`-th f32.
    fn check_rounding(step: usize) {
        for bits in (0..=u32::MAX).step_by(step) {
            let x = f32::from_bits(bits);
            assert_eq!(round_half_away(x), exact_round(x), "{x:e}");
        }
    }

    #[test]
    fn snapping_rounds_to_the_nearest_step_and_halves_away_from_zero() {
        let below_half = 0.5f32.next_down();
        for (x, want) in [
            (0.0, 0),
            (-0.0, 0),
            (0.5, 1),
            (-0.5, -1),
            (1.5, 2),
            (2.5, 3),
            (-2.5, -3),
            (below_half, 0),
            (-below_half, 0),
            (8_388_607.5, 8_388_608),
            (-8_388_607.5, -8_388_608),
            (1e10, 10_000_000_000),
        ] {
            assert_eq!(round_half_away(x), want, "{x:e}");
        }
        // Just either side of every half and whole number a snapped pixel
        // coordinate can reach on a large screen.
        for k in -1_000_000..=1_000_000 {
            for x in [k as f32, k as f32 + 0.5] {
                for y in [x.next_down(), x, x.next_up()] {
                    assert_eq!(round_half_away(y), exact_round(y), "{y:e}");
                }
            }
        }
        check_rounding(1009);
    }

    /// All 4,294,967,296 f32 values; takes a while.
    /// Run with `cargo test --release -- --ignored`.
    #[test]
    #[ignore]
    fn snapping_rounds_every_f32_exactly() {
        check_rounding(1);
    }

    #[test]
    fn half_a_square_fills_the_pixels_whose_centres_are_inside() {
        // Top-left half of a 4x4 square. Centres are at x + 0.5, y + 0.5, so
        // pixel (x, y) is inside when x + y < 3. The four centres exactly on
        // the diagonal (x + y = 3) belong to the other half.
        let got = covered([(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], 4, 4);
        assert_eq!(got, [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (2, 0)]);
    }

    #[test]
    fn corner_order_does_not_change_which_pixels_fill() {
        let a = covered([(0.3, 0.2), (7.6, 1.1), (2.2, 6.9)], 8, 8);
        let b = covered([(2.2, 6.9), (7.6, 1.1), (0.3, 0.2)], 8, 8);
        assert!(!a.is_empty());
        assert_eq!(a, b);
    }

    #[test]
    fn triangles_sharing_edges_cover_every_pixel_exactly_once() {
        // A fan of triangles around an awkward centre point, reaching well
        // past the edges of a 24x16 picture. Many pixel centres lie exactly
        // on the spokes; none may be drawn twice or missed.
        let (w, h) = (24usize, 16usize);
        let centre = (11.5, 7.5);
        #[rustfmt::skip]
        let rim = [
            (-8.0, -8.0), (5.5, -8.0), (11.5, -8.0), (31.5, -8.0), (40.0, 7.5),
            (40.0, 24.0), (23.5, 19.5), (11.5, 24.0), (-0.5, 19.5), (-8.0, 7.5),
        ];
        let mut count = vec![0u32; w * h];
        for i in 0..rim.len() {
            let tri = [centre, rim[i], rim[(i + 1) % rim.len()]];
            for (x, y) in covered(tri, w, h) {
                count[y * w + x] += 1;
            }
        }
        assert!(count.iter().all(|&c| c == 1), "coverage counts: {count:?}");
    }

    #[test]
    fn weights_recover_the_pixel_centre_from_the_corners() {
        let points = [(1.25, 0.5), (14.0, 3.75), (4.5, 12.0)];
        let xs = points.map(|p| snap(p.0));
        let ys = points.map(|p| snap(p.1));
        let mut checked = 0;
        fill_triangle(xs, ys, 16, 16, |x, y, k| {
            let px = k[0] * points[0].0 + k[1] * points[1].0 + k[2] * points[2].0;
            let py = k[0] * points[0].1 + k[1] * points[1].1 + k[2] * points[2].1;
            assert!((px - (x as f32 + 0.5)).abs() < 1e-3 && (py - (y as f32 + 0.5)).abs() < 1e-3);
            checked += 1;
        });
        assert!(checked > 40);
    }

    #[test]
    fn triangle_entirely_off_the_picture_draws_nothing() {
        assert!(covered([(-50.0, -50.0), (-10.0, -50.0), (-10.0, -5.0)], 8, 8).is_empty());
        assert!(covered([(100.0, 2.0), (140.0, 2.0), (100.0, 40.0)], 8, 8).is_empty());
    }

    // ---- whole-pipeline tests -------------------------------------------

    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

    /// Full brightness everywhere, so pixel colours equal material colours.
    const FLAT_LIGHT: Light = Light { direction: vec3(0.0, 0.0, 1.0), ambient: 1.0, diffuse: 0.0 };

    fn vertex(x: f32, y: f32, z: f32, u: f32, v: f32) -> Vertex {
        Vertex { pos: vec3(x, y, z), normal: vec3(0.0, 0.0, 1.0), uv: vec2(u, v) }
    }

    fn one_material_model(vertices: Vec<Vertex>, indices: Vec<u32>, material: Material) -> Model {
        Model { meshes: vec![Mesh { vertices, indices, material: 0 }], materials: vec![material], textures: vec![] }
    }

    fn coloured(color: [f32; 4]) -> Material {
        Material { base_color: color, ..Material::default() }
    }

    /// A camera at the origin looking down -Z with a 90 degree view: at
    /// distance d the picture is 2d wide and 2d tall.
    fn camera() -> Mat4 {
        Mat4::perspective(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 100.0)
    }

    fn draw(model: &Model, size: usize) -> (Framebuffer, Stats) {
        let mut fb = Framebuffer::new(size, size);
        let stats = Renderer::new().render(&mut fb, model, &Mat4::IDENTITY, &camera(), &FLAT_LIGHT);
        (fb, stats)
    }

    /// A square facing the camera that fills the whole picture at depth `z`.
    fn wall(z: f32) -> Vec<Vertex> {
        let d = -z;
        vec![
            vertex(-d, -d, z, 0.0, 1.0),
            vertex(d, -d, z, 1.0, 1.0),
            vertex(d, d, z, 1.0, 0.0),
            vertex(-d, d, z, 0.0, 0.0),
        ]
    }

    const WALL_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

    #[test]
    fn model_space_up_and_right_are_up_and_right_on_screen() {
        // A small triangle in the upper right of the view.
        let model = one_material_model(
            vec![vertex(0.5, 0.5, -1.0, 0.0, 0.0), vertex(0.9, 0.5, -1.0, 0.0, 0.0), vertex(0.9, 0.9, -1.0, 0.0, 0.0)],
            vec![0, 1, 2],
            coloured(RED),
        );
        let (fb, stats) = draw(&model, 20);
        assert_eq!(stats, Stats { triangles: 1, drawn: 1 });
        let red: Vec<(usize, usize)> = (0..20)
            .flat_map(|y| (0..20).map(move |x| (x, y)))
            .filter(|&(x, y)| fb.pixel(x, y) == [255, 0, 0])
            .collect();
        assert!(!red.is_empty());
        assert!(red.iter().all(|&(x, y)| x >= 15 && y < 5), "red pixels at {red:?}");
    }

    #[test]
    fn the_nearer_surface_wins_whatever_the_drawing_order() {
        for near_first in [true, false] {
            let near = Mesh { vertices: wall(-2.0), indices: WALL_INDICES.to_vec(), material: 0 };
            let far = Mesh { vertices: wall(-5.0), indices: WALL_INDICES.to_vec(), material: 1 };
            let meshes = if near_first { vec![near, far] } else { vec![far, near] };
            let model = Model { meshes, materials: vec![coloured(RED), coloured(GREEN)], textures: vec![] };
            let (fb, _) = draw(&model, 8);
            assert!(fb.color.iter().all(|&c| c == [255, 0, 0]), "near_first = {near_first}");
        }
    }

    #[test]
    fn two_triangles_of_a_wall_leave_no_gap_along_the_diagonal() {
        let model = one_material_model(wall(-3.0), WALL_INDICES.to_vec(), coloured(GREEN));
        let (fb, _) = draw(&model, 33);
        assert!(fb.color.iter().all(|&c| c == [0, 255, 0]));
    }

    #[test]
    fn back_faces_are_skipped_unless_the_material_is_double_sided() {
        // The wall with its corners listed clockwise: it faces away.
        let backwards = vec![0, 2, 1, 0, 3, 2];
        let single = one_material_model(wall(-3.0), backwards.clone(), coloured(RED));
        let (fb, stats) = draw(&single, 8);
        assert_eq!(stats.drawn, 0);
        assert!(fb.color.iter().all(|&c| c == [0, 0, 0]));

        let double = one_material_model(wall(-3.0), backwards, Material { double_sided: true, ..coloured(RED) });
        let (fb, stats) = draw(&double, 8);
        assert_eq!(stats.drawn, 2);
        assert!(fb.color.iter().all(|&c| c == [255, 0, 0]));
    }

    #[test]
    fn the_back_of_a_double_sided_surface_is_lit_as_if_it_faced_the_viewer() {
        // Normals point away from the camera (-Z); the light shines from the
        // camera. Seen from behind, the surface must still be fully lit.
        let mut vertices = wall(-3.0);
        for v in &mut vertices {
            v.normal = vec3(0.0, 0.0, -1.0);
        }
        let model =
            one_material_model(vertices, vec![0, 2, 1, 0, 3, 2], Material { double_sided: true, ..coloured(RED) });
        let light = Light { direction: vec3(0.0, 0.0, 1.0), ambient: 0.0, diffuse: 1.0 };
        let mut fb = Framebuffer::new(8, 8);
        Renderer::new().render(&mut fb, &model, &Mat4::IDENTITY, &camera(), &light);
        assert!(fb.color.iter().all(|&c| c == [255, 0, 0]));
    }

    #[test]
    fn a_surface_facing_away_from_the_light_gets_only_ambient_light() {
        let model = one_material_model(wall(-3.0), WALL_INDICES.to_vec(), coloured([1.0, 1.0, 1.0, 1.0]));
        let lit = |direction: Vec3| {
            let light = Light { direction, ambient: 0.25, diffuse: 0.75 };
            let mut fb = Framebuffer::new(4, 4);
            Renderer::new().render(&mut fb, &model, &Mat4::IDENTITY, &camera(), &light);
            fb.pixel(2, 2)[0]
        };
        assert_eq!(lit(vec3(0.0, 0.0, 1.0)), 255, "light head on");
        assert_eq!(lit(vec3(0.0, 0.0, -1.0)), linear_to_srgb(0.25), "light from behind");
        let slanted = lit(vec3(0.0, 0.8, 0.6));
        assert_eq!(slanted, linear_to_srgb(0.25 + 0.75 * 0.6), "light at an angle");
    }

    #[test]
    fn spinning_the_model_changes_its_lighting_but_not_the_light() {
        // Turn the wall's normal (+Z) a quarter turn to +X: a light from +X
        // then hits it head on. The wall itself is edge-on after the turn, so
        // check the lighting of a second wall that ends up facing the camera.
        let mut vertices = wall(-3.0);
        // Before the spin this wall faces -X and stands to the camera's
        // right; a quarter turn about Y brings it to face +Z.
        for v in &mut vertices {
            let p = v.pos;
            // Inverse of the quarter turn: (x, y, z) -> (-z, y, x).
            v.pos = vec3(-p.z, p.y, p.x);
            v.normal = vec3(-1.0, 0.0, 0.0);
        }
        let model = one_material_model(vertices, WALL_INDICES.to_vec(), coloured([1.0, 1.0, 1.0, 1.0]));
        let light = Light { direction: vec3(0.0, 0.0, 1.0), ambient: 0.0, diffuse: 1.0 };
        let mut fb = Framebuffer::new(4, 4);
        let spin = Mat4::rotation_y(std::f32::consts::FRAC_PI_2);
        Renderer::new().render(&mut fb, &model, &spin, &camera(), &light);
        assert!(fb.color.iter().all(|&c| c == [255, 255, 255]), "{:?}", fb.color);
    }

    #[test]
    fn a_triangle_crossing_the_near_plane_is_cut_not_garbled() {
        // A floor strip from in front of the camera to behind it, in the
        // lower half of the view. Without clipping, the corners behind the
        // camera would be projected upside down into the upper half.
        // (Not centred on the camera, so that both of its triangles are
        // partly in view.)
        let floor = vec![
            vertex(-50.0, -1.0, -60.0, 0.0, 0.0),
            vertex(50.0, -1.0, -60.0, 0.0, 0.0),
            vertex(50.0, -1.0, 40.0, 0.0, 0.0),
            vertex(-50.0, -1.0, 40.0, 0.0, 0.0),
        ];
        // Listed so the top of the floor is the front face.
        let model = one_material_model(floor, vec![0, 2, 1, 0, 3, 2], coloured(GREEN));
        let (fb, stats) = draw(&model, 16);
        assert_eq!(stats.drawn, 2);
        for y in 0..16 {
            for x in 0..16 {
                let expected = if y >= 8 { [0, 255, 0] } else { [0, 0, 0] };
                // The horizon row itself (y = 8) is where the far edge lands.
                if y != 8 {
                    assert_eq!(fb.pixel(x, y), expected, "pixel ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn a_triangle_entirely_behind_the_camera_draws_nothing() {
        let model = one_material_model(
            vec![vertex(-1.0, -1.0, 2.0, 0.0, 0.0), vertex(1.0, -1.0, 2.0, 0.0, 0.0), vertex(0.0, 1.0, 2.0, 0.0, 0.0)],
            vec![0, 1, 2],
            Material { double_sided: true, ..coloured(RED) },
        );
        let (fb, stats) = draw(&model, 8);
        assert_eq!(stats.drawn, 0);
        assert!(fb.color.iter().all(|&c| c == [0, 0, 0]));
        assert!(fb.depth.iter().all(|&d| d == f32::INFINITY));
    }

    #[test]
    fn a_huge_triangle_around_the_view_fills_it_without_overflow() {
        let far = 1.0e6;
        let model = one_material_model(
            vec![
                vertex(-far, -far, -1.0, 0.0, 0.0),
                vertex(far, -far, -1.0, 0.0, 0.0),
                vertex(0.0, far, -1.0, 0.0, 0.0),
            ],
            vec![0, 1, 2],
            coloured(RED),
        );
        let (fb, _) = draw(&model, 8);
        assert!(fb.color.iter().all(|&c| c == [255, 0, 0]));
    }

    #[test]
    fn broken_input_is_skipped_without_panicking() {
        let model = one_material_model(
            vec![
                vertex(f32::NAN, 0.0, -1.0, 0.0, 0.0),
                vertex(1.0, f32::INFINITY, -1.0, 0.0, 0.0),
                vertex(0.0, 1.0, -1.0, 0.0, 0.0),
            ],
            vec![0, 1, 2, 0, 1, 77],
            coloured(RED),
        );
        let (fb, _) = draw(&model, 8);
        assert!(fb.color.iter().all(|&c| c == [0, 0, 0]));
    }

    /// Left half black, right half white.
    fn black_white() -> Texture {
        let mut texels = Vec::new();
        for _ in 0..4 {
            texels.extend([[0, 0, 0, 255]; 2]);
            texels.extend([[255, 255, 255, 255]; 2]);
        }
        Texture::from_rgba8(4, 4, texels)
    }

    #[test]
    fn texture_is_drawn_the_right_way_round() {
        // 2x2 picture: red top-left, green top-right, blue bottom-left,
        // white bottom-right, on a wall facing the camera.
        let texels = vec![[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]];
        let mut model =
            one_material_model(wall(-3.0), WALL_INDICES.to_vec(), Material { texture: Some(0), ..Material::default() });
        let mut texture = Texture::from_rgba8(2, 2, texels);
        texture.wrap_u = crate::texture::Wrap::Clamp;
        texture.wrap_v = crate::texture::Wrap::Clamp;
        model.textures.push(texture);
        let (fb, _) = draw(&model, 8);
        assert_eq!(fb.pixel(0, 0), [255, 0, 0], "top-left");
        assert_eq!(fb.pixel(7, 0), [0, 255, 0], "top-right");
        assert_eq!(fb.pixel(0, 7), [0, 0, 255], "bottom-left");
        assert_eq!(fb.pixel(7, 7), [255, 255, 255], "bottom-right");
    }

    #[test]
    fn texture_on_a_receding_floor_is_perspective_correct() {
        // A floor from 2 to 6 units away. u runs 0 -> 1 with distance and the
        // texture turns from black to white at u = 0.5, i.e. 4 units away.
        // Seen from 1 unit above, distance d appears at height -1/d: the
        // near edge at -0.5, the far edge at -0.167 and the colour change at
        // -0.25, which is three quarters of the way up the strip on screen.
        // Blending u evenly across the screen would put it halfway instead.
        let floor = vec![
            vertex(-9.0, -1.0, -2.0, 0.0, 0.5),
            vertex(9.0, -1.0, -2.0, 0.0, 0.5),
            vertex(9.0, -1.0, -6.0, 1.0, 0.5),
            vertex(-9.0, -1.0, -6.0, 1.0, 0.5),
        ];
        let mut model =
            one_material_model(floor, WALL_INDICES.to_vec(), Material { texture: Some(0), ..Material::default() });
        let mut texture = black_white();
        texture.wrap_u = crate::texture::Wrap::Clamp;
        model.textures.push(texture);
        let size = 240;
        let (fb, _) = draw(&model, size);
        // Screen row for a height h in -1..1 (y pointing down).
        let row = |h: f32| ((0.5 - h * 0.5) * size as f32) as usize;
        let x = size / 2;
        assert_eq!(fb.pixel(x, row(-0.45)), [0, 0, 0], "near part is black");
        assert_eq!(fb.pixel(x, row(-0.30)), [0, 0, 0], "still black past the on-screen midpoint (-0.333)");
        assert_eq!(fb.pixel(x, row(-0.20)), [255, 255, 255], "white beyond 4 units");
        assert_eq!(fb.pixel(x, row(-0.10)), [0, 0, 0], "background above the far edge");
    }

    #[test]
    fn a_detailed_texture_drawn_small_blurs_to_its_average_instead_of_sparkling() {
        // A 64x64 black and white checker of single texels, on a wall that
        // covers only 7x7 pixels: about 84 texels per pixel. Picking texels
        // from the full-size picture would give an uneven mix of dark and
        // light pixels. Every pixel should instead be the grey that
        // half-black, half-white looks like. (7 rather than 8 so that pixel
        // centres do not happen to fall exactly between four texels, where
        // even the full-size picture would average out.)
        let mut texels = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                texels.push(if (x + y) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] });
            }
        }
        let mut model =
            one_material_model(wall(-3.0), WALL_INDICES.to_vec(), Material { texture: Some(0), ..Material::default() });
        model.textures.push(Texture::from_rgba8(64, 64, texels));
        let (fb, _) = draw(&model, 7);
        let grey = linear_to_srgb(0.5) as i32;
        for &c in &fb.color {
            assert!((c[0] as i32 - grey).abs() <= 3, "pixel {c:?} is not the average grey {grey}");
        }
    }

    #[test]
    fn alpha_cutoff_leaves_holes_that_show_what_is_behind() {
        // Texture: left half transparent, right half opaque white.
        let mut texels = Vec::new();
        for _ in 0..4 {
            texels.extend([[255, 255, 255, 0]; 2]);
            texels.extend([[255, 255, 255, 255]; 2]);
        }
        let mut texture = Texture::from_rgba8(4, 4, texels);
        texture.wrap_u = crate::texture::Wrap::Clamp;
        let front = Mesh { vertices: wall(-2.0), indices: WALL_INDICES.to_vec(), material: 0 };
        let behind = Mesh { vertices: wall(-5.0), indices: WALL_INDICES.to_vec(), material: 1 };
        let model = Model {
            // The cut-out wall is drawn first, so a hole that wrongly wrote
            // depth would hide the red wall behind it.
            meshes: vec![front, behind],
            materials: vec![
                Material { texture: Some(0), alpha_cutoff: Some(0.5), ..Material::default() },
                coloured(RED),
            ],
            textures: vec![texture],
        };
        let (fb, _) = draw(&model, 16);
        assert_eq!(fb.pixel(2, 8), [255, 0, 0], "through the hole");
        assert_eq!(fb.pixel(13, 8), [255, 255, 255], "solid part");
    }
}
