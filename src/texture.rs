//! Textures: the pictures that get wrapped around a model.
//!
//! A texture coordinate `(u, v)` says which point of the picture a vertex
//! shows. `(0, 0)` is the top-left corner of the picture and `(1, 1)` the
//! bottom-right, which is how glTF defines it.
//!
//! Colours in image files are stored in sRGB, a curve that spends more of the
//! 0..255 range on dark shades because eyes are more sensitive there. Light
//! does not add up correctly on that curve, so texels are converted to
//! "linear" values (proportional to actual light) when sampled, and converted
//! back when a pixel is written.

use std::sync::OnceLock;

/// The widest or tallest picture accepted. A terminal shows a few hundred
/// pixels across, so even this is far more detail than can be seen.
pub const MAX_SIDE: u32 = 8192;
/// Pixels allowed across all of a model's pictures: one of `MAX_SIDE` x
/// `MAX_SIDE`, or sixteen 2048 x 2048 ones like DamagedHelmet's. Stored at
/// 4 bytes per pixel plus a third for the smaller copies, that is 360 MB.
pub const MAX_TOTAL_TEXELS: usize = (MAX_SIDE * MAX_SIDE) as usize;
/// Different pictures one model may use; parts that name more are drawn in
/// their plain colour. Each one is a file to read and decode, and real
/// models use a handful.
pub const MAX_PICTURES: usize = 1024;

/// What to do with texture coordinates outside 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    /// Tile the picture: 1.25 means the same as 0.25.
    Repeat,
    /// Tile it, flipping every other copy.
    Mirror,
    /// Stretch the edge texel outwards.
    Clamp,
}

struct Level {
    width: usize,
    height: usize,
    /// sRGB red, green, blue and plain alpha.
    texels: Vec<[u8; 4]>,
}

/// A picture plus smaller copies of itself ("mip levels"), each half the size
/// of the one before.
///
/// The smaller copies matter in a terminal: a 2048x2048 texture drawn onto a
/// model that covers 100 pixels would otherwise pick texels almost at random
/// and sparkle as the model turns.
pub struct Texture {
    levels: Vec<Level>,
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
}

/// Convert one sRGB channel (0..=255) to linear light (0.0..=1.0).
pub fn srgb_to_linear(c: u8) -> f32 {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let s = i as f32 / 255.0;
            *v = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
        }
        t
    })[c as usize]
}

const TO_SRGB_STEPS: usize = 4096;

/// Convert linear light (clamped to 0.0..=1.0) to one sRGB channel.
pub fn linear_to_srgb(c: f32) -> u8 {
    static LUT: OnceLock<Vec<u8>> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        (0..=TO_SRGB_STEPS)
            .map(|i| {
                let l = i as f32 / TO_SRGB_STEPS as f32;
                let s = if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
                (s * 255.0 + 0.5) as u8
            })
            .collect()
    });
    // NaN survives the clamp but becomes 0 when converted to an index.
    let i = (c.clamp(0.0, 1.0) * TO_SRGB_STEPS as f32 + 0.5) as usize;
    lut[i]
}

impl Texture {
    /// Build a texture from rows of RGBA pixels, top row first.
    ///
    /// Panics if `texels.len() != width * height` or either size is zero.
    pub fn from_rgba8(width: usize, height: usize, texels: Vec<[u8; 4]>) -> Texture {
        assert!(width > 0 && height > 0, "texture must not be empty");
        assert_eq!(texels.len(), width * height, "texture size does not match its data");
        let mut levels = vec![Level { width, height, texels }];
        while levels.last().map(|l| l.width > 1 || l.height > 1).unwrap_or(false) {
            let next = half_size(levels.last().unwrap());
            levels.push(next);
        }
        Texture { levels, wrap_u: Wrap::Repeat, wrap_v: Wrap::Repeat }
    }

