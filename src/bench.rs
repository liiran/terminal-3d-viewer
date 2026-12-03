//! Measuring speed without a terminal.
//!
//! Three passes over the same frames, each timed on its own:
//! 1. drawing only (the rasterizer);
//! 2. drawing, then building the terminal output for the cells that changed;
//! 3. drawing, then building the terminal output for every cell.
//!
//! The model turns a little every frame, as it does on screen. That matters
//! for pass 2: with a still model nothing changes between frames, the
//! encoder has nothing to do, and the number would flatter the program.
//!
//! Nothing is written to a terminal, so the time the terminal itself takes
//! to draw is NOT included. Real on-screen speed can only be lower.

use std::hint::black_box;
use std::time::Instant;

use crate::camera::View;
use crate::raster::Framebuffer;
use crate::scene::Scene;
use crate::term::Encoder;

/// How far the model turns between two frames, in degrees: one full turn
/// every 300 frames (10 seconds at 30 frames per second).
pub const DEGREES_PER_FRAME: f32 = 1.2;

#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub frames: usize,
    pub width: usize,
    pub height: usize,
    /// Triangles in the model.
    pub triangles: usize,
    /// Average number of triangles left to fill per frame after removing
    /// those facing away or outside the view.
    pub triangles_drawn: f64,
    pub draw_fps: f64,
    pub draw_and_encode_changes_fps: f64,
    pub draw_and_encode_all_fps: f64,
    /// Average terminal output per frame, in bytes.
    pub bytes_changes: f64,
    pub bytes_all: f64,
    /// The fewest cells any frame after the first had to redraw.
    pub fewest_cells_changed: usize,
}

/// Run the three passes. `start` gives the tilt, zoom and first angle.
pub fn run(scene: &mut Scene, start: View, width: usize, height: usize, frames: usize) -> Report {
    let frames = frames.max(1);
    let mut fb = Framebuffer::new(width, height);
    let view_at = |frame: usize| View { yaw: start.yaw + (frame as f32 * DEGREES_PER_FRAME).to_radians(), ..start };

    // Pass 1: drawing only.
    let mut drawn = 0usize;
    let clock = Instant::now();
    for frame in 0..frames {
        drawn += scene.draw(&mut fb, view_at(frame), 1.0).drawn;
        black_box(&fb.color);
    }
    let draw_seconds = clock.elapsed().as_secs_f64();

    // Passes 2 and 3: drawing plus building the terminal output.
    let mut encode_pass = |all_cells: bool| {
        let mut encoder = Encoder::new();
        let mut out = Vec::new();
        let (mut bytes, mut fewest) = (0usize, usize::MAX);
        let clock = Instant::now();
        for frame in 0..frames {
            scene.draw(&mut fb, view_at(frame), 1.0);
            if all_cells {
                encoder.invalidate();
            }
            out.clear();
            let sent = encoder.encode(&fb, &mut out);
            black_box(&out);
            bytes += sent.bytes;
            if frame > 0 {
                fewest = fewest.min(sent.cells);
            }
        }
        (clock.elapsed().as_secs_f64(), bytes as f64 / frames as f64, fewest)
    };
    let (changes_seconds, bytes_changes, fewest_cells_changed) = encode_pass(false);
    let (all_seconds, bytes_all, _) = encode_pass(true);

    let fps = |seconds: f64| frames as f64 / seconds.max(1e-9);
    Report {
        frames,
        width,
        height,
        triangles: scene.triangle_count(),
        triangles_drawn: drawn as f64 / frames as f64,
        draw_fps: fps(draw_seconds),
        draw_and_encode_changes_fps: fps(changes_seconds),
        draw_and_encode_all_fps: fps(all_seconds),
        bytes_changes,
        bytes_all,
        fewest_cells_changed: if frames > 1 { fewest_cells_changed } else { 0 },
    }
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (w, h) = (self.width, self.height);
        writeln!(f, "size:       {w}x{h} pixels = {w}x{} terminal cells", h.div_ceil(2))?;
        writeln!(f, "frames:     {} per pass, model turned {DEGREES_PER_FRAME} degrees per frame", self.frames)?;
        writeln!(
            f,
            "triangles:  {} in the model, {:.0} drawn per frame on average",
            self.triangles, self.triangles_drawn
        )?;
        writeln!(f, "draw only:                        {:>9.1} frames/s", self.draw_fps)?;
        writeln!(
            f,
            "draw + encode changed cells:      {:>9.1} frames/s  ({:.0} bytes/frame)",
            self.draw_and_encode_changes_fps, self.bytes_changes
        )?;
        writeln!(
            f,
            "draw + encode every cell:         {:>9.1} frames/s  ({:.0} bytes/frame)",
            self.draw_and_encode_all_fps, self.bytes_all
        )?;
        write!(f, "(one thread; writing to a real terminal is not included)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    #[test]
    fn every_benchmark_frame_differs_from_the_one_before() {
        // If the model stood still, "encode changed cells" would measure
        // nothing. Every frame after the first must change some cells, and
        // sending only changes must come to fewer bytes than sending all.
        let mut scene = Scene::new(demo::cube()).unwrap();
        let report = run(&mut scene, View::default(), 80, 48, 25);
        assert_eq!((report.frames, report.triangles), (25, 12));
        assert!(report.fewest_cells_changed > 0);
        assert!(report.bytes_changes < report.bytes_all);
        assert!(report.triangles_drawn >= 2.0 && report.triangles_drawn <= 6.0);
    }
}
