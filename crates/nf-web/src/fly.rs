//! Free-fly camera for the browser level view.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//!
//! The turn and the walk match the native viewer's noclip camera
//! (`nf-view`: mouse sensitivity 0.0025, 8 units/s, 40 with Shift, pitch
//! clamped to ±1.55 rad). `07000005` is the level the page loads unless the
//! query picks another on-foot archive: it is the port's test level, the
//! castle approach in The Exchange.

/// `07000005`, The Exchange part 1. See `web/levels.js`.
pub const DEFAULT_LEVEL: &str = "07000005";

/// Shown when the page's backend is WebGL2. The level shader reads storage
/// buffers; WebGL2 has none, and emulating them is not worth a second renderer.
pub const WEBGPU_REQUIRED: &str = "This level view needs WebGPU. The renderer stores its frame data in storage buffers, which WebGL2 does not provide. Use Chrome and leave ?backend=webgl off.";

pub const MOUSE_SENSITIVITY: f32 = 0.0025;
pub const FLY_SPEED: f32 = 8.0;
pub const FLY_FAST: f32 = 40.0;

pub const KEY_W: u32 = 1;
pub const KEY_A: u32 = 2;
pub const KEY_S: u32 = 4;
pub const KEY_D: u32 = 8;
pub const KEY_UP: u32 = 16;
pub const KEY_DOWN: u32 = 32;
pub const KEY_FAST: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyCam {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl FlyCam {
    /// Looking direction. Yaw 0, pitch 0 faces +Z, matching `Camera::dir`.
    pub fn dir(self) -> [f32; 3] {
        [
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        ]
    }

    /// Screen-right from the yaw alone, matching `Camera::right`.
    pub fn right(self) -> [f32; 3] {
        [-self.yaw.cos(), 0.0, self.yaw.sin()]
    }

    pub fn look(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * MOUSE_SENSITIVITY;
        self.pitch = (self.pitch - dy * MOUSE_SENSITIVITY).clamp(-1.55, 1.55);
    }

    pub fn drive(&mut self, keys: u32, dt: f32) {
        let speed = if keys & KEY_FAST != 0 {
            FLY_FAST
        } else {
            FLY_SPEED
        } * dt;
        if speed == 0.0 {
            return;
        }
        let fwd = self.dir();
        let right = self.right();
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
        if keys & KEY_UP != 0 {
            mv[1] += 1.0;
        }
        if keys & KEY_DOWN != 0 {
            mv[1] -= 1.0;
        }
        self.pos[0] += mv[0] * speed;
        self.pos[1] += mv[1] * speed;
        self.pos[2] += mv[2] * speed;
    }
}

/// Mouse, then walk, so a turn in the same step moves along the new facing.
pub fn step(cam: &mut FlyCam, keys: u32, dx: f32, dy: f32, dt: f32) {
    cam.look(dx, dy);
    cam.drive(keys, dt);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin() -> FlyCam {
        FlyCam {
            pos: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    #[test]
    fn wasd_moves_along_the_facing_and_shift_is_faster() {
        let mut cam = origin();
        step(&mut cam, KEY_W, 0.0, 0.0, 1.0);
        assert!((cam.pos[2] - FLY_SPEED).abs() < 1e-4, "{:?}", cam.pos);
        assert_eq!(cam.pos[0], 0.0);
        let mut back = origin();
        step(&mut back, KEY_S, 0.0, 0.0, 1.0);
        assert!((back.pos[2] + FLY_SPEED).abs() < 1e-4, "{:?}", back.pos);
        // Sister: forward and back are not the same displacement.
        assert_ne!(cam.pos, back.pos);
        let mut fast = origin();
        step(&mut fast, KEY_W | KEY_FAST, 0.0, 0.0, 1.0);
        assert!((fast.pos[2] - FLY_FAST).abs() < 1e-4);
        assert_ne!(fast.pos[2], cam.pos[2]);
        let mut left = origin();
        step(&mut left, KEY_A, 0.0, 0.0, 1.0);
        // right() at yaw 0 is (-1, 0, 0), so A is +X.
        assert!((left.pos[0] - FLY_SPEED).abs() < 1e-4, "{:?}", left.pos);
    }

    #[test]
    fn mouse_yaws_and_pitch_stays_short_of_straight_up() {
        let mut cam = origin();
        step(&mut cam, 0, 1.0 / MOUSE_SENSITIVITY, 0.0, 0.0);
        assert!((cam.yaw + 1.0).abs() < 1e-4, "{}", cam.yaw);
        step(&mut cam, 0, 0.0, 10_000.0, 0.0);
        assert!((cam.pitch + 1.55).abs() < 1e-4, "{}", cam.pitch);
        // Sister: a zero mouse does not turn, and pitch did not run past the clamp.
        let still = origin();
        assert_ne!(cam.yaw, still.yaw);
        assert!(cam.pitch >= -1.55);
    }

    #[test]
    fn the_default_level_is_the_castle_approach() {
        assert_eq!(DEFAULT_LEVEL, "07000005");
        assert!(WEBGPU_REQUIRED.contains("WebGPU"));
        assert!(WEBGPU_REQUIRED.contains("storage"));
        // Sister: this is not a driving archive and not the WebGL clear.
        assert_ne!(DEFAULT_LEVEL, "09000023");
        assert!(!WEBGPU_REQUIRED.contains("WebGL2 is enough"));
    }
}
