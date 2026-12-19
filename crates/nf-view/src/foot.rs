//! Bond and the collision world for one loaded archive, plus the browser walk.
//!
//! The browser session builds [`OnFoot`] next to the static scene. [`Play`] then
//! steps Bond at a fixed 60 Hz (`ticks_for_frame`) and copies [`OnFoot::eye_pose`]
//! into the view camera. N toggles the free-fly camera; on-foot is the default.
//!
//! The spawn is the native cold load ([M] `Player_Start` 0x190fd0, `Player_Init`
//! 0x1910f8): [`nf_game::player::pick_start`] on the main map's registered starts,
//! then [`nf_game::player::Bond::stand_at`] and [`Bond::arm_spawn_settle`]. Channels
//! are the cold default (all off), so a gate-0 kind-1 plate wins. There is no
//! save: the profile helpers use `std::fs`.
//!
//! The world is [`nf_game::world::CollisionWorld::build`] (unscoped). `Bond::tick`
//! calls `capsule_push_scoped`, which walks this flat set while `bond.cel` is
//! `None`. The viewer's cel-scope buckets are built inside `Scene::build` only
//! when a drone context is passed; this load passes none, the same as the static
//! fly view.

use nf_formats::level::Level;
use nf_game::player::{pick_start, Bond, LevelStart, CROUCH_ROOT_HEIGHT, EYE, SS_WALK, SS_ZEROG_8};
use nf_game::triggers::Channels;
use nf_game::world::CollisionWorld;

/// How far [`OnFoot::ground_below`] looks, in world units. `Bond::stand_at` uses
/// 10. The free-fly camera can sit higher than the spawn, so the panel probe is
/// longer. Both call `CollisionWorld::floor_below`, which starts half a unit
/// above the point.
pub const GROUND_PROBE_DEPTH: f32 = 64.0;

/// Where the cold load put Bond. `Placed` is the registration position, before
/// `stand_at` snaps the feet to the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpawnSource {
    /// `pick_start` chose this kind-1 entry.
    Picked {
        index: usize,
        gate: u16,
        placed: [f32; 3],
        yaw: f32,
    },
    /// No kind-1 start. The native loader stands at the "Player1" placement
    /// and does not arm the spawn settle.
    Player1 { placed: [f32; 3], yaw: f32 },
    /// No kind-1 start and no Player1. Bond stays at the origin; the fly camera
    /// keeps the scene's bounds-centre fallback.
    Missing,
}

/// First-person eye. `pos` is `Bond::head` (feet + (0, eye − crouch drop, 0),
/// [M] `Player_GetHeadPos` 0x195aa0, eye 0.7). `pitch` is viewer radians: the
/// sim stores pitch in units of π/2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyePose {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// The player and the static collision world. Public fields so a later tick
/// can borrow `bond` and `world` separately; [`OnFoot::tick`] is that borrow
/// split for `Bond::tick`.
pub struct OnFoot {
    pub world: CollisionWorld,
    pub bond: Bond,
    pub source: SpawnSource,
}

impl OnFoot {
    /// Cold single-player load. `player1` is `Scene::start` (the named Player1
    /// placement), used only when `pick_start` finds no kind-1 entry.
    pub fn from_level(level: &Level, player1: Option<([f32; 3], f32)>) -> Self {
        let (instances, _) = level.instances(true);
        let world = CollisionWorld::build(level, &instances);
        let starts = crate::level_starts(level);
        let (bond, source) = spawn_bond(&world, &starts, &Channels::default(), player1);
        Self {
            world,
            bond,
            source,
        }
    }

    /// `Player_GetHeadPos`, with the sim pitch converted to viewer radians.
    /// `None` when nothing was spawned ([`SpawnSource::Missing`]).
    pub fn eye_pose(&self) -> Option<EyePose> {
        if matches!(self.source, SpawnSource::Missing) {
            return None;
        }
        let pos = self.bond.head();
        Some(EyePose {
            pos,
            yaw: self.bond.yaw,
            pitch: self.bond.pitch * std::f32::consts::FRAC_PI_2,
        })
    }