    /// Decode a PNG or JPEG file held in memory.
    ///
    /// A picture file can be tiny yet unpack to gigabytes (a 0.5 MB PNG of
    /// 11 500 x 11 500 plain pixels needs 500 MB), so its size is read from
    /// its header first. Pictures wider or taller than [`MAX_SIDE`] are
    /// refused. A picture that would take the model's pictures past
    /// `texels_left` pixels in total gives `Ok(None)`: it is left out and that
    /// part of the model is drawn in its plain colour. Otherwise
    /// `texels_left` is reduced by the picture's size.
    pub fn decode(bytes: &[u8], texels_left: &mut usize) -> Result<Option<Texture>, String> {
        let reader =
            || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string());
        let (width, height) = reader()?.into_dimensions().map_err(|e| e.to_string())?;
        let texels = width as usize * height as usize;
        if width > MAX_SIDE || height > MAX_SIDE {
            return Err(format!("picture too large ({width}x{height}; the limit is {MAX_SIDE} a side)"));
        }
        if texels > *texels_left {
            return Ok(None);
        }
        let picture = reader()?.decode().map_err(|e| e.to_string())?.to_rgba8();
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        if width * height == 0 || width * height > *texels_left {
            return Err("picture is empty or not the size its header says".into());
        }
        *texels_left -= width * height;
        Ok(Some(Texture::from_rgba8(width, height, picture.as_raw().as_chunks::<4>().0.to_vec())))
    }

    pub fn width(&self) -> usize {
        self.levels[0].width
    }

    pub fn height(&self) -> usize {
        self.levels[0].height
    }

    /// Which mip level to use when one screen pixel covers
    /// `texels_per_pixel` texels of the full-size picture (measured as an
    /// area). 1 or less means the full-size picture.
    pub fn level_for(&self, texels_per_pixel: f32) -> usize {
        if texels_per_pixel.is_nan() || texels_per_pixel <= 1.0 {
            return 0;
        }
        // Each level has a quarter of the texels of the one before.
        let level = (0.5 * texels_per_pixel.log2()).round() as usize;
        level.min(self.levels.len() - 1)
    }

    /// Colour at `(u, v)`: linear red, green, blue, then alpha.
    ///
    /// Blends the four texels around the point ("bilinear filtering") so the
    /// picture does not look blocky when it is drawn larger than it is.
    pub fn sample(&self, u: f32, v: f32, level: usize) -> [f32; 4] {
        let l = &self.levels[level.min(self.levels.len() - 1)];
        // Texel centres sit at half-integers: texel 0 covers 0..1.
        let x = u * l.width as f32 - 0.5;
        let y = v * l.height as f32 - 0.5;
        let (x0, y0) = (floor(x), floor(y));
        let (fx, fy) = (x - x0, y - y0);
        // Non-finite coordinates saturate to a huge index and then wrap or
        // clamp like any other out-of-range value.
        let (xi, yi) = (x0 as i64, y0 as i64);
        let xa = wrap_index(xi, l.width, self.wrap_u);
        let xb = wrap_index(xi.saturating_add(1), l.width, self.wrap_u);
        let ya = wrap_index(yi, l.height, self.wrap_v);
        let yb = wrap_index(yi.saturating_add(1), l.height, self.wrap_v);
        let t00 = to_linear(l.texels[ya * l.width + xa]);
        let t10 = to_linear(l.texels[ya * l.width + xb]);
        let t01 = to_linear(l.texels[yb * l.width + xa]);
        let t11 = to_linear(l.texels[yb * l.width + xb]);
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = t00[i] + (t10[i] - t00[i]) * fx;
            let bottom = t01[i] + (t11[i] - t01[i]) * fx;
            out[i] = top + (bottom - top) * fy;
        }
        out
    }
}

/// The same as `x.floor()`, written out because on plain x86-64 that is a
/// call into the C library, made twice for every textured pixel.
#[inline(always)]
fn floor(x: f32) -> f32 {
    // From 2^23 up every f32 is already whole; NaN and infinities land here too.
    if x.is_nan() || x.abs() >= 8_388_608.0 {
        return x.floor();
    }
    let towards_zero = (x as i32) as f32; // exact in this range
    let down = towards_zero - (x < towards_zero) as i32 as f32;
    // Keep the sign of zero as `floor` does: floor(-0.0) is -0.0.
    if down == 0.0 { 0.0f32.copysign(x) } else { down }
}

