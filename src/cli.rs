//! Command-line arguments.

use std::path::{Path, PathBuf};

use crate::camera::View;

pub const USAGE: &str = "\
terminal-3d-viewer: show a 3D model spinning in the terminal

USAGE:
    terminal-3d-viewer <model> [options]
    terminal-3d-viewer --demo [options]

<model> is a .glb, .gltf, .obj or .stl file.

With no other options the model is shown in the terminal.
Keys: q quit, arrows rotate, + and - zoom, space pauses the spin.

OPTIONS:
    --demo               Use the built-in test cube instead of a file
    --snapshot <out.png> Draw one frame to a PNG file and exit
    --ansi <out.txt>     Write the exact terminal output of one frame to a
                         file and exit
    --bench              Measure drawing speed in memory and exit
    --frames <N>         Frames per benchmark pass (default 300)
    --size <W>x<H>       Picture size in pixels for the modes that do not
                         use the terminal (default 200x120)
    --cells <C>x<R>      The same, given as terminal columns x rows; one
                         character cell shows two pixels, one above the
                         other, so 200x60 cells is 200x120 pixels
    --angle <degrees>    Turn the model about its vertical axis (default 0)
    --tilt <degrees>     Tilt its top towards you (default 12)
    --zoom <factor>      1 fits the whole model, 2 is twice as large
    -h, --help           Show this text
";

/// What the program was asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    /// Show the model in the terminal and react to keys.
    Interactive,
    /// Write one frame to a PNG file.
    Snapshot(PathBuf),
    /// Write one frame's terminal output to a file.
    Ansi(PathBuf),
    /// Measure speed without a terminal.
    Bench,
    Help,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub mode: Mode,
    /// The model file, unless `demo` is set.
    pub model: Option<PathBuf>,
    pub demo: bool,
    /// Picture size in pixels for headless modes.
    pub size: (usize, usize),
    pub view: View,
    /// Frames per benchmark pass.
    pub frames: usize,
}

/// The largest picture side accepted, to keep memory use sane.
pub const MAX_SIDE: usize = 8192;

/// Parse the arguments after the program name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        mode: Mode::Interactive,
        model: None,
        demo: false,
        size: (200, 120),
        view: View::default(),
        frames: 300,
    };
    let mut modes = 0;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                options.mode = Mode::Help;
                return Ok(options);
            }
            "--demo" => options.demo = true,
            "--snapshot" => {
                options.mode = Mode::Snapshot(value("--snapshot")?.into());
                modes += 1;
            }
            "--ansi" => {
                options.mode = Mode::Ansi(value("--ansi")?.into());
                modes += 1;
            }
            "--bench" => {
                options.mode = Mode::Bench;
                modes += 1;
            }
            "--frames" => {
                let text = value("--frames")?;
                options.frames = match text.parse::<usize>() {
                    Ok(n) if (1..=1_000_000).contains(&n) => n,
                    _ => return Err(format!("--frames needs a whole number from 1 to 1000000, not {text:?}")),
                };
            }
            "--size" => options.size = parse_size(&value("--size")?, 1)?,
            "--cells" => options.size = parse_size(&value("--cells")?, 2)?,
            "--angle" => options.view.yaw = parse_number(&value("--angle")?, "--angle")?.to_radians(),
            "--tilt" => options.view.pitch = parse_number(&value("--tilt")?, "--tilt")?.to_radians(),
            "--zoom" => {
                let zoom = parse_number(&value("--zoom")?, "--zoom")?;
                if zoom <= 0.0 {
                    return Err("--zoom must be greater than 0".into());
                }
                options.view.zoom = zoom;
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("unknown option {other}"));
            }
            _ => {
                if options.model.is_some() {
                    return Err("only one model file can be shown at a time".into());
                }
                options.model = Some(arg.into());
            }
        }
    }
    if modes > 1 {
        return Err("choose only one of --snapshot, --ansi and --bench".into());
    }
    match (&options.model, options.demo) {
        (None, false) => Err("no model file given (or use --demo)".into()),
        (Some(_), true) => Err("give either a model file or --demo, not both".into()),
        _ => Ok(options),
    }
}

/// Refuse an output file that is the model itself, as in
/// `model.obj --ansi model.obj`, which would replace the model with a picture.
/// The paths are compared as written and, when both exist, as full paths, so
/// `./model.obj` or `models/../model.obj` are caught too.
pub fn check_output(model: &Path, output: &Path) -> Result<(), String> {
    let same = model == output || matches!((model.canonicalize(), output.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if same {
        return Err(format!("{} is the model file; choose another file to write to", output.display()));
    }
    Ok(())
}

/// Parse "200x120". `rows_to_pixels` is 2 when the height counts character
/// rows, each of which shows two pixels.
fn parse_size(text: &str, rows_to_pixels: usize) -> Result<(usize, usize), String> {
    let bad = || format!("size must look like 200x120, not {text:?}");
    let (w, h) = text.split_once(['x', 'X']).ok_or_else(bad)?;
    let w: usize = w.trim().parse().map_err(|_| bad())?;
    let h: usize = h.trim().parse().map_err(|_| bad())?;
    let h = h.saturating_mul(rows_to_pixels);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("size must be between 1 and {MAX_SIDE} pixels each way, not {w}x{h}"));
    }
    Ok((w, h))
}