    /// First collision surface straight below `from`, or `None` when the ray misses.
    pub fn ground_below(&self, from: [f32; 3]) -> Option<f32> {
        self.world.floor_below(from, GROUND_PROBE_DEPTH)
    }

    /// One 60 Hz step of the existing player against this world (`Bond::tick`,
    /// ladders and water left at their defaults). [`Play::frame`] calls this.
    pub fn tick(&mut self, input: &nf_game::player::Input) {
        self.bond.tick(&self.world, input);
    }

    /// Panel text: the spawn, the static collision counts, and the ground under
    /// the eye. `ground` is the caller's probe result (`None` = the ray missed).
    pub fn report(&self, ground: Option<f32>) -> String {
        let missile = self.world.missile_triangle_count();
        let missile = if missile == 0 {
            String::new()
        } else {
            format!(", {missile} missile triangles")
        };
        let collision = format!(
            "collision loaded: {} triangles, {} planes{missile}",
            self.world.triangle_count(),
            self.world.plane_count(),
        );
        let ground = match ground {
            Some(y) => format!("ground under eye {y:.3}"),
            None => "ground under eye none".to_string(),
        };
        let body = match self.source {
            SpawnSource::Picked {
                index,
                gate,
                placed,
                yaw,
            } => {
                let f = self.bond.pos;
                let e = self.bond.head();
                format!(
                    "bond spawn feet {:.3} {:.3} {:.3} yaw {yaw:.3} (start {index}, gate {gate:#x}, placed {:.3} {:.3} {:.3})\nbond eye {:.3} {:.3} {:.3}",
                    f[0], f[1], f[2], placed[0], placed[1], placed[2], e[0], e[1], e[2],
                )
            }
            SpawnSource::Player1 { placed, yaw } => {
                let f = self.bond.pos;
                let e = self.bond.head();
                format!(
                    "bond spawn feet {:.3} {:.3} {:.3} yaw {yaw:.3} (no kind-1 start, player1 placed {:.3} {:.3} {:.3})\nbond eye {:.3} {:.3} {:.3}",
                    f[0], f[1], f[2], placed[0], placed[1], placed[2], e[0], e[1], e[2],
                )
            }
            SpawnSource::Missing => "bond spawn none".to_string(),
        };
        format!("{body}\n{collision}\n{ground}\non-foot; N toggles free-fly")
    }
}

/// Held-key bits the browser posts. Same layout as the free-fly camera, plus N.
pub const KEY_W: u32 = 1;
pub const KEY_A: u32 = 2;
pub const KEY_S: u32 = 4;
pub const KEY_D: u32 = 8;
pub const KEY_JUMP: u32 = 16;
pub const KEY_CROUCH: u32 = 32;
pub const KEY_FAST: u32 = 64;
pub const KEY_N: u32 = 128;

/// Catch-up cap, matching the native viewer's default (`NF_MAXTICKS` 4).
pub const MAX_TICKS: u32 = 4;

const FLY_SPEED: f32 = 8.0;
const FLY_FAST: f32 = 40.0;
const FLY_PITCH: f32 = 1.55;

/// One loaded level's walk: Bond, the collision world, the view camera, and the
/// 60 Hz clock. On-foot is the default. N toggles free-fly.
pub struct Play {
    pub foot: OnFoot,
    pub cam_pos: [f32; 3],
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub noclip: bool,
    anim_time: f64,
    ran_ticks: u32,
    prev_keys: u32,
    pending_jump: bool,
    pending_crouch: bool,
    turn: f32,
    look: f32,
}

impl Play {
    /// Seed the camera from Bond's eye. A missing spawn leaves the camera at the
    /// origin until the caller places it.
    pub fn new(foot: OnFoot) -> Self {
        let mut play = Self {
            foot,
            cam_pos: [0.0; 3],
            cam_yaw: 0.0,
            cam_pitch: 0.0,
            noclip: false,
            anim_time: 0.0,
            ran_ticks: 0,
            prev_keys: 0,
            pending_jump: false,
            pending_crouch: false,
            turn: 0.0,
            look: 0.0,
        };
        play.sync_cam_from_eye();
        play
    }

