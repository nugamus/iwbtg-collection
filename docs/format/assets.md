# Assets

Part of [format v0](v0.md).

- **Images:** PNG only, straight alpha, at most 4096 px on a side (a sprite wraps its frames into rows with `columns`).
- **Sprites:** `sprites/<id>.png` is a horizontal strip, or a grid of rows when the sidecar sets `columns`. Its sidecar:

  ```toml
  #:schema ../../../client/docs/format/schema/v0/sprite.schema.json
  frames = 4
  frame_size = [64, 64]
  columns = 4                # optional; frames per row of the image, default all frames in one row
  origin = [32, 32]
  collision = "precise"      # precise | rect | disk | diamond | none, as in GM8 sprite settings
  bbox = [0, 0, 63, 63]      # optional; computed from alpha if absent
  alpha_tolerance = 0
  separate_masks = false     # GM "separate collision masks": one mask per frame
  mask = "boss1_mask"        # optional separate mask sprite
  ```

  `columns` wraps the frames into a grid read row by row: frame `i` is at column `i % columns`, row `i / columns`, so the image is `columns * frame_width` by `ceil(frames / columns) * frame_height` px (the last row may be partly empty). It is at least 1 and at most `frames`. A sprite whose strip would pass 4096 px sets it (converter request CR15); both image sides stay at most 4096.

  `disk` and `diamond` are rasterized inside the box at load. `none` is GM's empty mask (an inverted box or a fully transparent sprite). `frames = 0` is a sprite without images: it needs no PNG and has an empty mask.

  `mask` names another sprite whose masks this sprite uses. A chain (`a` -> `b` -> `c`) resolves to the last sprite's own masks, so the result does not depend on the sidecar order; a sprite that names itself, or a chain that returns to a sprite, is a load error. The target covers every frame of the sprite that uses it: a shared mask covers any frame count, and a per-frame target needs at least as many masks as the sprite has frames.

  Collision masks are built from PNG alpha at load, so masks never drift from the art.

  A sidecar may carry an optional `[collider]` table: the canonical collider baked from the same alpha data. It is a typed form — `none`, `rect` (the whole box) or `bits` (one hex row per pixel row, the most significant bit first, `ceil(width / 4)` digits, and padding bits clear) — so a degenerate mask is an explicit `none`, never an inverted rectangle. The table declares its own required `alpha_tolerance`, which must equal the sidecar's, and holds either the shared `shape`/`bbox`/`bits` keys or one `frames` entry per frame when `separate_masks` builds separate masks. The loader re-derives the mask from the PNG and rejects a collider that differs, so a stale or hand-edited bake cannot change geometry; a package without the table loads exactly as before. `iwbtg pkg collider bake <dir>` writes the table from the art and `--check` reports a missing or stale one; ports run it after converting.

  ```toml
  #:schema ../../../client/docs/format/schema/v0/sprite.schema.json
  frames = 2
  frame_size = [2, 1]
  origin = [0, 0]
  separate_masks = true

  [collider]
  alpha_tolerance = 0
  frames = [
    { shape = "bits", bbox = [0, 0, 0, 0], bits = ["8"] },
    { shape = "none" },
  ]
  ```

  A sidecar may also carry an optional `[render_bounds]` table: the rectangle the client draws and culls with. `shape` is required and says what the bounds describe: `frame` is the whole frame (the default when the table is absent), `collider` is the tight box around every frame's solid collider pixels (an error when the mask is empty), and `custom` takes an inclusive `bbox` that must lie inside the frame and cover every solid collider pixel. The table is presentation data; the sim never reads it.

  ```toml
  #:schema ../../../client/docs/format/schema/v0/sprite.schema.json
  frames = 1
  frame_size = [16, 16]
  origin = [8, 8]
  collision = "precise"

  [render_bounds]
  shape = "custom"
  bbox = [1, 1, 14, 14]
  ```

  A sprite with the id `cherry` (at least two 21x24 frames) is also the client's pause menu selector, the delicious fruit (docs/decisions/0006-product.md, Pause); without one the client draws its own.
- **Backgrounds and tilesets:** `backgrounds/<id>.png`, with a sidecar for tile size and separation when used as a tileset (see Rooms).
- **Audio:** Ogg Vorbis. Sound effects in `sounds/`, music in `music/`. Loop points in `music/<id>.toml`; the game select music preview is `[preview]` in `game.toml` ([Music preview](game-metadata.md#music-preview)). FMOD and SuperSound calls in originals become plain sound and music ids. Audio never affects the sim.
- **Fonts:** bitmap PNG plus sidecar.
- **Package size:** at most 512 MB. At most 50,000 instances per room, a server-safety limit, not a design cap; changing it follows the [versioning](versioning.md) contract (#783).
- Every file that is not the creator's own work or ours is listed in `[[third_party]]`.

## Tags

`<games dir>/assets-index.toml` holds one entry per distinct asset content, keyed by the content hash, so every copy of the same bytes shares its `tags`. `iwbtg assets index <games dir>` writes the file and keeps the tags already there; an empty list is valid. The vocabulary is `crates/tools/asset-tags.txt` in the client repo: one tag per line, grouped by comments. A tag outside it prints a warning and is kept. Porters tag the entries for their game ([porting](../porting.md)).
