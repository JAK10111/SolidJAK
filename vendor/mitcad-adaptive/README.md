# mitcad-adaptive (MIT)

The adaptive roughing planner of MitCad 0.97.0 (github.com/mitcad/Mitcad, commit f6dbc104, `core/cam`),
Copyright (c) 2026 MitCad contributors, MIT, see `LICENSE`. `solidjak-cam` uses it for „Adaptives
3D-Schruppen“ and „Adaptives 2D-Schruppen“ (`crates/cam/src/ops/adaptive3d.rs`).

Changed for Solid JAK 29:

- Only the modules the planner needs: `geom`, `stock`, `stop`, `tool`, `toolpath`, `ops` (adaptive,
  contour, entry, path, pocket, roughing, surface, zlevel). No tests, G-code, posts, machines, other
  operations, and nothing from MitCad's `third_party`.
- Taken out of what is left: the router's own moves and `adaptive_face` (facing by the planner).
- `src/lib.rs` is new: `TriMesh`, `CamError`, `PlacedNote` in small, and `inset` (a region made
  narrower, islands kept).
- `ops/adaptive.rs`, `ops/roughing.rs`: `predrill`, holes drilled before, where the cutter may go
  straight down; `at_once`, how deep one level goes at once.

What Solid JAK checks itself stays outside: rapids, holder, vise and the model are checked again on
the finished path, as with every other operation.