    /// Place the camera when there is no spawn (the scene's start camera).
    pub fn seed_camera(&mut self, pos: [f32; 3], yaw: f32, pitch: f32) {
        if self.foot.eye_pose().is_none() {
            self.cam_pos = pos;
            self.cam_yaw = yaw;
            self.cam_pitch = pitch;
        }
    }

    /// Whole 60 Hz ticks actually run. Capped ticks are dropped, matching
    /// `ticks_for_frame`. The renderer uses this as the frame tick.
    pub fn ticks(&self) -> u32 {
        self.ran_ticks
    }

    /// One rendered frame. `dt` is seconds from the browser clock. Jump, crouch,
    /// and N are edges against the previous held set. Mouse deltas accumulate
    /// until a tick consumes them, matching the native viewer.
    pub fn frame(&mut self, dt: f32, keys: u32, dx: f32, dy: f32) {
        let dt = dt.max(0.0);
        let jump_edge = keys & KEY_JUMP != 0 && self.prev_keys & KEY_JUMP == 0;
        let crouch_edge = keys & KEY_CROUCH != 0 && self.prev_keys & KEY_CROUCH == 0;
        let noclip_edge = keys & KEY_N != 0 && self.prev_keys & KEY_N == 0;
        self.prev_keys = keys;
        if jump_edge {
            self.pending_jump = true;
        }
        if crouch_edge {
            self.pending_crouch = true;
        }
        if noclip_edge {
            self.toggle_noclip();
        }

        if self.noclip {
            fly_look(&mut self.cam_yaw, &mut self.cam_pitch, dx, dy);
            fly_drive(
                &mut self.cam_pos,
                self.cam_yaw,
                self.cam_pitch,
                keys,
                dt,
            );
            self.pending_jump = false;
            self.pending_crouch = false;
            self.turn = 0.0;
            self.look = 0.0;
            let n = crate::ticks_for_frame(&mut self.anim_time, dt, MAX_TICKS);
            self.ran_ticks = self.ran_ticks.saturating_add(n);
            return;
        }

        crate::mouse_look_add(&mut self.turn, &mut self.look, dx as f64, dy as f64, 1.0);
        let n = crate::ticks_for_frame(&mut self.anim_time, dt, MAX_TICKS);
        for _ in 0..n {
            let input = self.take_input(keys);
            self.foot.tick(&input);
        }
        self.ran_ticks = self.ran_ticks.saturating_add(n);
        self.sync_cam_from_eye();
    }

    fn take_input(&mut self, keys: u32) -> nf_game::player::Input {
        let held = |bit: u32| {
            if keys & bit != 0 {
                1.0
            } else {
                0.0
            }
        };
        let input = nf_game::player::Input {
            forward: held(KEY_W) - held(KEY_S),
            strafe: held(KEY_A) - held(KEY_D),
            turn: std::mem::take(&mut self.turn),
            look: std::mem::take(&mut self.look),
            jump: std::mem::take(&mut self.pending_jump),
            jump_held: keys & KEY_JUMP != 0,
            crouch: std::mem::take(&mut self.pending_crouch),
            crouch_held: keys & KEY_CROUCH != 0,
            ..Default::default()
        };
        input
    }

    fn toggle_noclip(&mut self) {
        if self.noclip {
            if !matches!(self.foot.source, SpawnSource::Missing) {
                let feet = [
                    self.cam_pos[0],
                    self.cam_pos[1] - nf_game::player::EYE,
                    self.cam_pos[2],
                ];
                let pitch = self.cam_pitch;
                self.foot.bond =
                    nf_game::player::Bond::stand_at(&self.foot.world, feet, self.cam_yaw);
                self.foot.bond.pitch = (pitch / std::f32::consts::FRAC_PI_2).clamp(-1.0, 1.0);
            }
            self.noclip = false;
            self.sync_cam_from_eye();
        } else {
            self.noclip = true;
        }
    }

    fn sync_cam_from_eye(&mut self) {
        if let Some(eye) = self.foot.eye_pose() {
            self.cam_pos = eye.pos;
            self.cam_yaw = eye.yaw;
            self.cam_pitch = eye.pitch;
        }
    }
}

