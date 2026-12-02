//! Reading model files into a [`Model`].

use std::path::Path;

use crate::model::Model;

pub mod gltf;
mod linked;
pub mod obj;
pub mod stl;

/// Limits that stop a small hostile file from using up all memory or time,
/// for example a glTF node that lists itself as its own child, or a mesh
/// copied a million times. The largest test model (DragonAttenuation) has
/// 135 000 triangles; these leave room for models about 30 times larger.
/// Every copy of a mesh counts.
pub const MAX_TRIANGLES: usize = 4_000_000;
/// Unindexed meshes have three vertices per triangle.
pub const MAX_VERTICES: usize = 3 * MAX_TRIANGLES;

fn too_many_triangles() -> String {
    format!("the model is too large: more than {MAX_TRIANGLES} triangles")
}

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
