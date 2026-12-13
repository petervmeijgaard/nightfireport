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
use nf_formats::level::Level;
use std::collections::HashMap;

/// Parse `bytes` as a level archive. The error text is the one the browser shows.
pub fn parse_level(bytes: &[u8]) -> Result<Level> {
    Level::parse(bytes).context("level archive")
}

/// Static world from an already-parsed archive: cels only, no skeletons, no drone sim.
pub fn scene_from_level(level: &Level) -> Scene {
    let skeletons = HashMap::new();
    let sequences = HashMap::new();
    scene::Scene::build(level, true, &skeletons, sequences, None, 0, None)
}

/// Parse `bytes` as a level archive and build the static world.
pub fn load_archive(bytes: &[u8]) -> Result<Scene> {
    Ok(scene_from_level(&parse_level(bytes)?))
}

/// Player1's placement, 1.6 above it, or the bounds centre. The browser session
/// replaces this with Bond's eye when [`crate::foot::OnFoot`] has a spawn.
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
    format!(
        "vertices {}\nindices {}\nmaterials {}\ntextures {}\ntexture bytes {tex_bytes}\ngeometry bytes {geom}\nskinned actors skipped",
        scene.vertices.len(),
        scene.indices.len(),
        scene.materials.len(),
        scene.textures.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive_error(bytes: &[u8]) -> String {
        match load_archive(bytes) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("a non-archive parsed as a scene"),
        }
    }

    #[test]
    fn a_non_archive_is_not_a_fly_level() {
        let err = archive_error(b"not a level");
        assert!(err.contains("level archive"), "{err}");
        // Sister: an empty buffer is not a successful scene either.
        let empty = archive_error(&[]);
        assert!(empty.contains("level archive"), "{empty}");
        assert_ne!(err, "ok");
    }
}
