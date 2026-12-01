//! Turning a picture into text a terminal can show.
//!
//! A terminal draws characters, not pixels, but each character cell can have
//! two colours: one for the character itself and one for the background
//! behind it. The character `▀` ("upper half block") fills exactly the top
//! half of its cell. So:
//!
//! - text colour       = the pixel in the top half of the cell,
//! - background colour = the pixel in the bottom half,
//!
//! and every cell shows two pixels, one above the other. A terminal 200
//! columns by 60 rows becomes a 200x120 pixel screen.
//!
//! Colours and cursor moves are sent as "escape codes": the ESC character
//! followed by a short command, for example `ESC[38;2;255;0;0m` for "text
//! colour red" (38;2 = text colour as red;green;blue, 48;2 = background).
//!
//! Sending every cell every frame is slow and can flicker. The [`Encoder`]
//! remembers the previous frame and sends only the cells that changed.

use crate::raster::Framebuffer;

pub const HALF_BLOCK: char = '▀';

/// Ask the terminal to hold the picture still until the matching
/// [`END_SYNC`], so a half-drawn frame is never visible. Terminals that do
/// not know this code ignore it.
pub const BEGIN_SYNC: &str = "\x1b[?2026h";
pub const END_SYNC: &str = "\x1b[?2026l";
/// Back to the terminal's default colours.
pub const RESET_COLORS: &str = "\x1b[0m";

/// What is shown for the bottom half of the last row when the picture has an
/// odd number of pixel rows.
const MISSING_PIXEL: [u8; 3] = [0, 0, 0];

/// Converts frames to escape codes, sending only what changed since the
/// frame before.
#[derive(Default)]
pub struct Encoder {
    /// The picture the terminal is showing now, if known.
    shown: Vec<[u8; 3]>,
    size: (usize, usize),
    known: bool,
}

/// How much one call to [`Encoder::encode`] sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Character cells redrawn.
    pub cells: usize,
    /// Bytes appended to the output.
    pub bytes: usize,
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder::default()
    }

    /// Forget what the terminal shows (after a resize or a clear), so the
    /// next frame is sent in full.
    pub fn invalidate(&mut self) {
        self.known = false;
    }

    /// Append to `out` the escape codes that change the terminal's picture
    /// into `fb`. The picture's top-left pixel goes in the top-left cell.
    /// Appends nothing at all when no cell changed.
    pub fn encode(&mut self, fb: &Framebuffer, out: &mut Vec<u8>) -> Sent {
        let (width, height) = (fb.width, fb.height);
        let full = !self.known || self.size != (width, height);
        let start = out.len();
        let pixel = |buffer: &[[u8; 3]], x: usize, y: usize| {
            if y < height { buffer[y * width + x] } else { MISSING_PIXEL }
        };

        let mut cells = 0;
        // Where the terminal's cursor is, when we know.
        let mut cursor: Option<(usize, usize)> = None;
        // The colours the terminal is currently set to.
        let (mut text, mut background) = (None, None);

        for row in 0..height.div_ceil(2) {
            for col in 0..width {
                let top = pixel(&fb.color, col, row * 2);
                let bottom = pixel(&fb.color, col, row * 2 + 1);
                if !full && top == pixel(&self.shown, col, row * 2) && bottom == pixel(&self.shown, col, row * 2 + 1) {
                    continue;
                }
                if cells == 0 {
                    out.extend_from_slice(BEGIN_SYNC.as_bytes());
                }
                match cursor {
                    Some(at) if at == (row, col) => {}
                    // A short hop to the right on the same row.
                    Some((r, c)) if r == row && c < col => {
                        out.extend_from_slice(b"\x1b[");
                        push_number(out, col - c);
                        out.push(b'C');
                    }
                    // Rows and columns are counted from 1.
                    _ => {
                        out.extend_from_slice(b"\x1b[");
                        push_number(out, row + 1);
                        out.push(b';');
                        push_number(out, col + 1);
                        out.push(b'H');
                    }
                }
                if text != Some(top) {
                    push_color(out, b"\x1b[38;2;", top);
                    text = Some(top);
                }
                if background != Some(bottom) {
                    push_color(out, b"\x1b[48;2;", bottom);
                    background = Some(bottom);
                }
                out.extend_from_slice(HALF_BLOCK.encode_utf8(&mut [0; 4]).as_bytes());
                cells += 1;
                // After the last column terminals differ on where the cursor
                // is, so treat it as unknown there.
                cursor = (col + 1 < width).then_some((row, col + 1));
            }
        }
        if cells > 0 {
            out.extend_from_slice(RESET_COLORS.as_bytes());
            out.extend_from_slice(END_SYNC.as_bytes());
        }

        self.shown.clear();
        self.shown.extend_from_slice(&fb.color);
        self.size = (width, height);
        self.known = true;
        Sent { cells, bytes: out.len() - start }
    }
}

