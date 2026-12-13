//! Cold spawn of 07000005 through `OnFoot::from_level`: the gate-0 kind-1 plate,
//! the floor snap, and a non-empty collision world. Opt-in via `NF_ISO`.
//! Positions, yaw and counts only — no archive bytes.

use nf_formats::iso9660::IsoImage;
use nf_formats::{disc, level::Level};
use nf_view::foot::{OnFoot, SpawnSource};

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() < tol
}

#[test]
fn exchange_cold_start_stands_on_the_gate_0_plate() {
    let Some(path) = std::env::var("NF_ISO").ok() else {
        eprintln!("NF_ISO not set — skipping");
        return;
    };
    let img = IsoImage::open(&path).unwrap();
    let (files, bin) = disc::files_bin_entries(&img).unwrap();
    let f = files
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("07000005.bin"))
        .expect("07000005.bin");
    let bytes = img
        .read_bytes(
            bin.lba as u64 * nf_formats::iso9660::SECTOR_SIZE as u64 + f.offset as u64,
            f.size as u64,
        )
        .unwrap();
    let level = Level::parse(&bytes).unwrap();
    let t = web_time::Instant::now();
    let foot = OnFoot::from_level(&level, None);
    let secs = t.elapsed().as_secs_f64();
    let tris = foot.world.triangle_count();
    let planes = foot.world.plane_count();
    eprintln!("07000005 collision {secs:.2}s, {tris} triangles, {planes} planes");
    let SpawnSource::Picked {
        gate, placed, yaw, ..
    } = foot.source
    else {
        panic!("07000005 has a kind-1 start");
    };
    assert_eq!(gate, 0);
    // Sister: the truck-reload plate's gate is not this one.
    assert_ne!(gate, 0x1d);
    assert!(near(placed[0], 104.95, 0.05), "{placed:?}");
    assert!(near(placed[1], 25.12, 0.05), "{placed:?}");
    assert!(near(placed[2], 108.83, 0.05), "{placed:?}");
    assert!(near(yaw, -2.15, 0.03), "{yaw}");
    // The tolerance distinguishes the cold plate from the warm one (105.91, 25.32, 108.13).
    assert!(!near(104.95, 105.91, 0.05));
    assert!(!near(placed[0], 105.91, 0.05), "{placed:?}");
    let eye = foot.eye_pose().expect("spawned");
    assert!((eye.pos[0] - foot.bond.pos[0]).abs() < 1e-4);
    assert!((eye.pos[1] - foot.bond.pos[1] - 0.7).abs() < 1e-3);
    // The old fly camera sat 1.6 above the placement, not 0.7 above the stood feet.
    assert!(
        (eye.pos[1] - (placed[1] + 1.6)).abs() > 0.2,
        "{}",
        eye.pos[1]
    );
    let ground = foot
        .ground_below(eye.pos)
        .expect("floor under the spawn eye");
    assert!(
        (foot.bond.pos[1] - ground - 1.1).abs() < 1e-2,
        "feet {:?} ground {ground}",
        foot.bond.pos
    );
    assert!(tris > 0);
    assert_eq!(planes, tris);
    // Sister: the plane count is not "one more than the triangles".
    assert_ne!(planes, tris + 1);
}
