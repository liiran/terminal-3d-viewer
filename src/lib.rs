//! terminal-3d-viewer: a 3D model viewer for the terminal.
//!
//! The crate is split so that everything except the interactive loop can be
//! used and tested without a terminal.
pub mod camera;
pub mod cli;
pub mod demo;
pub mod math;
pub mod model;
pub mod raster;
pub mod scene;
pub mod texture;
pub mod load;
pub mod term;
pub mod bench;
pub mod app;