fn push_color(out: &mut Vec<u8>, prefix: &[u8], color: [u8; 3]) {
    out.extend_from_slice(prefix);
    push_number(out, color[0] as usize);
    out.push(b';');
    push_number(out, color[1] as usize);
    out.push(b';');
    push_number(out, color[2] as usize);
    out.push(b'm');
}

/// Append a number in decimal.
fn push_number(out: &mut Vec<u8>, mut n: usize) {
    let mut digits = [0u8; 20];
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[i..]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::View;
    use crate::demo;
    use crate::scene::Scene;

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const GREY: [u8; 3] = [7, 80, 120];

    fn picture(width: usize, height: usize, pixels: &[[u8; 3]]) -> Framebuffer {
        let mut fb = Framebuffer::new(width, height);
        fb.color.copy_from_slice(pixels);
        fb
    }

    fn encode_to_string(encoder: &mut Encoder, fb: &Framebuffer) -> String {
        let mut out = Vec::new();
        encoder.encode(fb, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_two_by_two_picture_becomes_two_half_blocks() {
        // Top row red, red; bottom row blue, green.
        let fb = picture(2, 2, &[RED, RED, BLUE, GREEN]);
        let text = encode_to_string(&mut Encoder::new(), &fb);
        let expected = [
            "\x1b[?2026h",          // hold the picture
            "\x1b[1;1H",            // cursor to row 1, column 1
            "\x1b[38;2;255;0;0m",   // text colour: the top pixel, red
            "\x1b[48;2;0;0;255m",   // background: the bottom pixel, blue
            "▀",
            "\x1b[48;2;0;255;0m",   // next cell: same red on top, green below
            "▀",
            "\x1b[0m",              // default colours again
            "\x1b[?2026l",          // show it
        ]
        .concat();
        assert_eq!(text, expected);
    }

    #[test]
    fn an_unchanged_frame_sends_nothing() {
        let fb = picture(2, 2, &[RED, RED, BLUE, GREEN]);
        let mut encoder = Encoder::new();
        let mut out = Vec::new();
        assert_eq!(encoder.encode(&fb, &mut out).cells, 2);
        out.clear();
        assert_eq!(encoder.encode(&fb, &mut out), Sent { cells: 0, bytes: 0 });
        assert!(out.is_empty());
    }

    #[test]
    fn one_changed_pixel_redraws_only_its_cell() {
        let mut fb = picture(4, 4, &[GREY; 16]);
        let mut encoder = Encoder::new();
        encode_to_string(&mut encoder, &fb);
        // Pixel (2, 3) is the bottom half of the cell in row 2, column 3.
        fb.color[3 * 4 + 2] = RED;
        let text = encode_to_string(&mut encoder, &fb);
        assert_eq!(text, "\x1b[?2026h\x1b[2;3H\x1b[38;2;7;80;120m\x1b[48;2;255;0;0m▀\x1b[0m\x1b[?2026l");
    }

    #[test]
    fn changed_cells_on_one_row_are_reached_with_short_hops() {
        let mut fb = picture(8, 2, &[GREY; 16]);
        let mut encoder = Encoder::new();
        encode_to_string(&mut encoder, &fb);
        for x in [1, 2, 6] {
            fb.color[x] = BLUE;
        }
        let text = encode_to_string(&mut encoder, &fb);
        // Cells 2 and 3 are neighbours (no move between them, and no colour
        // codes because both colours repeat); cell 7 is three columns on.
        assert_eq!(text, "\x1b[?2026h\x1b[1;2H\x1b[38;2;0;0;255m\x1b[48;2;7;80;120m▀▀\x1b[3C▀\x1b[0m\x1b[?2026l");
    }

    #[test]
    fn a_new_size_or_an_invalidate_sends_the_whole_frame_again() {
        let mut encoder = Encoder::new();
        let mut out = Vec::new();
        encoder.encode(&picture(2, 2, &[GREY; 4]), &mut out);
        assert_eq!(encoder.encode(&picture(3, 2, &[GREY; 6]), &mut out).cells, 3);
        assert_eq!(encoder.encode(&picture(3, 2, &[GREY; 6]), &mut out).cells, 0);
        encoder.invalidate();
        assert_eq!(encoder.encode(&picture(3, 2, &[GREY; 6]), &mut out).cells, 3);
    }

    #[test]
    fn an_odd_number_of_pixel_rows_gets_a_black_bottom_half() {
        let text = encode_to_string(&mut Encoder::new(), &picture(1, 1, &[RED]));
        assert_eq!(text, "\x1b[?2026h\x1b[1;1H\x1b[38;2;255;0;0m\x1b[48;2;0;0;0m▀\x1b[0m\x1b[?2026l");
    }

    /// A very small terminal: understands exactly the codes the encoder
    /// uses and keeps the two colours of every cell.
    struct FakeTerminal {
        width: usize,
        /// (text colour, background colour) per cell; `None` = never drawn.
        cells: Vec<Option<([u8; 3], [u8; 3])>>,
        cursor: (usize, usize),
        text: Option<[u8; 3]>,
        background: Option<[u8; 3]>,
    }

    impl FakeTerminal {
        fn new(width: usize, rows: usize) -> FakeTerminal {
            FakeTerminal { width, cells: vec![None; width * rows], cursor: (0, 0), text: None, background: None }
        }

        fn feed(&mut self, bytes: &[u8]) {
            let text = std::str::from_utf8(bytes).expect("output is valid UTF-8");
            let mut rest = text;
            while let Some(c) = rest.chars().next() {
                if c == HALF_BLOCK {
                    let (row, col) = self.cursor;
                    assert!(col < self.width, "wrote past the right edge");
                    let colors = (self.text.expect("text colour set"), self.background.expect("background set"));
                    self.cells[row * self.width + col] = Some(colors);
                    self.cursor.1 += 1;
                    rest = &rest[c.len_utf8()..];
                    continue;
                }
                assert_eq!(c, '\x1b', "unexpected character {c:?}");
                let end = rest.find(|ch: char| ch.is_ascii_alphabetic()).expect("escape code ends in a letter");
                let (body, command) = (&rest[2..end], rest.as_bytes()[end]);
                let numbers: Vec<usize> = body.trim_start_matches('?').split(';').map(|n| n.parse().unwrap()).collect();
                match (command, numbers.as_slice()) {
                    (b'H', [row, col]) => self.cursor = (row - 1, col - 1),
                    (b'C', [n]) => self.cursor.1 += n,
                    (b'm', [38, 2, r, g, b]) => self.text = Some([*r as u8, *g as u8, *b as u8]),
                    (b'm', [48, 2, r, g, b]) => self.background = Some([*r as u8, *g as u8, *b as u8]),
                    (b'm', [0]) => (self.text, self.background) = (None, None),
                    (b'h' | b'l', [2026]) => {}
                    other => panic!("unexpected escape code {other:?}"),
                }
                rest = &rest[end + 1..];
            }
        }

        /// The pixels the terminal is showing.
        fn pixels(&self) -> Vec<[u8; 3]> {
            let rows = self.cells.len() / self.width;
            let mut out = vec![[0; 3]; self.width * rows * 2];
            for (i, cell) in self.cells.iter().enumerate() {
                let (row, col) = (i / self.width, i % self.width);
                let (top, bottom) = cell.expect("every cell was drawn");
                out[row * 2 * self.width + col] = top;
                out[(row * 2 + 1) * self.width + col] = bottom;
            }
            out
        }
    }

    #[test]
    fn a_terminal_fed_only_the_changes_always_shows_the_current_frame() {
        let mut scene = Scene::new(demo::cube()).unwrap();
        let (width, height) = (60, 40);
        let mut fb = Framebuffer::new(width, height);
        let mut terminal = FakeTerminal::new(width, height / 2);
        let mut encoder = Encoder::new();
        for step in 0..20 {
            scene.draw(&mut fb, View { yaw: step as f32 * 0.21, pitch: 0.3, zoom: 1.0 }, 1.0);
            let mut out = Vec::new();
            let sent = encoder.encode(&fb, &mut out);
            terminal.feed(&out);
            assert_eq!(terminal.pixels(), fb.color, "frame {step}");
            let all_cells = width * height / 2;
            if step == 0 {
                assert_eq!(sent.cells, all_cells);
            } else {
                // The cube covers well under half the picture; the still
                // background around it must not be sent again.
                assert!(sent.cells < all_cells / 2, "frame {step} redrew {} of {all_cells} cells", sent.cells);
            }
        }
    }
}
