# Plan

Goal: a native Rust port of 007: Nightfire (PS2, SLUS-20579) — rebuilt from the game's own data and logic (Ghidra
decomp of the disc's ELFs as the behaviour reference), identical behaviour with a controller, best performance, and
first-class mouse & keyboard. Model: rerac (Ratchet & Clank 1, Rust); methodology lessons in
`docs/research/native-port-methodology.md`.

End goal, accepted 2026-12-14: the full single-player campaign. The on-foot campaign comes first, then the
driving levels. Multiplayer is a separate later project. Terms: `GLOSSARY.md`. Decisions: `docs/adr/`.

## What we are porting (measured, docs/build-identity.md)

Two engines, one disc:
- **Action** (`ACTION.ELF`, Eurocom in-house engine — the predecessor of EngineX, *sourced:* wiki.nightfire.dev):
  on-foot missions, menus, multiplayer. Unstripped: 3,038 named functions. Data in `FILES.BIN` (118-entry `FileList`),
  audio banks `PS2/ENGLISH/SB_*`, music `PS2/MUSIC/MFX_*`, speech `STREAMS`, movies `MOVIES/30_FPS/*.PSS`.
- **Driving** (`DRIVING.ELF`, EA EAGL-based, stripped; `DRIVING.SYM` from another build gives hints): car, ski,
  submarine missions and the race. Data in EA formats in `DRIVING/*.VIV|MUS|SPE` (BIGF archives of SSH textures,
  CRP models, ASF audio, MPC video, ATR/TUN/DEF/REL…).
- Hand-off between the two: a "PTP" state block (*suggested:* wiki.nightfire.dev, 0x0031CF90 → 0x100000; to measure).
- The PC version is a different game (Gearbox, GoldSrc) and is irrelevant (*sourced*, docs/research/pc-version-and-emulator-patches.md).

## Status (2026-10-22)

- Formats, the asset viewer, the engine core, the on-foot gameplay, audio and the front end exist as code in the six
  crates below. All 27 on-foot archives load and run; the story levels' headless walkthroughs (`walk_*` tests) reach
  each level's exit, and real-input walkthroughs (`walkreal_*`) still have parked spots on 07000005, 07000006,
  0700000a, 07000014, 07000016, 0700001b and 0700004a (see each test's `#[ignore]` note and docs/levels/).
- The driving engine (phase 4's second half) has model code only (input mapping, AI traffic, mission scripts, HUD
  data under `nf_game::driving` / `nf_game::input::driving`); the five driving missions are not playable — the front
  end shows a notice and unlocks the next mission (`menu.rs`).
- Multiplayer: the game's on-foot match rules and bots on a single screen, plus a port-only online mode (`nf-net`:
  UDP lockstep, peer-to-peer with a lobby service for public lists and short join codes). No split screen.
- Phase 6 (polish): widescreen, high refresh with interpolation, and optional gamepad support exist; rebinding,
  rumble and accessibility do not.
- Open work: docs/GAPS.md; open questions: docs/UNKNOWNS.md.

## Targets

Desktop Chrome and Edge, with WebGPU. Safari and Firefox are best-effort. No mobile. WebGL2 only when it is
asked for.

## Hosting

Local use by the owner for now. Public hosting is a later deliberate decision. The site never serves game data.
Players bring their own disc.

## Budget

Steady 60 fps at native resolution in Chrome on the owner's MacBook Pro. The release wasm stays under about
15 MB (about 7 MB now, *measured* in docs/web-port.md). Each pull request reports the frame rate and the
release wasm size.

## Milestones

On-foot campaign first, then the driving levels. Multiplayer is a separate later project.

Ordering for that campaign, accepted 2026-12-14:

- Scripting (doors, triggers, objectives) comes before audio.
- Audio is one milestone, **Audio and video**. It includes the pre-rendered FMV cut-scenes
  (`MOVIES/30_FPS/*.PSS`, *measured* in "What we are porting").
- Saves are the milestone immediately before the full playthrough. A save mirrors the game's own save points,
  is stored in browser storage, and is never committed.
- The full playthrough is the last on-foot milestone.

The phases below are the native-port breakdown. They stay in that order.

## Phases

Each phase ends with verified steps committed with a WORKLOG entry. (Written 2026-10-08; see Status above for where
each phase stands.) Estimates are not in years: the action engine is
symbol-rich, two community projects already document most formats (facts only), and the RC2 tooling carries over.

