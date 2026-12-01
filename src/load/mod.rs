//! Reading model files into a [`Model`].

use std::path::Path;

use crate::model::Model;

pub mod gltf;

/// Load a model, choosing the loader by the file's extension.
pub fn load(path: &Path) -> Result<Model, String> {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let result = match extension.as_str() {
        "glb" | "gltf" => gltf::load_path(path),
        other => Err(format!("unsupported file type {other:?} (supported: .glb, .gltf)")),
    };
    result.map_err(|e| format!("cannot load {}: {e}", path.display()))
}