fn fly_look(yaw: &mut f32, pitch: &mut f32, dx: f32, dy: f32) {
    *yaw -= dx * crate::MOUSE_SENSITIVITY;
    *pitch = (*pitch - dy * crate::MOUSE_SENSITIVITY).clamp(-FLY_PITCH, FLY_PITCH);
}

fn fly_drive(pos: &mut [f32; 3], yaw: f32, pitch: f32, keys: u32, dt: f32) {
    let speed = if keys & KEY_FAST != 0 {
        FLY_FAST
    } else {
        FLY_SPEED
    } * dt;
    if speed == 0.0 {
        return;
    }
    let fwd = [
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    ];
    let right = [-yaw.cos(), 0.0, yaw.sin()];
    let mut mv = [0.0f32; 3];
    let add = |mv: &mut [f32; 3], d: [f32; 3], sign: f32| {
        mv[0] += d[0] * sign;
        mv[1] += d[1] * sign;
        mv[2] += d[2] * sign;
    };
    if keys & KEY_W != 0 {
        add(&mut mv, fwd, 1.0);
    }
    if keys & KEY_S != 0 {
        add(&mut mv, fwd, -1.0);
    }
    if keys & KEY_D != 0 {
        add(&mut mv, right, 1.0);
    }
    if keys & KEY_A != 0 {
        add(&mut mv, right, -1.0);
    }
    if keys & KEY_JUMP != 0 {
        mv[1] += 1.0;
    }
    if keys & KEY_CROUCH != 0 {
        mv[1] -= 1.0;
    }
    pos[0] += mv[0] * speed;
    pos[1] += mv[1] * speed;
    pos[2] += mv[2] * speed;
}

/// The live panel line: the view camera, and the ground straight under it.
pub fn live_line(cam: [f32; 3], ground: Option<f32>) -> String {
    let ground = match ground {
        Some(y) => format!("ground under camera {y:.3}"),
        None => "ground under camera none".to_string(),
    };
    format!("camera {:.2} {:.2} {:.2}\n{ground}", cam[0], cam[1], cam[2])
}

