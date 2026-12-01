//! Reading model files into a [`Model`].

use std::path::Path;

use crate::model::Model;

pub mod gltf;
pub mod obj;
pub mod stl;

/// Load a model, choosing the loader by the file's extension.
pub fn load(path: &Path) -> Result<Model, String> {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let result = match extension.as_str() {
        "glb" | "gltf" => gltf::load_path(path),
        "obj" => obj::load_path(path),
        "stl" => std::fs::read(path).map_err(|e| e.to_string()).and_then(|bytes| stl::load_bytes(&bytes)),
        other => Err(format!("unsupported file type {other:?} (supported: .glb, .gltf, .obj, .stl)")),
    };
    result.map_err(|e| format!("cannot load {}: {e}", path.display()))
}
