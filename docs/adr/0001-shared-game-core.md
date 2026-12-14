# ADR 0001: One shared game core

Date: 2026-12-14

## Context

Gameplay sits in the shared crates (`nf-game` and the crates beside it). Two shells run that code: `nf-view` on the desktop, and `nf-web` in the browser.

## Decision

All gameplay lives in the shared crates. `nf-web` is a thin platform layer: input, rendering, storage, and the frame loop. It holds no game logic.

## Consequences

- A rule, an AI behaviour, or a script is changed in the shared crates, and both shells pick it up.
- `nf-web` reads devices, draws, stores, and runs the frame loop. Game rules stay out of that crate.
