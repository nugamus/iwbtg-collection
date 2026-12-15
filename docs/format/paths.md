# Paths: `paths/<id>.toml`

Part of [format v0](v0.md).

```toml
#:schema ../../../client/docs/format/schema/v0/path.schema.json
points = [[0, 0], [32, 0, 50], [32, 32]]   # [x, y] or [x, y, speed factor]; the factor defaults to 100
closed = false                             # the last point connects to the first
smooth = false                             # curved path through the points' midpoints
precision = 4                              # smoothing precision: each curve piece is halved this often
```

At least two points. The path id is the file stem; params name a path by index (the loader orders paths by file path).

**Following** (`crates/sim/src/path.rs`, #1802). The follower moves along straight lines between the points, or for a `smooth` path between the cut points of its curve: each point gives a quadratic piece from the middle of the segment before it to the middle of the segment after it, with the point as its control, and each piece is cut in half `precision` times (its two ends are not cut points). A closed smooth path makes a piece for every point; an open one keeps its first and last points and makes pieces for the points between. Each tick the position moves by `path_speed * factor / 100` pixels, where `factor` is the speed factor interpolated at the current position. Matched to a trace of the original runner within 1e-12 px; the last few ULPs are OPEN.
