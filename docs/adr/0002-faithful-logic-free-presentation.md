# ADR 0002: Faithful logic, free presentation

Date: 2026-12-14

## Context

The port rebuilds the PS2 game's behaviour. The picture is drawn in a desktop browser. The original steps once per one or two vblanks (`FRAME_RATE_MUL` 1 or 2; docs/PLAN.md, Timing; docs/UNKNOWNS.md U-013). The port already runs that fast path as a fixed 60 Hz tick.

## Decision

Game logic matches the PS2 game: a 60 Hz tick, the original constants, and the original AI and script behaviour. Rendering may use the browser's resolution and widescreen. A visual enhancement is added only when the owner asks for it.

## Consequences

- The simulation tick stays at 60 Hz. The display rate does not change it.
- Resolution and widescreen are presentation. They do not change the tick.
- Extra visual effects wait for an explicit ask.