1. **Formats** (now). Disc ✔, BIGF ✔, ELF ✔. Next: FILES.BIN `FileList` reader; the level `.bin` archive (hashcode
   types: pack/mesh/texture/sequence/skin/script/level, *suggested*); textures (CLUT → PNG, pixel-exact cross-check);
   PS2_GFX VIF meshes (exact integer units); collision; sound banks (SFX/SHF/SBF), music (SMF/SSD), streams; PSS.
   Driving: SSH (SHPS), CRP, RefPack, ASF/EA audio, MPC. Every format: golden test + independent cross-check.
2. **Asset viewer**: `nf-view` (wgpu) — levels, models, textures, animation playback; screenshot-diffable against
   PCSX2 frames.
3. **Engine core**: main loop (fixed 60 Hz logic + interpolation, §Timing), object/cel system (`control_*`), camera,
   collision, script VM (`Script_*`), streaming/loading (`DirFile*`), save data.
4. **Gameplay**: player (move/aim/weapons/gadgets), drones (`NDrone2_*` AI), HUD/menus, missions; then the driving
   engine (EA code: car physics, road network, race).
5. **Audio**: SPU ADPCM (vag.rs) banks, music system, speech streams, EA ASF for driving.
6. **Polish**: widescreen/FOV, high refresh, rebinding UI, controller rumble, accessibility.

## Crate layout

The planned split (nf-input / nf-engine / nf-driving / nf-render / nf-app) was not kept. The workspace as built:

```
crates/nf-formats   disc/archive/asset readers (no I/O policy, no game logic)
crates/nf-extract   dev CLI over the disc image (writes to work/)
crates/nf-game      the fixed-tick simulation: input mapping, player, drones, weapons, scripts,
                    missions, MP rules/bots, the driving model code (nf_game::driving)
crates/nf-view      window, wgpu renderer, menus, launcher, movies: the playable app (NightfirePort.exe)
crates/nf-audio     SPU voices mixed in software, played through cpal
crates/nf-net       the UDP lockstep session, P2P join codes, lobby client
tools/              ghidra scripts, cross-check scripts, trace tools, release scripts (never product deps)
```

## Input design (from docs/systems/input.md)

- Devices map to **game actions**, not fake pad bytes. Controller: reproduce the original pipeline exactly
  (dead zone 40, `MapAnalogStick` table read from the disc's ELF, axis snap, styles, ramps, `FRAME_RATE_MUL`).
- Mouse look: raw deltas × sensitivity → yaw/pitch radians straight into the player's view angles; no dead zone,
  no curve, no ramp, optional invert. Bindings live in a config file (`config/bindings.toml`).
- Keyboard and mouse use standard PC-shooter bindings, with pointer lock in the browser. A gamepad follows the
  PS2 layout. Rebinding comes later.
- **D-001 (deviation):** auto-aim off by default when the mouse is the active aim device; configurable. Controller
  keeps the original difficulty-based behaviour.
- **D-002 (decision, 2026-10-09):** no manual-aim mode with a mouse — the mouse aims directly (the L1 cursor box
  is a controller feature); a controller keeps the original aim mode.
- Controller play stays bit-faithful; verified against PCSX2 traces (G-003).

## Timing

The original is variable-step (one update per 1 or 2 vblanks, `FRAME_RATE_MUL` 1/2; input.md §6). The port runs
logic at a fixed 59.94/60 Hz with `FRAME_RATE_MUL` = 1 (the original's fast path); input is sampled every rendered
frame and mouse deltas accumulate into the next tick; rendering interpolates between the last two logic states.
An optional "PS2 pacing" mode can reproduce the 30 Hz fallback once U-013 is measured.

## Workflow rules

See `CLAUDE.md` (evidence tags, docs first, ledgers, tests, cross-checks, licences).

## Verification sources

- Ghidra (`work/ghidra`, exports in `work/decomp/`), ghidra-mcp for interactive queries (G-009).
- PCSX2 + PINE (port 28011) for live reads and traces; savestates stay local, never committed.
- Community facts (no-licence projects: facts only): Raikaru/nightfire-engine docs, NightfireResearch (wiki CC BY 4.0).

The browser is the primary place new systems are checked by hand. The native build has to keep compiling and
keep passing its CI tests.

Planned: opt-in replay tests (`NF_ISO=<path>`). They feed recorded input through the sim and compare positions
and states against numbers from the native port or from PCSX2.