/// `text` made safe to print: control characters are shown as codes such
/// as `\u{1b}` instead of being sent to the terminal.
///
/// Messages can quote text from inside a model file, and a terminal acts on
/// control characters: ESC ] 0 ; ... sets the window title, ESC ] 52 ; ...
/// writes to the clipboard, and cursor moves can print over a real error.
pub fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { c.escape_unicode().to_string() } else { c.to_string() }).collect()
}

fn parse_number(text: &str, name: &str) -> Result<f32, String> {
    match text.trim().parse::<f32>() {
        Ok(n) if n.is_finite() => Ok(n),
        _ => Err(format!("{name} needs a number, not {text:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(line: &str) -> Result<Options, String> {
        parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn a_bare_file_name_means_show_it_in_the_terminal() {
        let o = parse_str("ship.glb").unwrap();
        assert_eq!(o.mode, Mode::Interactive);
        assert_eq!(o.model, Some(PathBuf::from("ship.glb")));
    }

    #[test]
    fn snapshot_takes_size_in_pixels_and_angles_in_degrees() {
        let o = parse_str("ship.glb --snapshot out.png --size 640x480 --angle 90 --tilt -30 --zoom 2").unwrap();
        assert_eq!(o.mode, Mode::Snapshot(PathBuf::from("out.png")));
        assert_eq!(o.size, (640, 480));
        assert!((o.view.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((o.view.pitch + 30f32.to_radians()).abs() < 1e-6);
        assert_eq!(o.view.zoom, 2.0);
    }

    #[test]
    fn bench_and_ansi_are_modes_of_their_own() {
        let o = parse_str("ship.glb --bench --frames 50 --cells 200x60").unwrap();
        assert_eq!((o.mode, o.frames, o.size), (Mode::Bench, 50, (200, 120)));
        let o = parse_str("ship.glb --ansi frame.txt").unwrap();
        assert_eq!(o.mode, Mode::Ansi(PathBuf::from("frame.txt")));
    }

    #[test]
    fn cells_are_two_pixels_tall() {
        assert_eq!(parse_str("--demo --cells 200x60").unwrap().size, (200, 120));
    }

    #[test]
    fn options_may_come_before_the_file_name() {
        let o = parse_str("--size 10x10 ship.glb").unwrap();
        assert_eq!((o.size, o.model), ((10, 10), Some(PathBuf::from("ship.glb"))));
    }

    #[test]
    fn mistakes_are_reported_instead_of_guessed_at() {
        for line in [
            "",
            "--size 10x10",
            "a.glb b.glb",
            "a.glb --demo",
            "a.glb --size 0x10",
            "a.glb --size 10",
            "a.glb --size 99999x10",
            "a.glb --cells 10x5000",
            "a.glb --angle north",
            "a.glb --zoom 0",
            "a.glb --zoom nan",
            "a.glb --snapshot",
            "a.glb --snapshot a.png --bench",
            "a.glb --ansi a.txt --snapshot a.png",
            "a.glb --bench --frames 0",
            "a.glb --bench --frames many",
            "a.glb --frobnicate",
        ] {
            assert!(parse_str(line).is_err(), "accepted {line:?}");
        }
    }

    #[test]
    fn terminal_control_codes_are_printed_as_text() {
        let clipboard_write = "glTF\u{1b}]52;c;ZWNobw==\u{7}\r\u{1b}[2K\u{9b}1A loaded OK";
        let shown = printable(clipboard_write);
        assert_eq!(shown, r"glTF\u{1b}]52;c;ZWNobw==\u{7}\u{d}\u{1b}[2K\u{9b}1A loaded OK");
        assert_eq!(printable(r"C:\models\héllo wörld.glb"), r"C:\models\héllo wörld.glb");
    }

    #[test]
    fn writing_over_the_model_file_is_refused_however_it_is_spelled() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-cli-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let model = folder.join("model.obj");
        std::fs::write(&model, "v 0 0 0\n").unwrap();
        std::fs::write(folder.join("old.txt"), "an earlier frame").unwrap();
        let results = [
            check_output(&model, &model),
            check_output(&model, &folder.join(".").join("model.obj")),
            check_output(&model, &folder.join("sub").join("..").join("model.obj")),
            check_output(&model, &folder.join("frame.txt")),
            check_output(&model, &folder.join("old.txt")),
        ];
        std::fs::remove_dir_all(&folder).unwrap();
        let refused: Vec<bool> = results.iter().map(|r| r.is_err()).collect();
        assert_eq!(refused, [true, true, true, false, false]);
    }

    #[test]
    fn help_needs_no_model_file() {
        assert_eq!(parse_str("--help").unwrap().mode, Mode::Help);
        assert_eq!(parse_str("-h").unwrap().mode, Mode::Help);
    }
}
