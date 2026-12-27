# The `clip.foreign` component

What a foreign file format holds that Sue does not map, kept on the
entity it was imported with, so an export to that format can put it
back. Sue Paint's `.clip` converter is its first user. This page is for
anyone who writes another converter that keeps data the same way, or who
reads a `.sue` file without Sue.

## Where it lives

`clip.foreign` is an extension component (`sue_model::Foreign`,
`crates/sue-model/src/foreign.rs`), version 1, registered by
`sue_model::register`. A build that does not know it keeps it as opaque
bytes, as every unknown component (Rule 3). It is written inside the
entity in `ARNA`, like any extension component.

## The component's bytes (version 1)

All numbers use Sue's codec (`crates/sue-core/src/codec.rs`): `varint` is
LEB128, a string or byte run is a varint length and then the bytes.

| Field | Encoding | Meaning |
| --- | --- | --- |
| `format` | string | The converter that kept it: `clip` |
| `part` | string | Which part of the file, either `layer`, `layer-copy` or `picture` |
| `fingerprint` | 32 raw bytes | A SHA-256 of the entity, in the converter's terms, as it was right after the import |
| `data` | byte run | What was kept, in the converter's own encoding (below) |

## How the fingerprint decides

On export the converter takes the fingerprint of the entity as it is now
and compares it with the stored one. The same fingerprint means nobody
changed the entity in Sue: `data` goes back into the file as it was, with
everything Sue does not understand. A different fingerprint means it was
changed: the entity is written from Sue's model and its `data` is left
out, for that entity only.

A fingerprint is a hash of content, not an arena revision. Revisions are
not saved, so only a hash can still tell after the picture was saved as
`.sue` and opened again.

The `.clip` converter's fingerprints (`crates/sue-paint/src/clip_io/print.rs`)
are SHA-256 over framed pieces (each run of bytes preceded by its length
as a little-endian 64-bit number):

- a layer (`part` = `layer`): the text `layer`, then the layer entity's
  name, class, encoded properties and pixels (width, height, pixel
  format, bytes), then its mask entity the same way, or a zero when it
  has none. Where it stands in the stack and which folder holds it are
  not part of it: moving a layer keeps its data.
- a picture (`part` = `picture`): the text `picture`, the width and the
  height.

## What the `.clip` converter keeps

`crates/sue-paint/src/clip_io/keep.rs`. Both encodings start with a
version byte, 2 (Sue still reads 1, which lacks the typed parts below).

A **layer** (`part` = `layer` or `layer-copy`) is one row of the `.clip`'s layer tree as
it was read, without what a folder holds: its `MainId`, name, the type,
folder, lock, clip, opacity, blend, visibility, offset, pixel offset and
draw color numbers as the file has them, its uuid, Sue's draft and
reference marks, its pixels and its mask (each with the ids and other
columns of its mipmap rows, the stored bitmap's id, the attribute and the
blocks still compressed), and every other column of its row by name.
Version 2 adds, after the columns, the layer's typed parts in the
encodings of `sue_io::clip::parts` (`docs/clip-sue-tables.md`): whether
it has content and, if so, the content's kind and bytes; its effects,
palette color and thumbnail, each as present-or-not and bytes; and its
rulers as bytes.

A duplicate uses `layer-copy` with the same layout. The writer assigns it
new layer, bitmap and external IDs so an animation track can still find
the original after a repaint or a reorder. The original raster keeps its
layer ID and UUID when repainted. Drawing roles are stored separately in
the timeline annotations and do not invalidate a native layer's pixels.

A **picture** (`part` = `picture`) is what belongs to no layer: the
canvas size and resolution, the canvas row's id and other columns, the
`Head` chunk, the root folder's row (as a layer, above), and everything
the reader kept as foreign: the shapes of the tables it reads, whole
tables it does not read, rows no layer reached, chunks of unknown kinds,
the extra columns of `ExternalChunk`, the columns of a `SueProject` row,
and the bytes before, between and after the chunks. Version 2 adds the
root folder's typed parts (as a layer's), and at the end the layer comps
as bytes, then the timeline and the canvas preview, each as
present-or-not and bytes.

Values from the database are a kind byte and then the value: 0 null, 1
whole number (zigzag varint), 2 real (64-bit float), 3 text, 4 bytes.

## Animation links and external changes

Keep the native timeline and its mixer chunks with the canvas. The
source layer identity follows the original raster even when its ink
changes. A duplicate gets fresh identities. The writer validates the
final assembled tree on every export, including a rename that leaves
the paths and timeline fingerprint unchanged. A supported time move
updates only the corresponding frame scalars and checksums before
recompressing. All proposed arrays must parse back to the requested
exposures before any native chunk is replaced.

If both the Sue assignments and native frame arrays are present and
disagree on an otherwise valid timing move, the picture remembers
`clip.source_timing_conflict`. A conversion cannot overwrite those
native arrays while they disagree. The writer keeps both versions,
returns a conflict in the report and restricts the editor to a copy.

For a document opened from disk the editor remembers the stamp of the
input bytes outside the picture. A successful save advances it. When a
writer has changed the destination in the meantime, keep that version
and the unsaved local edits. A review copy uses exclusive creation.

## Writing another converter

Use your own `format` name, keep the `part` names your format needs,
start your `data` with a version byte, and fingerprint only what your
converter maps, in a fixed order with every piece framed. Say what you
keep in a page like this one.
