//! Bond and the collision world for one loaded archive, plus the browser walk.
//!
//! The browser session builds [`OnFoot`] next to the static scene. [`Play`] then
//! steps Bond at a fixed 60 Hz (`ticks_for_frame`) and draws the camera between
//! the previous tick's eye pose and the current one, using the accumulator's
//! fractional remainder. N toggles the free-fly camera; on-foot is the default.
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

/// Blend two eye poses. Position and pitch are linear. Yaw takes the short arc
/// so a turn across ±π does not spin the long way (`lerp_yaw`, G-043).
pub fn lerp_eye(a: EyePose, b: EyePose, t: f32) -> EyePose {
    EyePose {
        pos: [
            a.pos[0] + (b.pos[0] - a.pos[0]) * t,
            a.pos[1] + (b.pos[1] - a.pos[1]) * t,
            a.pos[2] + (b.pos[2] - a.pos[2]) * t,
        ],
        yaw: crate::lerp_yaw(a.yaw, b.yaw, t),
        pitch: a.pitch + (b.pitch - a.pitch) * t,
    }
}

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
    prev_eye: EyePose,
    curr_eye: EyePose,
}

const ORIGIN_EYE: EyePose = EyePose {
    pos: [0.0; 3],
    yaw: 0.0,
    pitch: 0.0,
};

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
            prev_eye: ORIGIN_EYE,
            curr_eye: ORIGIN_EYE,
        };
        play.snap_cam_from_eye();
        play
    }

    /// Place the camera when there is no spawn (the scene's start camera).
    pub fn seed_camera(&mut self, pos: [f32; 3], yaw: f32, pitch: f32) {
        if self.foot.eye_pose().is_none() {
            let pose = EyePose { pos, yaw, pitch };
            self.prev_eye = pose;
            self.curr_eye = pose;
            self.apply_pose(pose);
        }
    }

    /// Accumulator remainder in `[0, 1)`. The rendered on-foot camera sits this
    /// far from the previous tick's eye toward the current tick's eye.
    pub fn alpha(&self) -> f32 {
        (self.anim_time - self.anim_time.floor()) as f32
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
            fly_drive(&mut self.cam_pos, self.cam_yaw, self.cam_pitch, keys, dt);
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
            self.capture_tick_eye();
        }
        self.ran_ticks = self.ran_ticks.saturating_add(n);
        self.apply_interpolated_cam();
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
            self.snap_cam_from_eye();
        } else {
            self.noclip = true;
        }
    }

    /// Previous tick pose becomes the current one, then the current pose is
    /// Bond's eye after this tick.
    fn capture_tick_eye(&mut self) {
        if let Some(eye) = self.foot.eye_pose() {
            self.prev_eye = self.curr_eye;
            self.curr_eye = eye;
        }
    }

    /// Draw between the last two tick poses. Free-fly does not use this: that
    /// camera already moves every rendered frame.
    fn apply_interpolated_cam(&mut self) {
        if self.foot.eye_pose().is_none() {
            return;
        }
        self.apply_pose(lerp_eye(self.prev_eye, self.curr_eye, self.alpha()));
    }

    /// Spawn and free-fly return: previous and current are the same pose, so
    /// the first drawn frame does not smear from a stale eye.
    fn snap_cam_from_eye(&mut self) {
        if let Some(eye) = self.foot.eye_pose() {
            self.prev_eye = eye;
            self.curr_eye = eye;
            self.apply_pose(eye);
        }
    }

    fn apply_pose(&mut self, pose: EyePose) {
        self.cam_pos = pose.pos;
        self.cam_yaw = pose.yaw;
        self.cam_pitch = pose.pitch;
    }

    /// Debug bind-pose body: hidden on foot so it never clips the eye camera,
    /// visible in free-fly. A missing spawn stays hidden.
    pub fn debug_body_visible(&self) -> bool {
        self.noclip && !matches!(self.foot.source, SpawnSource::Missing)
    }

    /// Root position and yaw the debug body uses: `Bond::pos` (`obj+0x30`) and
    /// `Bond::yaw`. Free-fly leaves Bond where he stood.
    pub fn debug_body_pose(&self) -> ([f32; 3], f32) {
        (self.foot.bond.pos, self.foot.bond.yaw)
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

/// Compact live panel text: mode, camera pose, on-foot state, and the ground
/// straight under the view camera.
pub fn live_line(
    noclip: bool,
    cam: [f32; 3],
    yaw: f32,
    pitch: f32,
    grounded: bool,
    crouched: bool,
    ground: Option<f32>,
) -> String {
    let mode = if noclip { "free-fly" } else { "on foot" };
    let ground = match ground {
        Some(y) => format!("ground under camera {y:.3}"),
        None => "ground under camera none".to_string(),
    };
    let pose = format!(
        "{mode}  {:.2} {:.2} {:.2}  yaw {yaw:.3}  pitch {pitch:.3}",
        cam[0], cam[1], cam[2]
    );
    if noclip {
        format!("{pose}\n{ground}")
    } else {
        let air = if grounded { "grounded" } else { "airborne" };
        let stance = if crouched { "crouched" } else { "standing" };
        format!("{pose}\n{air}  {stance}\n{ground}")
    }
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
        let hit = live_line(false, [1.0, 2.0, 3.0], 0.5, -0.25, true, false, Some(0.5));
        let miss = live_line(false, [1.0, 2.0, 3.0], 0.5, -0.25, true, false, None);
        assert!(hit.contains("on foot  1.00 2.00 3.00"));
        assert!(hit.contains("yaw 0.500"));
        assert!(hit.contains("pitch -0.250"));
        assert!(hit.contains("grounded  standing"));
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
        // 60 Hz frames leave alpha at 0, so the camera is the previous tick
        // (one tick behind, the native interpolator's remainder scheme).
        assert!(play.alpha() < 1e-4, "alpha {}", play.alpha());
        assert!((play.cam_pos[2] - play.prev_eye.pos[2]).abs() < 1e-4);
        assert!((play.cam_pos[2] - play.foot.bond.head()[2]).abs() < 0.2);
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
        assert!(
            crouch.foot.bond.crouched,
            "toggle crouch stays down while held"
        );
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
        assert!((walk.cam_pos[1] - walk.prev_eye.pos[1]).abs() < 1e-3);
        assert!((walk.cam_pos[1] - walk.foot.bond.head()[1]).abs() < 0.05);
        assert_ne!(play.noclip, true);
    }

    #[test]
    fn mouse_look_turns_bond_on_the_next_tick() {
        let mut play = play_at_origin();
        settle(&mut play);
        let yaw0 = play.foot.bond.yaw;
        play.frame(1.0 / 60.0, 0, 1.0 / crate::MOUSE_SENSITIVITY, 0.0);
        assert!(
            (play.foot.bond.yaw - (yaw0 - 1.0)).abs() < 1e-4,
            "{}",
            play.foot.bond.yaw
        );
        // Sister: a zero mouse does not turn. At alpha 0 the camera is the
        // previous tick, so it still shows the yaw from before this look.
        let mut still = play_at_origin();
        settle(&mut still);
        still.frame(1.0 / 60.0, 0, 0.0, 0.0);
        assert!((still.foot.bond.yaw - yaw0).abs() < 1e-5);
        assert_ne!(play.foot.bond.yaw, still.foot.bond.yaw);
        assert!(play.alpha() < 1e-4, "alpha {}", play.alpha());
        assert!((play.cam_yaw - play.prev_eye.yaw).abs() < 1e-5);
        assert!((play.cam_yaw - yaw0).abs() < 1e-4, "{}", play.cam_yaw);
        assert!((play.curr_eye.yaw - play.foot.bond.yaw).abs() < 1e-5);
        play.frame(1.0 / 120.0, 0, 0.0, 0.0);
        assert!((play.alpha() - 0.5).abs() < 1e-3, "alpha {}", play.alpha());
        let mid_yaw = crate::lerp_yaw(play.prev_eye.yaw, play.curr_eye.yaw, play.alpha());
        assert!((play.cam_yaw - mid_yaw).abs() < 1e-5);
        assert!((play.cam_yaw - play.foot.bond.yaw).abs() > 0.1);
    }

    fn pose(pos: [f32; 3], yaw: f32, pitch: f32) -> EyePose {
        EyePose { pos, yaw, pitch }
    }

    fn near_pose(a: EyePose, b: EyePose, tol: f32) -> bool {
        (a.pos[0] - b.pos[0]).abs() < tol
            && (a.pos[1] - b.pos[1]).abs() < tol
            && (a.pos[2] - b.pos[2]).abs() < tol
            && (a.yaw - b.yaw).abs() < tol
            && (a.pitch - b.pitch).abs() < tol
    }

    fn cam_pose(play: &Play) -> EyePose {
        EyePose {
            pos: play.cam_pos,
            yaw: play.cam_yaw,
            pitch: play.cam_pitch,
        }
    }

    #[test]
    fn lerp_eye_hits_the_ends_and_the_middle() {
        let a = pose([0.0, 1.0, 2.0], 0.2, -0.4);
        let b = pose([4.0, 5.0, 8.0], 0.6, 0.4);
        let at0 = lerp_eye(a, b, 0.0);
        let mid = lerp_eye(a, b, 0.5);
        let near1 = lerp_eye(a, b, 0.999);
        assert!(near_pose(at0, a, 1e-6), "{at0:?}");
        assert!((mid.pos[0] - 2.0).abs() < 1e-6);
        assert!((mid.pos[1] - 3.0).abs() < 1e-6);
        assert!((mid.pos[2] - 5.0).abs() < 1e-6);
        assert!((mid.yaw - 0.4).abs() < 1e-6);
        assert!((mid.pitch - 0.0).abs() < 1e-6);
        assert!((near1.pos[0] - 3.996).abs() < 1e-5);
        assert!((near1.yaw - 0.5996).abs() < 1e-5);
        assert!((near1.pitch - 0.3992).abs() < 1e-5);
        // Sister: the midpoint is neither end, and a linear yaw is not the wrap case below.
        assert!(!near_pose(mid, a, 1e-3));
        assert!(!near_pose(mid, b, 1e-3));
        assert!(!near_pose(near1, a, 1e-3));
        assert!((near1.pos[0] - b.pos[0]).abs() > 1e-4);
    }

    #[test]
    fn lerp_eye_yaw_takes_the_short_arc_across_pi() {
        let a = pose([0.0; 3], 3.0, 0.0);
        let b = pose([0.0; 3], -3.0, 0.0);
        let mid = lerp_eye(a, b, 0.5);
        let short = crate::lerp_yaw(3.0, -3.0, 0.5);
        let long: f32 = 3.0 + (-3.0 - 3.0) * 0.5;
        assert!((mid.yaw - short).abs() < 1e-6, "{}", mid.yaw);
        assert!((mid.yaw - std::f32::consts::PI).abs() < 0.05, "{}", mid.yaw);
        // Sister: a plain lerp of the raw angles walks through 0, the long way.
        assert!((long - 0.0).abs() < 1e-6);
        assert!(
            (mid.yaw - long).abs() > 1.0,
            "short {} long {long}",
            mid.yaw
        );
        let other = lerp_eye(b, a, 0.5);
        assert!(
            (other.yaw + std::f32::consts::PI).abs() < 0.05,
            "{}",
            other.yaw
        );
        assert!((other.yaw - 0.0).abs() > 1.0);
    }

    #[test]
    fn spawn_snaps_previous_and_current_to_the_eye() {
        let play = play_at_origin();
        let eye = play.foot.eye_pose().expect("spawned");
        assert!(near_pose(play.prev_eye, eye, 1e-6));
        assert!(near_pose(play.curr_eye, eye, 1e-6));
        assert!(near_pose(cam_pose(&play), eye, 1e-6));
        assert_eq!(play.alpha(), 0.0);
        // Sister: a camera left at the origin would not match this spawn eye.
        assert!((play.cam_pos[1] - 0.0).abs() > 0.5, "{:?}", play.cam_pos);
        assert_ne!(play.prev_eye.pos, [0.0; 3]);
    }

    #[test]
    fn a_half_frame_draws_halfway_and_near_one_draws_near_the_current_tick() {
        let mut play = play_at_origin();
        settle(&mut play);
        step_n(&mut play, 20, KEY_W);
        play.frame(1.0 / 60.0, KEY_W, 0.0, 0.0);
        assert!(play.alpha() < 1e-4, "alpha {}", play.alpha());
        let prev = play.prev_eye;
        let curr = play.curr_eye;
        assert!(
            (curr.pos[2] - prev.pos[2]).abs() > 0.01,
            "walk should separate the ticks: {prev:?} {curr:?}"
        );
        assert!(near_pose(cam_pose(&play), prev, 1e-3));

        let ticks_before = play.ticks();
        play.frame(1.0 / 120.0, KEY_W, 0.0, 0.0);
        assert_eq!(
            play.ticks(),
            ticks_before,
            "half a tick is not a whole tick"
        );
        assert!((play.alpha() - 0.5).abs() < 1e-3, "alpha {}", play.alpha());
        let mid = lerp_eye(play.prev_eye, play.curr_eye, play.alpha());
        assert!(
            near_pose(cam_pose(&play), mid, 1e-4),
            "{:?} vs {mid:?}",
            cam_pose(&play)
        );
        // Sister: halfway is not the current tick, and not the previous one.
        assert!(!near_pose(cam_pose(&play), play.curr_eye, 1e-3));
        assert!(!near_pose(cam_pose(&play), play.prev_eye, 1e-3));

        play.frame(0.49 / 60.0, KEY_W, 0.0, 0.0);
        assert!(
            play.alpha() > 0.98 && play.alpha() < 1.0,
            "alpha {}",
            play.alpha()
        );
        let almost = lerp_eye(play.prev_eye, play.curr_eye, play.alpha());
        assert!(near_pose(cam_pose(&play), almost, 1e-4));
        assert!(near_pose(cam_pose(&play), play.curr_eye, 0.01));
        // Sister: near-1 is still short of the current tick, and far from alpha 0.
        assert!(!near_pose(cam_pose(&play), play.curr_eye, 1e-5));
        assert!((play.alpha() - 0.0).abs() > 0.5);
        assert_eq!(play.prev_eye, prev);
        assert_eq!(play.curr_eye, curr);
    }

    #[test]
    fn returning_from_free_fly_snaps_the_eye_bracket() {
        let mut play = play_at_origin();
        settle(&mut play);
        step_n(&mut play, 10, KEY_W);
        let bond_z = play.foot.bond.pos[2];
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(play.noclip);
        play.frame(1.0, KEY_W, 0.0, 0.0);
        let flown = play.cam_pos;
        play.frame(1.0 / 60.0, 0, 0.0, 0.0);
        play.frame(0.0, KEY_N, 0.0, 0.0);
        assert!(!play.noclip);
        let eye = play.foot.eye_pose().expect("spawned");
        assert!(
            near_pose(play.prev_eye, eye, 1e-5),
            "{:?} vs {eye:?}",
            play.prev_eye
        );
        assert!(near_pose(play.curr_eye, eye, 1e-5));
        assert!(near_pose(cam_pose(&play), eye, 1e-5));
        // Sister: the fly camera left Bond behind, and a stale on-foot bracket
        // would still hold the pre-fly pose.
        assert!(
            (flown[2] - bond_z).abs() > 1.0,
            "flown {flown:?} bond_z {bond_z}"
        );
        assert!(
            (eye.pos[2] - bond_z).abs() > 1.0,
            "stood {eye:?} bond_z {bond_z}"
        );
        play.frame(1.0 / 120.0, 0, 0.0, 0.0);
        assert!(near_pose(cam_pose(&play), play.curr_eye, 0.05));
        assert_eq!(play.prev_eye.pos[2], eye.pos[2]);
    }

    #[test]
    fn the_live_readout_names_mode_pose_and_stance() {
        let foot = live_line(
            false,
            [104.95, 25.82, 108.83],
            -2.147,
            0.0,
            true,
            false,
            Some(24.963),
        );
        assert!(foot.contains("on foot  104.95 25.82 108.83"), "{foot}");
        assert!(foot.contains("yaw -2.147"), "{foot}");
        assert!(foot.contains("pitch 0.000"), "{foot}");
        assert!(foot.contains("grounded  standing"), "{foot}");
        assert!(foot.contains("ground under camera 24.963"), "{foot}");

        let jump = live_line(
            false,
            [104.95, 26.40, 108.83],
            -2.147,
            0.1,
            false,
            false,
            Some(24.963),
        );
        assert!(jump.contains("airborne  standing"), "{jump}");
        let crouch = live_line(
            false,
            [104.95, 25.37, 108.83],
            -2.147,
            0.0,
            true,
            true,
            Some(24.963),
        );
        assert!(crouch.contains("grounded  crouched"), "{crouch}");

        let fly = live_line(true, [110.00, 30.00, 100.00], 0.25, -0.1, true, false, None);
        assert!(fly.contains("free-fly  110.00 30.00 100.00"), "{fly}");
        assert!(fly.contains("yaw 0.250"), "{fly}");
        assert!(fly.contains("pitch -0.100"), "{fly}");
        assert!(fly.contains("ground under camera none"), "{fly}");
        assert!(!fly.contains("grounded"), "{fly}");
        assert!(!fly.contains("crouched"), "{fly}");

        // Sister: on foot is not free-fly, grounded is not airborne, and a hit is not a miss.
        assert_ne!(foot, fly);
        assert_ne!(foot, jump);
        assert_ne!(foot, crouch);
        assert!(!foot.contains("free-fly"));
        assert!(!foot.contains("airborne"));
        assert!(!jump.contains("grounded  standing"));
        assert!(!crouch.contains("standing"));
    }

    #[test]
    fn debug_body_is_hidden_on_foot_and_visible_in_free_fly() {
        let mut play = play_at_origin();
        settle(&mut play);
        assert!(!play.noclip);
        assert!(!play.debug_body_visible());
        let (pos0, yaw0) = play.debug_body_pose();
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(play.noclip);
        assert!(play.debug_body_visible());
        let (pos1, yaw1) = play.debug_body_pose();
        assert_eq!(pos1, pos0);
        assert_eq!(yaw1, yaw0);
        play.frame(1.0, KEY_W, 0.0, 0.0);
        let (pos_fly, _) = play.debug_body_pose();
        assert_eq!(pos_fly, pos0, "free-fly leaves Bond where he stood");
        play.frame(1.0 / 60.0, 0, 0.0, 0.0);
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(!play.noclip);
        assert!(!play.debug_body_visible());
        // Sister: walking on foot moves the body pose; free-fly does not.
        let mut walk = play_at_origin();
        settle(&mut walk);
        step_n(&mut walk, 30, KEY_W);
        let (walked, _) = walk.debug_body_pose();
        assert!(walked[2] > pos0[2] + 1.0, "{walked:?}");
        assert!(!walk.debug_body_visible());
    }

    #[test]
    fn debug_body_pose_follows_bond_after_a_walk_then_n() {
        let mut play = play_at_origin();
        settle(&mut play);
        let (start, _) = play.debug_body_pose();
        step_n(&mut play, 30, KEY_W);
        let (walked, yaw) = play.debug_body_pose();
        assert!(walked[2] > start[2] + 1.0, "{walked:?}");
        play.frame(1.0 / 60.0, KEY_N, 0.0, 0.0);
        assert!(play.debug_body_visible());
        let (shown, shown_yaw) = play.debug_body_pose();
        assert_eq!(shown, walked);
        assert_eq!(shown_yaw, yaw);
        // Sister: the shown pose is not the spawn pose.
        assert_ne!(shown, start);
    }
}