/// `Player_Start` + the level-load `Player_Init` stand-in. `channels` all off
/// is a cold boot. Kind-0 entries never win ([M] 0x190fd0). With no kind-1
/// entry, `player1` is the native fallback and the settle is not armed.
pub fn spawn_bond(
    world: &CollisionWorld,
    starts: &[LevelStart],
    channels: &Channels,
    player1: Option<([f32; 3], f32)>,
) -> (Bond, SpawnSource) {
    if let Some(i) = pick_start(starts, channels) {
        let s = starts[i];
        let mut bond = Bond::stand_at(world, s.pos, s.yaw);
        bond.arm_spawn_settle();
        // [M] Player_Init 0x1910f8:152-183. p3 == 2 zeroes gravity and starts
        // substate 8. p3 == 3 starts crouched with the full eye drop.
        bond.world_gravity = if s.p3 == 2 {
            [0.0; 3]
        } else {
            [0.0, -9.8, 0.0]
        };
        if s.p3 == 2 {
            bond.substate = SS_ZEROG_8;
        }
        if s.p3 == 3 {
            bond.crouched = true;
            bond.cc = CROUCH_ROOT_HEIGHT;
            bond.crouch_drop = 0.45;
        }
        return (
            bond,
            SpawnSource::Picked {
                index: i,
                gate: s.gate,
                placed: s.pos,
                yaw: s.yaw,
            },
        );
    }
    if let Some((pos, yaw)) = player1 {
        let bond = Bond::stand_at(world, pos, yaw);
        return (bond, SpawnSource::Player1 { placed: pos, yaw });
    }
    (Bond::new([0.0; 3], 0.0), SpawnSource::Missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_game::player::Input;

    fn start(pos: [f32; 3], yaw: f32, gate: u16, p3: u32, kind: u16) -> LevelStart {
        LevelStart {
            pos,
            yaw,
            gate,
            p3,
            kind,
        }
    }

    /// Two triangles covering x,z in ±10 at y = 0, wound so the normal points up
    /// (a downward ray is a front face; `segment` skips `n · dir >= 0`).
    fn floor() -> CollisionWorld {
        CollisionWorld::from_triangles(vec![
            [[-10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [10.0, 0.0, -10.0]],
            [[-10.0, 0.0, -10.0], [-10.0, 0.0, 10.0], [10.0, 0.0, 10.0]],
        ])
    }

    fn cold(starts: Vec<LevelStart>) -> (Bond, SpawnSource) {
        spawn_bond(&floor(), &starts, &Channels::default(), None)
    }

    #[test]
    fn the_cold_pick_is_the_gate_0_kind_1_and_stands_on_the_floor() {
        // Kind 0 first, then a gated kind 1, then the gate-0 kind 1 the cold boot takes.
        let (bond, source) = cold(vec![
            start([0.0, 5.0, 0.0], 0.5, 0, 0, 0),
            start([9.0, 5.0, 0.0], 0.25, 0x1d, 0, 1),
            start([3.0, 5.0, 1.0], -2.0, 0, 0, 1),
        ]);
        assert!(matches!(
            source,
            SpawnSource::Picked {
                index: 2,
                gate: 0,
                ..
            }
        ));
        assert!((bond.pos[0] - 3.0).abs() < 1e-3, "{:?}", bond.pos);
        assert!((bond.pos[2] - 1.0).abs() < 1e-3, "{:?}", bond.pos);
        assert!(
            (bond.pos[1] - 1.1).abs() < 1e-3,
            "floor + 1.1, got {}",
            bond.pos[1]
        );
        assert!((bond.yaw + 2.0).abs() < 1e-4);
        assert_eq!(bond.settle_hold, 4);
        assert!(!bond.crouched);
        assert_eq!(bond.substate, SS_WALK);
        let eye = bond.head();
        assert!((eye[1] - (bond.pos[1] + EYE)).abs() < 1e-4);
        // Sister: the kind-0 plate and the gated plate are not this spawn.
        assert!((bond.pos[0] - 0.0).abs() > 1.0);
        assert!((bond.pos[0] - 9.0).abs() > 1.0);
        assert_ne!(bond.settle_hold, 0);
    }

    #[test]
    fn crouch_and_zero_g_starts_follow_player_init() {
        let (crouch, _) = cold(vec![start([3.0, 5.0, 1.0], 0.0, 0, 3, 1)]);
        assert!(crouch.crouched);
        assert!((crouch.crouch_drop - 0.45).abs() < 1e-6);
        assert!((crouch.cc - CROUCH_ROOT_HEIGHT).abs() < 1e-6);
        let dropped = crouch.pos[1] + EYE - 0.45;
        assert!(
            (crouch.head()[1] - dropped).abs() < 1e-3,
            "{}",
            crouch.head()[1]
        );
        let (zg, _) = cold(vec![start([3.0, 5.0, 1.0], 0.0, 0, 2, 1)]);
        assert_eq!(zg.substate, SS_ZEROG_8);
        assert_eq!(zg.world_gravity, [0.0; 3]);
        // Sister: a normal start is not crouched and keeps gravity.
        let (stand, _) = cold(vec![start([3.0, 5.0, 1.0], 0.0, 0, 0, 1)]);
        assert!(!stand.crouched);
        assert_eq!(stand.substate, SS_WALK);
        assert!(stand.world_gravity[1] < -9.0);
        assert_ne!(crouch.head()[1], stand.head()[1]);
        assert_ne!(zg.world_gravity[1], stand.world_gravity[1]);
    }

    #[test]
    fn no_kind_1_uses_player1_without_the_settle_and_none_stays_at_the_origin() {
        let world = floor();
        let (bond, source) = spawn_bond(
            &world,
            &[start([9.0, 5.0, 0.0], 1.0, 0, 0, 0)],
            &Channels::default(),
            Some(([1.0, 5.0, 2.0], 0.25)),
        );
        assert!(matches!(source, SpawnSource::Player1 { .. }));
        assert!((bond.pos[0] - 1.0).abs() < 1e-3);
        assert!((bond.pos[1] - 1.1).abs() < 1e-3);
        assert_eq!(bond.settle_hold, 0);
        let (missing, src) = spawn_bond(&world, &[], &Channels::default(), None);
        assert!(matches!(src, SpawnSource::Missing));
        assert_eq!(missing.pos, [0.0; 3]);
        // Sister: the kind-0 plate was not the fallback, and the origin is not Player1.
        assert!((bond.pos[0] - 9.0).abs() > 1.0);
        assert_ne!(missing.pos, bond.pos);
    }

    #[test]
    fn the_eye_pitch_is_viewer_radians_and_the_probe_hits_the_floor() {
        let world = floor();
        let (bond, source) = spawn_bond(
            &world,
            &[start([3.0, 5.0, 1.0], -2.0, 0, 0, 1)],
            &Channels::default(),
            None,
        );
        let head_y = bond.head()[1];
        let mut foot = OnFoot {
            world,
            bond,
            source,
        };
        let eye = foot.eye_pose().expect("spawned");
        assert!((eye.pos[1] - head_y).abs() < 1e-6);
        assert_eq!(eye.pitch, 0.0);
        foot.bond.pitch = 1.0;
        let up = foot.eye_pose().unwrap();
        assert!((up.pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        // Sister: the sim's pitch unit is not the viewer radian.
        assert!((up.pitch - foot.bond.pitch).abs() > 0.5);
        let ground = foot.ground_below(eye.pos).expect("floor");
        assert!(ground.abs() < 1e-3, "{ground}");
        assert!(foot.ground_below([100.0, 5.0, 0.0]).is_none());
        // Sister: a miss is not the floor height.
        assert_ne!(foot.ground_below([100.0, 5.0, 0.0]), Some(0.0));
    }

    #[test]
    fn the_report_names_the_spawn_and_an_empty_world_does_not() {
        let world = floor();
        assert_eq!(world.triangle_count(), 2);
        assert_eq!(world.plane_count(), 2);
        assert_eq!(world.missile_triangle_count(), 0);
        let (bond, source) = spawn_bond(
            &world,
            &[
                start([0.0, 5.0, 0.0], 0.0, 0, 0, 0),
                start([3.0, 5.0, 1.0], -2.0, 0, 0, 1),
            ],
            &Channels::default(),
            None,
        );
        let foot = OnFoot {
            world,
            bond,
            source,
        };
        let text = foot.report(foot.ground_below(foot.eye_pose().unwrap().pos));
        assert!(
            text.contains("bond spawn feet 3.000 1.100 1.000 yaw -2.000"),
            "{text}"
        );
        assert!(text.contains("start 1, gate 0x0"), "{text}");
        assert!(
            text.contains("collision loaded: 2 triangles, 2 planes"),
            "{text}"
        );
        assert!(text.contains("ground under eye 0.000"), "{text}");
        assert!(text.contains("bond eye 3.000"), "{text}");
        assert!(text.contains("on-foot; N toggles free-fly"), "{text}");
        let empty = OnFoot {
            world: CollisionWorld::empty(),
            bond: Bond::new([0.0; 3], 0.0),
            source: SpawnSource::Missing,
        };
        let none = empty.report(None);
        assert!(none.contains("bond spawn none"), "{none}");
        assert!(
            none.contains("collision loaded: 0 triangles, 0 planes"),
            "{none}"
        );
        assert!(none.contains("ground under eye none"), "{none}");
        // Sister: the floor report is not the empty world, and the counts can disagree.
        assert_ne!(text, none);
        assert!(!text.contains("triangles 0"));
        assert!(!none.contains("triangles 2"));
        assert_ne!(empty.world.plane_count(), foot.world.plane_count());
        let hit = live_line([1.0, 2.0, 3.0], Some(0.5));
        let miss = live_line([1.0, 2.0, 3.0], None);
        assert!(hit.contains("camera 1.00 2.00 3.00"));
        assert!(hit.contains("ground under camera 0.500"));
        assert!(miss.contains("ground under camera none"));
        assert_ne!(hit, miss);
    }

    #[test]
    fn one_tick_borrows_bond_and_the_world_together() {
        let world = floor();
        let (bond, source) = spawn_bond(
            &world,
            &[start([3.0, 5.0, 1.0], -2.0, 0, 0, 1)],
            &Channels::default(),
            None,
        );
        let mut foot = OnFoot {
            world,
            bond,
            source,
        };
        assert_eq!(foot.bond.settle_hold, 4);
        foot.tick(&Input::default());
        assert_eq!(foot.bond.settle_hold, 3);
        // Still over the floor. Sister: the hold did count down.
        assert!(
            foot.bond.pos[1] > 0.5 && foot.bond.pos[1] < 3.0,
            "{:?}",
            foot.bond.pos
        );
        assert_ne!(foot.bond.settle_hold, 4);
    }

    fn play_at_origin() -> Play {
        let world = floor();
        let (bond, source) = spawn_bond(
            &world,
            &[start([0.0, 5.0, 0.0], 0.0, 0, 0, 1)],
            &Channels::default(),
            None,
        );
        Play::new(OnFoot {
            world,
            bond,
            source,
        })
    }

    fn step_n(play: &mut Play, n: u32, keys: u32) {
        for _ in 0..n {
            play.frame(1.0 / 60.0, keys, 0.0, 0.0);
        }
    }

    fn settle(play: &mut Play) {
        step_n(play, 8, 0);
    }

    #[test]
    fn a_sixtieth_runs_one_tick_and_a_slow_frame_is_capped() {
        let mut play = play_at_origin();
        assert_eq!(play.ticks(), 0);
        play.frame(1.0 / 60.0, 0, 0.0, 0.0);
        assert_eq!(play.ticks(), 1);
        play.frame(1.0 / 120.0, 0, 0.0, 0.0);
        assert_eq!(play.ticks(), 1, "half a tick is not a whole tick yet");
        play.frame(1.0 / 120.0, 0, 0.0, 0.0);
        assert_eq!(play.ticks(), 2);
        play.frame(0.2, 0, 0.0, 0.0);
        assert_eq!(play.ticks(), 6, "0.2 s asks 12 ticks and is capped at 4");
        // Sister: a 60 Hz frame is not the capped slow frame, the clock still
        // advanced the dropped ticks, and an uncapped scheduler would disagree.
        assert_ne!(play.ticks(), 1);
        assert!(play.anim_time as u32 > play.ticks());
        play.frame(-1.0, 0, 0.0, 0.0);
        assert_eq!(play.ticks(), 6, "a negative dt runs nothing");
        let mut other = 0.0;
        assert_eq!(crate::ticks_for_frame(&mut other, 1.0 / 60.0, MAX_TICKS), 1);
        assert_ne!(crate::ticks_for_frame(&mut other, 0.2, MAX_TICKS), 12);
    }

    #[test]
    fn wasd_walks_bond_and_idle_does_not() {
        let mut play = play_at_origin();
        settle(&mut play);
        let z0 = play.foot.bond.pos[2];
        let x0 = play.foot.bond.pos[0];
        step_n(&mut play, 30, KEY_W);
        assert!(
            play.foot.bond.pos[2] > z0 + 1.0,
            "W should walk forward: {:?}",
            play.foot.bond.pos
        );
        assert!((play.cam_pos[2] - play.foot.bond.head()[2]).abs() < 1e-4);
        let mut idle = play_at_origin();
        settle(&mut idle);
        let idle_z = idle.foot.bond.pos[2];
        step_n(&mut idle, 30, 0);
        assert!((idle.foot.bond.pos[2] - idle_z).abs() < 0.05);
        // Sister: walking is not standing still, and A strafes left (+X at yaw 0).
        assert_ne!(play.foot.bond.pos[2], idle.foot.bond.pos[2]);
        let mut left = play_at_origin();
        settle(&mut left);
        step_n(&mut left, 30, KEY_A);
        assert!(left.foot.bond.pos[0] > x0 + 0.5, "{:?}", left.foot.bond.pos);
        assert_ne!(left.foot.bond.pos[0], play.foot.bond.pos[0]);
    }

    #[test]
    fn space_jumps_and_ctrl_crouches() {
        let mut play = play_at_origin();
        settle(&mut play);
        let y0 = play.foot.bond.pos[1];
        play.frame(1.0 / 60.0, KEY_JUMP, 0.0, 0.0);
        let mut top = y0;
        for _ in 0..40 {
            play.frame(1.0 / 60.0, 0, 0.0, 0.0);
            top = top.max(play.foot.bond.pos[1]);
        }
        assert!(top > y0 + 0.4, "jump apex {}", top - y0);
        // Sister: standing still does not leave the floor.
        let mut still = play_at_origin();
        settle(&mut still);
        let still_y = still.foot.bond.pos[1];
        step_n(&mut still, 40, 0);
        assert!((still.foot.bond.pos[1] - still_y).abs() < 0.1);
        assert!(top > still.foot.bond.pos[1] + 0.3);

        let mut crouch = play_at_origin();
        settle(&mut crouch);
        assert!(!crouch.foot.bond.crouched);
        let eye_stand = crouch.cam_pos[1];
        crouch.frame(1.0 / 60.0, KEY_CROUCH, 0.0, 0.0);
        assert!(crouch.foot.bond.crouched);
        step_n(&mut crouch, 20, KEY_CROUCH);
        assert!(crouch.foot.bond.crouched, "toggle crouch stays down while held");
        assert!(
            crouch.cam_pos[1] < eye_stand - 0.2,
            "eye {} vs stand {eye_stand}",
            crouch.cam_pos[1]
        );
        // Sister: a held crouch with no press edge on a fresh stand does not crouch.
        let mut held = play_at_origin();
        settle(&mut held);
        held.prev_keys = KEY_CROUCH;
        step_n(&mut held, 5, KEY_CROUCH);
        assert!(!held.foot.bond.crouched);
        assert_ne!(held.foot.bond.crouched, crouch.foot.bond.crouched);
    }

    #[test]
    fn n_toggles_free_fly_and_back() {
        let mut play = play_at_origin();
        settle(&mut play);
        assert!(!play.noclip);
        let bond_z = play.foot.bond.pos[2];
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(play.noclip);
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(play.noclip, "holding N does not toggle again");
        play.frame(1.0, KEY_W, 0.0, 0.0);
        assert!(
            play.cam_pos[2] > bond_z + 1.0,
            "free-fly W moves the camera: {:?}",
            play.cam_pos
        );
        assert!(
            (play.foot.bond.pos[2] - bond_z).abs() < 0.05,
            "Bond stays put in free-fly: {:?}",
            play.foot.bond.pos
        );
        play.frame(1.0 / 60.0, 0, 0.0, 0.0);
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(!play.noclip);
        // Sister: without N, W walks Bond instead of flying the camera off him.
        let mut walk = play_at_origin();
        settle(&mut walk);
        step_n(&mut walk, 30, KEY_W);
        assert!(!walk.noclip);
        assert!(walk.foot.bond.pos[2] > bond_z + 1.0);
        assert!((walk.cam_pos[1] - walk.foot.bond.head()[1]).abs() < 1e-3);
        assert_ne!(play.noclip, true);
    }

    #[test]
    fn mouse_look_turns_bond_on_the_next_tick() {
        let mut play = play_at_origin();
        settle(&mut play);
        let yaw0 = play.foot.bond.yaw;
        play.frame(1.0 / 60.0, 0, 1.0 / crate::MOUSE_SENSITIVITY, 0.0);
        assert!((play.foot.bond.yaw - (yaw0 - 1.0)).abs() < 1e-4, "{}", play.foot.bond.yaw);
        // Sister: a zero mouse does not turn, and the camera yaw matches Bond.
        let mut still = play_at_origin();
        settle(&mut still);
        still.frame(1.0 / 60.0, 0, 0.0, 0.0);
        assert!((still.foot.bond.yaw - yaw0).abs() < 1e-5);
        assert_ne!(play.foot.bond.yaw, still.foot.bond.yaw);
        assert!((play.cam_yaw - play.foot.bond.yaw).abs() < 1e-5);
    }
}
