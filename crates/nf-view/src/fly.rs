//! A static fly-over of one on-foot level archive.
//!
//! The native viewer (`load_impl`) still builds the full sim. This path parses
//! one archive and builds the scene with static cels only: no drone context, no
//! skeletons, so skinned actors are skipped (`Scene::build` continues when a
//! skin's skeleton is absent). Bond's bind-pose skin `0x05000007` is appended
//! afterwards as a debug body. The default level for the browser is `07000005`,
//! The Exchange part 1, which is the port's test level
//! (`docs/systems/levels.md`). Its archive is about 10.6 MB and its static
//! world is 160,328 vertices.

use crate::scene::{self, Scene, SkinLayout};
use anyhow::{Context, Result};
use nf_formats::anim::Mat4;
use nf_formats::character::Skeleton;
use nf_formats::level::Level;
use nf_formats::levelbin::LevelBin;
use nf_formats::placement::object_matrix;
use std::collections::HashMap;

/// Bond's default single-player skin (`Player_Init` 0x1910f8:94-108; 07000005
/// and most on-foot levels). The browser debug body loads this hash only.
pub const BOND_SKIN: u32 = 0x0500_0007;

/// Palette park used by `Scene::skin_palette` for a hidden character: zero 3×3
/// and y = −10000, which the renderer skips (`p[1] <= -9000`).
const FAR: Mat4 = [[0.0; 4], [0.0; 4], [0.0; 4], [0.0, -10000.0, 0.0, 1.0]];

/// What the fly load found for skin `0x05000007`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BondBodyLoad {
    pub character: usize,
    pub bones: u8,
    pub vertices: usize,
    pub triangles: usize,
}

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

/// Skeletons in one level archive, keyed by id. `Level::parse` reads them only
/// far enough to size each skin; the fly path needs the full records to append
/// Bond's bind-pose body.
pub fn skeletons_from_archive(bytes: &[u8]) -> Result<HashMap<u8, Skeleton>> {
    let lb = LevelBin::parse(bytes).context("level archive")?;
    lb.entries
        .iter()
        .filter(|e| e.kind == 6)
        .map(|e| {
            nf_formats::character::parse_skeleton(lb.data(bytes, e))
                .map(|s| (s.id as u8, s))
                .map_err(|e| anyhow::anyhow!("{e}"))
        })
        .collect()
}

/// Append Bond's bind-pose skin `0x05000007`. Missing skin, skeleton, or meshes
/// returns `None` and leaves the static scene unchanged.
pub fn attach_bond_body(
    scene: &mut Scene,
    level: &Level,
    skeletons: &HashMap<u8, Skeleton>,
) -> Option<BondBodyLoad> {
    let (character, vertices, triangles) =
        scene.append_bind_pose_skin(level, BOND_SKIN, skeletons)?;
    let bones = scene.characters.get(character)?.skeleton.bones;
    Some(BondBodyLoad {
        character,
        bones,
        vertices,
        triangles,
    })
}

/// Native Bond-body matrix: `object_matrix([0, yaw, 0], pos)` — the same
/// placement the viewer uses for Bond on the wire (`scene.rs` `bond_body`).
/// `pos` is `Bond::pos` (`obj+0x30`, the root), yaw 0 faces +Z.
pub fn bond_body_matrix(pos: [f32; 3], yaw: f32) -> Mat4 {
    object_matrix([0.0, yaw, 0.0], pos)
}

/// Bind-pose palette for the debug body. Hidden parks every slot at FAR so the
/// first-person eye never sees the mesh. Visible writes the object matrix into
/// the character slot and every bone slot (bind-pose skinning is identity).
pub fn bond_body_palette(
    layout: &SkinLayout,
    body: BondBodyLoad,
    visible: bool,
    pos: [f32; 3],
    yaw: f32,
) -> Vec<Mat4> {
    let mut pal = vec![FAR; layout.n_mats.max(1) as usize];
    if !visible {
        return pal;
    }
    let Some(&base) = layout.char_base.get(body.character) else {
        return pal;
    };
    let m = bond_body_matrix(pos, yaw);
    let base = base as usize;
    let n = 1 + body.bones as usize;
    for k in 0..n {
        if let Some(slot) = pal.get_mut(base + k) {
            *slot = m;
        }
    }
    pal
}

/// White colour table sized for `layout`. The debug body has no sim tint.
pub fn bond_body_colours(layout: &SkinLayout) -> Vec<[f32; 4]> {
    vec![[1.0; 4]; layout.col_one as usize + 1]
}

