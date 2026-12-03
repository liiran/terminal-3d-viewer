use std::path::Path;
use std::process::ExitCode;

use terminal_3d_viewer::app;
use terminal_3d_viewer::bench;
use terminal_3d_viewer::cli::{self, Mode, Options};
use terminal_3d_viewer::demo;
use terminal_3d_viewer::load;
use terminal_3d_viewer::model::Model;
use terminal_3d_viewer::raster::Framebuffer;
use terminal_3d_viewer::scene::Scene;
use terminal_3d_viewer::term::Encoder;

fn main() -> ExitCode {
    let options = match cli::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {}\n\n{}", cli::printable(&message), cli::USAGE);
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Errors can quote the model file, so they are made printable.
            eprintln!("error: {}", cli::printable(&message));
            ExitCode::FAILURE
        }
    }
}

fn run(options: &Options) -> Result<(), String> {
    if options.mode == Mode::Help {
        print!("{}", cli::USAGE);
        return Ok(());
    }
    if let (Some(model), Mode::Snapshot(output) | Mode::Ansi(output)) = (&options.model, &options.mode) {
        cli::check_output(model, output)?;
    }
    let mut scene = Scene::new(load_model(options)?)?;
    match &options.mode {
        Mode::Snapshot(path) => snapshot(&mut scene, options, path),
        Mode::Ansi(path) => ansi(&mut scene, options, path),
        Mode::Bench => {
            let (width, height) = options.size;
            println!("{}", bench::run(&mut scene, options.view, width, height, options.frames));
            Ok(())
        }
        Mode::Interactive => app::run(&mut scene, options.view),
        Mode::Help => Ok(()),
    }
}

fn load_model(options: &Options) -> Result<Model, String> {
    match &options.model {
        None => Ok(demo::cube()),
        Some(path) => load::load(path),
    }
}

/// Draw one frame and save the escape codes that would show it. Printing the
/// file in a terminal at least as large as the picture shows the frame
/// (for example `cat frame.txt`).
fn ansi(scene: &mut Scene, options: &Options, path: &Path) -> Result<(), String> {
    let (width, height) = options.size;
    let mut fb = Framebuffer::new(width, height);
    scene.draw(&mut fb, options.view, 1.0);
    let mut out = Vec::new();
    let sent = Encoder::new().encode(&fb, &mut out);
    std::fs::write(path, &out).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!(
        "{}: {width}x{height} pixels as {width}x{} cells, {} bytes",
        cli::printable(&path.display().to_string()),
        height.div_ceil(2),
        sent.bytes
    );
    Ok(())
}

/// Draw one frame and save it as a PNG.
fn snapshot(scene: &mut Scene, options: &Options, path: &Path) -> Result<(), String> {
    let (width, height) = options.size;
    let mut fb = Framebuffer::new(width, height);
    let stats = scene.draw(&mut fb, options.view, 1.0);
    let bytes: Vec<u8> = fb.color.iter().flatten().copied().collect();
    image::save_buffer(path, &bytes, width as u32, height as u32, image::ColorType::Rgb8)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!(
        "{}: {width}x{height} pixels, {} of {} triangles drawn",
        cli::printable(&path.display().to_string()),
        stats.drawn,
        stats.triangles
    );
    Ok(())
}