fn to_linear(t: [u8; 4]) -> [f32; 4] {
    [srgb_to_linear(t[0]), srgb_to_linear(t[1]), srgb_to_linear(t[2]), t[3] as f32 / 255.0]
}

fn wrap_index(i: i64, size: usize, wrap: Wrap) -> usize {
    let n = size as i64;
    match wrap {
        Wrap::Repeat => i.rem_euclid(n) as usize,
        Wrap::Clamp => i.clamp(0, n - 1) as usize,
        Wrap::Mirror => {
            let m = i.rem_euclid(2 * n);
            (if m < n { m } else { 2 * n - 1 - m }) as usize
        }
    }
}

/// Average each 2x2 block into one texel. The averaging is done on linear
/// values so that, for example, a black-and-white checker shrinks to the grey
/// it actually looks like from far away.
fn half_size(src: &Level) -> Level {
    let width = (src.width / 2).max(1);
    let height = (src.height / 2).max(1);
    let mut texels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(src.width - 1);
                let sy = (y * 2 + dy).min(src.height - 1);
                let t = to_linear(src.texels[sy * src.width + sx]);
                for i in 0..4 {
                    sum[i] += t[i] * 0.25;
                }
            }
            texels.push([
                linear_to_srgb(sum[0]),
                linear_to_srgb(sum[1]),
                linear_to_srgb(sum[2]),
                (sum[3] * 255.0 + 0.5) as u8,
            ]);
        }
    }
    Level { width, height, texels }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    /// 2x2 picture:  red   green
    ///               blue  white
    fn four_colours() -> Texture {
        Texture::from_rgba8(2, 2, vec![RED, GREEN, BLUE, WHITE])
    }

    fn rgb8(c: [f32; 4]) -> [u8; 3] {
        [linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2])]
    }

    /// Check `floor` against exact double-precision floor for every
    /// `step`-th f32, sign of zero included.
    fn check_floor(step: usize) {
        for bits in (0..=u32::MAX).step_by(step) {
            let x = f32::from_bits(bits);
            let (got, want) = (floor(x), (x as f64).floor() as f32);
            assert!(got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()), "{x:e}: {got:e} vs {want:e}");
        }
    }

    #[test]
    fn floor_matches_exact_arithmetic() {
        for (x, want) in [(0.3f32, 0.0f32), (-0.3, -1.0), (2.0, 2.0), (-2.0, -2.0), (-2.5, -3.0), (1e10, 1e10)] {
            assert_eq!(floor(x), want, "{x:e}");
        }
        assert!(floor(-0.0).is_sign_negative() && floor(0.0).is_sign_positive());
        assert!(floor(f32::NAN).is_nan());
        assert_eq!(floor(f32::NEG_INFINITY), f32::NEG_INFINITY);
        // Just either side of every whole number a texture coordinate can
        // reach in a large picture.
        for k in -1_000_000..=1_000_000 {
            let x = k as f32;
            for y in [x.next_down(), x, x.next_up()] {
                assert_eq!(floor(y).to_bits(), ((y as f64).floor() as f32).to_bits(), "{y:e}");
            }
        }
        check_floor(1009);
    }

    /// All 4,294,967,296 f32 values; takes a while.
    /// Run with `cargo test --release -- --ignored`.
    #[test]
    #[ignore]
    fn floor_matches_exact_arithmetic_for_every_f32() {
        check_floor(1);
    }

    #[test]
    fn texel_centres_return_the_exact_texel_with_v_zero_at_the_top() {
        let t = four_colours();
        assert_eq!(rgb8(t.sample(0.25, 0.25, 0)), [255, 0, 0]);
        assert_eq!(rgb8(t.sample(0.75, 0.25, 0)), [0, 255, 0]);
        assert_eq!(rgb8(t.sample(0.25, 0.75, 0)), [0, 0, 255]);
        assert_eq!(rgb8(t.sample(0.75, 0.75, 0)), [255, 255, 255]);
    }

    #[test]
    fn repeat_wrap_tiles_the_picture() {
        let t = four_colours();
        assert_eq!(rgb8(t.sample(1.25, -0.75, 0)), [255, 0, 0]);
        assert_eq!(rgb8(t.sample(-0.25, 2.25, 0)), [0, 255, 0]);
    }

    #[test]
    fn clamp_wrap_stretches_the_edge() {
        let mut t = four_colours();
        t.wrap_u = Wrap::Clamp;
        t.wrap_v = Wrap::Clamp;
        // Far off the right edge of the top row: still green.
        assert_eq!(rgb8(t.sample(7.0, 0.25, 0)), [0, 255, 0]);
        // Far above the left column: still red.
        assert_eq!(rgb8(t.sample(0.25, -3.0, 0)), [255, 0, 0]);
    }

    #[test]
    fn mirror_wrap_flips_every_other_copy() {
        let mut t = four_colours();
        t.wrap_u = Wrap::Mirror;
        // The second copy runs backwards, so its left texel is green.
        assert_eq!(rgb8(t.sample(1.25, 0.25, 0)), [0, 255, 0]);
        assert_eq!(rgb8(t.sample(1.75, 0.25, 0)), [255, 0, 0]);
    }

    #[test]
    fn halfway_between_two_texels_is_an_even_blend_of_light() {
        let t = Texture::from_rgba8(2, 1, vec![BLACK, WHITE]);
        let c = t.sample(0.5, 0.5, 0);
        assert!((c[0] - 0.5).abs() < 1e-4, "got {}", c[0]);
    }

    #[test]
    fn smallest_mip_level_is_the_average_colour() {
        // A fine black and white checker reflects half the light.
        let mut texels = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                texels.push(if (x + y) % 2 == 0 { BLACK } else { WHITE });
            }
        }
        let t = Texture::from_rgba8(8, 8, texels);
        let level = t.level_for(64.0);
        assert_eq!(level, 3, "64 texels per pixel is three halvings");
        let c = t.sample(0.3, 0.9, level);
        assert!((c[0] - 0.5).abs() < 0.02, "got {}", c[0]);
    }

    #[test]
    fn mip_level_grows_by_one_for_every_quadrupling() {
        let t = Texture::from_rgba8(16, 16, vec![WHITE; 256]);
        assert_eq!(t.level_for(0.1), 0);
        assert_eq!(t.level_for(1.0), 0);
        assert_eq!(t.level_for(4.0), 1);
        assert_eq!(t.level_for(16.0), 2);
        assert_eq!(t.level_for(1e12), 4, "never past the 1x1 level");
        assert_eq!(t.level_for(f32::NAN), 0);
    }

    #[test]
    fn non_square_and_odd_sizes_still_reach_one_texel() {
        let t = Texture::from_rgba8(5, 3, vec![GREEN; 15]);
        assert_eq!(rgb8(t.sample(0.5, 0.5, 99)), [0, 255, 0]);
    }

    #[test]
    fn srgb_round_trip_is_exact_for_every_byte() {
        for b in 0..=255u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(b)), b);
        }
    }

    #[test]
    fn non_finite_coordinates_do_not_panic() {
        let t = four_colours();
        for u in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30] {
            let _ = t.sample(u, u, 0);
        }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let pixels = vec![200u8; (width * height * 3) as usize];
        let mut out = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut out,
            &pixels,
            width,
            height,
            image::ColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .unwrap();
        out.into_inner()
    }

    #[test]
    fn decoding_spends_from_the_pixel_allowance_and_skips_pictures_once_it_runs_out() {
        let picture = png(4, 4);
        let mut left = 40;
        assert_eq!(Texture::decode(&picture, &mut left).unwrap().unwrap().width(), 4);
        assert_eq!(Texture::decode(&picture, &mut left).unwrap().unwrap().height(), 4);
        assert_eq!(left, 8);
        assert!(Texture::decode(&picture, &mut left).unwrap().is_none(), "only 8 pixels were left");
        assert_eq!(left, 8);
    }

    #[test]
    fn a_picture_wider_than_the_limit_is_refused_from_its_header() {
        // 8193 x 1 is tiny, but a picture header can claim any size.
        let mut no_limit = usize::MAX;
        let err = Texture::decode(&png(MAX_SIDE + 1, 1), &mut no_limit).err().unwrap();
        assert!(err.contains("too large"), "{err}");
        assert!(Texture::decode(b"not a picture", &mut 100).is_err());
    }
}