/// Load-summary line for skin `0x05000007`.
pub fn bond_body_report(body: Option<BondBodyLoad>) -> String {
    match body {
        Some(b) => format!(
            "bond skin 0x05000007 loaded: {} vertices, {} triangles",
            b.vertices, b.triangles
        ),
        None => "bond skin 0x05000007 absent".to_string(),
    }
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
        "vertices {}\nindices {}\nmaterials {}\ntextures {}\ntexture bytes {tex_bytes}\ngeometry bytes {geom}\nother skinned actors skipped",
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

    fn empty_level() -> Level {
        Level {
            maps: Vec::new(),
            skins: HashMap::new(),
            by_hash: HashMap::new(),
            nis: HashMap::new(),
            map_sounds: Vec::new(),
        }
    }

    fn empty_scene() -> Scene {
        Scene::from_static_world(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            ([0.0; 3], [0.0; 3]),
            None,
            String::new(),
        )
    }

    #[test]
    fn missing_bond_skin_is_absent_and_does_not_panic() {
        let mut scene = empty_scene();
        let level = empty_level();
        let body = attach_bond_body(&mut scene, &level, &HashMap::new());
        assert!(body.is_none());
        assert!(scene.characters.is_empty());
        assert_eq!(bond_body_report(body), "bond skin 0x05000007 absent");
        // Sister: a loaded report is not the absent line.
        let loaded = BondBodyLoad {
            character: 0,
            bones: 1,
            vertices: 3,
            triangles: 1,
        };
        assert_ne!(bond_body_report(Some(loaded)), bond_body_report(None));
        assert!(bond_body_report(Some(loaded)).contains("3 vertices"));
        assert!(bond_body_report(Some(loaded)).contains("1 triangles"));
    }

    #[test]
    fn bond_body_matrix_uses_root_and_yaw() {
        let pos = [10.0, 20.0, 30.0];
        let m0 = bond_body_matrix(pos, 0.0);
        assert!((m0[3][0] - 10.0).abs() < 1e-5);
        assert!((m0[3][1] - 20.0).abs() < 1e-5);
        assert!((m0[3][2] - 30.0).abs() < 1e-5);
        let fwd = nf_formats::placement::transform(&m0, [0.0, 0.0, 1.0]);
        assert!((fwd[0] - 10.0).abs() < 1e-4, "{fwd:?}");
        assert!((fwd[2] - 31.0).abs() < 1e-4, "{fwd:?}");
        let turned = bond_body_matrix(pos, std::f32::consts::FRAC_PI_2);
        let fwd_turned = nf_formats::placement::transform(&turned, [0.0, 0.0, 1.0]);
        // Sister: yaw π/2 faces +X, not +Z.
        assert!((fwd_turned[0] - 11.0).abs() < 1e-4, "{fwd_turned:?}");
        assert!((fwd_turned[2] - 30.0).abs() < 1e-4, "{fwd_turned:?}");
        assert!((fwd[2] - fwd_turned[2]).abs() > 0.5);
        let moved = bond_body_matrix([11.0, 20.0, 30.0], 0.0);
        assert!((moved[3][0] - m0[3][0]).abs() > 0.5);
    }

    #[test]
    fn hidden_palette_parks_and_visible_palette_places() {
        let layout = SkinLayout {
            char_base: vec![0],
            attach_base: 3,
            sl_base: 3,
            door_base: 3,
            pick_base: 3,
            n_mats: 3,
            col_att: 1,
            col_pick: 1,
            col_sl: 1,
            col_door: 1,
            col_one: 1,
            wt_stride: 0,
            n_tgt: 0,
        };
        let body = BondBodyLoad {
            character: 0,
            bones: 2,
            vertices: 3,
            triangles: 1,
        };
        let hidden = bond_body_palette(&layout, body, false, [4.0, 5.0, 6.0], 0.0);
        assert!(hidden.iter().all(|m| m[3][1] <= -9000.0));
        let shown = bond_body_palette(&layout, body, true, [4.0, 5.0, 6.0], 0.0);
        assert!((shown[0][3][0] - 4.0).abs() < 1e-5);
        assert!((shown[0][3][1] - 5.0).abs() < 1e-5);
        assert!((shown[1][3][1] - 5.0).abs() < 1e-5);
        assert!((shown[2][3][2] - 6.0).abs() < 1e-5);
        // Sister: hidden and visible palettes differ, and a parked slot is not at Bond.
        assert_ne!(hidden[0][3][1], shown[0][3][1]);
        assert!(shown[0][3][1] > -9000.0);
    }
}
