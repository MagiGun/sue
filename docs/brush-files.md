# Brush files: the library, shared brushes and `.sut`

Sue's brushes are files a person can make, share, install and remove.
This page says what those files hold. The brush itself is a
`BrushPreset`, the component `sue.brush` (`HUMANZ.md`, the brush model);
what its paint behaviours store on it is in `docs/brush-behaviours.md`.

## The brush library

The library is an ordinary `.sue` project (`crates/sue-io/src/brushes/library.rs`).
Its arena holds:

| Entity | Class | What it carries |
| --- | --- | --- |
| The library | `sue.folder` | the property `sue.brush.library` (true); named `Brushes` |
| A set | `sue.folder`, a child of the library | its name; the property `sue.brush.tool` when it is made for one tool (`pen`, `pencil`, `brush`, `airbrush`, `decoration`, `eraser`) |
| A brush | `sue.brush`, a child of its set | the `BrushPreset`; its entity name is the preset's name |
| A picture | `sue.brush.picture`, a child of the library | the encoded file (`sue.encoded`, format `png`); its name is the lowercase hex SHA-256 of the file |

A brush refers to each picture it uses (its tip, its paper, its second
tip) with a `sue.ref` relation, and a preset names the same picture by
that SHA-256. Children keep their order, so a set lists its brushes as
the Sub Tool palette shows them.

Sue's own brushes keep the same entity ids in every library: each id is
made from the SHA-256 of `sue.brush.library:` and the preset's id
(`sue.pen.g_pen`), the sets' from `set:<tool>/<group>`. A brush a
person makes, copies or installs gets a new id.

Every change to the library is one undo step: adding, editing, renaming,
copying, moving and deleting a brush, adding and deleting a set, and
installing a shared file.

## A shared brush file

A brush or a set a person shares is a `.sue` file laid out as the
library is, holding only that set (or that one brush in its set) and the
pictures it uses. Installing it adds its sets at the end of the library
with new ids; a picture the library already holds (the same SHA-256) is
used, not copied.

## Built-in brushes

Sue's built-in brushes are written by hand in
`crates/sue-brush/src/presets.rs`. Each has an id that never changes,
`sue.<tool>.<name>`, and the group its tool lists it under:

| Tool | Groups |
| --- | --- |
| `pen` | Pen, Marker |
| `pencil` (the Sketch tool) | Pencil, Pastel |
| `brush` | Watercolor, Thick paint, Ink |
| `airbrush` | Airbrush |
| `decoration` | Effect, Flower, Hatching, Nature, Clothing, Lines, Building, Texture |
| `eraser` | Eraser |

`presets.rs` stores one field of its own on a preset:

| Field | Kind | Values | Meaning |
| --- | --- | --- | --- |
| `erase.vector` | choice | `touched`, `intersection`, `whole` | How an eraser takes vector lines away: only where it touches, up to the lines it crosses, or every line it touches. Absent: `touched` |

## A sub tool as a brush (Sue Paint)

Sue Paint writes a sub tool as a brush preset with every setting Tool
Property and Sub Tool Detail show, so a sub tool saved with "Save all
settings as default" or registered as a brush shape comes back the
same. Its tip pictures are named (`Named`) by the brush tip they are in
Sue Paint, and the preset carries these fields of its own beside the
paint behaviours (`docs/brush-behaviours.md`); a build that does not know
them keeps them as they are.

| Field | Kind | Meaning |
| --- | --- | --- |
| `sue_paint.tip` | text | The sub tool's tip as its 0.0.75 text (`size=8;opacity=1;...`) |
| `sue_paint.tips` | text | The names of the tip's pictures, one a line, when it lays several |
| `sue_paint.mode` | byte | The sub tool's mode within its tool |
| `sue_paint.gap` | choice | The gap preset: `fixed`, `narrow`, `normal` or `wide` |
| `sue_paint.thickness_vertical` | flag | The tip's thickness runs up and down |
| `sue_paint.snapping` | flag | Its strokes snap to rulers and the grid (Enable snapping; on when absent) |
| `sue_paint.correction_by_speed` | flag | Post correction grows with the pen's speed |
| `sue_paint.correction_by_scale` | flag | Post correction is measured on the screen |
| `sue_paint.correction_bezier` | flag | Post correction lays Bezier curves |
| `sue_paint.anti_overflow` | text | Anti-overflow as `tolerance scaling` (`0.5 0`), empty when off |

The brush's own blending mode, its amount of paint, color stretch and
blur intensity, thickness and brush density are the preset's own
(`blend`, `mix.load`, `mix.pull`, `mix.blur`, the `aspect` and `density`
parameters).

Sue Paint keeps these brushes in `sub-tool-brushes.sue` in its data
folder: a library with a set `Defaults` (one brush for each sub tool
saved as its default, named `<tool id>/<sub tool name>`) and a set
`Brush shapes` (the shapes a person registered). It is an ordinary brush
file: it can be shared, and installed in any library.

## Colored tips and recorded strokes

