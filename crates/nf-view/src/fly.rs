//! A static fly-over of one on-foot level archive.
//!
//! The native viewer (`load_impl`) still builds the full sim. This path parses
//! one archive and builds the scene with static cels only: no drone context, no
//! skeletons, so skinned actors are skipped (`Scene::build` continues when a
//! skin's skeleton is absent). The default level for the browser is `07000005`,
//! The Exchange part 1, which is the port's test level
//! (`docs/systems/levels.md`). Its archive is about 10.6 MB and its static
//! world is 160,328 vertices.

use crate::scene::{self, Scene};
use anyhow::{Context, Result};
use std::collections::HashMap;

/// Parse `bytes` as a level archive and build the static world.
pub fn load_archive(bytes: &[u8]) -> Result<Scene> {
    let level = nf_formats::level::Level::parse(bytes).context("level archive")?;
    let skeletons = HashMap::new();
    let sequences = HashMap::new();
    Ok(scene::Scene::build(
        &level, true, &skeletons, sequences, None, 0, None,
    ))
}

/// The viewer's start camera: Player1's placement, eye 1.6 above it, or the
/// bounds centre when the archive has no Player1.
pub fn camera(scene: &Scene) -> crate::Camera {
    super::start_camera(scene)
}

/// Counts the page can show. Bytes are the scene's own buffers, not the disc.
pub fn summary(scene: &Scene) -> String {
    let tex_bytes: usize = scene
        .textures
        .iter()
        .map(|t| t.rgba.len() + t.more.iter().map(|f| f.len()).sum::<usize>())
        .sum();
    let geom = scene.vertices.len() * std::mem::size_of::<scene::Vertex>()
        + scene.indices.len() * std::mem::size_of::<u32>();
    let start = match scene.start {
        Some((p, yaw)) => format!(
            "camera {:.2} {:.2} {:.2} yaw {yaw:.3}",
            p[0],
            p[1] + 1.6,
            p[2]
        ),
        None => "camera (no Player1)".to_string(),
    };
    format!(
        "vertices {}\nindices {}\nmaterials {}\ntextures {}\ntexture bytes {tex_bytes}\ngeometry bytes {geom}\n{start}\nskinned actors skipped",
        scene.vertices.len(),
        scene.indices.len(),
        scene.materials.len(),
        scene.textures.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_non_archive_is_not_a_fly_level() {
        let err = load_archive(b"not a level").unwrap_err().to_string();
        assert!(err.contains("level archive"), "{err}");
        // Sister: an empty buffer is not a successful scene either.
        let empty = load_archive(&[]).unwrap_err().to_string();
        assert!(empty.contains("level archive"), "{empty}");
        assert_ne!(err, "ok");
    }
}