A picture with a color tip can use its original RGB values or paint in
the drawing color. On a transparent image the coverage follows alpha.
On a fully opaque image the mask follows darkness. When Keep tip colors
is on, a chromatic opaque image uses the source alpha instead, preserving
white paper and leaving padding outside a rectangular image empty.
Grayscale tips, paper, masks and erasers use coverage alone.

A recorded vector stroke stores its resources alongside the geometry.
For a mask, the content identifier covers width, height and coverage.
For a color tip it additionally covers the straight RGB8 bytes. The
renderer filters color weighted by alpha and uses the same coordinates
and mip levels for both. Resources which have only a mask replay in
the drawing color. The app cannot infer colors from a mask.

Thickness by adds a linear binding on `aspect` for tilt, pressure or
speed. A simple binding is editable by its two endpoint values. A
nonlinear curve, multiple bindings or an unknown input is kept as a
custom binding. Saving a brush and recording a line use the same
preset representation.

## Clip Studio Paint sub tools (`.sut`)

A `.sut` is an SQLite database (`crates/sue-io/src/brushes/sut.rs`). What
follows was learnt from files made on this machine: Clip Studio Paint's
own tool database and sub tools it exported. Nothing of Clip Studio's is
kept in Sue: tests build their `.sut` files in code.

The Clip Studio Paint manual describes the [order of tip images](https://help.clip-studio.com/en-us/manual_en/810_subtools/S.htm),
[texture settings](https://help.clip-studio.com/en-us/manual_en/810_subtools/T.htm)
and [secondary brush controls](https://help.clip-studio.com/en-us/manual_en/810_subtools/Number.htm).
These are references for the controls an artist sees. Sue's mappings of
database values come from the file observations below.

| Table | What it holds |
| --- | --- |
| `Manager` | one row: the file's version, the root node |
| `Node` | a row per sub tool: `NodeName`, `NodeVariantID` (its settings now), `NodeInitVariantID` (as first installed) |
| `Variant` | a row of settings per variant, one column per setting |
| `MaterialFile` | a row per material: `OriginalPath`, and `FileData`, a tar archive with `thumbnail/thumbnail.png` and the material's own picture |
| `SueBrush` | written by Sue only: `VariantID` and `Preset`, the whole `BrushPreset` |

What each `Variant` column becomes:

| Columns | Sue |
| --- | --- |
| `BrushSize`, `BrushSizeUnit` | `size` in pixels: unit 0 pixels, 1 centimeters, 2 millimeters, 3 inches, 4 points, 5 Q, at 350 dpi |
| `Opacity`, `BrushHardness`, `BrushFlow`, `BrushThickness` (0 to 100) | `opacity`, `hardness`, `flow`, `aspect` |
| `BrushInterval`, `BrushAutoIntervalType` | `spacing` as a share of the size; type 0 is a fixed spacing (`ratio`), the others the engine's own (`auto`) |
| `BrushRotation`, `BrushRotationEffector`, `BrushRotationRandomScale` | `angle`, and added bindings of the angle: bit 16 pressure, 32 the line's direction, 64 the pen's tilt direction, 128 random (half a turn either way times the scale) |
| `...Effector` of size, opacity, density, spacing, thickness, texture density, amount and density of paint, particle size and density | bindings of that parameter: bit 16 pressure, 32 speed, 64 tilt, 128 random; header words 3 to 6 their minimums in percent; words 8, 9 and 11 the sizes of the pressure, speed and tilt curves that follow the header, each a list of points as two doubles |
| `AntiAlias` | 0 none, 1 weak, 2 medium, 3 strong |
| `CompositeMode` | 0 normal, 27 erase; other numbers are kept |
| `FlickerReduction`, `FlickerReductionBySpeed` | stabilization and its loosening with speed |
| `BrushUseRevision`, `BrushRevision` | post correction, a tenth of the number |
| `BrushUseIn`, `BrushInLength`, `BrushInRatio`, `BrushUseOut`, ... `BrushInOutType`, `BrushInOutBySpeed` | starting and ending: by length (type 0), by percent (1) or fading (2) |
| `BrushUsePatternImage`, `BrushPatternImageArray`, `BrushPatternOrderType`, `BrushChangePatternColor`, `BrushRibbon`, `BrushBlendPatternByDarken` | the tip's pictures, as the materials the array names; how they are taken; whether they keep their colors; the ribbon |
| `BrushPatternReverseHorizontal`, `BrushPatternReverseVertical` | the tip's flips: 0 off, 1 always, 2 random, 3 on reversed strokes. Sue wrote 1 for all three before 0.0.9; `sut.flips` in the embedded preset marks the files that tell them apart, and in the others a 1 is the flip the embedded preset has |
| `TextureImage`, `TextureScale`, `TextureScale2`, `TextureRotate`, `TextureDensity`, `TextureBrightness`, `TextureContrast`, `TextureReverseDensity`, `TextureStressDensity`, `TextureForPlot` | the paper |
| `BrushUseWaterColor`, `BrushMixColor`, `BrushMixAlpha`, `BrushMixColorExtension`, `BrushBlur` | mixing: amount of paint, density of paint, color stretch, blur |
| `BrushUseSpray`, `BrushSpraySize`, `BrushSpraySizeSyncBrushSize`, `BrushSprayDensity`, `BrushSprayBias`, `BrushRotationEffectorInSpray` | the spraying effect |
| `BrushUseWaterEdge`, `BrushWaterEdgeRadius`, `...AlphaPower`, `...ValuePower`, `BrushWaterEdgeBlur`, `...AfterDrag` | the watercolor edge |
| `BrushHueChange`, `BrushSaturationChange`, `BrushValueChange`, `BrushSubColor`, `BrushChangeStrokeColor` and the stroke's own | color jitter |
| `UseDualBrush`, `DualSize`, `SyncDualBrushSize`, `DualInterval`, `DualHardness`, `DualPatternImageArray` | the second tip |
| `BrushAdjustFlowByInterval`, `BrushContinuousPlot`, `BrushSharpenCorner`, `BrushEraseAllLayer`, `BrushUseVectorEraser`, `BrushVectorEraserType` | density by gap, continuous spraying, sharp corners, erasing on every layer, `erase.vector` |

A preset read from a `.sut` keeps these fields for export.

| Preset field | What it keeps |
| --- | --- |
| `sut.variant` | the whole `Variant` row: each column's name, declared type and value |
| `sut.initial` | the row it was first installed with |
| `sut.node` | its `Node` row |
| `sut.manager` | the file's `Manager` row |
| `sut.materials` | the material archives its pictures came from, with their paths |
| `sut.material_rows` | other MaterialFile fields for those paths, including catalog paths, material IDs and unrecognized values |

Writing a `.sut` starts from those rows and rewrites the settings changed
in Sue. The `SueBrush` table embeds the preset. If another editor changes
the second tip's size, spacing or hardness, Sue applies those values and
keeps the embedded mode and scatter for the same tip pictures. Without
the embedded preset, Sue uses Multiply and its default scatter. Unknown
numeric blend modes stay in the imported row.

For tips, paper and second tips, Sue matches the exact `OriginalPath` or
the longest catalog prefix before checking the image. The member after
`:data:` selects the file inside that archive. For example, two tips can
use `material_3.png` and `material_17.layer` from one catalog. They keep
their order and repetitions. Sue retains the shared archive once per
sub tool. Disabled arrays and the reset variant keep their source archives
without adding tips or thumbnail warnings to the active brush.

Changing the order setting, a flip, texture density or second tip size
keeps the original image records, even if two layers share a preview or
some members cannot be read. Replacing the image selection writes the
new pictures. An external edit that clears the active picture tip, paper
or second tip image takes precedence over the embedded picture reference.
Sue checks each array against its 256-picture limit on import and export.
A truncated active array reports a missing picture.

Paint stores downloaded primary tips under names derived from the brush
name and a digest of the ordered image sizes and pixels. Two imported
brushes with the same name can therefore keep different tips. When one
image is both a rectangular paper and a second tip, the paper tiles
edge to edge and the tip is centered in a square.

Sue borrows archive and PNG data during lookup and validates each
distinct PNG once per file. Each imported brush needs its own retained
material for independent export. The combined cost of all retained
original paths, material row metadata, archives and encoded PNG copies is limited to 128 MiB
per file, including copies used by several sub tools. Sue rejects an
import above that limit before installing any sub tools. Decoded tip
pixels have their own 128 MiB limit.

If the named member, its PNG counterpart and its thumbnail are all
unreadable, Sue reports a missing picture. An unreadable exact match
blocks substitution from a broader catalog. Sue keeps up to 16 MiB
of such opaque archives and their paths within that total. A source
larger than the remaining budget is skipped. Keep the original file
when the import reports missing pictures.

What a `.sut` cannot say the same way:

- Sue looks for an original PNG at the material path or beside it. When
  only a proprietary layer and a thumbnail are available, Sue paints
  with the thumbnail, reports the fallback and keeps the original archive.
  A picture made in Sue goes out as a PNG in the thumbnail slot.
- For a variant with two scale fields Sue reads the positive
  `TextureScale2` first, then `TextureScale`. On a paper edit Sue writes
  the new percentage to both fields if both exist. A density or rotation
  edit in another program keeps Sue's diameter and stroke variation
  settings on the same paper when the embedded preset survives.
- Some numbers have no meaning Sue knows yet (other blend, paper and
  second tip modes, the speed effector's word 10, the start and end
  targets). They are kept, not mapped.
- Sue combines the coverage of a second tip with the primary stroke.
  Secondary tip color, independent secondary texture and proprietary
  layer compositing are outside the current importer.
- Sue's own papers are made by rule and have no file, so a brush on one
  of them goes out without a paper.
- The Decoration tool's own shapes (stars, chain, lace and the rest) are
  made by rule too, so a decoration brush goes out with a round tip; the
  `SueBrush` table brings the shape back when Sue reads the file.
- Files written by Sue for Clip Studio have not yet been opened in Clip
  Studio itself.
