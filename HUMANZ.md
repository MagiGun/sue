# HUMANZ: Sue Systems Specification

> "A jack of all trades is a master of none, but oftentimes better than a master of one."

This is the architectural specification of **Sue: Singular Unified Environment**.
It is written for systems engineers. The plain-English
companion is [`HUMANS.md`](HUMANS.md); the backbone rules every contributor,
human or AI, follows are in [`AGENTS.md`](AGENTS.md).

The words **MUST**, **MUST NOT**, **SHOULD** and **MAY** are used as in RFC 2119.
Type names in `code` refer to real items in the workspace. §1 is the backbone
every feature shares. §7 maps every part of this specification to its
implementation status, and §8 maps the features Sue may grow into onto the
backbone. Like every file in the
repository, this one contains no em dashes, en dashes or middle dots (house
style).

---

## 0. Design tenets

| # | Tenet | Enforced by |
| --- | --- | --- |
| T1 | **One data model.** Every asset is an entity in one arena, with a stable id, typed components, properties and relations. | `sue-core`, rule 1 |
| T2 | **Zero-copy.** Subsystems exchange handles, ids and shared buffers, never copies. | `sue-core`, rule 5 |
| T3 | **Everything is reversible.** Every data change is a `ReversibleTransaction` storing a delta. | `sue-core`, rule 2 |
| T4 | **Everything is riceable.** Tunable look and feel lives in `.suerice` parameters. | `sue-rice` (guideline) |
| T5 | **Platform isolation.** OS-specific code exists only in `sue-platform`. | rule 6 |
| T6 | **Hardware empathy.** Static scenes cost 0 frames. Budgets follow `HardwareProfile`. | `sue-wm`, `sue-rice` (guideline) |
| T7 | **Offline first.** AI, codecs and updates work with no network. | `sue-ai`, `sue-pkg` |
| T8 | **Open by registration.** Component types, formats, operators, node types and applets register at runtime; unknown data round-trips untouched. | `sue-core`, `sue-wm`, rule 3 |

### 0.1 Crate graph

```text
bins/sue      ──► every crate below                   + egui
sue-writer    ──► sue-type, sue-picture, sue-wm, sue-lang, sue-io, sue-model, sue-platform, sue-core   (the writing engine: templates, manuscripts, publishing; no interface)
sue-ve        ──► sue-type, sue-picture, sue-lang, sue-io, sue-model, sue-platform, sue-core   (the video engine: timeline, playback, audio, effects, export; no interface)
sue-paint     ──► sue-picture, sue-wm, sue-lang, sue-io, sue-model, sue-rice, sue-platform, sue-core   + egui
sue-picture   ──► sue-type, sue-lang, sue-io, sue-model, sue-platform, sue-core   (the picture engine: layered pictures, compositing, brushes, selections, fills, filters; no interface code of its own, no studio)
sue-type      ──► sue-wm, sue-lang, sue-io, sue-model, sue-core   + egui, ttf-parser
sue-wm        ──► sue-lang, sue-rice, sue-platform, sue-core   + egui, ttf-parser
sue-lang      ──► fluent-bundle, fluent-syntax, intl-memoizer, unic-langid   (no engine crates)
sue-ai        ──► sue-platform, sue-core
sue-rice      ──► sue-platform, sue-core
sue-io        ──► sue-model, sue-core                 + jxl-oxide, zune-jpegxl, zune-png, zune-jpeg, jpeg-encoder, symphonia, image, flacenc, miniz_oxide, ttf-parser
sue-model     ──► sue-core
sue-brush     ──► sue-model, sue-core                 (the brush engine: no egui, no platform, no studio; empty until the 0.0.8 engine lands)
sue-pkg       ──► sha2, ed25519-dalek, semver         (no engine crates)
sue-core      ──► nothing                              (leaf)
sue-platform  ──► winit, wgpu, egui, egui-winit, egui-wgpu, arboard, pollster, cpal, audio_thread_priority, rfd, open, sys-locale; in the browser wasm-bindgen, web-sys, js-sys, web-time   (no engine crates)
```

The graph is acyclic by construction. `sue-core` and `sue-platform` are leaves
among the engine crates, so the data kernel never depends on an operating
system, and the OS layer never depends on the data model. `winit` (windows and
OS input), `cpal` (audio devices), `rfd` (native dialogs on desktops), `jni`
(Android's file pickers, in Java), `objc2-ui-kit` (iOS's, in `sue-ios`) and
`open` (the system browser and file manager), `arboard` (the clipboard),
`egui-winit` (OS input for egui), `egui-wgpu` (egui's painter) and, in the
browser, `wasm-bindgen`, `web-sys`, `js-sys` and `web-time` are used only by
`sue-platform`. `egui` itself is a portable, immediate-mode widget library with
no OS bindings: `sue-wm` builds the whole shell with it, and the platform host
paints what it produces. On a computer the host gives each of egui's immediate
viewports (`show_viewport_immediate`) a system window of its own
(`sue-platform/src/viewports.rs`), so a studio's dialogs and floating
palettes can leave the main window; in the browser and on phones they are
drawn inside it, as egui does by itself. egui hands an immediate viewport's
commands (its own title bar's drag, its edges' resize, focus, close) over
with the frame of the window that drew it, so the host carries them out
after that frame (`Viewports::run_commands`). A viewport asks for its
place and size only while it opens (the dialog host also for its height
until someone sizes it), never every frame, or nobody could move it. The
host compares the size drawn with the window's own before each frame
(`WindowSurface::follow`): under Wayland a size that was asked for holds at
once and no event tells of it. The
dialog host keeps each dialog's place and size in
`sue_wm::ui::dialog::places`, which the shell writes to the rice
(`display.dialog_places`) once a move has rested. `unsafe` code is forbidden workspace-wide
(`[workspace.lints] rust.unsafe_code = "forbid"`). The `wgpu` window surface is
created through its safe API, so `sue-platform` keeps the lint too. Native FFI
is relaxed only in its two small entry crates, each item approved by the
maintainer: `crates/sue-platform/android` (the native activity's entry and the
two raw JNI pointers it wraps) and `crates/sue-platform/ios` (UIKit's
document picker and keyboard notifications); `sue-platform` calls Java
through `jni`'s safe API.

---

## 1. The backbone (`sue-core`, `sue-model`)

Sue is meant to grow into one app that does the work of many: documents,
spreadsheets, design, photo, video, audio, 3D and CAD, engineering drawings
and more (§8). Those features will be built one by one, many years
apart, by different people. The backbone is the part they all share, and it is
what makes them **one** app: a feature added later reads, links, saves, undoes
and exports the data of every feature added before it, without knowing it
exists. The rules that protect the backbone are in [`AGENTS.md`](AGENTS.md).

The backbone is these pieces, each described below:

| Piece | Type names | Section |
| --- | --- | --- |
| One arena of entities with stable ids | `Arena`, `Entity`, `EntityId`, `AssetHandle` | §1.2, §1.3 |
| Seven frozen built-in buffers and projections | `ComponentData`, `ComponentKind`, `Projection` | §1.4 |
| Open, versioned extension components | `ComponentType`, `ComponentRegistry`, `OpaqueComponent` | §1.5 |
| Typed, ordered relations | `Relation`, `RelationStore`, `OrderKey`, `CHILD`, `REF` | §1.6 |
| A shared vocabulary | `Value`, `Properties`, `PropertySchema`, `Quantity`, `Color`, `Time`, `Rate`, `Timecode` | §1.7 |
| Delta-tree undo and generic edits | `ReversibleTransaction`, `UndoStack`, `txn::*`, `Batch` | §1.8 |
| The `.sue` project file | `SueFile`, `Chunk` | §1.9 |
| One format registry and bundles | `FormatHandler`, `FormatRegistry`, `Bundle`, `InsertBundle` | §1.10 |
| One operator registry and presets | `Operator`, `OperatorRegistry`, `Preset`, `PresetLibrary` | §1.11 |
| Background work and shared buffers | `JobPool`, `Shared` | §1.12 |
| Shared data models | `sue_model::*` | §1.13 |

### 1.1 Why there are no $O(N^2)$ converters

A conventional suite that supports $N$ file formats and wants any-to-any
conversion needs a converter for every ordered pair: $N(N-1) = O(N^2)$ code paths.
Each program also keeps its own in-memory model, so moving work from the video
editor to the DAW is one more conversion, and usually a lossy one.

Sue routes every format through **one data model**: entities made of shared
components (§1.3 to §1.5).

$$
\text{format}_i \xrightarrow{\ \text{import}_i\ } \text{entities} \xrightarrow{\ \text{export}_j\ } \text{format}_j
$$

Supporting $N$ formats takes at most $2N$ handlers, which is $O(N)$. A format
handler adds one format to every feature at once. Features never convert
between themselves: a table made by the CSV importer is the same `sue.table`
component a spreadsheet, a BIM schedule and a chart read, and a clip on a video
timeline points at the very entity the audio editor changes.

### 1.2 The Arena, `AssetHandle` and `EntityId`

All engine data lives in `sue_core::Arena`, a generational slot arena of
entities. At runtime an entity is addressed by an `AssetHandle`, a
`#[repr(transparent)]` `u64`:

```text
 63                              32 31                               0
┌──────────────────────────────────┬──────────────────────────────────┐
│        generation (u32)          │          slot index (u32)        │
└──────────────────────────────────┴──────────────────────────────────┘
```

Invariants:

1. A slot's first occupant has generation **1**. Generation 0 is never live, so
   `AssetHandle::NULL` (all bits zero) never resolves.
2. Despawning increments the slot's generation, so every outstanding handle to
   the old occupant goes stale. This prevents ABA reuse bugs. Lookups of stale
   handles return `CoreError::StaleHandle` instead of the new occupant.
3. A slot whose generation reaches `u32::MAX` is **retired** and never reused.
4. Freed slots are recycled LIFO through a free list. `spawn` and `despawn` run
   in $O(1)$.
5. `Arena::split_pair(read, write)` hands out a shared borrow of one entity and an
   exclusive borrow of another at the same time, with no copying and no `unsafe`
   (it uses `split_at_mut`). This is the primitive behind every zero-copy
   pipeline (§6.4). Passing the same handle twice returns
   `CoreError::AliasedHandles`.

Handles are fast but temporary: they change when a document is reopened. Every
entity therefore also has an **`EntityId`**, a random version 4 UUID that is its
name for good. It survives saving, loading, undo and redo, copying to another
document and sending to another device. The arena keeps an id to handle map
(`handle_of`, `get_by_id`, `get_by_id_mut`), and `insert_keep_id` refuses a
duplicate id (`CoreError::DuplicateId`). **Everything that links data across
features, files or time links by `EntityId`**: relations, clips, frames on a
page, links in a note, AST children, node graph parameters.

**Revisions.** The arena counts changes: every spawn, despawn, relation edit and
every mutable borrow (`get_mut`, `get_by_id_mut`, the writer of `split_pair`)
raises `Arena::revision()` and stamps the entity's `Entity::revision()`. "Is the
document modified?" and "is this thumbnail stale?" are one comparison. A
mutable borrow that ends up changing nothing still counts; the counter errs on
the side of rebuilding.

**Concurrency model.** The target is a **lock-free shared arena**: slot pages are
allocated in fixed-size chunks that never move. Generations are atomics. Readers
validate a handle with one acquire-load and never block. Writers append to
per-thread command buffers that are merged at frame boundaries, and freed memory
is reclaimed epoch by epoch. Sue ships the single-writer form of the same
contract: mutation requires `&mut Arena`, and `Arena: Send + Sync` allows any
number of concurrent readers. Long work runs on the job pool (§1.12) over
`Shared` buffers and comes back as a transaction. Code written against today's
API (handles, ids, split borrows, transactions) carries over unchanged.

### 1.3 Entities

An `Entity` has:

| Part | Type | Meaning |
| --- | --- | --- |
| `id()` | `EntityId` | Stable identity (§1.2) |
| `name()` | `String` | Display name, e.g. a file name |
| `class()` | `String` | **What it is**: `sue.image`, `sue.sheet`, `cad.part`, `bim.wall`. Features decide whether they open an entity by its class first. `sue_model::class` lists the well-known ones. |
| `base_kind()` | `Option<ComponentKind>` | The built-in buffer it was made from, if any. Folders, tables, scenes and graphs have none. |
| `components()` | `ComponentData` | Built-in buffers, at most one per kind (§1.4) |
| `exts()` | `dyn Component` | Extension components, at most one per type name (§1.5) |
| `properties()` | `Properties` | Edit state any feature can read and write (§1.7) |
| `metadata()` | `String` to `String` | Facts about where it came from (source path, codec, decode time) |
| `revision()` | `u64` | Arena revision of its last change |

`Entity::new(name, base)` makes an entity from a buffer (its class defaults to
the kind's, e.g. `sue.text`); `Entity::empty(name, class)` makes one without a
buffer. Builders (`with_class`, `with_property`, `with_ext`, `with_component`,
`with_meta`, `with_id`) assemble an entity before it enters an arena.
`remap_entities` rewrites every link inside an entity (properties, AST
children, extension components), which is how copies get fresh ids.

Class names are namespaced like every other registry key: `sue.*` for the core,
a feature's own prefix for its own.

### 1.4 The built-in buffers and projections

The seven built-in components are dense, typed buffers for the data every
feature touches. Their encodings are **frozen**: new data types are extension
components (§1.5), never new built-in kinds.

| `ComponentKind` | Payload | Layout | Zero-copy `f32` tensor view |
| --- | --- | --- | --- |
| `StringBuffer` | UTF-8 text | `String` | n/a |
| `PCMFloat1D` | Interleaved audio | `sample_rate: u32`, `channels: u16`, `Vec<f32>` | samples |
| `VectorSpline2D` | Cubic Bézier chain | `Vec<[f32; 2]>` with `3n + 1` knots, `closed` | knots, flattened |
| `RasterTile2D` | Pixel tile | `width`, `height`, `PixelFormat::{Gray8, Rgba8, RgbaF32}` | `RgbaF32` pixels |
| `MeshBuffer3D` | Indexed triangles | `Vec<[f32; 3]>` positions, `Vec<u32>` indices | positions, flattened |
| `TimeSpan` | Interval on the global clock | `start`, `duration` in flicks (§1.7) | n/a |
| `ASTNode` | Syntax / scene-graph node | `kind`, byte span, `Vec<EntityId>` children | n/a |

Constructors validate their invariants (for example, sample count divisible by
channel count, or triangle indices in bounds), and so does
`ComponentData::decode`, so a component that exists is well-formed.
`ComponentData::f32_view{,_mut}` exposes the numeric payload as a borrowed
slice, and that slice is the tensor interface of §6.

A **projection** is a way of viewing an entity, one per built-in kind:

| `Projection` | Native component | Typical feature |
| --- | --- | --- |
| `Document` | `StringBuffer` | Documents, notes, code |
| `Audio` | `PCMFloat1D` | Audio editing, playback |
| `Vector2D` | `VectorSpline2D` | Vector art, sketches |
| `Raster2D` | `RasterTile2D` | Painting, photos, thumbnails |
| `Mesh3D` | `MeshBuffer3D` | 3D, CAD previews, game levels |
| `Timeline` | `TimeSpan` | Video, animation, slideshows |
| `Code` | `ASTNode` | IDE, scene trees |

Each entity carries a `ProjectionMask`. Putting a document on the timeline is
`Arena::attach_projection(handle, Projection::Timeline, TimeSpan)`. This adds a
`TimeSpan` component and sets one bit. It **MUST NOT** copy, move or mutate any
existing buffer; the heap allocation behind every other component keeps its
exact address, and a unit test asserts this pointer stability.
`detach_projection` returns the removed component, so the operation can be
reversed, and the base projection cannot be detached
(`CoreError::CannotDetachBase`). An entity without a base takes the first
attached buffer as its base.

### 1.5 Open components

Most future data does not fit seven buffers: a spreadsheet, a node graph, a
rig, a BIM wall, a physics body. A feature defines such a type once:

```rust
pub trait ComponentType: Clone + Send + Sync + fmt::Debug + 'static {
    const NAME: &'static str;   // namespaced, never changed: "sue.table"
    const VERSION: u32;         // bumped whenever the encoding changes
    fn encode(&self, out: &mut Writer);
    fn decode(version: u32, input: &mut Reader<'_>) -> Result<Self, CodecError>;
    fn heap_bytes(&self) -> usize { 0 }
    fn remap_entities(&mut self, map: &mut dyn FnMut(EntityId) -> EntityId) {}
}
```

and registers it: `ComponentRegistry::register::<T>()`. A blanket impl gives
every `ComponentType` the object-safe `Component` trait the arena stores, so
`entity.ext::<Table>()`, `entity.ext_mut::<Table>()` and `entity.ext_named("sue.table")`
work for any type. `components_equal` compares two components by encoding.

Compatibility follows from three rules:

1. **Only the current version.** `decode` receives the stored version; a
   version older than `VERSION` is refused with an error that says it is
   from an older Sue. Sue does not convert files of older versions.
2. **Never lose the unknown.** A type that is not registered, or a version newer
   than this build knows, decodes as an `OpaqueComponent` holding the bytes, and
   encodes back byte for byte. A document made by a Sue with more features
   passes through an older Sue unharmed. `ComponentRegistry::upgrade` turns an
   opaque component into its real type once the feature is installed.
3. **Links are ids.** `remap_entities` rewrites them when entities are copied.

The binary encoding uses `sue_core::codec` (`Writer`, `Reader`): little-endian
numbers, LEB128 varints, length-prefixed strings and nested runs, with bounds
checks so hostile input returns `CodecError` instead of panicking or
allocating without limit. It has no third-party dependency, so the file format
never depends on a serializer's stability.

### 1.6 Relations

A `Relation` is a typed, ordered edge between two `EntityId`s with optional data
(`Properties`). `Arena::relate` and `Arena::unrelate` keep them in the
`RelationStore`, indexed both ways (`targets`, `sources`, `involving`).

- `CHILD` (`sue.child`) is a **tree**: one parent per child, no cycles
  (`RelationError::SecondParent`, `RelationError::Cycle`). Folders, layer
  stacks, book chapters, scene trees, assemblies and building storeys are
  `CHILD` trees. Other kinds can be registered as trees with `add_tree_kind`.
- `REF` (`sue.ref`) and any other kind form a **graph**: a link in a note, a
  material used by a mesh, a sidechain from one track to another.
- Siblings are ordered by an `OrderKey`, a base-36 fractional key.
  `OrderKey::between(a, b)` always finds a key strictly between two others, so
  moving one item rewrites only that item (which also merges well in future
  collaboration).
- Despawning an entity drops its relations; `despawn_with_relations` returns
  them so `DespawnEntity` can put them back on undo.

### 1.7 The shared vocabulary

Features agree on values, units, color and time, so their data can meet.

**`Value` and `Properties`.** `Value` is the one dynamic type: `Bool`, `Int`,
`Float`, `Text`, `Vec2`/`Vec3`/`Vec4`, `Color`, `Quantity`, `Time`, `Entity`
(a link), `List`, `Map`, `Bytes`, and `Opaque` (a value type from a newer Sue,
kept byte for byte). Entity properties, node parameters, cell contents, preset
fields and relation data are all `Value`s. Keys are namespaced by the feature
that owns them (`text.size`, `audio.gain`, `physics.gravity`). A
`PropertySchema` holds `PropertyDef`s (key, label, `ValueType`, default, range,
help, group), so a generic Inspector can edit any property of any feature and
`validate` it; unknown keys are allowed. `sue_model::register_properties` adds
the shared ones (opacity, blend mode, fill, stroke, font, size, gain, pan,
material, layer).

**`Quantity` and units.** A number with a `Unit` from one table that covers
length (mm to miles, typographic points and picas, CSS pixels), area, volume,
angle, time, frequency, mass, force, pressure (Pa to psi and inches of water),
energy (J to kWh, BTU), power (W to hp, BTU/h, tons of refrigeration),
temperature (K, °C, °F, affine), velocity, flow (L/s, cfm, gpm), voltage,
current, resistance, capacitance, inductance, luminous intensity, data and
level. Conversions are exact within a dimension, and mixing dimensions is an
error (`DimensionMismatch`), never a silent bug. `"12.5 mm".parse::<Quantity>()`
reads user input.

**`Color`.** A color carries its `ColorSpace`: sRGB, linear sRGB, Rec. 709,
Display P3, linear Rec. 2020, Rec. 2100 PQ and HLG, ACEScg, ACES2065-1 and XYZ.
Conversions go through CIE XYZ with matrices derived from the published
primaries, Bradford adaptation between the D65 and ACES whites, and exact
transfer functions (sRGB, BT.1886, PQ, HLG). Out-of-gamut values are kept, not
clipped, so grading never loses data.

**Time.** `Time` counts **flicks**: $1\ \text{s} = 705{,}600{,}000$ flicks
(`FLICKS_PER_SECOND`). The number divides evenly by every common frame rate (24,
25, 30, 48, 50, 60, 90, 100, 120 fps) and sample rate (8 kHz to 192 kHz,
including 44.1 kHz). `Rate` is an exact rational rate (23.976 is 24000/1001), and
frame and sample positions convert with no drift (a test checks NTSC rates over
a full day). `Timecode` reads and writes SMPTE timecode, drop-frame included.
`TimeSpan` is the built-in interval on the same clock.

### 1.8 Delta-tree undo and generic edits

Every mutation is a `ReversibleTransaction<T>`:

```rust
pub trait ReversibleTransaction<T>: Send {
    fn label(&self) -> String;
    fn apply(&mut self, target: &mut T) -> Result<(), TxnError>;
    fn revert(&mut self, target: &mut T) -> Result<(), TxnError>;
}
```

Contract:

- `apply` is **atomic**: on `Err`, the target is unchanged.
- `revert` is the **exact inverse** of the most recent successful `apply`.
- A transaction stores a **delta**, never a snapshot. `InsertText` stores the
  inserted text. `DeleteText` captures only the removed range during `apply`.
  `AttachProjection` holds the component and takes it back on `revert`. Memory is
  $O(\sum_i |\delta_i|)$, not $O(k \cdot |\text{state}|)$ for $k$ snapshots.

`UndoStack<T>` is a **tree**, not a stack. Undoing and then making a new edit
does not throw the old future away. It becomes a sibling branch.

```text
root ── A ── B ── C          undo ×2, then apply D:
             └── D  ◄ cursor  (C is still reachable)
```

- `apply` appends a child of the cursor and moves the cursor to it.
- `record` adds an edit that already happened in place (typing in a live
  editor) without applying it again.
- `undo` reverts the cursor's transaction and moves to the parent.
- `redo` re-applies the **preferred child**: the branch most recently created or
  visited. `select_redo_branch` changes it.
- `checkout(node)` walks to any node: it undoes up to the lowest common ancestor,
  then redoes down to the target. The cost is the path length.
- `undo_label` and `redo_label` name the step `undo` and `redo` would move
  over, so menus can read "Undo G-pen". A label is what people read:
  `SetProperty` names its key through `txn::readable_key`
  (`sue_paint.tool_size` reads "tool size").

The kernel ships generic edits that name entities by `EntityId`, so they stay
valid however often an entity is removed and brought back: `SpawnEntity`
(optionally with relations), `DespawnEntity` (restores relations), `SetProperty`,
`SetMeta`, `Rename`, `Relate`, `Unrelate`, `SetExtension` (swap a whole extension
component; fine-grained edits like `sue_model::SetCell` and `GraphEdit` store
smaller deltas), `ReplaceComponent` (swap the component of a kind, a raster
for an edited one, under the same id), `RasterEdit` (the rectangles of a raster an in-place pixel edit
changed, before and after: a brush stroke stores only the 64-pixel tiles it
touched), `InsertBundle` (§1.10) and `Batch<T>`, which applies several
transactions as one step and takes back the done ones if a later one fails.

`UndoStack<T>` is generic. Sue keeps **one history per document**, each an
`UndoStack<sue_wm::World>`, where `World { arena, rice }` holds everything
undoable; `ArenaEdit(txn)` and `RiceEdit(txn)` lift arena and rice
transactions onto the world. The engine's history in use belongs to a
`HistoryKey`: Sue's own (`Sue`: settings, the language) or a
studio's or tool's for one document (`Applet(id, scope)`, the scope being
`SueApplet::history_scope`: the entity in `focus` by default, a Sue Paint
canvas or its story). Each frame the runtime puts in use the history of the
studio or tool on the page and its document (`Runtime::follow_history`),
parking the others; typing still open goes to the history it was typed in.
`Ctrl+Z` steps back only through that history. Settings changed from inside
a studio (`AppletContext::edit_rice`) and by the shell (`ShellIo::apply_sue`)
go to Sue's own. A document new to its studio takes the steps made since
the history in use was last looked at (`UndoStack::take_since`,
`record_boxed`): they made it, so undo in the canvas that was open then
cannot take it away. New and Open drop those steps instead
(`SuePaint::start_work`), so undo stops at the canvas as it came.

A step says what pixels it holds (`ReversibleTransaction::held`), and the
tree keeps the sum. Each frame the runtime holds all histories to a third of
the computer's memory (`sue_platform::undo_memory`,
`Engine::keep_histories_within`): `UndoStack::keep_within` drops branches
first and then the oldest steps, which stay done; `first` is the earliest
state left. The last two steps and what Redo brings back are never dropped.

### 1.9 The `.sue` project file

A project is one file:

```text
magic    8 bytes   "SUE\0FILE"
version  u32       container version (1)
extra    bytes     length-prefixed header extension (empty in version 1)
chunks   repeated  tag [u8; 4], version u32, length u64, payload, crc32 u32
end      chunk     tag "END\0", length 0
```

The chunk framing never changes. Each chunk has its own version, so one part
can evolve without touching the others, and a CRC-32 per chunk reports damage
by name. A reader keeps every chunk it does not understand and writes it back
unchanged (`SueFile` holds them; the app keeps the open file so they survive the
next save). Chunks today:

| Tag | Version | Holds | Owner |
| --- | --- | --- | --- |
| `ARNA` | 1 | Every document entity (ids, classes, buffers, extension components, properties, metadata) and every relation | `sue-core` |
| `META` | 1 | Document properties (title, author) | `sue-core` |
| `PRST` | 1 | A preset library (§1.11) | `sue-core` |
| `THMB` | 1 | A preview picture (reserved) | `sue-core` |
| `SCNE` | 1 | The layout of the infinite canvas of builds before the Hub: nodes naming entities by id, rectangles, node properties. This build does not read it and keeps it untouched, like any chunk it does not know | older `sue-wm` |

Opening a project replaces the document. Loading never reuses a
handle that was live before, so caches keyed by handle cannot show stale data.
Saving a loaded file is byte for byte stable (a test checks it), and a document
whose extension types are unknown to this build still round-trips byte for
byte. Big buffers are stored raw today; compressed chunks (JPEG XL for rasters)
are planned as a new `ARNA` version.

#### What a later Sue wrote is kept

Besides unknown chunks and unknown extension types, three more things
survive a load and a save by a build that cannot read them
(`sue-core/tests/container.rs` builds such files and checks each):

- The header. A file of a later container version keeps its version number
  and its header extension (`SueFile::container_version`,
  `header_extension`).
- An entity's tail. Bytes after the last field of an entity this build
  knows are kept on the entity (`Entity::unread_tail`) and written back
  after it.
- A raster in a pixel format this build does not know (the codes are
  `PixelFormat::code`: 0 `Gray8`, 1 `Rgba8`, 2 `RgbaF32`). It no longer
  fails the whole file. Its payload is kept as bytes
  (`Entity::unread_component`), it is no projection of the entity, so no
  compositor shows it and no tool edits it, and it is written back in its
  place. When this build gives the entity pixels of its own, they take the
  unread ones' place.

`Entity::holds_unread` tells a saver that an entity carries such bytes,
which may refer to data elsewhere in the file that must then be kept too.

#### Reading and writing in pieces

`SueFile::scan` takes any `Read + Seek`, reads the header and the 16 byte
frame of each chunk, seeks over the payloads and returns a `Directory`:
tag, version, offset, length and stored checksum of every chunk.
`Directory::read` then fetches one chunk and checks its checksum, so a
thumbnail or the document properties are read without loading the pixels.
`SueFile::write_to` writes a file into any `Write`, the same bytes as
`to_bytes`, without building them in memory first. A file that ends before
its end mark is an error for both readers.

#### The tile codec benchmark

Which codec a stored tile of pixels gets is decided by measuring, not by
guess. `sue-core/tests/codec_bench.rs` generates pictures (flat shapes,
line art, noise, a gradient, a photo-like field, a painting of 20 layers)
at four sizes, cuts them into 256 pixel tiles, and prints stored size and
encode and decode speed for raw, deflate at levels 1, 3 and 6 with three
predictors and without one, and lossless JPEG XL at four efforts. Every
blob is decoded and compared with its tile. It is an ignored test:

```bash
cargo test --release -p sue-core --test codec_bench -- --ignored --nocapture
```

Its crates are development dependencies of `sue-core` only: the kernel
itself still depends on nothing.

#### The pixel store (`PIXL`, `ARNA` version 2)

This section replaces two older sentences above: big buffers are no longer
stored raw when they are rasters, and the kernel now depends on two pure
Rust crates of the workspace, `sha2` and `miniz_oxide`.

| Tag | Version | Holds | Owner |
| --- | --- | --- | --- |
| `ARNA` | 2 | As version 1, except that a raster may be written by reference to the pixel store | `sue-core` |
| `PIXL` | 1 | The pixel store: every distinct tile of the rasters, once | `sue-core` (`pixels.rs`) |

`SueFile::set_arena` cuts every raster into tiles of 256 pixels (the
brush's 64 pixel working tiles divide them exactly; edge tiles are what is
left). A tile is `empty` (every byte zero), `solid` (one pixel value,
written in the raster) or a `blob`, named by a key: SHA-256 of a salt, the
format, the size and the pixels, cut to 128 bits. A store that meets a key
it already holds compares the pixels before it shares the blob, and a
different tile with the same key is hashed again with the next salt, so a
collision costs a second blob and never a wrong picture. Tile size, hash
kind and key width are written at the head of `PIXL`; a reader takes them
from there and never recomputes a key. A raster by reference has the bit
`0x80` set in its format byte (`pixels::TILED`).

Each blob says its codec, format and size. Codec 1 (`CODEC_PLANES`) splits
the tile into one plane per byte of a pixel, alpha first, runs the median
predictor of LOCO-I over each plane and deflates the residues; a tile it
would not make smaller is stored as codec 0, raw. The choice comes from
the tile codec benchmark: 3.4 % of the raw size at deflate level 1 and
3.0 % at level 3 over its pictures without noise, against about 3.1 %
for lossless JPEG XL at less than half the speed. Save writes level 3
(`PixelOptions::SAVE`), and `PixelOptions::AUTOSAVE` is level 1; one
reader reads every level. Tiles are encoded, and decoded, on as many
threads as the machine has, and the bytes do not depend on how many.

A document without rasters is written as `ARNA` version 1 (every raster
inline, no `PIXL`). There is no copy for older Sue.

Rule 3 for blobs: when the file being saved was read with a store, and it
holds a chunk this build does not know or an entity holding an unread
component, a tail, an opaque extension component or an opaque value,
every old blob is written back as it was, under its old key, whether a
raster this build understands points at it or not; tile size and key
width stay the old file's then. Otherwise only the blobs the rasters use
are written. A blob in a codec, or a tile of a kind, this build does not
know leaves its raster unread and kept, like an unknown pixel format. A
damaged or missing tile fails the load with the name of its entity.

Pixel format codes 3 (`Gray16`, `PixelFormat::GRAY16_CODE`) and 4
(`Rgba16`, `RGBA16_CODE`) are kept for 16-bit integer pixels, one
little-endian `u16` per sample. No build reads them yet: such a raster is
kept and not drawn.

#### Incremental saves and tile revisions (0.0.8)

Every raster carries a revision for each of its 256 pixel tiles
(`RasterTile2D::tile_revisions`). Each way to write pixels gives the tiles
it may change a number no write was given before: `bytes_mut` and
`f32_samples_mut` all of them, `bytes_mut_in(rect)` only those the
rectangle touches (a `RasterPatch`, so undo and redo of a stroke mark only
its tiles). A clone keeps the revisions of the pixels it shares, so two
tiles of one place with one revision hold the same pixels. Revisions live
in memory only and play no part in `==`.

A `SueFile` remembers how its last `set_arena_with` wrote each tile
(`pixels::SaveCache`, beside the file, dropped when its `PIXL` chunk is
replaced by any other means). Saving into the same `SueFile` again writes a
tile whose revision did not change without reading, hashing or encoding it,
and copies the old store's encoded blob, compared byte for byte, for every
tile whose pixels it already holds. The bytes equal a save into a new file
whenever the old blobs were written at the same deflate level.
`SueFile::last_save` counts what a save did (tiles written, remembered,
hashed, copied, encoded). The benchmark in `tests/incremental.rs`
(release build, this machine, 2026-11-15): an A4 page at 350 dpi of 20
layers, 3.4 MiB on disk, saves in 0.74 s whole, 0.15 s with nothing
changed and 0.14 s after a one-tile patch (one tile encoded); an empty
20 layer A4 is 5.4 KiB. Kept work is written as a whole file and a
journal of changes (`journal.rs`, `docs/autosave-journal.md`).

### 1.10 Formats and bundles

Every importer and exporter is a `FormatHandler` in one `FormatRegistry`:

```rust
pub trait FormatHandler: Send + Sync {
    fn info(&self) -> FormatInfo;                  // id, name, extensions, MIME, category
    fn sniff(&self, head: &[u8]) -> bool;          // content first
    fn can_import(&self) -> bool;
    fn import(&self, bytes: &[u8], name: &str, options: &Properties) -> Result<Bundle, FormatError>;
    fn can_export(&self, entity: &Entity) -> bool;
    fn export(&self, arena: &Arena, ids: &[EntityId], options: &Properties) -> Result<Vec<u8>, FormatError>;
    fn options(&self) -> Vec<PropertyDef>;         // quality, sample rate, page size
}
```

`FormatRegistry::importer_for` asks every handler's `sniff` first and falls back
to the extension, so a misnamed file still opens. `exporters_for(entity)` lists
what an entity can become. Export options are `PropertyDef`s, so export dialogs
and export presets (`export.<format id>`) work for every format alike.

A `Bundle` is entities plus the relations between them, outside any arena. It
is what importers return, what the clipboard carries (`Bundle::encode`), and
what moves between documents: `Bundle::copy_from(arena, ids, descendants)`
lifts entities out, `renew_ids` gives the copies fresh ids and rewrites every
link between them (properties, components, relations), and `InsertBundle` puts
a bundle into an arena as one undo step, optionally `under` a parent.

`sue_io::formats(registry)` registers every format this build knows (§2): PNG,
JPEG, JPEG XL, WAV, MP3, FLAC, Ogg Vorbis, AAC, plain text, Markdown, CSV, TSV,
Wavefront OBJ and `.sue`. Formats Sue recognizes but cannot decode yet (MP4,
QuickTime, Matroska, AVI, PDF, MIDI, GIF, WebP, TIFF, BMP, PSD, AVIF, HEIF, glTF
binary, fonts) open as entities of the right class carrying
`sue_model::Encoded`, the original bytes, which export unchanged and wait for a
decoder.

### 1.11 Operators and presets

Every action a feature offers is an `Operator<T>`: an id (`audio.normalize`), a
label, a category, a parameter schema (`Vec<PropertyDef>`), an availability test
on the target and the selection (a slice of `EntityId`), and `plan`, which
returns the change as a transaction without making it. `FnOperator` builds one
from closures. The `OperatorRegistry<T>` resolves parameters (defaults, then
the given values, each validated) and `run` applies the plan through the undo
history. The command palette, menus, shortcuts, macros, scripting, batch
processing and AI tools are meant to drive features only through operators, so
a feature is reachable everywhere the moment it registers.

A `Preset` is a named set of values for one operator or format id. A
`PresetLibrary` adds, replaces, lists by target, merges and encodes presets; it
saves inside a project (`PRST`) or on its own, so presets travel between
projects and people.

### 1.12 Background jobs and shared buffers

`JobPool` runs long work (render, export, transcode, simulate, index, infer)
on worker threads that sleep when idle (`for_this_machine`: as many as the
computer has cores up to four, one fewer with more, at most eight). A job may
hand out parts of its work to its own pool and `wait` for them: a worker that
waits for a job nobody has begun does it itself, so jobs never wait for each
other, however many there are (mirrored strokes are a job each). A job gets a
`JobContext` to report progress and notice cancellation; a panic inside a job becomes `JobError::Panicked` instead of
taking Sue down. Jobs read data through `Shared<T>` handles (reference counted,
copy-on-write: a write copies only while someone else still holds the buffer),
and hand back a result that the interface applies as a transaction, so undo
covers background work too. Where no thread can start (the browser), `JobPool::new` gives
`JobPool::inline`, which runs each job on the spot as it is spawned.

The pixels of every `RasterTile2D` sit in such a handle
(`PixelStorage::U8(Shared<Vec<u8>>)`, and the same for `F32`). Cloning a
raster, an entity or a whole arena is therefore a snapshot that copies no
pixel: a background save or a worker reads the clone on its own thread
while the interface goes on painting, and nothing painted afterwards shows
in it. The writer pays once: the first `bytes_mut` (or `f32_samples_mut`)
on a layer while a snapshot of it is alive copies that one layer, and later
writes go in place. A raster nobody else holds is always written in place.
Ask for the mutable slice only when about to write, since asking is what
copies. `sue_core::shared_copies` counts every copy made on the calling
thread, so a test can prove that a path made none.

### 1.13 Shared data models (`sue-model`)

`sue-model` defines the data shapes many features share, as registered
extension components (`sue_model::register`):

| Model | Name | Holds | Shared by |
| --- | --- | --- | --- |
| `TextMarks` | `sue.text.marks` | Formatting ranges over the entity's text (bold, link, heading, list, font, size, color, inline math, comment, footnote, embedded entity); paragraph marks ride on each paragraph's newline and follow edits through `insert_text` and `delete_text` (§3.8) | word processing, notes, Markdown, novels, LaTeX, layout |
| `Table` | `sue.table` | Sparse cells (`Value` plus optional formula text), typed columns, A1 references, row insert and remove; `SetCell` edits | spreadsheets, databases, CSV, schedules, bills of materials, cue lists |
| `Animation`, `Curve` | `sue.animation` | Keyframes (constant, linear, Bezier) per property key | motion graphics, animation, rigging, automation, grading keyframes |
| `Response` | (a plain value, kept in settings and tool presets) | A curve from 0 to 1 in to 0 to 1 out: up to eight control points, the first at input 0 and the last at input 1, evaluated as a clamped B-spline (degree up to 3) that passes through the ends and bends toward the rest without overshoot; written as text, `0,0 0.5,0.35 1,1` | pen pressure, brush dynamics, tone and level curves, audio transfer curves |
| `Sequence`, `Track`, `Clip` | `sue.sequence` | Tracks of clips pointing at any entity, with trims, speed and split | video editing, DAWs, slideshows, podcasts, subtitles |
| `Notes`, `Note` | `sue.notes` | Note events with pitch, velocity, channel, lyric and expression | MIDI, piano roll, notation, singing synthesis |
| `NodeGraph`, `NodeRegistry` | `sue.graph` | Nodes with typed ports and parameters, links, evaluation order; `GraphEdit` edits | compositing, shaders, audio patches, procedural geometry, game logic |
| `Geometry`, `Transform` | `sue.geometry`, `sue.transform` | Double-precision points, polygons, polylines and Bezier prims with attributes per domain; placement | 3D, CAD, BIM, vector art, rigging, game levels |
| `PageLayout` | `sue.layout` | Pages (size, margins, bleed, masters) and frames showing other entities | publishing, books, slides, PDF pages, drawing sheets |
| `Encoded` | `sue.encoded` | The original bytes of a file Sue cannot decode yet | every format before its decoder exists |
| `BrushPreset`, `BrushRegistry` (`sue_model::brush`) | `sue.brush` | One brush: what lays the paint down (a swept stroke, dabs, a ribbon, a blend), the tip (a disc, or pictures named by the SHA-256 of their files), a value per parameter key (`size`, `opacity`, `flow`, `hardness`, `spacing`, `angle`, `scatter` and more) and a list of bindings, each making one parameter follow one input key (`pressure`, `speed`, `tilt`, `direction`, `random` and more) through a `Response` between a minimum and a maximum; starting and ending, color jitter, mixing, texture, stabilization. Parameters and inputs register in a `BrushRegistry`, and a preset keeps keys no build knows. The encoding leads with its version, then every field is a key and its bytes with their length: unknown fields are kept and written back. `BrushPreset::from_legacy_text` reads the brushes Sue 0.0.75 kept as text | every studio that paints: brushes and brush sets as entities (class `sue.brush`, a set is a folder), stored strokes, the brush engine (`sue-brush`) |

Three shared shapes need no component of their own:

| Model | Stored as | Holds | Shared by |
| --- | --- | --- | --- |
| Layered pictures (`sue_model::picture`) | a `sue.image` entity without a base, ordered `CHILD` layers, shared properties | Size (`image.width`, `image.height`) and resolution (`image.dpi`); raster layers (any child with a `RasterTile2D` base, usually class `sue.layer`) and paper layers (`sue.layer.paper`, one `layer.color`); `LayerStyle` reads visibility, opacity, blend, clipping, draft and offset from `style.*` and `layer.*` properties | painting, photo editing, compositing, textures, thumbnails |
| Manuscripts (`sue_model::manuscript`) | a `sue.manuscript` entity, ordered `CHILD` folders and documents | A binder with draft, research and trash folders (`manuscript.role`); synopsis, notes, status, label, include, word target and keywords as `doc.*` properties (§3.8) | novels, scripts, theses, manuals, e-books, outlines |
| `BlendMode` | its name in `style.blend` | 28 blend modes (normal; darken, multiply, burns, subtract; lighten, screen, dodges with glow dodge, add with add glow; overlay and the lights; difference, exclusion, divide; hue, saturation, color, luminosity) and W3C compositing with straight alpha; names from a newer Sue fall back to normal | every feature that stacks layers |

`sue.sequence` version 2 (0.0.83, Sue VE) adds to `Sequence` what an
edit needs, so every timeline shares one model: each `Clip` has an id
unique in its sequence (`Sequence::ensure_ids`, `alloc_id`), an enabled
switch, a link group (a picture and its sound) and an `Animation` keyed in
the source's time (trims never move keys); each `Track` has
`Transition`s (a kind, a span, the ids of the clips it joins); the
sequence has `Marker`s, `Properties` (a video's frame size, the in and out
marks) and `next_id`. Version 1 reads with every new field at its default
(a test reads bytes written as 0.0.82 wrote them). `SequenceEdit` is the
undo step of a change to a sequence: it keeps only the tracks that
changed, before and after, and the rest of the sequence when that changed
too, and refuses to apply to a sequence that is not as it found it.

A layer can be any raster entity, so a photo in the project can also be a
layer of a picture: the same entity, never a copy.

A feature that needs something new adds its own `ComponentType` the same way,
under its own prefix, and registers it.

---

## 2. First-class JPEG XL pipeline (`sue-io`; future `sue-jxl`)

### 2.1 Universal magic-byte sniffer

`sue_io::sniff_stream(&[u8]) -> IngestRoute` reads only content, never the file
extension, and sends each stream to one of three tiers:

| Tier | `IngestRoute` | Handles | Lands in |
| --- | --- | --- | --- |
| 1 | `Native(NativeFormat)` | Media with a native decoder: JPEG XL (codestream and container), JPEG, PNG, GIF, WebP, BMP, TIFF, PSD, ICO, AVIF, HEIF, MP3, FLAC, WAV, Ogg, MIDI, MP4/M4A, QuickTime, Matroska/WebM, AVI, glTF binary, PDF, fonts | `RasterTile2D`, `PCMFloat1D`, `TimeSpan`, `MeshBuffer3D`, `VectorSpline2D`, `StringBuffer` |
| 2 | `Structured(StructuredFormat)` | UTF-8 text with structure: JSON, XML, SVG, HTML, TOML / `.suerice`, Markdown, scripts, plain text | `ASTNode`, `StringBuffer`, `VectorSpline2D` (SVG) |
| 3 | `ByteMap(ByteMapHint)` | Anything else: an interactive hex view plus a **byte map** (bytes rendered as a `Gray8` raster) | `RasterTile2D` |

Detection order:

1. Fixed signatures at offset 0, longest first (for example the 12-byte JXL
   container signature before the 2-byte codestream marker `FF 0A`).
2. Structured containers: `RIFF` + form type (`WAVE`, `WEBP`, `AVI `), and ISO-BMFF
   `ftyp` + major brand (`avif`, `heic`/`mif1`, `qt  `, `M4A `, others → MP4).
3. Weak signatures with plausibility checks: an MPEG audio frame sync must have
   valid version and layer bits, BMP must have zero reserved bytes, and PE must
   point at `PE\0\0`.
4. Text: the first 4 KiB must be valid UTF-8 (a code point cut at the window edge
   is accepted) and free of control bytes. A BOM is skipped, then the leading
   syntax is classified. TOML is recognised by `[table]` or `key = value` lines,
   so `.suerice` files are not mistaken for Markdown despite their `#` comments.
5. Otherwise Tier 3. `ByteMapHint` carries the Shannon entropy in bits per byte
   (above 7.5 suggests compressed or encrypted data) and, when known, a binary
   signature label (ZIP, gzip, zstd, 7z, xz, ELF, PE, Mach-O, WASM, SQLite).

An empty stream is an empty plain-text document.

### 2.2 JPEG XL everywhere

JPEG XL is Sue's **default internal image format**: internal image and texture
caches default to `.jxl`.

| Use | Feature relied on |
| --- | --- |
| 120 FPS thumbnails of folders full of pictures | Progressive decoding. The DC pass (1:8 scale) is decodable from the first bytes, so a thumbnail never waits for the full file. |
| Multi-layer raster canvases | Native layers / extra channels; one `.jxl` per document |
| 32-bit float HDR 3D textures | Float samples and wide-gamut / HDR colour encodings |
| Importing existing JPEGs | **Lossless JPEG recompression**: about 20% smaller, with a `jbrd` box that reconstructs the original JPEG **bit for bit** |
| Undo history of raster edits | Tile cache of encoded tiles (§2.3) |
| `.suerice` assets | Wallpapers and icons shipped inside themes |

`JxlPipeline` is the codec-facing trait:

| Method | Purpose |
| --- | --- |
| `probe` | Parse the container or codestream header without decoding pixels |
| `decode(bytes, ProgressiveTarget)` | Decode to `DcPreview` (1:8), a given pass, or `Full`, into an `Rgba8` `RasterTile2D` plus `JxlImageInfo` |
| `transcode_jpeg_lossless(jpeg)` | JPEG → JXL with reconstruction data |
| `reconstruct_jpeg(jxl)` | JXL with `jbrd` → the original JPEG bytes |
| `encode_layers(layers, effort)` | Encode a layered canvas |

`probe` is implemented natively. It validates the container signature
`00 00 00 0C 'JXL ' 0D 0A 87 0A`, walks ISO-BMFF boxes (32-bit, 64-bit and to-EOF
sizes), recognises `ftyp`, `jxll` (level), `jxlc` (codestream), `jxlp` (partial
codestream with a 4-byte sequence index), `jbrd` (JPEG reconstruction), `Exif`,
`xml ` and `brob` (Brotli-wrapped boxes). It then decodes the codestream
`SizeHeader` after the `FF 0A` marker. That header is bit-packed least
significant bit first:

```text
small: Bool
if small:  ysize = (u(5) + 1) * 8
else:      ysize = U32(1 + u(9), 1 + u(13), 1 + u(18), 1 + u(30))
ratio: u(3)
if ratio == 0:  xsize = (small ? (u(5) + 1) * 8 : U32(…))
else:           xsize = ysize * {1/1, 12/10, 4/3, 3/2, 16/9, 5/4, 2/1}[ratio - 1]
```

`NativeJxlPipeline` is the pipeline Sue ships:

- **Decoding** uses the pure-Rust `jxl-oxide` decoder. The first frame is
  rendered to 8-bit samples in the image's encoding (sRGB for typical files), and
  gray, gray + alpha and RGB are widened to RGBA. `DcPreview` box-filters the
  full decode by 8; until the streaming decoder lands, `Pass(n)` decodes fully.
  CMYK images are reported as unsupported.
- **JPEG reconstruction** (`reconstruct_jpeg`) rebuilds the original JPEG bit for
  bit from the `jbrd` box through `jxl-oxide`, after checking
  `jpeg_reconstruction_status`.
- **Encoding** (`encode_layers`) is lossless modular encoding with the pure-Rust
  `zune-jpegxl` encoder, for one `Gray8`, `Rgba8` or `RgbaF32` layer of at least
  2×2 pixels. A test encodes and decodes a test card and checks every pixel.
- **Lossless JPEG recompression** (`transcode_jpeg_lossless`) still returns
  `JxlError::CodecUnavailable`: no pure-Rust JPEG→JXL transcoder exists yet.

`sue_io::ingest_bytes` turns any opened or dropped file into one entity, routed
by content: JPEG XL decodes through the pipeline, PNG and JPEG through
`zune-png` / `zune-jpeg`, all into `Rgba8` rasters; MP3, FLAC, WAV, Ogg Vorbis
and AAC / M4A decode through `symphonia` into `PCMFloat1D` (`probe_audio`
reads a file's tags and length without decoding it); text becomes a
`StringBuffer`; anything else, including media Sue has no decoder for yet,
becomes a `Gray8` byte-map raster. Each entity carries metadata (`bytes`,
`route`, `format`, size, decode time, colour and depth, codec and tags,
entropy, and the source path). For export, `encode_png` writes
compressed PNG; `encode_wav_as`, `encode_aiff` and `encode_flac` (with
`flacenc`) write WAV (16, 24 or 32-bit float), AIFF and FLAC; and
`decode_picture` and `encode_picture` read and write BMP, GIF, ICO, PNM, QOI,
TGA, TIFF and WebP through the `image` crate (`PictureFormat`).
`PICTURE_SAVE_TYPES` lists every picture format Sue writes (PNG, JPEG XL,
JPEG, WebP, TIFF, BMP, TGA, GIF, QOI) for a Save As type list, and
`encode_as` writes a raster as the one an extension names (JPEG over white,
JPEG XL losslessly).

### 2.3 Tile cache

`TileCache` keeps encoded tiles in memory under a byte budget, keyed by
`TileKey { layer, level, x, y }`, where `level` is a mip or progressive level.
Eviction is least-recently-used, ordered by a monotonic tick in a `BTreeMap`, so
`get`, `insert` and eviction cost $O(\log n)$. A tile larger than the whole
budget is refused rather than flushing the cache. `invalidate_layer` drops every
tile of an edited layer. Hits, misses and evictions are counted for the
diagnostics overlay. The cache stores opaque bytes; by default those bytes are
`.jxl`-encoded tiles.

---

## 3. Adaptive cross-platform window manager (`sue-wm` & `sue-platform`)

**Project resources.** A fill can resolve a named swatch in the same
arena. Only linked fills use that value. The palette has a project undo
stack and save cursor, separate from each canvas's history. An image
placement can resolve raw RGBA8 pixels by its source layer's entity id.
The placement retains its own mask and transforms. A missing source
falls back to its embedded copy from link time. Search results use the
current project and installed materials, with a virtualized result list.

**Image brushes.** Colored tip resources retain straight RGB alongside
coverage. Filtering uses premultiplied channels, avoiding color bleed
from transparent texels. The picture hash includes the RGB bytes only
when present. A recorded vector line references its own resources.
Image masks and erasers use the mask path. Dynamic nib thickness uses
the existing aspect parameter and the input samples recorded with it.
The two brush previews share a 4 MiB pixel cache with up to 96 entries.
Compare the settings and weak references to the registered tips to catch
same-name replacements. Only a miss needs to clone and render the tool.
See [brush files](docs/brush-files.md).

**Continuous input.** The stroke driver reuses packet buffers, evaluates
curves on bounded scratch space and drains taper samples from a queue.
A visibility sweep connects consecutive pen positions in the eye column
and includes the release packet. The layer editor records the old values
once at the end, including when a shortcut hid the panel.

**Image placement and deformation.** A canvas receives picture drops
in picture coordinates using the view at the release point. Resolve the
tile or window first, then place each decoded raster with an integer
layer offset. A batch of new layers shares one history step. A file
picker uses the page center. A browser drop carries its own release
point while all files are staged. Keep the cursor independent of reads.

The placed layer is immediately editable. Box, lattice and pin transforms
keep source pixels for Cancel. Before Apply, preflight changed extents
against 16,384 pixels per side and 48 Mi pixels per grown layer. A grown
raster and its offset are one undoable edit. Preview pins reuse their
silhouette and a padded texture during a drag. A one-row scan finds
occupied cells. Interactive pin spacing scales to bound the mesh to
32,768 squares.

The flat reader applies EXIF orientation, tracks displayed-axis DPI and
keeps supported source ICC bytes in `image.source_icc` for provenance.
Working pixels are sRGB after successful conversion. RGB matrix profiles
up to 1 MiB are eligible. Unsupported embedded profiles produce a notice.
Save asks before merging layers, baking a mask or re-encoding a JPEG.

**Palette history.** Compare a settled layout to its last observed
state, keeping up to 32 arrangements per workspace session. A changed
group, switch or size counts as a step. A tab activation, open menu or
lock change does not. The command bar and Quick Access take part in
the delayed file write but stay out of palette undo. The comparison
avoids building the workspace's text on each redraw.

**Moving palettes.** The dock lays out a prospective drop with the real
visibility rules. The preview and the commit share that layout. The Shift
modifier moves the source group's full tab order. A floating stack has
one rectangle per palette and a shared tab list. Only its active visible
member draws the window. The dock normalizes duplicate placements on load.
See [workspace files](docs/paint-workspace-files.md).

**Pen releases.** A short dwell at the end of a physical pen stroke
suppresses the synthesized flick in the brush worker. A finalization flag
follows queued packets. Replay uses the tip settings recorded for that
stroke. The distance threshold is measured on screen.

**Story text.** Story Editor keeps an independent draft for each text
entity. Imports compare entity id, source and the selected language's
prior text before staging. The edit checks for changed or locked layers.
The project carries the original, language drafts and readings under
`sue.paint.script.*`. Rasterization drops those properties, with Undo
restoring the original entity. They are private to the Sue project.

**Book production.** Display proofing keeps one presentation buffer and
updates dirty areas. A bidirectional CMYK printer ICC is session data.
Print, PDF, TIFF and Photoshop files share an output switch of their own.
The PDF writer streams page rasters and embeds a single shared profile for
ICCBased CMYK, with a separation for each page. Book
pages retain their DPI, trim and bleed. Print uses the sheet placement
shared with Print Settings. PDF and EPUB jobs share a snapshot of arena
data, flatten one page at a time, omit drafts and draw folios. A failed
page or a cancel before replacement leaves an existing book intact.
Each file in a sequence is replaced separately. This writer produces
raster pages and makes no PDF/X compliance claim.

**Saving during edits.** Each project write carries the history positions
of all open pictures and story scopes from the start of its transfer.
Completion marks those positions saved. Clearing history rebases a current
mark or invalidates a discarded one. Canceling the transfer leaves the
current destination unchanged.

**Named recovery points.** The shell streams a regular project plus a
checked record into a new `work/points/<id>.suepoint`. Creation and copy
use background transfers and exclusive new files. The list reads record
tails. Copy validates the selected payload and its arena. Rotation keeps
ten per full saved project path or first document id for untitled work.
It rechecks ownership immediately before removing an older point. The
current journal and the in-memory undo tree remain separate.

### 3.1 Platform isolation

`sue-platform` is the **only** crate allowed to touch OS-specific APIs
(`windows-sys`, `libc`, `jni`, `objc`, and so on). Everything above it talks to
the `PlatformHost` trait and the portable services next to it:

| `PlatformHost` method | Abstracts |
| --- | --- |
| `os`, `form_factor` | `OsFamily::{Windows, Linux, MacOs, Android, Ios, Web, Other}`, `FormFactor` |
| `capabilities` | `HardwareCapabilities`: logical cores, refresh rate, graphics API, GPU tier and vendor, memory, power source, touch, stylus |
| `paths` | `PlatformPaths`: config, data, cache and home folders, plus derived `rice_dir`, `packages_dir`, `models_dir` |
| `create_surface`, `resize_surface`, `destroy_surface`, `surface` | Window / swap-chain surfaces with logical size, scale factor and safe-area insets |
| `poll_events` | Drains `InputEvent`s |

| Service | What it does |
| --- | --- |
| `AudioOutput` / `AudioSink` | A `cpal` output stream fed from a lock-free ring (§3.5); `NullAudio` is a device-free clock for tests |
| `fs::{read, read_to_string, write, metadata, exists, is_file, is_dir, create_dir_all, remove_file, remove_dir_all, rename}` | The file calls everything above the platform makes: std's own on computers, phones and tablets; the page's files in the browser (below) |
| `time::{Instant, SystemTime, UNIX_EPOCH, since_start}` | The clock everything above the platform reads: std's, except in the browser, where std's panics and `web-time` reads the page's clock; `since_start` is a plain function for code below the platform that times its work (ingest) |
| `random_seed` | Random bits for `sue_core::seed_entity_ids` (the browser gives std's hasher no randomness) |
| `list_dir`, `hidden_by_os`, `write_atomic` | Sorted folder listings (Sue Paint's Batch import reads a whole folder), without dot files or, on Windows, the legacy junctions (`NetHood`, `PrintHood`, `Cookies`, `SendTo`, `Recent`, `Start Menu`, `Templates`, `Application Data`, `Local Settings`, `My Documents`); crash-safe writes (temporary file, sync, rename) |
| `copy_text` | The system clipboard (`arboard`; the browser's in the browser) for buttons such as Copy All; text fields copy and paste through `egui-winit` |
| `EguiPainter`, `TextureUpload` | Paints egui frames with `egui-wgpu` into the window or an offscreen texture; uploads image pixels the caller borrows from the arena straight into GPU textures (rule 5) |
| `open_url`, `reveal_folder` | The system browser (only `http` and `https`, validated by `web_url`; on Android through Sue's activity) and file manager |
| `update::{check_latest, plan, download, run_update, replace_appimage}` | Sue's own updates from GitHub releases (§5.5) |
| `pick_open_file`, `pick_save_file`, `pick_folder` | The system's own open, save and folder dialogs: every file Sue asks for goes through them. Each answers a `Picking`: `Chosen(path)`, `Cancelled`, `Failed(why)`, or `Waiting` on phones and tablets (below) |
| `poll_picks`, `deliver_picked_files`, `picks_busy` | The answers of pickers that run beside Sue (`PickNews`), the hand-back of files written to the paths they chose, and whether to keep polling; no-ops on desktops |
| `shown_place`, `shown_path`, `file_manager` | How to name a path to people: what they chose for a staged path (`ShownPlace`, a name and, where the system says it, a folder), else the path itself; and the file manager `reveal_file` shows files in (`Explorer`, `Finder`), `None` on phones and tablets, which hide "show it" actions |
| `stays_in_cache` | `true` for a path under the staging folder that stands for nothing people chose (beside an opened document's copy), so a write there never leaves Sue's cache; always `false` on desktops |
| `stylus::{pressure, source, tilt, eraser}` | A pen's pressure (0 to 1, while it touches), tilt (-1 to 1 each way) and eraser end where the window's touch events do not carry them, refreshed every frame from the `PenSource`: WinTab on Windows, Wayland's tablet-v2 or XInput2 on Linux and the BSDs, the page's pointer events in the browser (see "Pen tablets" below) |
| `stylus::{take_samples, Sample, SampleKind}` | The reading of each pointer event the host makes for a pen this frame (Wayland's tablet-v2), in order; `Sample::is_for` pairs one with its egui event by kind and position |
| `stylus::{take_pen_samples, PenSample, PenKind, PenSource}` | The pen's sample stream: one `PenSample` for each packet of every device that can draw (a WinTab, XInput2, Wayland or browser pen, the window's touches, a mouse), oldest first, with its place in the main window, its time (the device's own steps on Sue's monotonic clock, never backwards), pressure, tilt, twist, eraser end and `PenKind` (`Down`, `Move`, `Up`). An `Up` carries its place and time only; a mouse presses 1 while its main button is held; a touch without force has no pressure. Whoever takes a frame's samples has them; the rest go when the frame has run. The calls in the two rows above are readers of this stream, kept until the canvas draws from the samples |

Path resolution is a pure function of the OS and an injected environment lookup,
so it can be tested without touching the real environment:

| OS | Config | Data | Cache |
| --- | --- | --- | --- |
| Windows | `%APPDATA%\Sue` | `%LOCALAPPDATA%\Sue` | `%LOCALAPPDATA%\Sue\cache` |
| macOS | `~/Library/Application Support/Sue` | same | `~/Library/Caches/Sue` |
| Linux / other | `$XDG_CONFIG_HOME/sue` or `~/.config/sue` | `$XDG_DATA_HOME/sue` or `~/.local/share/sue` | `$XDG_CACHE_HOME/sue` or `~/.cache/sue` |
| Android / iOS | `<sandbox>/config` | `<sandbox>/data` | `<sandbox>/cache` |
| Web | `/sue/config` | `/sue/data` | `/sue/cache` |

Relative `XDG_*` values are ignored, as the XDG Base Directory specification
requires. On mobile, the sandbox root comes from the native runtime (for example
`Context.getFilesDir()` or `NSFileManager`).

On every desktop, `SUE_HOME` set to an absolute folder puts all three in
it (`config`, `data` and `cache`), for a portable copy, a test run or an
assistant whose sandbox cannot write the usual folders; the home folder
people's own files start in does not move, and a relative value is
ignored. Phones and the browser keep their sandbox.

Two hosts implement the trait:

- `HeadlessHost` has virtual surfaces and an injectable input queue. CI, the
  self-check, offscreen snapshots and remote scripting use it.
- `DesktopHost` opens one native window titled `Sue` (`winit` 0.30) with a
  `wgpu` 30 surface, sRGB where available and presented with vsync, and runs
  egui 0.37 on it: `egui-winit` turns OS events into egui input (mouse, wheel,
  keyboard, text and IME, the clipboard, file drops) and `EguiPainter` draws
  each frame. It fills `HardwareCapabilities` from the adapter and the
  monitor's refresh rate. The application builds every frame into egui's root
  `Ui` through `DesktopApp::ui`.

**More than one window.** Besides the main window an application lists
the windows it wants (`DesktopApp::windows`, each a `WindowSpec`: a key,
a title, a size and where on the desktop it opens, in the desktop's
pixels, since screens of different scales share no points). On a desktop each
becomes a system window of its own with Sue's frame, which can go to
another screen (`sue-platform/src/windows.rs`). All windows share one egui
context, so fonts, the theme and textures are shared; each window is an
egui viewport whose frame runs as a pass of its own (`DesktopApp::window_ui`)
with its own input, scale factor and surface. A window draws for its own
input, for its own motion, and when what it shows changed elsewhere
(`DesktopApp::revision`), never because another window drew; a dialog
belongs to the window that showed it. Closing one
(`DesktopApp::window_close_requested`) leaves the others. Where the system
has one window (`WindowSupport::One`: phones, tablets, the browser) the
shell draws the same content in a frame floating over the page. Applets
reach this through `ShellRequest::OpenView` and `SueApplet::view_ui`.
`HeadlessWindows` drives several windows without a screen for tests, and
`HeadlessHost` keeps each surface's events apart (`inject_into`,
`poll_events_of`).

**Pen tablets.** On Windows, X11 and in the browser a pen moves the
pointer, so its motion, tip and barrel buttons reach Sue as mouse events;
what else it measures comes per system into `stylus`. On Windows a WinTab
driver's packets (`wintab_pen`), drained every frame.

**The pen's sample stream.** Every source feeds one queue in `stylus`
(`Stream`), which keeps it sound whatever a driver sends: a source goes
down once before it moves touching and up once after, only a touching
sample has a pressure, and time never runs backwards. A WinTab packet
(`pkTime`, x and y on the tablet, tip pressure, orientation as tilt and
twist, its status for the eraser end), an XInput2 raw event and a browser's pen event do not say where
the pen is in Sue's window, so each is queued as a `Reading` and the
host's `stylus::Router` joins a frame's readings with the path the
pointer took in that frame (`CursorMoved` and `MouseInput` of the main
window): one sample for each packet, as far along the path as the pen
had travelled on its device when the packet was made, or evenly where
packets do not say. `DeviceClock` carries a device's millisecond stamps
over to Sue's clock, keeps their steps, survives a 32-bit wrap and lines
up again after a driver restarts. Pointer events of a frame without
packets are a mouse's samples, unless a pen spoke within a quarter of a
second, still touches or pressed the button being let go. Touch events
are samples as they come (the first touch to land; the others belong to
gestures); a pen heard both as a touch and through WinTab is in the
stream once, as the touch. A Wayland pen's pointer events are samples at
their tablet frame's time. For the readers that go by pointer events
(`take_samples`) the router queues, for each pointer event of a pen, the
reading of the packet made where that event is, so WinTab, XInput2 and
browser strokes take each point's own pressure too.

Under Wayland, winit 0.30 does not speak the tablet protocol (`tablet-v2`),
and a compositor sends a pen only to the client owning the surface under
it, as tablet events (or, in some compositors, as a mouse; under niri the
pen did nothing at all, issue #2). So `wayland_pen` reads tablet-v2 on
winit's own connection. Joining that connection takes winit's raw
`wl_display` pointer, the one `unsafe` call in Sue's own code outside the
Android and iOS entries: `sue_wayland::join` (`crates/sue-platform/wayland`,
a crate that relaxes rule 6's `forbid` to `deny` like `sue-android` and
`sue-ios`, approved by the maintainer on 2026-11-03 for this call only)
wraps it in wayland-backend's `Backend::from_foreign_display`, a guest
backend with its own event queue that never closes the display. Its safety
rests on the connection going first: the host drops the tablet in
`ApplicationHandler::exiting` and leaks it if it is still there when
`run_app` returns, a panic unwinding out of it included (caught with
`catch_unwind` only to leak the tablet, then resumed). Everything else is wayland-client's safe API, with the
backend, client and protocol versions winit uses. winit reads the socket
as always; `about_to_wait`, every frame and the watcher's wake dispatch
Sue's queue, and first read the socket themselves, but only after a
zero-timeout `poll` (rustix's, safe) says bytes wait: libwayland's
`wl_display_read_events` waits for every other prepared reader of the
display (the Vulkan driver's presenting thread, sharing winit's
`wl_display`) to read too, so a read begun on an empty socket could
stall the loop. A wake that brought winit nothing of its own (tablet
events only, on Sue's queue) never reaches the loop, so while the loop
sleeps (`Step::Wait` or `WaitUntil`) `wayland_pen::Waker` arms a thread
that waits on a duplicate of the socket's descriptor with `poll` alone
(nothing of libwayland's, so it takes no events from anyone) and sends
the loop an `EventLoopProxy` wake once it is readable; `user_event`
then polls the tablet and redraws. It wakes once per sleep, costs nothing
while idle, ends on a closed socket, and goes with the tablet (a stop
socket ends its wait). Its state machine is `tablets::Watch`. These
three findings (the lost wake, the stalling read and per-event samples
below) come from mahesh-labs' fork, tested on a Huion Kamvas 22 Plus
under KDE Plasma 6.
The tablet manager is bound at the lower of the compositor's version and
the one Sue's protocol tables know (a higher one would let the compositor
send events Sue cannot parse, ending the whole connection), seats at
version 1, and every tablet, tool, pad, group, ring, strip and dial the
compositor announces is accepted. A tool's events are gathered up to each
`frame` and turned by `tablets::PenTrack` into pointer events for the
surface it is over: coming near and moving are `PointerMoved`, the tip the
primary button, `BTN_STYLUS` the middle and `BTN_STYLUS2` the secondary
button, going away `PointerGone` (letting go of anything still held). The
main window's go into its egui input, scaled from logical pixels to points;
other windows' wait in `wayland_pen::events_for` for the viewport windows
to take them. Pressure (0 to 65535), tilt (degrees, as -1 to 1 of 90) and
an eraser tool go to `stylus` as `PenSource::WaylandTablet`; a lifted tip
keeps its last pressure until a frame has drawn the stroke's end. Each
pointer event also carries the reading of its own moment
(`tablets::Reading`: pressure while touching, the pressure before a
lift on the release, tilt, eraser), queued as a `stylus::Sample` beside
the egui event in the same order (`stylus::take_samples`, cleared after
each frame), so a stroke takes each point's own pressure instead of the
frame's last; a frame that only changes a touching tip's pressure or
tilt moves it in place. A tool
near Sue's surface shows the cursor the mouse would: the compositor's
cursor-shape-v1 (bound like the rest, at the lower version) gives the tool
a shape device, set with the `proximity_in` serial to the named shape for
egui's cursor of the last frame over the main window (no cursor at all
when egui hides it, the default over other windows), and again whenever
egui's cursor changes. A compositor without cursor-shape-v1 keeps its own
tablet cursor; drawing a cursor image of Sue's own (a `wl_shm` surface) is
left out.

Before the event loop opens (`tablets::display_server`), Sue stays on
Wayland unless a pen tablet is in the kernel's device list
(`/proc/bus/input/devices`, readable by every user: a device with
`BTN_TOOL_PEN` and `ABS_PRESSURE`), an X server is reachable (`DISPLAY`)
and a short connection of its own finds no tablet-v2 global: then XWayland,
which speaks it and hands the pen to X11 programs as an XInput2 device that
also moves the pointer. `SUE_DISPLAY_SERVER=wayland` or `x11` chooses by
hand. Under X11
or XWayland, `xinput_pen` opens a second X11 connection (the pure Rust
`x11rb` winit already uses), selects raw XInput2 motion and button events
of every device on the root window (they arrive over any window and while
a button is held, and cannot clash with winit's own selections), finds
the pens by their `Abs Pressure` valuator (`Abs Tilt X` and `Y` for tilt,
"eraser" in the device name for the eraser end, touch screens left out),
lists them again when devices come and go, and drains the queue every
frame. Pressure counts while the tip's button is down, or before one is
seen, while it is above 0. Tilt is read in degrees as under Wayland
(`tablets::lean`): a signed axis within 90 is degrees (libinput's -64 to
63), a wider signed one with a resolution is radians times it, anything
else spans 60 degrees each way; a newly listed pen starts from its tilt
axes' current values.

**GPU choice.** The window draws on the GPU picked by `display.gpu_preference`
(`GpuPreference`). `auto`, the default, uses the GPU that drives the display: on
Windows the adapter DXGI lists first (which also follows the per-app choice in
the Windows graphics settings), matched by vendor and device id through the
first backend `wgpu` itself would choose; elsewhere the integrated GPU, which
drives the screen on most laptops. `integrated` and `discrete` map to `wgpu`'s
`LowPower` and `HighPerformance`. The rule decides the idle cost: when one GPU
draws and the monitor hangs off another, Windows copies every presented frame
between adapters, and that path kept a time-critical driver thread spinning at
a full core while Sue slept at 0 FPS (measured with an AMD integrated GPU
drawing for a monitor on an NVIDIA card; on the display GPU the same idle
window used 0.3% of one core). The value is read from the rice file before the
window opens, so a change applies after a restart. Offscreen rendering
(snapshots, tests) uses the integrated GPU, since nothing is presented.

**Frame pacing (the event loop).** `run_desktop(app, options)` drives a
`DesktopApp`. Every time the loop is about to wait (`about_to_wait`) it combines
two questions: the application's `FramePacing`, and when egui wants its next
frame (`repaint_delay` of the last frame: zero while a widget animates or the
shell called `request_repaint`, the caret's blink
time while a text field has focus, never otherwise).

| Answer | Loop step |
| --- | --- |
| `Animate { target_hz }`, or egui's repaint is due | Request the next redraw now when vsync paces it; with a lower cap, wait for the next frame slot after the last frame |
| `WakeAt(t)` or a later egui repaint | `ControlFlow::WaitUntil` the earlier one; a due `WakeAt` runs `DesktopApp::timer`, which redraws only if it asks to |
| `Sleep`, and egui wants nothing | `ControlFlow::Wait`: no frames and no CPU until input arrives |

The loop never requests a redraw from inside the redraw handler (some platforms
drop such requests); it does so from `about_to_wait`, so an animation started by
a click keeps its frames coming with no further input. Input events ask for one
redraw each; `egui-winit` also reports the redraw event itself as needing a
repaint, and the loop ignores that one, or it would draw forever. Closing the
window asks the application first (`close_requested`), which can show a
confirmation, and `exit` lets it save before the loop ends.

### 3.2 Form-factor topologies

| `FormFactor` | Input model | Geometry |
| --- | --- | --- |
| `Desktop` | Mouse + keyboard, keybinds from rice | The top bar is 28 points tall |
| `Tablet` | Stylus pressure curves ($p' = p^{\gamma}$), larger targets | The top bar is at least 44 points tall. Studio shares the desktop dock and folds columns as space runs out |
| `Mobile` | Touch | The top bar is at least 52 points tall, for 44 point buttons; Sue START's cards narrow; Sue Paint moves its palettes into bottom sheets |

Classification follows Android's resource-qualifier convention: on a mobile OS, a
smallest screen side of **at least 600 dp** is a tablet (`FormFactor::classify`).
Desktop operating systems are `Desktop`.

People can override it: `display.interface` (`auto`, `desktop`, `tablet`,
`phone`) goes through `FormFactor::chosen` before the shell lays out or hands
`ShellView::form_factor` to applets, so a phone can run the desktop layout and
a desktop the touch ones. `Shell::form_factor` is that one path: the shell's
layout, Sue START and every `ShellView` read it, so no studio has code of its
own for the switch. Settings (Display, Interface) sets it, an undoable rice
edit that the shell takes at once. On a desktop, `Shell::shape_window` makes
the window 9 to 16 when the phone layout comes and gives it its size back when
that goes; `main_window_commands` (`sue-platform`) keeps a window of a new size
on its screen. Input stays what the device has: mouse and keyboard keep
working in the touch layouts. Every form factor has the same structure: the top
bar with the Sue button, the page (Sue START, a studio or a tool) across the
whole width. Sue Paint draws its own phone layout
(`phone.rs`: its row of 44 point buttons in the top bar after the Sue button, a
bottom bar of them, palettes and menus as bottom sheets) and, on tablets, docks
the tool strip and layers and iconizes the rest. Two-finger pan, pinch and turn come from egui's
`multi_touch`; a second finger takes back the stroke the first began (the
stroke is finished and undone, so no half stroke stays), and short two- and
three-finger taps undo and redo.

**Phones and tablets.** `sue-platform` builds for Android and iOS with the
desktop-only crates (`arboard`, `rfd`, `open`, `audio_thread_priority`) left
out by target. On Android, `crates/sue-platform/android` is a `cdylib` whose
items are the exported `android_main` and `java` (the `unsafe_code` lint is
relaxed there from `forbid` to `deny`, with an audited `allow` on each,
approved by the maintainer on 2026-10-28 for the entry and on 2026-10-29 for
`java`, which wraps the raw JNI pointers of Java's VM and the activity once);
it hands the `AndroidApp`, the VM and a global reference to the activity to
`sue_platform::android` and runs `sue::run_window`, the same
app the desktop executable runs, then ends the process, because a window's
event loop can be made once per process. The host:

- lays egui out in the content rectangle Android reports (`raw.screen_rect`),
  so nothing hides under the system bars (the app theme opts out of forced edge
  to edge);
- tries Vulkan alone and then OpenGL ES alone, since an Android window takes
  only one graphics API;
- drops the surface on `suspended` and makes a new one on `resumed`, skipping
  resizes in between;
- keeps config and data in the app sandbox (`internal_data_path`).

iOS uses the ordinary executable in an app bundle; its sandbox is `HOME`.
egui lays out over the whole window there (`egui-winit` takes winit's outer
size), and the host shrinks `raw.screen_rect` from the bottom by
`sue_ios::keyboard_inset()`, the points the on-screen keyboard covers. That
crate observes `UIKeyboardWillChangeFrameNotification` and
`UIKeyboardWillHideNotification` on the main queue with blocks (approved by
the maintainer on 2026-10-29), keeps the keyboard's end frame in screen
coordinates, and converts it into the key window's coordinates when asked,
so a window that does not fill the screen (Slide Over, Stage Manager) loses
only the part the keyboard really covers. A keyboard that floats or is split
on an iPad, or does not reach the window's bottom edge, covers nothing, as
UIKit's keyboard layout guide counts it (`cover.rs`, tested on every
system). The keyboard moves with no winit event, so `about_to_wait` compares
the inset with the last frame's (`SurfaceInfo::safe_area.bottom`) and
redraws when it changed.

**File pickers on phones and tablets.** Desktops show `rfd`'s dialogs, which
block until they close. Android and iOS show the system's own picker beside
Sue: it answers later, and the place chosen is not a path Sue can write.
`sue-platform/src/picks.rs` bridges both with one engine, `Picker<S: System>`,
over a small `System` trait (show, answer, name, copy in, copy out, make a
document in a folder, export), so the whole flow runs headless in tests with a
stand-in:

- a pick answers `Picking::Waiting`; the runtime keeps the `FilePick`, wakes
  every 200 ms while `picks_busy`, and turns the answer from `poll_picks` into
  `ShellRequest::Picked`, the same request a desktop dialog makes;
- a chosen file is *staged* under `<cache>/picked/<n>/<name>`, keeping the
  name the system shows (it says the format): an opened document is copied
  there on a worker thread and that copy's path is the answer;
- `deliver_picked_files` (after every `serve_requests`) compares each staged
  file's size and time of change with the last hand-back and copies a written
  file back on a worker thread; hidden files (`write_atomic`'s temporaries)
  are skipped, and a failure comes back as `PickNews::Failed`;
- the staging folder is emptied when Sue starts, since what it held stood for
  places of the last run;
- each staged path whose writes reach a place (Android's documents and
  folders, iOS's exports) remembers what people chose, a name and a folder
  (`System::folder`), and a file made in a chosen folder is in that folder.
  `shown_place` answers it, so messages never print Sue's cache. Android's
  folder is read from the content URI alone: the device's storage
  (`primary:Download/Comics/a.png` is in `Download/Comics`, `home:` is
  Documents) and the Download folder; other apps' documents have none. An
  iOS place is in the folder that holds it, unless that is the top of a
  place in Files;
- every other path under the staging folder stands for nothing people chose
  (a new file beside an opened document's copy: Android granted only that
  document, and iOS's copy is Sue's own), so writes there stay in the cache.
  `stays_in_cache` says so, and what would write there asks for a folder
  first through `FilePick` (Sue Paint's batch conversion, when it comes).

| | Android (`android::Documents`) | iOS (`ios::Files`) |
| --- | --- | --- |
| Reached through | `SueActivity` (`packaging/android/java`), a `NativeActivity` subclass with no native methods, called with `jni` 0.21's safe API on a `GlobalRef` the launcher makes: `showPicker`, `takePicked`, `displayName`, `copyIn`, `copyOut`, `createIn` and `listIn`, strings in and out (approved by the maintainer on 2026-10-29) | `sue-ios` (`crates/sue-platform/ios`): a `UIDocumentPickerDelegate` class and the calls that show the picker over the key window's topmost view controller |
| Open | `ACTION_OPEN_DOCUMENT` (MIME types from the extensions, any file when one is unknown); the copy's writes go back to the document | `initForOpeningContentTypes:asCopy:` with `UTType`s from the extensions; the copy is Sue's own |
| Save | `ACTION_CREATE_DOCUMENT` asks first; every write to the staged path (`Ctrl+S` too) goes to the document (`"wt"`, else `"w"`) | The staged path is the answer at once; once written, `initForExportingURLs:asCopy:` asks where it goes, each time |
| Folder | `ACTION_OPEN_DOCUMENT_TREE`; the tree's top-level files are copied in first on a worker thread (`listIn`, at most 500, hidden ones left out) and each written back to its own document; each new file written in the staged folder becomes a document in the tree (`createDocument`), then is updated in place | The folder's own path, with security-scoped access started |

**The browser.** `sue-platform` also builds for `wasm32-unknown-unknown`,
with the desktop-only crates left out by target and everything that
touches the browser in `src/web/` (`page.rs`, `store.rs`) and behind
`cfg(target_arch = "wasm32")` in the host. It needs only static files
(`packaging/web`): no server and no wasm threads, which would need the COOP
and COEP headers that static hosts such as GitHub Pages cannot send. The
host:

- draws on the page's `<canvas id="sue">`, which the page sizes to the
  window, through winit's web event loop (`EventLoopExtWebSys::spawn_app`,
  so `run_desktop` returns at once);
- opens the GPU without blocking, which the browser forbids: the window
  opens in `resumed`, an async task reads the page's saved files and opens
  WebGPU where the browser has it (`wgpu::util::new_instance_with_webgpu_detection`
  decides before the canvas is touched, since a canvas takes one kind of
  drawing) and WebGL2 otherwise, and a winit user event (`Wake::Ready`)
  brings the GPU back to the loop, which then makes the host and starts the
  application; a failure, or a panic later, shows on the page's loading
  screen;
- keeps files in a `Vfs` (`src/vfs.rs`, plain Rust and tested everywhere),
  an in-memory tree of files and folders under `/sue`, which `fs::*`,
  `list_dir` and `write_atomic` reach; whatever is written under
  `/sue/config`, `/sue/data` and `/sue/documents` (settings, autosaves,
  documents) is put into IndexedDB (database `sue`, store `files`, keyed by
  path) as it is written and read back before Sue starts, so it survives a
  reload; caches and staged files stay in memory;
- picks files like a phone: `pick_open_file` and `pick_folder` click a
  hidden `<input type=file>` (`webkitdirectory` for folders; its `cancel`
  event answers `Cancelled`) and answer `Waiting`; the chosen file's bytes
  are staged under `/sue/picked/<n>/<name>`, and that path is the answer;
  `pick_save_file` uses the File System Access API's `showSaveFilePicker`
  where the browser has it (Chrome and Edge) and answers with a staged path
  once it closes, else answers a staged path at once; `deliver_picked_files`
  hands every staged file Sue wrote since the last call back, into the
  chosen file (`createWritable`) or as a download (a `Blob` and an
  `<a download>`), so an opened file saved again downloads too;
- turns files dropped on the page (the page's `drop` event, which winit's
  web backend does not report) into staged files egui gets as
  `dropped_files`, so the shell opens them as it opens dropped files on a
  desktop;
- carries the clipboard through the browser's own `copy`, `cut` and `paste`
  events (egui-winit's clipboard shortcuts are off): winit keeps every key
  from the browser, so a capture listener lets Ctrl or Cmd with C, X or V
  through for that one key, and `CopyText` output goes to
  `navigator.clipboard.writeText`;
- plays sound through `cpal`'s Web Audio host, on the browser's own audio
  thread; seeds entity ids from the page (`random_seed`); runs background
  work where it is asked for, and the font scan finds nothing, so text
  uses the bundled Inter and Hack;
- counts as a tablet or phone (by the shorter side of the screen) when
  touch is how the page is used (touch points and no fine pointer), else
  as a desktop (`FormFactor::for_browser`); a phone whose user agent no
  longer says it is mobile (Request Desktop Site) is a desktop, while a
  tablet stays a tablet whatever its user agent says, since tablets ask
  for desktop sites by default;
  `OsFamily::Web`, and `GraphicsApi::WebGpu` or `Gles` (WebGL2).

`packaging/web/build.sh` builds the `web` profile (`opt-level = "s"`, fat
LTO, one codegen unit), runs `wasm-bindgen --target web` (of the version in
`Cargo.lock`) and `wasm-opt -Os`, and writes `dist/web/`: `index.html`
(the canvas, a loading screen, and a message when the browser has neither
WebGPU nor WebGL2), `image-drop.js`, `sue.js`, `sue_bg.wasm` and `icon.png`, every path
relative. The Web workflow (`.github/workflows/web.yml`) builds it on every
push to `main` and commits it into the `try/` folder of the `gh-pages`
branch, leaving the rest of the site alone; CI checks and lints the wasm
build on every push and pull request.

Browser drops with files go to the platform file reader unchanged.
When there are only strings, `image-drop.js` reads them during the event.
An image inside a link takes precedence over the link. The browser
fetches the resource without credentials or a referrer, subject to CORS.
The bridge limits linked files to 128 MiB and waits up to 25 seconds for
the download. It dispatches a file at the original client coordinates
so the active applet handles it. A failed link keeps those coordinates
for an image paste or a file selection until dismissed. The active
studio routes dedicated formats through `studio::canvas_import`.
SVG drawing files keep their vector import path. Embedded SVG icons
are decoded as isolated images. Single-file models can be imported
directly. Linked textures and model sidecars need to be available
to the reader. Dropping an action set imports it without playback. Run
`python packaging/web/test_image_drop.py dist/web SAMPLE_PNG OUTPUT_DIR`
with Playwright Chromium and Pillow to check a linked image in a local
fixture. Use a high contrast sample at least 500 by 270 pixels. Add
`--recover paste` or `--recover choose` to test a blocked read.

**Packages.** `packaging/` has a script per system: for Windows a portable
zip, an `.msi` (WiX, with Sue's icon on its pages and its Start menu
shortcut) and a setup `.exe` that wraps the `.msi` and carries the icon
itself; a Linux tarball, `.deb`, `.rpm` and AppImage (also buildable in
Docker from any system); a universal macOS app and disk image; an unsigned
iOS `.ipa` and a simulator build; and an Android APK for arm64, armv7 and
x86_64 linked, aligned and signed with the SDK's own tools (no Gradle), with
an adaptive launcher icon. Every Linux package names its desktop entry and
icon after the app id `io.github.MagiGun.Sue` (`sue_wm::brand::APP_ID`),
which the window also reports (Wayland's app id, X11's `WM_CLASS`), so the
desktop shows the icon on the window. On Windows `sue-platform` sets the
window's small and big icons from the one built into `Sue.exe` and shows
the window only after its first frame: the taskbar asks a newly shown
window for its icon once, and a window still starting up answers too late. The CI workflow runs
the four checks on Windows, macOS and Linux and builds Android and iOS; the
Release workflow builds every package on a `v*` tag and publishes them with
checksums.

### 3.2.1 Design tokens

Every size and color the interface draws comes from the tokens in
`sue_wm::ui::tokens`; widgets never hardcode their own.

- Type: one family, Inter (`sue_wm::fonts`), and Hack for code.
  `TextRole`: Caption 12 Regular (line 17), Body 13 Regular (18),
  BodyStrong 13 Medium (18), Title 15 Medium (21), Heading 20 SemiBold
  (28), Display 28 SemiBold (36), Mono 12 Hack (17). Nothing is smaller
  than `MIN_TEXT_SIZE` (12) except the brush size numbers
  (`BRUSH_SIZE_NUMBER`, 11). Text in a row is centered by its capitals
  (`cap_centered_top`), so labels and values share a baseline.
- Space: `Space` P2, P4, P8, P12, P16, P24, P32, P48.
- Densities (`Density`): control height, icon button and row are 24 in
  Compact (palettes), 28 in Regular (dialogs, settings) and 44 in Touch;
  icons 16 (22 on touch); number boxes 64 and 80.
- Bars: menu bar 28, command bar 32, dock tab strip 26, canvas tab strip
  28, dialog title bar 36, tool column 40 (buttons 32, icons 20), scroll
  bars 8.
- Radii (`Radius`): Xs 2 (checkbox, slider thumb, menu rows), Sm and Md 3
  (controls), Lg and Xl 5 (cards, menus, dialogs, notices). Bars, panels,
  tabs and list rows are square. There are no pills.
- Lines: a hairline is one physical pixel (`hairline_width`); the focus
  ring is one point of `border_active` inside the control. Rect edges,
  hairlines and text origins are snapped to physical pixels (`snap`,
  `snap_rect`), so 125 and 175 percent stay sharp.
- Elevation: only floating surfaces (menus, popovers, notices) and modal
  dialogs cast the one shadow; everything else is flat.
- Colors: two presets, Gray and Dark Gray, tested to keep text on panel
  at least 9 to 1, muted text 5 to 1, disabled text 3 to 1, hairlines 1.25
  to 1 against both neighbours and the chosen fill 1.5 to 1 on the panel.
- Scale (`sue_wm::scale`): Auto by default (under 1200 logical pixels of
  monitor height 100 percent, under 1800 125, else 150), or 100 to 200;
  Ctrl+Alt+= and Ctrl+Alt+- step it (Ctrl+Alt+0 stays Sue Paint's 100
  percent view; Auto is chosen again in Settings).

### 3.3 Layout solver

`solve_layout(&LayoutRequest) -> LayoutSolution` is a pure function. It names
every region in screen points: the top `bar`, the `sue_button` square at its
left and the `menus` after it, the `page` and the `status` bar.

```text
┌────────┬──────────────────────────────────────────────────────────────────┐
│  Sue   │ File  Edit  ...  (the open studio's or tool's menus)             │ bar
├────────┴──────────────────────────────────────────────────────────────────┤
│                                                                           │
│              the page: Sue START, a studio or a tool                      │
│                                                                           │
└───────────────────────────────────────────────────────────────────────────┘
```

- **Inputs:** viewport, safe-area insets, form factor and `LayoutMetrics` (the
  bar's height).
- **The bar** is 28 points tall on a desktop, at least 36 points on
  a tablet and 52 on a phone (`bar_height`); the Sue button is as wide as the
  bar is tall (12 points wider on a desktop).
- **Invariants (tested):** the bar and the page stack without gaps, the page has the whole width, the Sue button sits in the top left
  corner, safe areas keep the bars clear of notches, and a tiny window still
  lays out in order.

### 3.4 Hybrid render scheduler

Sue redraws **only when something changed**:

```rust
pub enum RenderDemand { Sleep, ActiveFrame { target_hz: u32 } }
```

`FrameScheduler` collects damage rectangles (merged by union) and an "animating"
flag. With no damage and no running animation it reports `Sleep`. The frame-rate
target comes from the active `HardwareProfile`:

| `HardwareProfile` | Frame cap | Shader passes | Blur | Graphics path | Canvas composited on (auto) |
| --- | --- | --- | --- | --- | --- |
| `HighRefresh` | display rate (240 Hz+) | 8 | yes | Vulkan / DX12 / Metal, multi-pass | GPU if measured faster |
| `Balanced` | 60 | 4 | yes | Vulkan / DX12 / Metal | GPU if measured faster |
| `LegacyLowSpec` | 30 | 0 | no | OpenGL / GLES | CPU |
| `MobileBatterySaver` | 30 | 1 | no | GLES / Vulkan / Metal | GPU if measured faster on Vulkan or Metal |

The last column is `display.gpu_compositing` left at `auto`: with
Vulkan, Direct3D 12 or Metal, unless the profile is `LegacyLowSpec`, a
short measurement once a launch (`composite::gpu_probe`) decides; the
CPU on OpenGL, WebGL2 and without a GPU (see "The canvas on the GPU").
A picture with a 3D layer asks less of the GPU, on any profile. `on` uses
any GPU.

`HardwareProfile::recommend` picks a profile from `HardwareCapabilities`:
low-power mode becomes `MobileBatterySaver`; a software or legacy GPU, or at most
2 cores, becomes `LegacyLowSpec`; 120 Hz or more with a high-end GPU becomes
`HighRefresh`; otherwise `Balanced`. There is no setting for it.

**Pacing in the runtime.** The runtime answers the host's pacing question from
these facts, in order:

1. Something asked egui for the next frame (a stroke, a progress bar):
   `Animate`.
2. Within `WmConfig::SETTLE_GRACE` (300 ms) of the last change: `Animate`.
3. Timed work is pending: `WakeAt(earliest)` for the next audio top-up while
   something plays (every 40 ms), a burst of typing to close into one undo step
   (`TYPING_PAUSE`, 900 ms), or the last notice's time running out.
4. Otherwise `Sleep`: 0 FPS and no CPU. A focused text field still blinks its
   caret through egui's own repaint delay (`WmConfig::CARET_BLINK`, 530 ms).
   The rich text editor's caret asks egui
   for one frame at each turn of its blink, and for none once it has rested
   `sue_type::caret::BLINK_FOR` (10 s).

Each frame measures real elapsed time, `dt = now - last_frame` clamped to
$[0.0001, 0.05]$ s; the first frame after sleeping advances by one nominal
frame. The self-check drives the whole shell through real egui frames and
asserts that a page clicked open in Sue START is in place at once, and that
afterwards neither the runtime nor egui asks for a frame.

**No interface motion.** Pages, windows, menus, dialogs, sheets, notices,
tabs and the palette appear and go at once: nothing slides, fades, springs
or eases. What still moves says something: a progress bar or spinner while
work goes on, and the canvas following the pen.

**Painting.** egui tessellates every frame and `EguiPainter` draws it with
`egui-wgpu`. Images (pictures, Sue Paint's layers) are uploaded from the arena's own bytes into
native textures by key and version: a layer's version is its `revision`
metadata, bumped by every stroke and by undo and redo. Textures no frame used
are freed. Every image texture has mip levels as well, which a small blit
pipeline fills again after each upload and each layer change. Whenever a
picture appears smaller than its size (a zoomed-out canvas, a thumbnail), it
is read through those levels, so each screen pixel averages the picture
pixels it covers and thin lines keep an even weight. The blits treat the
texture as sRGB and so average in linear light; devices without view formats
(the GL and WebGL backends) average the stored bytes instead, and the levels
are laid out alike in both cases. Zoomed-in pixels still read the base level
with the nearest filter, keeping painting at 800% as sharp as before.

**Messages.** There is no status bar: every message is a notice
(`Shell::notify`), the newest at the bottom of the page.
A file written anywhere (`cx.saved(path, note)`, `ShellRequest::Saved`) is
reported with its name, a note and its folder for at least ten seconds; its
Show in Folder runs `reveal-file:<path>`, which shows the file
selected in Explorer or Finder (`sue_platform::reveal_file`), or its folder
elsewhere. A staged file reads as what people chose (`shown_place`), and
where there is no file manager (`file_manager()` is `None`) the notice
has no button.

### 3.5 Real-time audio thread isolation

The device callback runs on the audio backend's real-time thread and
**MUST NOT** allocate, lock, log or make syscalls. `AudioOutput` meets that
with a single-producer, single-consumer ring of `f32` samples stored as atomic
bit patterns (safe Rust, no `unsafe`): the UI thread pushes, the callback pops,
and a flush index lets the producer drop queued audio after a seek without a
lock. Volume is an atomic gain applied in the callback, so it takes effect at
once. A paused stream is stopped at the device and costs no CPU.

```text
UI / arena ──(SPSC ring: interleaved f32 samples)──► audio callback
audio callback ──(atomics: frames played, underruns)──► UI
```

`AudioConfig` takes the device from rice (`audio.output_device`) and asks
for 48 kHz (falling back to the device's rate) in buffers of 512 frames
(used when the device accepts a fixed size), with real-time priority, which
registers the callback thread with the OS real-time scheduler
(`audio_thread_priority`: MMCSS on Windows) on its first call and reports
whether the OS granted it. The stream opens when something first plays and
reopens when its settings change. The shared `Transport` (Sue Paint's
animation sound uses it today) plays a `Clip` whose `ClipSource` is an arena
entity or a `Shared<PCMFloat1D>` held outside the arena (a mix made on the
fly, which is not project data); it tops the ring up every 40 ms from the
next slice of the clip, resampled linearly to the
device rate; the ring is the device boundary, like a texture upload. A DAW graph
will run on the same ring discipline.

### 3.6 Applets, the Launchpad, Sue START and the top bar

Every studio, tool and window implements `SueApplet`:

```rust
pub trait SueApplet: Send {
    fn manifest(&self) -> AppletManifest;   // id, name, summary, role, icon, order
    fn rice_declarations(&self) -> Vec<RiceDeclaration> { Vec::new() }
    fn accepts(&self, entity: &Entity) -> bool { false }            // what it works on
    fn templates(&self) -> Vec<FileTemplate> { Vec::new() }         // the Sue menu's New
    fn create(&mut self, key: &str, cx: &mut AppletContext<'_>) {}
    fn focus(&self) -> Option<EntityId> { None }                    // what the page works on
    fn bar_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {}  // its menus, after the Sue button
    fn page_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {} // its page
    fn window_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {}
    fn tick(&mut self, cx: &mut AppletContext<'_>) -> Tick { Tick::default() }
    fn commands(&self) -> Vec<PaletteEntry> { Vec::new() }
    fn command(&mut self, name: &str, cx: &mut AppletContext<'_>) -> bool { false }
    fn navigate(&mut self, target: &str) -> bool { false }        // e.g. a Settings page
    fn captures_keys(&self) -> bool { false }                      // e.g. recording a shortcut
    fn picked(&mut self, pick: &FilePick, path: &Path, cx: &mut AppletContext<'_>) {}
    fn sue_actions(&self, focus: Option<&Entity>, current: bool) -> Vec<SueAction> { Vec::new() }
    fn take_entity(&mut self, purpose: &str, entity: EntityId, cx: &mut AppletContext<'_>) {}
    fn opens_file(&self, path: &Path) -> bool { false }
    fn reserved_keys(&self) -> Vec<Keybind> { Vec::new() }
    fn settings_page(&self) -> Option<SettingsPage> { None }       // its own page of Settings
    fn setting_choices(&self) -> Vec<(String, Vec<Choice>)> { Vec::new() }
    fn thumbnail(&self) -> Option<Thumbnailer> { None }             // card pictures of its files
}
```

The **role** decides where an applet lives. A `Studio` is a whole workspace
for making something (Sue Paint, the one workspace for now); a `Tool` does a focused job on a
file or an entity (Sue ships none of its own; a package may add one). Both
fill the **page** under the top bar (`page_ui`) and put their menus in the
bar after the Sue button (`bar_ui`), so a tool opens exactly like a studio.
A `Window` (Settings) floats over the page. There are no side panels.

Three hooks let applets reach Sue START and Settings without the shell
naming them; each does nothing until an applet fills it. `settings_page`
and `setting_choices` give Settings an applet's own page and its live
choices (a choice can show grayed out). `thumbnail` hands Sue START a
`Thumbnailer`, how the studio turns one of its files into a card picture
in the background. (The Hub's places, `hub_places`, `hub_ui`, `HubPlace`
and `ShellRequest::HubPlace`, went with the Hub in 0.0.9.)

**Which applets Sue registers** is decided in one place,
`bins/sue/src/applets.rs`. Sue is one application with one workspace (Sue
Paint) for now. Sue Writer and Sue VE are no longer studios: what is
left of them is their engines (`sue-writer`, `sue-ve`), which nothing
registers.

**The files browser** (`sue_wm::files`) lists the work Sue remembers as
cards, for one studio or for several: `items(work, studios)` takes each
studio's Sue projects (by the studio they were last worked on in), the
other files it takes (`Studio::opens`, or else the files last worked on
in it) and its kept work; `shown` filters them by shelf (all, favorites,
a label), type, studio and search, and sorts them. `projects_ui` draws
the page (labels, search, type chips, a studio chip each when more than
one studio shows, the toolbar, the cards), `project_popup` what one
project is, `transfers_popup` the Data Transfers; the host does what
the returned `Event`s ask. `Thumbs` makes the cards' pictures on a
background job, kept until the file changes: a `.sue` file's own
preview (its `THMB` part, read without decoding the document) first,
else the `Thumbnailer` of the studio whose work it is
(`Thumbs::set_maker`), else the picture formats `sue-io` reads. Sue
START uses `Thumbs` for its cards. `browse` takes a `Browse`:
`compact` (labels as chips over the cards, a toolbar of sort and view)
and `drawn`, where each card (`Spot::Card`) and kept work's Recover and
Discard were drawn; cards are `ui::ThumbnailCard`s and rows
`ui::ListRow`s, so their text ends before their buttons.

**Sue START** is a page in `shell/hub.rs`. The outside command remains
`ShellRequest::Hub`. On first launch `Shell::boot` follows
`launchpad.open_at_launch` even with no recents. An explicit page or
file request takes precedence. Draw opens the first studio without
creating a canvas, and New and Open run the existing file commands.
The rail includes Recovery Points and scrolls in short windows.

In `shell/hub/welcome.rs` studios supply `FileTemplate::canvas` for
the preset grid. Keep the catalog of studies separate. Opening START
should never evaluate a study or request its thumbnail.
`Shell::start_templates`,
`Shell::start_buttons` and `Shell::start_search` provide hit rectangles
for headless tests.

The launcher filters recent projects by title or source path before
limiting the list to twelve cards. Missing files stay dimmed. Removing
a card forgets only the entry. An unsaved card recovers its project or
offers Discard with Undo. The preview worker reads embedded thumbnails
first. Memory limits on preview decoding do not restrict opening files.

Every card shows its hover at once, so an idle Sue START asks for no
frame. Tab is the command palette's, so the arrow keys walk the cards
(`ui::FocusScope`) and `Enter` opens the one in focus; Left from the
first column enters the side bar (its own vertical roving scope) and
Right leaves it. `Shell::hub_rows`
reports where the last frame drew each card and its Remove (`HubRow`),
for scripted runs and tests.

**The top bar** runs across the window (§3.3). The **Sue button** sits once,
in its top left corner, with Sue's silhouette; no studio or tool draws one of
its own. Right after it come the open page's menus: a studio or tool draws
them in `bar_ui` with a `MenuBar` (menus are data, `Menu` and `MenuItem` with
a command and a shortcut; each frame the applet says per command whether it
works and whether it is checked, `ItemState`, so items whose feature is not
built yet are grayed out). On Sue START the bar holds the Sue button only. On a phone Sue Paint
puts its row of large buttons there instead.

**The Sue menu** (`ShellRequest::SueMenu`, or a click on the Sue button) drops
down under the button, built for what is open (`MenuBar::dropdown`):

| Item | What it does |
| --- | --- |
On Sue START it holds exactly Command Palette, Check for Updates,
Settings, About Sue and Quit Sue (Quit on a computer only). With a page
open it starts with more:

| Item | What it does |
| --- | --- |
| Sue START | Sue START (`ShellRequest::Hub`) |
| File | In a tool only (a studio has its own File menu): Open File (`Ctrl+O`), Open Recent (the `WorkList`'s ten newest), and what applets add there |
| Project | In a tool only: Open Project, Save Project (`Ctrl+S`), Save Project As |
| Send To | What the page works on (`focus`), into every other studio or tool whose `accepts` takes it (`ShellRequest::OpenIn`); empty, so hidden, while the workspace is the only page |
| Any other submenu | `SueAction`s on a menu of an applet's own |
| Command Palette, Check for Updates, Settings, About Sue, Quit Sue | As on Sue START, with their shortcuts |

**About Sue** (`ShellRequest::About`; the Sue menu, a studio's Help,
About, and the command palette) is a dialog the shell draws itself
(`sue-wm/src/shell/about.rs`, on the shared `ui::Dialog`), like the
quit question: Sue's Appropriate Legal Notices under the AGPL. Its fixed
lines (the copyright, the attribution "Sayn was here" that the license's
section 7(b) term asks every version to show, the source address) and
the repository's `NOTICE` and `LICENSE`, built in with `include_str!`,
live in `sue-wm/src/about.rs`, never in a language file. So does the
list of contributors, read from `CONTRIBUTORS.md`, which
`packaging/contributors.py` writes before each release from GitHub's
commits, pull requests and issues and Git's co-authors (names only, no
addresses, no programs); the Release workflow warns when it misses
someone. Its License
page shows NOTICE, then LICENSE, as selectable Mono text. A guard in
`bins/sue/src/legal.rs` drives the dialog from the Sue menu and from
Help and fails if it stops showing those lines or the license.

The Studios, Tools and New submenus went in 0.0.9: there is one
workspace, and its File menu makes new files.

Applets add to it with `sue_actions(focus, current)`: `SueAction`s on a named
submenu (`sue_menu::FILE`, `sue_menu::PROJECT`, `sue_menu::SEND_TO`, or one of
their own) with the request each runs; an item whose label is already on its
submenu is not added twice, and a submenu with nothing on it does not show.
Studios offer nothing for themselves while open, since their menus sit right
beside the Sue button.

**Shared features.** Sue owns its features and every studio uses them: one
color wheel (`color_button`), one way to pick and save files (`FilePick`,
answered by the system's dialogs), one set of export formats in `sue-io`,
one theme system, and the shared models. When a studio needs more, the
shared feature gains a mode or parameter. Work moves between studios by
`EntityId`: `ShellRequest::OpenIn { entity, applet }` hands an entity to a
studio or tool (`take_entity` with the purpose `open`) and opens its page,
and `ShellRequest::SendEntity` hands one to an applet for a purpose of its
own (`figure`, `adopt`).

**Opening files.** A file opened anywhere (Open File, a drop on the window)
goes first to an applet whose `opens_file` takes it as it is (Sue Paint: every picture
file, which opens as a new canvas whose entity carries the file's path and
size as `source` and `bytes`, brush files, and a sound file while a canvas
is in front). Anything else is read into the arena through the ingest path
(§2.2), a `.sue` project replacing the document, and opens in the first
studio, then tool, whose `accepts` takes the entity (`Applets::page_for`).
A flat picture already in the project (`sue_io::is_flat_picture`) is Sue
Paint's too: 8-bit color pixels become the canvas's layer as they are, and
gray or float pixels are copied to 8 bit for the canvas while the entity
itself stays as it was. A file nothing opens is not kept in the project,
and a notice says so.

**The work Sue remembers.** `sue_wm::WorkList` is one list for every studio
and tool, kept in Sue's data folder (`<data>/work`), read by the shell for
Sue START and by applets through `AppletContext::work` (Sue
Paint's File, Open Recent filters it to the pictures it opens). Only the
runtime changes it; applets ask with `ShellRequest::Remember { path, saved }`
and `ShellRequest::Forget`. `recent.txt` holds one line per file (when it
was opened, when saved, the page it was worked on in, the path), newest
first, at most 100, under a format line. The runtime remembers every file
`open_path` opens and every project `save_project_to` writes; Sue START keeps
files that are gone on its list, greyed, until they are removed
(`ShellRequest::Forget`). On first use the list
takes over Sue Paint's old `paint/recent.txt`.

**Labels.** The same list keeps labels for its files (`labels.txt`, under a
format line: `label`, `mark` and `favorite` lines, each path last): a
first run has Work, people add, rename and remove their own, and any file
can be a favorite. Applets change them with `ShellRequest::Labels`
(`LabelEdit::{Add, Rename, Remove, Mark, Favorite}`); the runtime writes
them; `WorkList::{labels, has_label, is_favorite}` read them. Sue START's
Files place sorts the work with them.

**Data transfers.** `sue_wm::Transfers` lists what this run brought in,
wrote out and copied
(`TransferKind::{Import, Export, Copy}`), newest
first: the runtime notes every file it opens and every project it saves,
the shell every `ShellRequest::Saved`, and an applet runs a long transfer
with `AppletContext::transfers.spawn`, a `JobPool` job reporting progress
that the runtime polls every 100 ms while one runs. `clear_completed`
forgets the finished ones.
Work a person waits for (an export) is spawned with
`spawn_noticed`: while it runs the shell keeps a notice for it with a
progress bar (`Toast::progress`, moved on in place with
`Toasts::set_progress`) and a Cancel button that cancels the job;
closing the notice only hides it. `claim_written` keeps the Saved notice
of such a file from listing it twice. An error is said through
`sue_wm::plain_error`, which reads the `io::Error` (or a text carrying its
`(os error N)`) as a sentence people act on: no permission, disk full,
read-only, in use by another program (`sue_platform::fs::in_use`), gone,
damaged; anything else keeps its words. `AppletContext::fail_with` (the
request `ShellRequest::FailWith`) gives an error notice a button that asks
for a next step; a failed save asks for Save As. Sue Paint's exports
(`sue-paint/src/studio/exports.rs`) run this way on a clone of the arena
taken when they start, so nothing drawn meanwhile reaches them; a file
is written whole only after the last frame is made, and the files of a
sequence wait under hidden temporary names (`Staged`) that a cancel
takes away.

**Start pages** (`sue_wm::start`). Shared widgets for the page a studio
opens on: icon buttons (`icon_button`; `square_icon` draws an icon of
Sue's set, `sue_wm::icons`, in the middle of a box), a search box,
chips, a tri-state check (`check`), toolbar actions, a
dropdown, category rows and trees (`category`), cards with a picture, a
tick, a heart and a `>` (`card`, `list_row`), and popups (`popup`) centered
over the dimmed page with a title, an X and grouped rows (`group`, `Row`,
`Trailing::{More, External, Switch, Text}`). Corners take the theme's
radius and every color is the theme's, as on Sue START.
`ShellRequest::Command("open-url:<link>")` opens a
web page in the system's browser.

**Autosave.** Work nobody saved is kept by itself: `general.autosave_seconds`
(60; 0 turns it off) after the arena's revision changes, and at quit
(`Runtime::shutdown`), the runtime writes the project as it would be saved
into `<data>/work/autosave/<id>.sue` with a note (`<id>.txt`: when, the
project file it belongs to, what it holds, its page). A digest of the bytes
skips work that equals the saved file or the last copy kept, and saving the
project lets the copy go. The id is the run's own (seconds, process and a
count), so runs never share one, and a run never lists its own kept work.
Opening another project (or recovering kept work) first keeps the work it
replaces, then starts a new id. Recovering loads the copy as the project,
with its project file, opens it in its page (`open_first_page`: the page it
names if it takes something, else the first studio, then tool, that does)
and adopts its id, so it stays kept until saved. Kept work its project file
has since caught up with is let go when Sue START opens. Discarding kept
work (`WorkList::set_aside`) takes it off the list and renames its note to
`<id>.aside`, so no run lists it; `WorkList::restore` renames it back, and
the next start of Sue (`WorkList::open`) deletes what was set aside. Only a runtime that
remembers (`Runtime::remembering`, on in the desktop and mobile window)
touches the data folder; tests choose it, and the self-check never does.

**Saving and keeping on a job (0.0.8).** This replaces the digest above.
Save and Save As (`Runtime::start_save`) and keeping unsaved work run on a
job in the transfers list, from a snapshot of the arena (a clone, which
shares every raster's pixels): people go on working while the file is
written, and a save asked for meanwhile follows the running one. The job
saves into the project's `SueFile`, lent to it and handed back, so the
save is incremental; it puts the first picture's preview into `THMB`
(`runtime/save.rs`) and streams the file through
`sue_platform::write_atomic_with`, so a save that fails at any byte leaves
the old file whole. Kept work goes through `Autosave::write`: the first keep
writes `<id>.sue` whole, later ones append a record of what changed to
`<id>.journal`, and a journal larger than the whole file (or 4 MiB) or of
256 records is compacted into a new whole file. Whether the work changed is
the arena's revision at the snapshot (`saved_at`, `kept_at`).
The project's `SueFile` is held in an `Arc`, so the first keep after a
save or an open starts from it with the copy made on the keep's job. A
keep that ends after a save of the same or a later revision is let go at
once, so saved work is never offered as unsaved.
`save_project_to` does the same work before it returns; quitting, opening
another project and recovering wait for running jobs first.

**Asking for a file.** No applet opens a dialog itself. It sends
`ShellRequest::PickFile(FilePick)` (who asks, what for, a title, the
extensions or the kinds of file it takes, a file name when saving, a folder
to start in, or a folder instead of a file); the runtime shows the system's
own open, save or folder dialog (`sue_platform::pick_open_file`,
`pick_save_file`, `pick_folder`, the kinds as its filters,
`FilePick::filters`). The chosen path comes back as `ShellRequest::Picked`,
which the shell delivers to the asking applet's `picked`; a pick with no
applet behind it (opening a file or a project, saving the project, exporting
the rice) goes to the engine. A headless run keeps the pick for a script to
answer (`Runtime::answer_pick`), which is how the tests and snapshots choose
files. A pick made with `FilePick::many` lets several files be chosen on
desktops (`sue_platform::pick_open_files`): the first comes back as the
path and the rest in `FilePick::also` (`FilePick::chosen` gives them all).

**Studio themes.** Sue has one theme, Gray or Dark Gray, and every
studio and tool wears it: none has colors of its own. A page may still
shade it (`Theme::with_density_from`, Sue Paint's Adjust density). The
shell sets egui's visuals to the page's theme while the page and its part of
the top bar draw, so its menus and popups wear it too, and back to Sue's for
the palette and Settings. The page's and the bar's own `Ui`s
are handed that style (`UiBuilder::style`): an egui child takes its parent's
style, not the context's, so without it a studio in Gray inside a Paper Sue
got Paper's white fields. A light theme (`Theme::is_light`, a light page)
starts from egui's light visuals, so what egui picks by itself reads on it.

**Design tokens** (`sue_wm::ui`). Everything drawn takes its numbers from
the theme by name, not as literals. `ui::tokens` holds the names, all
methods on `Theme`: six radii (`Radius`: 2, 4, 6 for controls, 10 for
cards, 14 for windows and menus, and full), a spacing scale on a 4 pt
grid (`Space`, shares of the 8 pt padding), control sizes for three densities (`Density`: Compact
for palettes, Regular for dialogs, Settings and Sue START, Touch; a
`Density::scope` reaches everything drawn inside it), a type scale of
seven roles with a floor of 10 px (`TextRole`, fixed sizes that
`display.ui_scale` scales), one stroke rule (hairline, icon, focus and
selected), four shadows (`Elevation`), the layer order mapped to egui's
in one place (`Layer`), and color roles: `surface(0..=3)`, the hover,
pressed and selected fills, `text_muted`, `text_disabled` (the one
disabled rule: the text color at 38 percent over its surface, never
under 3 to 1), `border_strong` (a border that reaches 3 to 1), `focus`,
`scrim`, and `danger`, `warning`, `success`, `info` and `link`, which
are the text color in the shipped themes, so those stay monochrome and
such things are always told apart by a glyph too. A test computes the
contrast of every preset: 4.5 to 1 for text and secondary text on every
surface and on a hovered control, 3 to 1 for strong borders, the focus
ring and disabled text. `Theme::visuals` and `Theme::apply` build egui's
own style from the same tokens.

Nothing in the design system animates: a hover, a press, a toggle or a
chosen tab shows in the frame it happens. `Theme::apply` sets egui's own
animation time to 0, so egui's toggle switches snap too.

`ui::focus` draws the focus ring (`focus_ring`, `FOCUS_RING_WIDTH` of
2 points in the focus color just inside the control's edge, so it never
moves the layout, shown for focus that came by keyboard and not for a
click) and gives groups of controls their keyboard
behaviour (`FocusScope`: a first focus when the group appears, Tab held
inside for dialogs, arrow keys with Home and End for menus, lists and
tab strips).

**Inputs and sliders** (`sue_wm::ui::input`, `sue_wm::ui::slider`).
Every field and slider a studio needs, built on the tokens, each named
by a salt its caller gives it (never by where it is drawn), sized by the
`Density` of its `Ui`, and telling assistive technology its role, name
and value. `text_field` and `search_field` (a magnifier before the text
and a clear button while it holds any) take one line; `number_field`
drags sideways (Shift a tenth as fast), types on a click with all of the
number chosen, steps with the arrow keys while typed in, reads numbers
the way the language writes them (a unit typed after the number too),
keeps to its range and drops a typo with an alert mark; `dropdown`
opens a list that walks with the arrows, Home, End and type-ahead, and
steps without opening with the keys while it holds focus and with the
wheel once the pointer has rested on it for 0.2 seconds (a dropdown the
page scrolls under the pointer leaves the wheel to the page), each step
taking effect at once so whatever it drives previews it; `combo` is a
text field that also offers a list (`Combo::suffix` for a number with
its unit). `slider` is a value bar: one inset body lit up to the value,
the number inside at its right end (as much of it as fits: decimals,
then the unit, drop before a digit would be cut), dragged sideways from
where it was (its lit part follows the pointer), typed after a short
click or a digit while it holds focus; `field(false)` makes it a bare
track with a thin upright handle; `tall_slider` stands upright with the most at the top, its
opacity form fading over a checkerboard; `range` holds two handles that
keep a least gap. Every slider follows the pointer
from where it went down, takes the arrows, Page Up and Down, Home and
End while it holds focus, and can map its values by their logarithm.
Every value control slows to a tenth with Shift, snaps with Ctrl
(`input::snapped`: the step, else round values about a twentieth of the
range apart, round sizes on a logarithmic range), steps with Ctrl and
the wheel under the pointer (the wheel alone is the page's), and with
`default_value` goes back to its default on Ctrl+click and from a
one-row right-click menu, the default marked by a tick. Tool Property
and Sub Tool Detail get their rows' defaults from `Rows::values`, the
rows run unseen over `SubTool::builtin` (what Reset to Initial
Settings brings) and kept by row name, so the row helpers pass them on
and callers stay as they were; a filter-like dialog's sliders take
`filter::opened_with`, the value each had when the dialog opened. A
dial with `default_value` resets on Ctrl+click, a double click on its
ring (a single click there does nothing) and the same menu. The lit
part of a bar is `Theme::fill_value`: the selected fill moved toward
the text until it stands 2.5 to 1 from the page while the number keeps
4.5 to 1 on it, and the edge line shows at every value, 0 too, but
never under the number. A typed number is a left-aligned edit placed
where the text leaves room before the unit (egui's right alignment put
the galley over it). A number field
drags 300 points across its range (by the logarithm with
`logarithmic`), and every number field reads small sums (`parse_number`:
`1920/2`, `(10+5)*2px`, and `*2`, `+10`, `/2` on the current value).
Slider labels are the property grid's (Body, muted).
`input::sheet` and `slider::sheet` draw all of them in every state for
review (snapshot scenes 28c to 28g2, the value bar's own page last).
`Slider::angle` puts a small angle dial inside the start of the bar,
so an angle row's bar starts and ends where its neighbours' do; a palette's slider rows give one to every value
a whole turn wide (`whole_turn`), such as a brush tip's angle; that
dial leaves the wheel to the page (`Dial::wheel(false)`), as sliders do.

**Dials** (`sue_wm::ui::dial`): `angle_dial` is an endless ring with a
needle, turned by the angle the pointer travels around its middle
(relative, so a press never jumps it); `knob` is a 270 degree arc,
optionally logarithmic, turned by dragging up or right, never in a
circle. Both take Shift (a tenth), Ctrl (15 degree steps, or the knob's
stops), the wheel after the pointer has rested on them, the arrows,
Page Up and Down, Home and End, and a dial 32 points across or more can
carry a button in its middle, a Tab stop of its own; `DialResponse`
says whether it was pressed. `paint_compass` draws the face alone, for
a turn something else makes. `dial::sheet` draws them in every state
(scenes 28s and 28t).

**Pie** (`sue_wm::ui::pie`): up to eight items in a ring of radius 72
around a point, each a 40 point round target with its icon (or swatch,
or first letter) and its name in Caption under it. `pie_pick` gives the
item a pointer points toward from the middle at any distance (each owns
the slice around its direction, the first at the top), none inside the
24 point dead zone; `pie_press` only on the ring; `pie_center` moves
the ring in from an edge so all of it shows. `pie` draws it in a
foreground area over the whole window (so nothing under it takes a
press), takes Esc and 1 to 8, and says what was hovered, picked or
closed; the caller owns whether it is open and which key holds it.
Sue Paint's Quick Access at the pointer (`window.quick_access.at_pointer`,
Q held) feeds it the first eight buttons of the Quick Access set
showing and runs the one let go over.

**Export settings and the batch list** (`sue_wm::export`,
`sue_wm::job_list`). Every export of a picture or a sound goes through
one dialog, `ExportDialog`, with a picture page (`PictureSettings`: the
format from `sue_io::PICTURE_SAVE_TYPES`, the output size in six ways,
resampling, color or grays, the background, JPEG quality and JPEG XL
effort for their formats only, and the note when a format's largest
side fits the picture, an icon's 256 pixels) and a sound page
(`SoundSettings`: WAV, FLAC or AIFF, bits, sample rate, channels,
normalize). The settings are plain values and the work is `sue_io`'s
pure functions (`picture_ops`, `transform_sound`), so it runs on a
worker as well; quality starts from `io.jpeg_quality` and effort at 7. `JobList` is the batch list of pictures: files and
folders added (pictures only, `picture_ops::reads`), one `JobPool` job
a file with its status, results next to each file or in one folder
(`io.convert_dir`), a name pattern with `{name}`, keep both or replace
(never the source, never two results on one name), the phone guard
that asks for a folder when results would stay in the picker's cache
(`sue_platform::stays_in_cache`), and the group "Change every picture"
(turn, mirror, brightness, contrast, saturation). Brightness, contrast
and saturation have one implementation, `sue_io::picture_ops`
(`brightness_contrast`, `hue_saturation`), which Sue Paint's
corrections call too. The list asks its host for the system's dialogs
(`JobListRequest`). Snapshot scenes 28n to 28r show both.

**Docking** (`sue_wm::dock`). A studio's palettes, as Clip Studio
Paint's: the studio lists them as a `DockPanel` (a stable key, an optional
fixed width, a least height, a floating size, whether it stays when its
side folds, its least width, whether it is optional, and its default
layout), and `DockLayout` keeps where they are: columns at the left and
right made of `Group`s (palettes stacked as tabs, sharing the column's
height by weight), a row of groups across the top of the window (a
command bar's) and one under the work area (`Holder::Top`,
`Holder::Bottom`), floating windows inside the studio, windows of their
own (`windows`, `pop_out`), and an icon strip. `layout` places everything
for a frame (folding the widest columns into the strip when the window is
narrow); `tabs_ui`, `grip`, `splitters` and `drop_ui` draw the tabs, start
a drag from a title bar, tab or icon, resize columns (every column,
narrow ones too, within `min_width`; `set_column_width`), groups and both
rows, light up the drop target (`drop_at`, the work area's top edge
docking at the top) and move the palette there (`put`); the studio only
draws each palette in its rect, calling `grip` before it draws so its own
buttons keep their clicks. `begin_drag` starts a drag from anything else:
a studio tears a palette's inner tab off into an optional palette
(`DockPanel::optional`), which is nowhere until then and is not put back
by `fill_missing`. `reset` goes back to a saved default layout, or to the
studio's own when the layout already is that default. `to_lines` and
`from_lines` keep a layout as text by key (`top` and `window` lines too;
also reading the lines from before groups and from before the top row),
and a layout missing a palette gets it where the default layout has it.

**Layout styles in the dock** (`sue_wm::dock`). A studio may have more
than one design for its workspace: `DockPanel::styles` lists them as
`LayoutStyle`s (a stable `id` kept in settings files, a language key for
its name, whether it is built yet, and its layout), the default first.
`DockPanel::style` and `style_layout` give the style an id names, or the
first built one when the id is unknown or names a style that is not built
yet, so a grayed style can never be in use; `default_layout` is the first
style's. `reset` and `fill_missing_from` take the layout of the style in
use (`from_lines_with` reads a saved layout against it), so Reset goes to
that style's arrangement. `close` takes a palette away for good: it is
kept in `closed`, written as a `close` line, and neither `fill_missing`
nor reading the layout again brings it back until it is placed again, so
an emptied layout stays empty. The top and bottom rows fold into an icon
strip (`row_folded`, `Laid::top_strip` and `bottom_strip`, the bottom one
under the work area) or close to a thin bar (`row_hidden`,
`Laid::row_handles`) as the sides do, and a drop on either goes into the
row. Collapsed palettes keep their tab groups as icon groups
(`iconize_group`, `join_icon`, `icon_groups`, `Laid::icon_groups`); the
lines for all of this are new words older readers skip.

**Shortcuts.** Every applet assigns keys the same way, through
`sue_wm::shortcuts`: it lists its commands with their default chords
(`Shortcut::new("file.save_as", "Save As", "Ctrl+Shift+S or Ctrl+Alt+S")`),
`declarations` turns each into a key setting in the applet's own section
(`<section>.<command>`, dots as underscores, such as `sue_paint_keys`,
`sue_writer_keys` and `image_viewer_keys`), and `take` consumes this frame's
presses of the chords as they are set now. A `Keybinds` value holds any
number of chords, written `A or B`; `keys::consume` matches exact modifiers,
so `Ctrl+S` never fires for `Ctrl+Shift+S`. `shortcuts::Bound` keeps an
applet's menus showing its current first chords and gives the shell the
chords the open page keeps for itself (`SueApplet::reserved_keys`). The
shell's own keys (`[keys]`: the palette, Settings, open, save, quit, undo
and redo) work the same way; `Ctrl+O` asks the open page first.

**Commands.** `sue_wm::commands` is one registry per studio: a
`Command<S>` has a stable name (saved data: shortcut settings, Auto
Actions and custom keys store it), a label in the studio's language
namespace, a group, default chords, an icon name, `Flags` (`FAMILY` for a
prefix such as `file.recent.open.`, `PALETTE`, `RECORDABLE`,
`LEAVES_CANVAS`, `HIDDEN`) and two function pointers, `state` and `run`,
which both get the `Call` (the full name and, for a family, what follows
the prefix). Modules keep their commands in `const` tables and the studio
adds them to a `CommandRegistry`, which finds a name (a plain name first,
then the longest family prefix), runs it, says how its item looks, lists
the palette's entries and a `Shortcut` row for every command that can
have a key, and names what is wrong with the tables (`problems`: a name
twice, chords that do not parse, a label without an English message, a
family that shadows a name, two names with one setting, one chord on two
commands). Commands without
a default chord get no setting each: the keys people give them live in
one text setting, `<section>.custom` (`shortcuts::SparseKeys`, written
`view.grid=F7 or F8 layer.merge_down=Ctrl+E`); `shortcuts::bind` says
where a new key goes, `shortcuts::conflicts` finds a chord two commands
hold as set now, and `show_in_menus` also writes the shell's own keys
beside Undo, Redo, Open, Save and Quit. Sue Paint reads
the registry (below).

**Sue Paint's commands.** `crates/sue-paint/src/commands` holds Sue
Paint's registry: one file per group (`file.rs`, `edit.rs`, `story.rs`,
`anim.rs`, `layer.rs`, `select.rs`, `view.rs`, `filter.rs`,
`window.rs`, `help.rs`, `canvas.rs`, `figure.rs`, `tool.rs`), each with
its `const` table and the arms that do its commands (`run_<group>`) and
say how their items look (`state_<group>`, from the `Basis` every
state looks at). `mod.rs` builds the registry and holds what every
command does first: `SuePaint::run` keeps words being typed, picks a
tool for a tool key, closes a torn-off palette, follows Studio Mode's
keys, records Auto Actions and hands Story and Animation commands to
their own match before the registry runs the rest; `SuePaint::state`
grays a name that is not registered and checks a torn-off palette's
item. The menus (`menus.rs`) are a tree of names with labels from the
registry and keys from the settings; the shortcut table is a row for
every command but the five the shell's keys run (`edit.undo`,
`edit.redo`, `file.open`, `file.save`, `app.quit`) and the hidden ones;
the command palette lists every command but the families and the hidden
ones, each with its place in the menus (`menus::places`) and gray while
`SueApplet::command_ready` says it cannot run. The studio's state
and its applet live in `crates/sue-paint/src/studio/` (`mod.rs` with
the types, `applet.rs`, `frame.rs`, `files.rs`, `clipboard.rs`,
`layers.rs`, `edit.rs`, `rulers.rs`, `three.rs`, `media.rs`,
`materials.rs`).

**Sue Paint's canvas.** `crates/sue-paint/src/canvas/` holds the
canvas: `mod.rs` lays out the column (tabs, the view, Window, Canvas,
Tile and the empty canvas); `input.rs` reads the pointer, pen and touch
events in order and turns them into gestures; `tools/` holds what each
tool does as the pen goes down, moves and lifts, one file per tool or
group of tools (`tools/mod.rs` only hands each press to its tool and
each drag and release to its gesture, and `tools/keys.rs` is what the
modifier keys do first); `pick.rs` finds the color, layer or figure
part under the pen; `fill.rs` has the bucket, lasso fill, auto select and gradients;
`shape.rs` figures and straight lines; `view.rs` draws the picture with
its tone overlay, page frames, edge rulers and scrollbars; `overlays.rs`
draws selections, previews, the brush outline, rulers and the camera
frame over it; `marks.rs` is how every handle, pin and guide over the
picture is drawn (from the theme, two tones, so it reads on any
picture); `puppet.rs` is puppet warp's pins and bar; `status.rs` is the
strip below. Outside the folder, `launchers.rs` draws the launchers (the
Selection launcher's buttons are a list of command names kept in
`selection_launcher.txt`) and `transform_ui.rs` the transform box, its
modes, rotation centre, lattice and bar.

**Sue Paint's canvas chrome.** `canvas/tabs.rs` draws the tab strip
with Sue's own `ui::tab_strip` (reorder, tear off, a tab's right-click
menu) and Window, Canvas, Tile; `canvas/window.rs` keeps canvases in
windows of their own. Such a canvas is still one of Sue Paint's `Doc`s,
marked with the number of its window (`Doc::window`); its view is
`canvas:<number>`, opened with `ShellRequest::OpenView` and drawn by
`SueApplet::view_ui`, which makes that `Doc` current for the frame and
keeps it current only when a button went down in its window. The same
holds for the column while the current canvas is in a window. A
picture dropped on the canvas is noted for that frame
(`Chrome::drops`), so the file the shell hands back as `import` becomes
a layer; anything else handed to Sue Paint opens as a canvas.

**App icon preference.** The editable masters in `assets/icons` are square
SVGs without a background, cropped to the shape. `sue_icon.svg` is Plume.
Each alternate has its own file. Their `edge` path is a thin see-through
outline, gray on a light taskbar and unseen on a dark one. `AppIcon::paint` draws the
`-logo` files, which leave it out, everywhere inside Sue. Use the dedicated
small artwork up to 48 physical pixels. Regenerate the fifteen Windows
entries and platform sizes with `python tools/app_icons.py` using resvg-py
0.6.0 and FFmpeg with libjxl. macOS, iOS and Android put a plate behind
every icon, so only their files get a slate tile (`sue_tile_*.png`). The
Android themed mask has a separate vector source. Package launchers use
Plume. The older monochrome and inverted assets remain available.

`display.app_icon` is a profile preference. The shell uses
`sue_wm::brand::AppIcon` and caches textures by choice and size.
The Windows host refreshes application windows on a settings or scale
change. X11 receives the current large icon. The browser keeps the
packaged PNG and adds a single local SVG link for the current choice.
`bins/sue/build.rs` embeds the default multi-size icon in Windows
executables. Changing the setting never rewrites packages or shortcuts.

The following description covers the original six-size assets and the
legacy monochrome path. Current shell surfaces use the choice above.

**Sue's icon.** `assets/icons` holds the app icon and the bare silhouette,
each as SVG (the source), PNG and JPEG XL at 1024 pixels, and a Windows
`.ico` with six sizes, plus inverted and black versions. `sue_wm::brand`
reads the `.ico` sizes: the app icon is the window's and the taskbar's
(`DesktopOptions::icon`), and `brand::mark` draws the silhouette, white on
clear, tinted to the theme's text color, on the Sue button. On Windows,
`bins/sue/build.rs` copies the icon's sizes into a compiled resource file the
MSVC linker takes, so `sue.exe` itself carries the icon (plain Rust reading
Cargo's target variables, no resource compiler).

**Going in and out of a page.** Opening a studio or tool from Sue START
puts it in place at once (`ShellView::reveal` is 1), and Sue START is not
drawn under it. Going back to Sue START (`ShellRequest::Hub`, the Sue
menu's Sue START, or a studio's File, Sue START) shows Sue START at
once. Opening one page from another switches straight to it.

Nothing in the shell names an applet: where Sue opens comes from the
manifests' `role` and `order`, New from the applets' `templates`, Send To from `accepts` and `sue_actions`, the palette
from `commands`, and opened files go to the first applet that `opens_file`
or `accepts` them. `Launchpad` is the runtime registry of factories;
`Applets` is the set of live instances, sorted by `order`.

Applets hold `AssetHandle`s and `EntityId`s, never media. They change the
world only through the global `UndoStack<World>` (`cx.apply`, `cx.edit_rice`,
or `cx.record` for an edit that already happened in place), and ask for
things through `cx.request(ShellRequest::…)`: open a studio or tool or the
Sue START, make a new file from a template, open an entity in an applet,
send one, ask for a file, run an engine command, open Settings or the
palette, show a message.

**The world.** `World` holds the arena and the live rice: every project is
the arena's entities and relations (§1.9), with no layout of its own.

**The shell** (`Shell::ui`) draws, in order: Sue START (unless a page covers it
whole), the page, the top bar with the Sue button and the page's menus, then the
floating surfaces:

| Surface | Behavior |
| --- | --- |
| Sue menu | A drop-down under the Sue button, built for what is open; submenus open on hover; `Esc` or a click outside closes it. |
| Command palette | `Ctrl+Enter`, `Tab` or `/` when no text field has focus (unless the page keeps the key; Sue Paint keeps Tab and `/`, so `Ctrl+Enter` is the one the menus show): fuzzy search (in-order letters, bonuses for runs and word starts) over Sue START, Sue's own actions, every template (`New Picture: Square Post`) and the applets' `commands`. |
| Settings window | Over a scrim, sized to the screen by `sheet_rect`; category sidebar (190 px on a desktop, 30% on a tablet) or, on a phone, a list that opens one page at a time; filter field (§4.3). |
| Quit dialog | When several pieces of work are not saved: one question for all of them (Save All, Do Not Save, Cancel). |

A file dropped anywhere opens as above.

**Text and undo.** Every text surface is an `egui::TextEdit` or `sue-type`'s
editor. Text in the arena is edited in place through `ArenaText`, an egui
`TextBuffer` that records each insert and delete as a byte-offset delta.
`Typing` groups a burst (same entity, no pause of 900 ms) into one
`TextEdits` transaction and records it, already applied, in the global undo
tree. The shell consumes the riced undo and redo chords (`Ctrl+Z`,
`Ctrl+Shift+Z`, `Ctrl+Y`) before any widget sees them, closes the open burst,
and walks the global tree, so text fields never run egui's private undo.

The built-in applets are registered by the binary, like any package would
register its own:

| Applet | Role | Templates | What it does |
| --- | --- | --- | --- |
| Sue Paint | Studio | Picture: Illustration, Print A4, Full HD, Square Post, Sprite, Webtoon, Profile Picture, Banner, Wallpaper, Phone Wallpaper, Custom... | The painting studio (§3.7) |
| Settings | Window | n/a | Preferences by category (§4.3) |

### 3.7 Sue Paint (`sue-paint`)

Sue START's `shell/hub/library.rs` filters an existing `WorkList`.
A file's stars and labels use the same catalog as Files. A search narrows
the list before paging. Browsing preserves the last-opened time.

In `sue-picture`, `doc/pattern.rs` stores repeat settings on a material
layer with a generated tile. A selection becomes an ordinary layer mask.
Changing the recipe and replacing its tile happen in one edit. The
`model3d/fbx` reader handles binary and ASCII FBX 7.x. It resolves the
scene hierarchy, materials, embedded pictures and corner attributes into
a single GLB. `rig` bakes each skin where its bones stand in the file and
writes those bones as plain places, so a joint's zero is that stance. Up
to eight weights a point are kept, blend shapes become morph targets, and
curves are left to the motion reader. External image paths are never opened. A broken skin
or face index fails before a layer is added.

In `sue-paint`, `panels/history` derives the graph from the undo tree
without applying edits. Its previews keep up to twelve 40 by 32 samples
from displayed frames for one tab. The Information palette's canvas
timing is active while the palette is in use. The memory report counts
shared pixel buffers once and gives a separate uncompressed estimate.

**Workspace state.** Built-in layouts use the same dock as a custom
workspace. The previous workspace stack is bounded to 32 switches per
session. Locking affects pointer gestures. The dock line format stores the
lock, and the default for a layout without that line is unlocked.
The compact header fits an active label before inactive labels. Its overflow
picker and the paging of collapsed icons do not change tab order.

**Stroke costs and editing.** The brush catalog shares immutable preset
templates, cloning the requested editable settings. The four built-in paper
mip chains are initialized individually on first use. The worker publishes
an estimate of provisional work along with its committed progress. On lift
the compositor can leave a long percent taper to the worker even when it
covers a small area. Vector edits rebuild the tiles they change from the
recorded samples and resources. See [stored strokes](docs/stored-stroke-format.md).

**Dock and brush verification.** The optional snapshot group
`SUE_SNAPSHOT_ONLY=gauntlet` exercises a tab move, branching history and
the pressure pad at 1366 by 768, then checks the 1920 by 1080 layout.
`sue-wm::dock` projects a drag onto a copy of the layout. Paint applies
the same visible and empty panel rules as in its live pass. Release takes
the projected state. A resize uses measured lengths, preserving unrelated
groups. A manual sizing line per column records which axes the artist set.

Wet previews use a continuation of the brush reservoir on temporary
tiles. Only the settled path contributes to the committed patch. The
worker and replay tests check contact, release, cancellation and pixel
identity. The brush import tests can write synthetic .sut examples to
an existing `SUE_SUT_EXAMPLES` folder. PNG tips are capped at 320 pixels,
source sides at 4096 and imported primary RGBA data at 128 MiB. A preview
is labeled as such. The fixtures do not exercise native layer decoding.

The .clip review holds the planned bytes and their export report until
the artist decides. The picture revision and the destination's length and
modification time guard the decision. A replacement with the same metadata
can go unnoticed. An exclusive new file keeps a copy from overwriting a
file created in the meantime. Undo branch choices and pressure diagnostics
are session state. These changes do not revise the project file format.

Sue Paint is the painting and illustration studio, a clean-room studio laid
out the way painting apps usually are. It fills the window with:

| Part | What it holds |
| --- | --- |
| Menus | File, Edit, Story, Animation, Layer, Select, View, Filter, Window, Help, in Sue's top bar after the Sue button (`SueApplet::bar_ui`); about 230 items, the unbuilt ones grayed out; File, Sue START; hidden with `Shift+Tab` |
| Command bar | New, Open, Save (with a menu for Save As and the exports); Undo, Redo; Clear, Clear Outside, Fill, Deselect, Transform; view flip, rotate and fit; snapping; shortcuts, about, and search (the command palette) |
| Tool strip | Zoom, Hand, Operation, Move Layer, Selection, Auto Select, Eyedropper, Pen, Pencil, Brush, Airbrush, Decoration, Eraser, Blend, Fill, Gradient, Figure, Frame Border, Ruler, Text, Balloon, Correct Line; main and sub color chips |
| Sub Tool and Tool Property | The sub tools of the tool (G-Pen, Mapping Pen, Turnip Pen, Marker; Pencil, Mechanical, Rough; Watercolor, Opaque Watercolor, Gouache, Ink Brush; Soft, Strong, Fine airbrushes; Hard, Soft, Rough erasers; fill, gradient, figure, selection modes) and their settings, with a live stroke preview |
| Size | Vertical brush size and opacity sliders |
| Color Wheel, Color Slider | A hue ring around a saturation and value square; RGB and HSV sliders and hex |
| Color Set, Color History | Color sets (Default, Grays, Skin Tones, Pastels, and the user's) in a drop-down, kept in the data folder (`color_sets.txt`), with a settings menu (new, duplicate, delete, swatch size, restore), GIMP palette and hex import, GIMP palette export, and add, replace and delete; the colors painted with, newest first |
| Canvas | Tabs of open pictures; the view zooms (1% to 6400%), scrolls, turns and mirrors; a status strip with zoom and rotation (each a number, a small dial and its buttons), flip, size, resolution and the pointer's pixel; a compass while the Rotate tool turns the view, and for 0.6 seconds (the canvas's readout, `ReadoutOf::Turn`) after a key or a button turns it |
| Navigator, Sub View | The whole picture with the visible area outlined (drag to scroll), a zoom knob (Fit or 100% in its middle, zoom out and in at its arc's ends) and a rotation dial (Reset Rotation in its middle, turns and flips around it), each with its number; reference pictures (import through the system's open dialog, previous, next, list, eyedropper, zoom, turn, fit, delete) |
| Layer, Layer Property, History | Blend mode (26), opacity, clip, draft, lock, lock transparent pixels; new, duplicate, merge down, move, delete; the stack with visibility, thumbnails, rename by double-click; the current layer's settings; the undo list |
| Timeline, Animation Cels | The timeline picker, new timeline, animation folder and cel, specify and delete cels, keyframes, onion skin, light table and playback, grayed out until animation arrives; the timeline's top edge resizes it |

**Palettes and docking** (`dock.rs`, on the shared `sue_wm::dock`). The
palettes (Tool, Sub Tool, Brush Size, Color Wheel, Color Set, Navigator,
Layer, Timeline and the ones folded in the strip) are a `DockPanel` enum
with stable keys; `Dock` is `sue_wm::dock::DockLayout<Palette>`. They sit
in groups (one palette, or several as tabs) in columns at the left and
right, each column's height shared by weight, in a row across the top
(the command bar's by default, `Palette::CommandBar`) and in a row under
the canvas (the timeline's by default). A column's inner edge drags its
width (170 to 560 points; the tool strip from 38 and Tool Sliders from
56, and `tool_strip` lays the tools in as many columns as fit, or along a
line in a row, with `panels::Flow`, as the command bar wraps), the line
between two groups their shares. Dragging a palette by its title bar, tab,
icon or grip (the command bar's and a row's tool palette's, at their left
end) drops it into a group, beside one, into a new column, at the top,
under the canvas, into the strip or into a floating window. Every
palette is one of its own (`Palette::of_window_command` maps each Window
item to it): a palette in the dock shows only its own header tab
(`torn_header` keeps the old inner tabs for a phone's sheet), and
`SuePaint::toggle_palette` shows it or closes it for good
(`DockLayout::close`; one with a switch in `Panels` keeps its place),
`show_palette` putting one the layout lacks back where the layout style
has it. A palette's menu (`palette_menu`, top left of its header, on
floating palettes too) lists `Palette::menu_commands`, then docks it on
either side, in a new column on either side, at the top or at the
bottom, floats it in an `egui::Window` over the canvas (collapsible: a
double-click on the title rolls it up), pops it out into a viewport of
its own (`DockLayout::windows`, where Sue has its own windows),
collapses it to an icon in the strip at the far right (shown beside the
strip on a click, or kept open as a tab, `strip_as_tab`), and ends with
Hide X Palette. Rows folded into icons (`Laid::bottom_strip`) and closed
rows are drawn by `row_strips`. Hide All Palettes keeps `(Panels, Dock)`
in `hidden_all` and puts them back.

**Layout styles** (`layout_style.rs`, D9): a registry of
`sue_wm::dock::LayoutStyle<Palette>` read through `DockPanel::styles`;
`classic` ("Clip Studio", `dock::classic_layout`) is built, `sue_paint`
is listed unavailable. The rice key `sue_paint.layout_style` is an enum
of the ids; `layout_style::current` falls back to the default for an
unavailable or unknown id, the Window menu's family
`window.layout_style.<id>` and Settings' drop-down
(`SueApplet::setting_choices`, merged into the catalog by the engine)
never offer it, and `follow_layout_style` follows a change each frame
(`switch_layout_style` keeps the old style's lines, in memory and in its
files, and loads the new style's). Each style has its own `layout`,
`workspaces` and `default_workspace` files (`layout_style::file_for`). When the columns, the strip and 300 points of canvas
do not fit, the widest columns (never the tools) fold into the strip for
that frame. The layout, with the Window menu's palette flags, the menu bar, the
style, the strip's mode and the command bar's items (`workspace_now`), is
written to `layout.txt` in Sue Paint's data folder half a second after
it last changed (`sue_paint.remember_layout`, on by default) and read at
start; registered workspaces are the same lines by name in
`workspaces.txt`, and Use Current Workspace as Default writes them to
`default_workspace.txt`, which Reset to Default
(`window.workspace.reset`) goes back to (and Sue Paint starts with when
no layout was kept). The lines are a file format written with `format!`,
never through the language database (`docs/paint-workspace-files.md`).
A tablet layout keeps the desktop's aside and gives it back.

**Timeline navigation** (`anim_ui::TimelineView`): the Timeline keeps its
zoom (points per frame, 4 to 60), the frame at its left edge (fractional
while panning) and how far its tracks are scrolled. Over the frames the
wheel zooms around the pointer, Shift and the wheel pan, Alt and the wheel
scroll the tracks, Space or the middle button and a drag pan, and
scrollbars along the bottom and right drag; `settle` keeps the view on the
timeline and brings the current frame into view when it changes. The eye
beside an animation folder sets the folder's `layer.visible` (an older
project's track without a folder mutes instead).
Tabs show a dot when a picture's composite changed since it was opened or
saved.

**Shortcuts.** Clip Studio Paint's defaults: the File, Edit, Layer,
Selection, View, Window and Help chords; the tool letters; comma and period
for sub tools; `C` for the transparent color; and on the canvas Shift+Space
(turn), Ctrl+Space and Alt+Space (click-zoom), Ctrl+Shift+click (pick a
layer), Ctrl+Alt+drag (brush size), Shift+drag (straight line), right-click
(eyedropper) and Shift+wheel (turn). Chords for features not built yet are
bound and report that. `tool.opacity_down` and `tool.opacity_up` (5
percent steps, 1 to 100) have no default chord: Clip Studio's Ctrl+[ and
Ctrl+] are Move Down and Move Up of layers here.

**Canvas feedback.** `Gesture::BrushSize` keeps its press (`anchor`),
where `canvas/overlays.rs` draws the outline and the size; `Gesture::Pick`
keeps the drawing color from before the press for the loupe and for Esc.
A key or the wheel sets `SuePaint::readout` (`ReadoutOf::Size` or
`Opacity`), shown at the pointer for `Readout::STAYS` (0.6 s) by egui's
clock, never during a stroke. Handles grab within
`marks::grab_reach(density)` (half of `Density::min_hit`: 12 pt, 22 on
touch), kept in `SuePaint::grab_reach` each frame; while nothing is
dragged and no key is held, `hover_handle` (`canvas/tools/handles.rs`)
asks what a press would grab, which lights that handle (`hovered`) and
sets the cursor (`hover_cursor`, `transform_ui::frame_cursor`). The studio reserves `Tab`, `Shift+Tab`, `/` and
`Ctrl+0` from the shell (`SueApplet::reserved_keys`).

**Data.** A picture is the shared layered picture of §1.13, made by the New
dialog (presets as backbone `Preset`s, paper sizes, px, cm, mm and inches,
resolution, paper color) or by opening a PNG, JPEG or JPEG XL through the
format registry. Every open tab is a picture in the arena: tabs appear for
pictures made, opened, loaded with a project or brought back by redo, and
closing a tab leaves the picture in the project. The studio keeps only views,
screen images, the current layer and selections. Other studios and tools reach
the same entity by `EntityId`: Send To Sue Paint opens a layered picture as it
is, and any other picture (a raster entity of the project, say) becomes a
layered picture whose layer is that very entity.

**Painting.** The brush engine (`sue_paint::brush`) is built so lines come out
clean without the brush feeling slow. A stroke passes through these stages:

| Stage | What it does |
| --- | --- |
| Input | egui's raw event stream, in order, so a fast stroke keeps every sample between frames; each frame's samples are spread over its time, so speeds are real. Pen pressure comes from egui touch events with force (Windows Ink, macOS, Linux, phones), else from `sue_platform::stylus` (a WinTab tablet on Windows, drained each frame through the `wintab` crate, a pen's tablet-v2 events under Wayland or its XInput2 device under X11 on Linux and the BSDs, or a pen's pointer events in a browser, which winit hands over as a mouse), through the pen pressure curve every tool shares (`sue_paint.pen_pressure`, a `Response`, by default `0,0 0.4,0.5 1,1`). The eraser end (`stylus::eraser()`) drives `tools::EraserEnd`, a small state machine: turning the pen over picks the Eraser through `Toolbox::pick` (its sub tool as last picked, so the Tool palette and Tool Property show it), turning it back picks the tool and sub tool before; it changes only while no gesture is under way, and a tool picked by hand meanwhile stays. |
| Dynamics | Brush Size and Opacity each have a `Dynamics`, as in Clip Studio Paint: pen pressure, velocity (the pen's speed, still to 2,000 points per second), tilt (the pen's lean, `hypot` of `stylus::tilt()`, 0 upright to 1 flat; with no tilt source, a mouse included, it reads 0, upright, so a setting that follows tilt stays at its minimum) and random, each on or off with a minimum value and, for pressure, velocity and tilt, its own curve; the inputs multiply. Each `Sample` carries its tilt (`Stroke::set_tilt`), and a vector line keeps it as a `tilt` point attribute (lines kept before it read as upright). Tips save the keys `<setting>.tilt`, `.tilt_min` and `.tilt_curve`; a tip saved before them loads with tilt off. *Turn with pen tilt* (`Tip::follow_tilt`, key `follow_tilt`, off for tips saved before it) turns a shaped tip's dabs toward the pen's lean: each `Sample` also carries `lean`, the lean's direction in the layer's space (the screen lean through the view's `to_picture`, so a turned or flipped view turns it too, and through each symmetry copy's linear part), `brush::tilt_turn` gives its angle, none below 3 degrees, where Turn along the line takes over if on. Vector lines keep it as a two-wide `lean` point attribute (none before it: no turn). Random is steady along the path, so the stroke painted again from its corrected path keeps its sizes. *Specify by size on screen* keeps the brush the same size at any zoom; *At least 1 pixel* keeps a light line from thinning below a pixel. |
| Stabilization | A time-based filter (lag of about 4 ms per level, the same at any sample rate) that the brush follows. *Adjust by speed* loosens it as the pen speeds up (from 150 to 1500 points per second the lag drops to a tenth), so slow lines lose their tremor while quick hatching stays snappy. However fast the pen, the brush never trails it by more than 10 screen points plus 1.5 per level (`Stabilizer::most_behind`). On lift the brush catches up along the pen's own recent points, from the one nearest the brush, so it follows the way the pen went instead of cutting straight across. |
| Painting live | Pen-like tips paint a continuous tapered capsule between consecutive samples: each pixel's coverage comes from its exact distance to the segment (four anti-aliasing widths, hardness falloff), so there are no gaps, ridges or beads at any speed, and lines thinner than a pixel stay unbroken as lighter ink. Airbrushes and mixing brushes stamp dabs at a tight spacing instead, because their dabs add up. The start taper grows the line from a point. |
| Finishing on lift | The hooks a pen leaves when it touches down and lifts are trimmed; the samples become a centripetal Catmull-Rom spline (no loops or overshoot), so even a fast mouse that reported a few points ends as a curve; *post correction* (0 to 10) resamples the path evenly, finds deliberate corners (a turn of more than about 65 degrees over arms a brush wide, on a lightly smoothed copy) and smooths everything between them with a gaussian along the path that grows with the level and the brush; a quick *flick* (over 700 points per second) carries the line on along the pen's momentum. The stroke is then painted again from the finished path with its end tapered, the flick thinning to a point. |
| Color mixing | Mixing brushes pick up the color under them and are reloaded with their own paint, both per distance travelled, so a stroke settles at the mix amount of the canvas color whatever the spacing. |
| Starting and ending | Measured as Clip Studio Paint's How to specify offers: in pixels, as percentages of the whole stroke (exact once the pen lifts and the stroke is painted again), or Fade (gone by a length however long the stroke); they thin the brush, fade the paint or both, and with *by speed* quicker strokes get longer ones. |
| Color jitter | Per dab for brushes that stamp (hue, saturation, luminosity, toward the sub color) and per stroke for any brush, from steady chances along the path, so a repainted stroke keeps its colors. |

A stroke never stacks on itself: each touched 64-pixel tile keeps its pixels
from before and a coverage mask, and every pixel is recomputed from the two, so
a 50% pen stays at 50% where it crosses itself, and painting the finished path
again starts from untouched pixels. On release the tiles become one
`RasterEdit`. Each pen and brush sub tool ships with its own stabilization,
correction, tapers, flick and mixing, all editable in Tool Property; an ignored
test (`stroke_sheet`) paints a sheet of simulated strokes for tuning by eye.

**The 0.0.8 engine (`sue-brush`), Phase 6.** Its resampler lays the
fixed-rate ticks along a centripetal Catmull-Rom curve through the
device's records (one record of lookahead; the tail and the lift lay the
newest piece with the way it was going), so sparse input is joined by
arcs. The stabilizer's drain follows the pen's smoothed path forward from
the place on it nearest the brush. An ending comes to a clean point
(at least two widths long, extended by at most 6,000 square pixels of
line) or stays a round end; a flick's run out lies inside the ending
taper. A mixing brush (`paint::wet`) lays what it carries: it takes up the
paint its leading edge meets, refills with its own paint per brush width
travelled, mixes with the wet paint right under it and lays fresh paint
as the eighth power of its amount; blend tools work by the way they
moved. The built-in papers are white noise blurred by box passes, with no
grid. The Blend tool's blenders are presets of tool `blend`
(`EngineKind::Blend`); a sub tool's paint behaviours that its tip text
cannot say live in `SubTool::behaviours` and are written over its preset
when it paints.

**Performance (0.0.81).** A stroke costs what its new samples cost,
however long it is, and the interface never waits for it. The pipeline
hands its committed points to whoever lays them and keeps only what can
still change (`Pipeline::take_committed`). A mixing dab finds each tile
it covers once, works in buffers kept from dab to dab, and a big one is
worked out and written on the pool's threads by bands of tile rows
(`WetCanvas::stamp_shared`); dabs still go down one after another and
every pixel is the same arithmetic in the same order, so the bytes do
not depend on the threads. The tiles an update changed are laid for the
live view on several threads, and a watercolor edge shows again only the
tiles a change reaches (`StrokeBuffer::take_dirty_rects`). A worker's job
lays a slice of about a frame, shows it (`LiveView::take_fresh`) and goes
on, so a stroke it is behind on still grows frame by frame, and a stroke
given up stops after the sample in hand. On the lift Sue Paint asks how
much is left (`StrokeWorker::work_left`) and how much the stroke spans:
a small stroke is finished on the spot, any other settles on the worker
(`StrokeWorker::settle`), which works the undo step out on a copy of the
part of the layer the stroke spans (`Stroke::prepare`, patch for patch
the edit of the merge); the interface then only writes the patches. A
press, a key or a command meanwhile lands the stroke first. What stays
as it was: a taper by percent of the line keeps the whole stroke
provisional, a mixing stroke holds about 53 bytes for each pixel of the
tiles it touched until it lands, and brushes that do not mix lay their
dabs on one thread. `sue-brush/tests/perf.rs` holds the bytes against
hashes recorded before the change and has the benchmark (ignored);
`bins/sue/src/runtime/tests/paint_brush_long.rs` follows a long stroke
through the runtime.

Since 0.0.9 `StrokeBuffer`'s painter works a shape out a row of a tile at
a time: `Shape::even` answers for the solid middle of a wide tip from its
two ends, and `Shape::cover` works the rest out in one loop without
branches, bit for bit what `Shape::coverage` gives a pixel (a test holds
the two together). A round tip's stroke of 256 tiles or more is merged on
all of the pool's threads (`merge_shared`), its patches in order.
A dab reads sixteen pixels of a row together (`Dab::cover_at`): where each
reads the tip (`Places`, bent by the hairs of a brush in `Fan::contacts`),
then the picture (`TipImage::sample_run`). The heights of the paper are
worked out once for a tile and a stroke (`texture::sheet`), not once more
for every dab over it, and the watercolor edge's means run over several
rows at once (`finish::smooth`). The ignored test
`how_long_every_brush_takes_on_one_core` in `sue-picture` lists what share
of one core each brush needs (`SUE_BRUSH`, `SUE_SIZE`); more than 100 %
falls behind the pen on a computer with nothing else to help.

**Transform.** Scale/Rotate (Ctrl+T) and Free Transform (Ctrl+Shift+T)
lift the selected part of the current layer, or all of it
(`sue_paint::transform::lift`), and draw it onto a quad with one projective
mapping (a homography from the piece's rectangle, worked backwards with
premultiplied bilinear sampling). Scale/Rotate keeps the quad a turned,
scaled rectangle (center, scale, angle; corners keep the aspect unless
Shift, edges stretch, inside moves, outside turns); Free Transform moves
each corner. OK records one `RasterEdit` and moves the selection along.

**Keeping big strokes fast.** A stroke paints row spans of its shape only,
and skips pixels it already covers as strongly as it would now (and whole
64 pixel tiles, each knowing the least coverage in it, so lower opacity
skips as well as full). Paper grain and the selection shade a pen's pixels
as they are written rather than its coverage, so grained and selected
strokes skip the same way. A continuous line skips what lies behind the
point it goes on from when the segment before was even (the same radius and
strength all along, so it covers the disc at its end; a widening one does
not), looks a soft edge up in a table by squared distance instead of a
square root and a smoothstep per pixel, and waits until it has moved a
twenty-fifth of the brush's width before painting again (`Stroke::flush`
paints the waiting point when the pen lifts). None of this changes a pixel:
the stroke sheet paints as before to within rounding. Pixels are blended over
straight alpha in place, with a byte table and rounding without the
library call, and a pixel that comes out unchanged is not reported. Areas
with a lot left to paint split into bands of tile rows on every core
(`composite::workers`, `SUE_THREADS` to override); small ones stay on one,
since starting threads costs more. Finishing a stroke on lift (tapers,
correction) paints it again from its smoothed path and reports only the
pixels that came out different. It reports the rectangle
each tile changed (`take_dirty_tiles`). The compositor repaints just those
(`refresh_rects`), keeping the stacks under and over the painted layer per
tile while nothing else changes (`Focus`), passing over each layer's empty
tiles with a bit test (`Occupancy`, found on full composites per revision),
and, zoomed out, one sample per block a screen pixel spans, with what is off
screen left for later (`refresh_view`, `view_step`); between strokes
`refine` brings those tiles to full detail a few a frame. The texture cache
then uploads only the changed rectangles (`TextureUpload::texture_changed`,
`Compositor::changed_since`; versions come from one count for every
compositor). A stroke frame that writes to its layer without changing a
pixel is accepted as no change (`Compositor::accept`). `brush_speed`,
`brush_effects_speed` (each brush setting and effect), `composite_speed`,
`stroke_frames` (each setting's brush and screen time and area),
`paint_frame_speed` and `paint_tools_frame_speed` (Sue Paint's own brushes
in the running app) are ignored tests that time it.

**Layer changes by tiles (0.0.82).** When the layers change behind the
compositor's back (a property, a reorder, undo, another animation frame)
it no longer composites a rectangle of the picture. It keeps one number
for each 64 pixel tile (`tiles::tile_hashes`): the layers that show
anything in the tile, bottom first, each with a key of what it shows
(pixels by their tile revisions, place, style, mask, effects) and, for a
clipped layer, of what it is clipped to; a folder composited on its own
gives a number a tile from its members. Two stacks with the same number
for a tile composite to the same pixels there, so `Compositor::sync`
composites exactly the tiles whose number changed: a reorder where the
moved layer overlaps others, a hidden folder where its layers have paint,
a frame of playback where its cels differ (`set_view` no longer redraws
the picture). A tile is composited from only the layers that show in it
(`rows::picks`; a layer with no pixel in the tile, a hidden one and a
layer clipped to either are left out, which changes no pixel because a
source with no alpha changes nothing under any blend mode), on every
core with each thread taking the next tile not yet begun
(`tiles::each_index`, sized by `composite::workers` as before). Composited
tiles are kept by tile and number (`TileCache`, 96 MB unless
`set_tile_memory` says otherwise; the studio keeps them for the canvas
in front only, and a quarter as many off the desktop), so undo, a layer
shown again or an animation's next round is a copy. `Compositor::sync_within` is `sync` for
a frame of the interface: it composites for the time it is given, what
is on screen first, and, when the picture is seen small, first one
sample a screen pixel all over what is on screen and the detail on the
frames after; the studio uses it while a button is held (a slider or a
row dragged), and `sync` when it is let go, which is always exact. A
`refresh` of the whole picture after an edit in place goes the same way
when what each tile showed before is known, and the tiles a stroke showed
through its kept byte stacks (`Focus`, a step off at most) are
composited again once the stroke is over; that pass changes
`display`'s version but not `content_version`, which the timelapse goes
by, so it keeps one image a change. The test
`random_layer_operations_keep_the_image_exact` compares the screen image
with every layer composited at every pixel after a few hundred seeded
operations with undo and redo; `layer_operations_speed` times it.

**Large pictures from a window (0.0.9).** A picture of more than 4,096 by
4,096 pixels that the GPU does not show (`sue-paint`'s `canvas/large.rs`;
the GPU takes up to 8,192 by 8,192) has no screen image of all of it.
`Compositor::keep_window` keeps a `composite::window::Window` instead: a
buffer about the size of the screen, one sample to `step` by `step`
pixels, the step never coarser than a screen pixel. It wraps round, so a
pan makes only the tiles that come into view, and its texture wraps the
same way (`TextureUpload::texture_wrapped`). `Compositor::look` is the
frame: tiles that changed first, from as many points as the frame has
time for (measured rates, one with and one without a stroke being laid),
then, while the pen rests, every tile as the mean of all its pixels, and
the overview the Navigator shows. A tile not made yet shows from the last
zoom or the overview, never blank. `Compositor::land` lets go of a live
stroke without making its tiles again. The same test holds the window to
the exact picture. `RasterTile2D` knows the tiles that were never painted
(`is_blank_tile`, found by the `zero` revision), and nothing reads those:
it would make the system hand out a gigabyte of empty memory a page at a
time under the stroke.

**The interface before the brush.** A frame must never wait for a core
the brush is busy on. `sue_core::threads_to_share` says how many threads
work that is waited for may take: every core, or, while the brush's pool
(`JobPool::for_this_machine`) is laying a stroke, only the cores the pool
leaves free. The calling thread always does part of the work itself, so
on two cores nothing is started at all. At the start
`sue_platform::serve_interface_first` has the system run the interface's
thread first when both want one core (one step of priority on Windows, a niceness of 3
for the pool on Linux and Android, nothing elsewhere), so on a computer of up to four
cores the pool uses all of them and the interface still gets its part of
one. Nothing long happens under a lock the interface takes: the live view
(`worker::LiveView`) has its tiles copied before and freed after it. What a finished stroke held is
freed on the pool. `SUE_CORES=n` has Sue believe the machine has `n`
cores, and the ignored test `huge_canvas_frames_benchmark` prints how
long each frame of a stroke takes on a canvas of `SUE_WIDE` by `SUE_HIGH`
pixels (`SUE_BRUSH`, `SUE_SIZE`).

**Whole-layer edits by tiles.** A `Selection` keeps its coverage in 64
pixel cells, each one value or its own pixels, so Select All of a huge
canvas is a list of ones. `composite::Reader` gathers a picture's layers
once and gives any rectangle of it, or says that a rectangle is one color
without reading it; `fill::Look` is what a fill looks at (a layer, the
picture, the reference layers). `fill::area` finds the pixels a bucket or
a selection by color reaches cell by cell, sixty four at a time as bits,
and reads only the cells it enters. `doc::rewrite_where` has a change
made to the tiles a selection covers, several at once, and keeps patches
of them, or, where much of the layer changed, the layer itself
(`ReplaceComponent`: undo shares every tile that did not change).
Transforms lay their pieces the same way (`transform::lay`). Each is held
by a test to what the plain way gives pixel by pixel.

**What takes longer than a frame.** `SuePaint::later`
(`sue-paint/studio/later.rs`) runs such an edit at once when it is small,
or on a worker that reads a clone of the document (its pixels are
shared), and keeps it as one step when it is there. Everything that
changes the document next settles it first: `engine_before_edit` for
commands and tools, a press on the canvas, and Undo and Redo through
`SueApplet::before_history`, which the shell calls on the open page
before it steps the history. What settles it waits for 0.4 s at most
(`Patience::Moment`): then a window names the edit, keys and presses are not
heard, and its Cancel or `Esc` gives the edit up, so no frame waits longer.
Tests and pictures do each edit at once (`Patience::AtOnce`), and an agent's
tool ends with `Runtime::finish_edits`. What reads what such an edit made
(a dialog on the new layer, the next step of an Auto Action, the track of
a new layer) belongs in what the edit leaves to do or in
`after_command`, never after the call: there it may not be done yet. An
Auto Action pauses at such a step and `poll_later` goes on with it.
`p87_every.rs` does every command both ways and compares what is left.
`later_after` takes away a preview that showed meanwhile. `p87_waits.rs` measures, on a canvas of 10,000 pixels
a side with two cores, how long every command keeps Sue from answering (by
hand, minutes).

**Comic pages.** Frames and balloons are shapes kept as properties of
their layer (`manga::{PANELS, SHAPES}`), and the pixels are drawn from
them. `manga/draw.rs` has one `Drawing` for a border, the mask of a frame
folder and balloons: it draws any rectangle at either depth, and says that
a rectangle is one value when no edge comes near it. `doc/comic.rs` turns
changed shapes into an edit that draws again only the tiles that come to
look different, so moving a border of a huge page costs what the border
covers. `manga/division.rs` cuts panels along a line, a polyline or a
curve. Sue Paint's side is `sue-paint/comic/`: `edges.rs` the handles of a
picked panel and what moves along with a border, `styles.rs` a panel's own
line, `balloons.rs` balloons with their words and tails. Every edit there
goes through `comic_step`, which is `later` with the size of the page.
`paint_comic/large.rs` holds them to it, and `huge_page_frames_benchmark`
(by hand, `SUE_SIDE` sets the size) prints the longest frames.
`SUE_SNAPSHOT_ONLY=frames` shoots a page made with these tools.

**The selection in a transform.** A transform moves the selection along
with the pixels. `transform_ui/history.rs` keeps the selection of both
ends with the step, and Undo and Redo put it back; a new selection
forgets those.

**A box left open.** While a transform or a Puppet Warp is open, the
layer's pixels are not the ones the history knows, so nothing else may
change the picture (`sue-paint/studio/open.rs`). `before_command` keeps
it first, as Enter does, but for the commands that go with it
(`MEANWHILE`: looking, tools, colors, the box's own). `before_history`
answers `true` when Undo took it back, and the shell then leaves the
history alone. When another canvas comes to the front,
`Runtime::follow_history` calls `SueApplet::before_leaving_history` while
the history in use is still the old canvas's. `p87_every.rs` runs every
command with a box open and compares Undo and Redo bit by bit (by hand,
minutes).

**Whose history.** Each picture has its own undo tree, and the pages of a
story share the story's. A picture that becomes a story's first page
takes its tree along (`Engine::continue_history`,
`SueApplet::history_scope_of`), and gets it back when the story is undone
(`return_history`), so Undo and Redo run through that step.

**The canvas on the GPU (0.0.9).** `composite::gpu::GpuCompositor` draws
the same screen image on the GPU, through `sue_platform::CanvasGpu`
(`GpuCanvas`: layer tiles in 256 pixel pages of texture arrays, color,
mask and 16 bit coverage pages, one WGSL program, canvases with their
smaller levels). Each layer's tiles go up by their revision only; the
canvas is drawn again only in the 256 pixel tiles whose words or pages
changed. Every blend mode, clipping, masks, Through folders, onion skin
tints, gradient layers (their colors from a 16 bit ramp of two pages)
and every correction run in the shader: per-channel ones by tables, Hue
and Saturation, Color Balance, Binarization and the gradient maps as
`Filter::point` does them, bytes in and out. At most 1 a channel from
the CPU reference (`gpu_tests`, `gpu_bake_tests`; Binarization, which
turns at a threshold, at most 1 pixel in 1000 over that). A stroke being
painted shows as `LiveView::over` shows it: its coverage tiles go up as
coverage pages and the shader lays the ink as `paint_row` does (paint
or erase); brushes that mix color send their laid RGBA tiles. A layer
the shader does not draw itself (material and pattern layers, tone and
the effects that look at neighbors, float pixels, camera folders, a
layer seen through a camera while a stroke is painted on it, folders
nested deeper than the shader's stack) is baked: `rows::unblended`, what it lays before its opacity,
clipping and blending, is made on the CPU into pages of the canvas's
own squares and blended in the shader like any layer, again only in the
squares whose rasters, masks or stroke changed (with the reach of
borders and edges). That is exact because none of it reads under the
layer. The GPU's budget for a picture's pages is sized from what the
system says of its memory (`paint::canvas_budget_from`, DXGI's figures
on Windows through `sue_windows::memory`, the physical memory from
`device::system_memory`): half a card's own memory (what Windows lets
Sue use of it) between 1 and 6 GiB, a quarter of the memory an
integrated GPU shares between 512 MiB and 4 GiB, an eighth of a phone's
memory between 256 MiB and 1 GiB, and `BUDGET_DISCRETE` 2 GiB,
`BUDGET_INTEGRATED` 512 MiB or `BUDGET_MOBILE` 256 MiB where nothing is
known (here: the RTX 5070 5.5 GiB, the Radeon of the Ryzen 3.9 GiB). A
picture whose pages pass it has its
lowest layers baked into one (`fit_budget`; exact, as they composite
from nothing either way), as few as leave the rest room; only a canvas
that alone passes the budget stays on the CPU. Pages of layers not
shown are kept while they fit, the longest unused freed first. Pages
live in texture arrays that never move: chunk 0 grows in size, each
next chunk holds twice the layers and is made when needed, so the GPU
never copies all pages at once. A raster layer seen through an
animation camera (`Layer::warp`) keeps its own pages: the tile's words
carry the camera's matrix and a table of the pages the tile can see,
and the shader reads them bilinear and premultiplied as `Layer::sample`
does, the mask at the nearest pixel as `Layer::seen` does, both taking
the nearest pixel 1/1024 past the point seen (`NEAREST_NUDGE`, so round
camera scales do not leave whole rows to rounding). A moving camera
then sends words only (`gpu_camera_tests`; 20 layers of 4000 by 3000 on
the RTX 5070 under Vulkan went from 1.5 s a frame to under 12 ms).
A write of 64 KiB or less with nothing staged (a stroke's tile) goes
through `Queue::write_texture`; larger uploads go from mapped staging
buffers sent as each fills, the first of a frame 256 KiB and each next
twice as big up to 32 MiB (a frame must not pay for making 32 MiB),
whole 8-bit pages straight from the raster, and a picture's squares
are looked at on every core. The program is made once per device and
shared by every canvas on it (`gpu_canvas::Programs`), on a thread of
its own (`program_ready`), the CPU showing the picture meanwhile; the
shell starts it at launch (`sue_paint::warm_gpu`). The program comes
in two (`composite::gpu::program_with`, a `const EXTRA` put before
`gpu.wgsl`): the plain one, and one with what few pictures use
(cameras, corrections that mix channels, gradient layers and layer
effects, `needs_extra`), started beside the interface once the plain
one is made (`CanvasGpu::program_soon`). Direct3D 12's compiler (FXC)
took 3.6 to 4.1 s of processor time for the single program of 0.0.8
and takes 0.55 to 0.7 s for the plain one: its time grew with the blend
mode switch, inlined three times a layer before the layer loop called
`mix_mode` once. Made in (frame_costs, a busy machine): RTX 5070 under
Direct3D 12 0.7 to 0.9 s plain, 2.3 to 3.0 s with the extras, the 3D
program 0.27 to 0.6 s and the five filter programs 0.08 to 0.36 s; the
Radeon 0.5 to 0.8 s, 1.8 to 2.6 s, 0.18 to 0.49 s and 0.07 to 0.17 s.
Vulkan makes them in a few to 400 ms. A picture moves to the GPU only between strokes and drags.
Sue Paint chooses per picture and per frame (`canvas::gpu`): with
`display.gpu_compositing` allowing it, no color proof and no timelapse
being recorded, the GPU draws the canvas, the navigator and the tiled
tabs, and the CPU compositor is parked (`Compositor::park`): it only
keeps its size and version in step, so a pen going down after a layer
change never waits for it. Taking the screen back composites the whole
picture at once before the frame is drawn. The eyedropper, the Info
palette and the canvas probe read one pixel composited on the CPU
(`shown_pixel`); thumbnails, exports and saving use the CPU reference
as before. With `auto`, the first time Sue Paint shows a canvas it has
the program made, then measures on a thread of its own, with a GPU
canvas of its own (`TextureUpload::canvas_gpu_probe`), what painting
pays on 16 layers over 1024 by 1024 pixels: a 64 pixel square of a
layer changed and frames of a soft airbrush stroke, through both
compositors' real code, the GPU's timed until it is done, the best of
four rounds each. The GPU is used when it is at least
`gpu_probe::MARGIN` (2) times as fast, for a picture with a 3D layer
`MARGIN_3D` (0.5) times, as drags of 3D are drawn by the GPU then: on a
2400 by 1800 picture with four cores a figure's drag frame took the small
Radeon 11 ms and the processor 33 (a model of 100,000 triangles 25 and
70), while the two are a few milliseconds apart at a stroke. The CPU
shows the picture until
the answer comes (a quarter to two and a half seconds, most of it
making the program). A discrete GPU that lost is measured again, at
most `gpu_probe::RETRIES` (6) times, when a picture opens a while after
the last try (20 s, then three times as long each time: 1, 3 and 9
minutes, then every 10, `gpu_probe::retry_wait`) or after 3 minutes or
that wait (`gpu_probe::measure_again`), so a card busy at launch gets
the canvas once it is free (tried for real in 0.0.9 with eight processes
loading the RTX for 150 s and a picture opening every 30 s: the old
fixed 20 s spent all three tries inside the load, at 33, 64 and 94 s,
0.15 to 0.21 times the processor each, and never measured again; with
the growing wait the tries came at 32 and 93 s, inside the load, and
273 s, after it, where the card was 6 times as fast as under the load); an integrated or
software one that lost is that slow and is not. Measured here: an RTX 5070 7 to 11 times as fast
as 8 processor threads, the two-unit Radeon of a Ryzen 7000 0.85 to
1.0 times under Vulkan and 0.5 to 0.9 under Direct3D 12 (measured again
in 0.0.9 at the commit that first said 1.1 to 1.2, with the same
answer: the driver, not the code). Settings, Display, Graphics card says what the canvas is
composited on and why. A GPU error sends that picture back to the CPU and says so
once in the log; a lost device makes every tab forget its pages and
show from the CPU. On the desktop the window loop then opens a GPU
again (`DesktopHost::gpu_ready`): the painter takes up the new device
(`EguiPainter::renew`) and sends egui's textures again from the copies
it keeps of them (the font atlas, icons), every window's surface is
made anew, pictures go up again as they are asked for, and a
`GpuCompositor` given a canvas on another device
(`CanvasGpu::device`) sends all its pages again by itself. While no
GPU opens nothing is drawn and it is tried again each second. Phones
and tablets open it the same way; the browser, which may not wait,
opens it on the page's time and takes it up at the next frame (not
yet tried on a device). `SUE_SNAPSHOT_ONLY=gpu` shoots the README
pictures both ways and compares them, on the GPU the window would take
(`GpuContext::headless_as_window`: `display.gpu_preference` or
`SUE_GPU`, with `WGPU_BACKEND`), and `gpu-report.txt` names the
adapter, the time to make the program, auto's measurement and answer,
and each picture's first composite; `frame_costs` has the GPU columns
and the `first` and `camera` cases.

On 32-bit Windows the window and offscreen renderer default to OpenGL.
This avoids a Vulkan debug callback crash and a DX12 paint pipeline
failure seen on the x86 trial. An explicit `WGPU_BACKEND` still wins.

**Dropping rows in the Layer palette (0.0.82).** A dragged row lands by
where in the row under the pointer it is let go (`anim::DropPlace`,
`anim::drop_layer_at`): above a layer from its upper half, below it from
its lower half (so the bottom of a folder can be reached), above a folder
from its top edge and into it from the rest; nothing goes under the
paper, and a drop that would move nothing makes no step. Only rows in
the list's own part of the screen take a drop, the list scrolls while a
row is held at its top or bottom edge, and rows out of sight are not
drawn at all. A press on an eye held over other eyes shows or hides each
as the first one (`EyeSweep`): set in place, recorded as one step when
the button is let go. `p82_layers` drives all of it on a picture of
sixty layers.

**Layer folders.** A folder is a `sue.folder` entity in the picture's stack,
right above its layers, and each layer in it is linked by a
`sue.paint.member` relation, so layers stay where every edit already finds
them. The compositor passes folders through, folding in their visibility
and opacity (Clip Studio Paint's Through); the palette indents members and
hides those of closed folders; moving a layer past its folder's top or
bottom takes it out, onto a folder puts it in, and a folder moves with its
layers.

**Layer masks.** A mask is an RGBA raster entity (`sue.paint.layer_mask`)
linked from its layer by `sue.paint.mask`; its alpha multiplies the layer's
in the compositor, and the picture's signature includes it, so its edits
recomposite. Strokes go to the mask while it is being edited: the pen
shows, the eraser hides, one `RasterEdit` each.

**Folders as units (0.0.8).** This adds to the two paragraphs above and
wins where they differ. A folder is a unit (D18 of the 0.0.8 plan): a new layer made with a
folder picked goes in it, on top of what it holds, and with a layer in a
folder picked it goes beside that layer in the folder (`doc::landing`,
used by every maker); duplicate copies a folder with all it holds, each
layer with its mask, and an animation folder with its timeline track;
delete, show, hide, lock, move, merge, rasterize and Create Folder and
Insert Layer act on every picked layer and on all a picked folder holds
(`doc/picked.rs`). Each of these is one `Batch` with its undo pair tested.

How a folder composites is its blend mode (`style.blend`). With none
stored it is `through` (`BlendMode::Through`, what every folder of 0.0.75
was): its layers mix with what is under the folder, and the folder's
visibility, opacity and mask pass down to each of them. Any other mode
makes the compositor gather the folder as one layer (`Source::Group`): its
layers are composited on their own from nothing, so a correction layer in
it corrects only the folder and a layer clipped to it clips to all of it,
and the result is laid on with the folder's mode, opacity, clipping and
mask. A folder's layer color (and sub color) reaches every layer in it
that has none. The palette indents members and hides those of closed
folders; moving a layer past its folder's top or bottom takes it out,
onto a folder puts it in, and a folder moves with its layers.

**Masks on every layer (0.0.8).** A mask is a raster entity (`sue.paint.layer_mask`) linked
from its layer by `sue.paint.mask`. Any layer takes one: a raster layer's
is its size, a folder's, paper's or correction's the picture's. Its cover
is the alpha of an `Rgba8` mask (what Sue writes, paints and 0.0.75 reads)
or the value of a `Gray8` one (`doc::cover` reads both). While
`layer.mask_linked` is on (the default) the mask's own `layer.x` and
`layer.y` are relative to its layer, so it moves with it; unlinked they are
picture pixels and the layer moves under it. The picture's signature
includes masks, so their edits recomposite. Strokes go to the mask while
it is being edited: the pen shows, the eraser hides, one `RasterEdit` each.
Canvas size, resolution and quarter turns lay masks out again with their
layers.

**Live layer kinds.** A fill layer (`sue.paint.fill_layer`, `fill.color`),
a gradient layer (`sue.paint.gradient_layer`, `gradient.from_x` and
`from_y`, `to_x` and `to_y`, `start`, `end`, `radial`) and an image
material layer (`sue.paint.material_layer` with its image entity linked by
`sue.paint.material_image`; `material.x`, `y`, `scale`, `angle`, `tile`)
have no pixels of their own: the compositor draws them from these
properties, so they stay editable. A Sue that does not know the class
keeps the layer and leaves it out of the picture (Rule 3). Rasterize turns
any of them, any effect and any folder into a plain raster layer of what it
showed. A palette color (`layer.palette_color`, six offered by stable name
in `doc::PALETTE_COLORS`) labels layers and folders and never shows in the
picture.

**Blend modes.** The 28 modes a layer takes follow Clip Studio Paint's list
and order (`BlendMode::ALL`); folders take `through` first
(`BlendMode::FOLDER`). Glow Dodge (`glow-dodge`) and Add (Glow)
(`add-glow`) mix the backdrop with the layer's color taken by its alpha, so
soft paint glows brighter where it clips; opaque they equal Color Dodge and
Add. Luminosity reads Brightness; the stored names never change.

**Canvas.** Change Canvas Size moves every layer by the anchor and cuts or
widens it to the new canvas, Crop is the same to the selection's bounds,
and Change Image Resolution resamples every layer (averaged when shrinking,
bilinear when growing, premultiplied); frame panels and balloons move and
scale with them. Each is one `Batch` of `ReplaceComponent`s and properties.

**Symmetry.** The symmetrical ruler (the Ruler tool) has a center, an angle,
a number of lines (counting the mirrored ones, as Clip Studio Paint does)
and Line symmetry; a stroke paints once through each of its copies
(`brush::symmetry`, affine maps) into the one stroke's coverage, so copies
never stack and the stroke stays one undo step.

**Vector layers.** A vector layer is a raster layer of class
`sue.paint.vector` (its pixels composite like any layer's) whose `Geometry`
keeps its lines (`sue_paint::vector`): a polyline a line over the pen's
samples as drawn, with pressure and speed per point, and per primitive the
brush (`Tip::to_text`, `key=value` pairs that skip unknown keys), the start
and sub colors, the finish (post correction and flick) and the symmetry
copies. A stroke on one is painted live as usual and kept as a line when the
pen lifts, both in one undo step: the `RasterEdit` and the lines the step
took out and put in, nothing of the others. Painting a line again from its samples gives the same pixels, since
strokes take their chances from their own path. The eraser on a vector
layer takes lines away as its Vector setting says (Erase touched area cuts
the line where the eraser meets it, Erase up to intersection cuts it at the
nearest crossings with other lines either side, Whole line takes it all),
paints again what the lines it took covered, and records one step on
release. Raster-only tools (fill, gradient, blend, filters, transform) say
so on a vector layer. The Operation tool's Object picks vector lines (Shift
adds or takes away), drags them and deletes them, each one step; Select
layer picks the layer under the pointer.

**Editing vector lines (0.0.8, P4-14).** The model is in
`sue_picture::vector`: `Restyle` and `restyled` (main and sub color,
brush size, brush shape; a line of the brush engine gets its brush made
again from the new tip and its `brush_hash` with it), `bounds`,
`corners`, `map_point` and `transformed` (a box mapped onto four corners
by blending between them, so a scaled box stays a box and a corner moved
alone bends it; Adjust line thickness when scaling scales the brush by
the square root of the area's change), `in_loop` (a line is picked when
half its samples are inside the loop), `figure_line`, `snap_end` and
`snap_ends` (Vector magnet, and closing a line), `path_reference` (Fill
up to vector path: referred vector layers drawn as two pixel paths
instead of their pixels), and `relined`, which changes a layer's lines
and paints what they covered again as one undoable step. `update_lines_kept` is the
menu's Update Lines to New Brush Engine: engine 1 has no flick and no
post correction, so a legacy line finished with either stays legacy and
the count is reported. On the canvas, `sue_paint::canvas::lines` runs the
loop, the box's handles and the eraser over several layers as
`Gesture::Lines`, and Tool Property's changes as a preview kept on
release (`line_changes`, called once a frame by the Sub Tool palette).
A pen stroke on a vector layer is painted in place; with Vector magnet
on, `keep_stroke` snaps its ends, takes the stroke's pixel edit back
and paints that line again, so the step holds the joined line and its
pixels.

**Vector layers of any length.** A change costs what lies near the pen,
not how many lines the layer holds. `Geometry` keeps its lines in runs of a bounded
number behind shared handles (`sue_model::geometry::Run`), so a copy is a
few handles, a line lands in the last run, and `splice` takes out and puts
in lines without touching the rest; a file holds the same bytes as before.
`sue_picture::vector` works on the lines as they are kept:

- `index` notes the box, the corridor and the brush reach of every line
  once per run, and finds those near a point or on a set of tiles.
- `kept` holds the tools (erase, move, restyle, correct, magnet), each
  giving the changed geometry.
- `Mend` is one gesture: `show` puts a changed geometry on the layer and
  paints the 64 pixel tiles its changed lines touch, with every line that
  touches them in order, and answers with the rectangles to refresh;
  `keep` makes the undo step of the lines and pixels that changed,
  `cancel` puts all back. A line whose brush mixes with the paint below
  reads tiles around it, so those are painted with it.
- `Sharp` paints a part of a layer 2 to 16 times as large for a view
  closer than 100 %: the recorded dabs, grain and chance at that scale.
  It answers `None` where the lines are not all the layer shows, or
  where one is of the legacy engine, mixes, or is drawn in whole pixels.
  `sue_brush::replay::larger` does the painting.

`cargo test -p sue --lib -- --ignored --nocapture vector_layer_costs`
prints what each tool costs on layers of 100 to 50,000 lines.

**Sharp vector lines.** Closer than 100 % the canvas shows vector lines
as fine as the screen (`sue-paint`'s `canvas/crisp.rs`; the setting is
`sue_paint.sharp_vector_lines`). Three parts share the work:

- `Compositor::crisp` gives the layers as the screen shows them.
  `CrispLayers::hold` copies what one tile of the picture needs (about
  512 finer pixels a side; nothing where no line lies), and
  `CrispPart::render` paints it on a worker thread: the lines through
  `Sharp`, then the ordinary compositing of `composite::rows` once for
  every finer pixel, of the picture pixels that have any. So blend modes,
  clipping, masks, folders and corrections are those of the picture. A
  `Crisp` keeps only those pixels, and beside them what the picture
  showed there. Layers with a tone, an expression color, a border or a
  bend keep their own pixels.
- `TextureUpload::finer` draws such parts over the picture's texture. The
  shader compares the texture as it is now with what the part was made
  of and leaves out each pixel that differs by more than 2 a channel. A
  live stroke, a preview or an undo is therefore seen at once, whether
  the processor, the GPU or a window of a large picture shows the canvas,
  and nothing has to be thrown away in time. The shader is translated on a
  thread of its own the first time, and a frame sends new parts for 2 ms
  or 4 MB at most, the rest with the next ones.
- The canvas asks for tiles once the view and the picture have rested for
  a tenth of a second, from the middle out, with 2 ms of a frame for the
  copies. `CrispLayers::stamp` tells whether a tile is still right. While
  the pen is down nothing is made and what was being made is given up.
  All open pictures together keep 128 MB of tiles at most. There are none
  while colors are proofed or an animation plays, and none in the
  browser, which has no worker threads.

`cargo test -p sue --lib -- --ignored --nocapture sharp_lines_cost` prints
how long they take and the longest frames with them and without; on two
cores (`SUE_CORES=2`, the process held to two of them) a canvas of about
1920 by 1080 at 400 % over 5,000 lines has its first sharp tile after 0.3
and all of them after 1.6 seconds. `SUE_SNAPSHOT_ONLY=crisp` shoots them
at 300 % and 800 %.

**Pixel art.** Nothing here is a mode of the picture: pixel art is a
raster layer painted by tools that lay whole pixels.

- `sue_brush::pixel`: tips of whole pixels (`PixelTip`, `PixelLine`),
  dither patterns (`Dither`, `DitherMix`) and the steps between shades
  (`Shades`). A brush with a pixel tip lays coverage of 0 or 1 only.
  Patterns are fixed to the picture's pixels by the tip's origin, so
  strokes, fills and gradients fit each other.
- `sue_picture::pixel`: exact figures (`shape`), palettes and reduction
  (`palette`), and edits that keep pixels whole (`edit`: outline, whole
  multiples, and turning through Scale2x three times over).
  `Filter::Reduce`, `Filter::ReplaceColor` and `Filter::Outline` are
  filters like the others.
- `sue_paint::pixel_art`: their side in the studio, and the tiled view
  (`tiled.rs`): a stroke is laid in copies, as a symmetry ruler does it,
  so nothing costs more while it is off. The copies lie far apart, so the
  brush engine lands a stroke by the rows of tiles it touches inside the
  layer (`sue_brush::paint::parts`), never by the box around them all.
- `sue_io::ase`: Aseprite files, read and written from the public
  description of the format (`read`, `Ase::write`, `sniff`), with limits
  on size, frames and memory. Adobe's swatch files and the 3D text format
  of the same ending are told apart by their first bytes. `Lost` says what
  a file had that Sue does not keep.
- `sue_picture::ase_io`: a file as a picture (`open`) and back (`save`,
  `encode`). `reel` gives the drawings of a timeline as frames that each
  show as long as they hold; the sprite sheet uses it too. `choose` picks
  the frame rate: the lowest whole one of 1 to 60 that gives every time
  back to the millisecond, else a shared rate up to 120, else the one with
  the least error. `real_tests.rs` holds a folder of real files, which are
  not part of Sue, against the pictures their program made of them.
- `sue_picture::anim::tags`: tags are markers of the sequence.
- `sue_io::sheet`: sheets laid out (`Maker`), described (`json`) and cut
  (`Grid`). `sue_io::palettes`: palette files. `write_held_animation`:
  animated pictures whose frames show for more than one frame of the
  timeline.
- Left out: selections, Move Layer, gradients and text do not wrap in the
  tiled view, and replacing a color does not reach vector lines. Tile
  layers of a file open and save as pixels. Playback in Sue does not
  follow a tag's way to play.

**Endless Canvas.** A drawing without an edge or a deepest zoom. The
engine is `sue_picture::endless`, its canvas `sue-paint`'s
`canvas/endless.rs` and the folder beside it.

- *The plane.* There is no root and no absolute place. `Cell` is a square
  of 512 units at a zoom level, named by its level and two whole numbers
  of any length; a cell one level further in is half as wide. A line
  (`Line`: knots with a half width and a strength, a color, an opacity, a
  hardness, and whether it is ink, erases or fills its outline) lies in
  the cell and at the level it was drawn at, so its numbers are small
  however deep that is. `Cell::map` takes places from one cell to another
  near it, exactly; cells too far apart have nothing to do with each
  other.
- *In the project.* The picture is an ordinary one marked
  `sue.paint.endless`, its layers are raster layers without pixels, and
  each cell that has lines is an entity of its own tied to the layer
  (`endless::store`). Adding a line writes that line alone. Lines have a
  number in their layer: what came later lies on top, whatever its level.
- *Raster layers.* One marked `sue.paint.endless.raster` keeps pixels: a
  sparse pyramid of panes (`endless::pane`), each 512 by 512 pixels for a
  cell of the level it was painted at, an entity like the cells of lines.
  Only cells that were painted on have one. A pane has a number too and
  lies between lines and other panes by it, so finer pixels are not always
  on top: what is painted far out over them covers them. A cell gets a
  second pane only where something of another level came between. Where an
  eraser took away what lies under it, a pane has a second plane (holes).
- *From line to pixels.* A stroke on a raster layer goes into the document
  as a line, so it shows at once, and melts then: `World::melt` says which
  cells it is on, workers paint those (`melt::Job`), and `melt::put` puts
  the pixels in its place, which is the undo step (patches of 64 by 64
  pixels). `canvas/endless/raster.rs` does one stroke after the other.
  The next stroke does not wait; whatever else changes the document does
  (`finish_sweeping`). `melt::rasterize` does all lines of a layer, a
  level finer than their cells, for a quarter of the memory at most.
- *Finding lines.* `World` follows the document: it reads a cell again
  only when its revision is another, and within a time that is given to
  it. For a place, `World::sheets` gathers the lines of its own level and
  of those further in, and from the parent's list, cut down to the cell,
  those from further out. Within 20 levels these keep their exact knots.
  Beyond, a rim is close to straight over the whole cell, and four
  numbers at the corners say all about it (`field`), halved with each
  level, so nothing overflows and nothing trembles.
- *One line through many levels.* The view may zoom, turn and move while
  a line is drawn. `sue_brush::input::Carry` is that motion: the pipeline
  takes the samples it holds along, so the stabilizer, the curve and the
  spacing go on as if nothing had happened, and each point knows how much
  larger what was drawn there looks by now. In the document such a line
  is several (`Line::part`), each in a cell of about the level it was
  drawn at. They lie one after the other in their layer and are one line
  to whoever looks: a tile lays what all of them cover once
  (`tile::layer_of`), and picking, erasing and undoing take all.
- *Tiles.* `tile::paint` makes the pixels of one cell, always the same
  ones, with a rim of a pixel so that tiles meet without a seam. Lines
  are drawn by their distance to the pixel (`cover`, `stamp`): a wide one
  only between the two ends of each stretch, so most pixels are painted
  once and not once for each disc over them. A soft one that is far
  larger than the tile by now changes little from pixel to pixel: its
  curves are cut up by how wide it fades, not by pixels, and it is worked
  out at every eighth pixel. So it takes no longer however near it is.
- *Every brush.* A line of more than an even round tip has a `Brushed`:
  the brush's number, what the pen did beside each knot, and the seed of
  its chance. The brushes themselves are entities of the picture
  (`store::with_brushes`), one for all lines drawn with them, tip pictures
  and papers included. `sue_brush::replay` paints such a line from its
  points at any size, always the same dabs, so a tile at any level shows
  what was drawn. Dabs cost by their number and not by their size, so a
  line far off is never replayed: `print` lays what it was seen to lay
  closer in (a print made from the four tiles under it), or as an even
  line as strong as its brush lays on average (`usual`, measured once for
  each brush). Tiles show that even look at once (`Hurry`) and get their
  grain when nothing else waits. Nearer than eight times as large as it was
  drawn (`print::most`: four for wide, close dabs, 64 for hard pixel
  tips) a line is not replayed either: it is painted that large once, and
  every level further in enlarges that (`print::larger`), which costs the
  same however near one is. A line being drawn is painted beside the
  interface; where it is worked out anew (another level, a Shift line, a
  correction) its last picture stays until the new one is there. Scatter
  and spray turn with a line that is turned (`Making::turned`).
- *On the screen.* `Tiles` paints on worker threads, what is in sight
  first and from the middle out. Until all tiles of the level one zooms to
  are there, one other level shows all over (`Tiles::together`), and the
  new one goes over it in 150 ms; after 3 s each tile comes as it is ready.
  Two levels further out are painted first when nothing near is there. A
  tile whose brushes are not painted yet never covers one that has them.
  A frame sends new tiles for 2 ms at most. The
  textures of tiles long out of sight go to the next ones (`image`),
  since making one can take a graphics driver many milliseconds. What is
  out of sight keeps 192 MB at most.
- *Without threads.* A browser has none, so painting is asynchronous:
  it rests after every dab and every few rows (`pace::rest`), and
  `Tiles::paint_here` goes on with it for 6 ms of each frame, 16 when the
  view is still (`pace::Bits`). On a thread the same code runs through
  (`pace::at_once`). `SUE_WORKERS=0` starts Sue or a test that way, and
  `zooming_deep_cost` measures a zoom either way.
- *Places.* The picture keeps them in one property
  (`endless::places`): the middle of the view in its cell, zoom, turn
  and flips, so a window of another size shows the same middle. To one
  far off, `Place::way` goes out until both show, then in.
- *Zoom Movie.* `movie::Flight` says where the view is at each moment
  (as many levels each second, but for a soft start and end), and
  `endless::view::Reel` paints the pictures one after the other. It keeps
  the tiles two of them share, so most of a picture is read and not
  painted. The writer is the one of the other movies
  (`sue_platform::movie`), in the background, as `run_export` does it.
- *The pen.* `Live` draws only what is new of the line, tells which runs
  of 16 pixels look different, and those alone are laid over the layers
  again. The line stays there until every tile that shows it has it.
- *The pen through a zoom.* When the view comes to another level, the part
  being drawn ends and the next one begins. What is on the screen of the
  line stays there: tiles that are not painted yet, or older than the
  line, show the ones that had all of it the last (`Tiles::instead`), and
  only what is new is drawn over them. So a level more costs the same
  however long the line is, however late the tiles are. What a part has
  under it of the parts before (`Under`) comes with the tiles, and until
  then from those of the level before.
- *Numbers of lines.* `Line::after` leaves `Line::ROOM` (2^36) between two
  lines; the parts of a stroke follow each other by 1. What a tool makes
  out of a line gets numbers in that room, so it stays between the lines
  it was between. New lines anywhere have to be numbered this way.
- *Cutting.* `World::cut_at` (`endless/cut.rs`) finds the lines under a
  round tip and where others cross them (boxes halved, then Newton) and
  cuts the curves exactly there (`stretch`), so what is left has the
  knots, pens and dabs it had; `Brushed::before` says how far along the
  brush is where the second piece begins. `World::exchange` puts that in
  the document, and `World::follow_some` reads only the cells it changed.
  `cut_at` is the short form of `cut::Cutting`, which can stop after any
  line and go on later. The erasers and Correct Line are one gesture,
  `Sweep` (`canvas/endless/sweep.rs`). What it goes over waits in a
  queue, and a frame works on it for 3 ms at most, 8 ms when no pen is
  down. Once it has lifted it goes on in `Plane::sweeping` until all is
  done, and is one undo step then. Whatever changes, saves or closes the
  document calls `finish_sweeping` first. With thousands of lines under
  the tip at one place a frame still takes longer, since what changed
  there goes into the document in one piece.
- *Correcting.* `endless/correct.rs`: `Mending` does what a `Mend` says
  at one place, one line after the other, like `Cutting`; `Pinch` and
  `Grip` hold a line or a control point and say what it is like pulled
  by so much, always from how it was. A width changes along the very
  same curves, which are halved only where a new width needs it. Where
  the way changes (`correct/bend.rs`, `Open`), all parts of a line are
  laid open together as places about a pixel apart, in pixels of the
  screen, and the curves through them are found as for a new stroke;
  curves that did not change keep their bytes. Control points are the
  places where two curves meet; a line keeps no list of them.
- *Restyling.* `endless::restyle::Restyle` is what Tool Property asks.
  Color, opacity and width change numbers; another brush runs the line
  through the input pipeline again, pressed as hard at each place as the
  line is wide there. While a control is held a worker makes a `World` of
  the picked lines as they would look, shown in the place of the pick
  (`canvas/endless/restyle.rs`); the document hears of it once, on
  release.
- *Lines in the hand.* The Object tool holds a `Pick`: the numbers of
  the lines and a `World` of those alone, painted by `Tiles` of its own.
  A drag only changes the view these are drawn with (`Turned::place`), so
  it costs the same for one line and for 100,000. The canvas leaves the
  lines out meanwhile (`World::lift`), from the moment they show on their
  own until its tiles have them again. On lifting, `Motion` moves the
  lines in whole numbers of any length, exact at any depth, and
  `endless::pick::replace` puts them in the document as one step.
- *What works.* `gate.rs` has the one list of commands that do. Every
  other one, also one added later, is refused in `SuePaint::run` and is
  gray in the menus. A new way for something to come onto a picture (a
  drop, a paste) has to ask `endless_refuses` first.
  `no_command_harms_a_world` runs every command there is on one.

`cargo test -p sue --lib -- --ignored --nocapture endless_cost` prints the
longest frames and the time until all is sharp with 100,000 lines over 40
levels (`SUE_ENDLESS_LEVELS=1`: all in one place). On two cores with an
integrated GPU and a canvas of about 1920 by 1080, zooming, moving and
drawing keep 99 of 100 frames under 6 ms on a quiet computer, the longest
single one was 17, and a tile set is sharp again within half a second; a
brush of 2000 pixels takes 8 to 10 ms a frame. A soft brush that draws while
the view zooms through all levels keeps 99 of 100 under 21 ms
(`SUE_ENDLESS_ZOOM=1`: only the lines). `SUE_SNAPSHOT_ONLY=endless` shoots a
small world at four depths. `SUE_SECONDS=600 cargo test -p sue --lib --
--ignored --nocapture endless_sessions` does anything in any order for as
long, and compares the document and the picture at each step with what they
were (`SUE_SEED=17` repeats one). In the engine,
`a_tile_looks_like_the_four_under_it` holds the look of every kind of line
together from one level to the next.

**Correct Line.** Every brush sample carries a width and an opacity share
(`Sample::width`, `Sample::alpha`, 1 as drawn) that scale its dab, so a
vector line can be made wider, narrower or fainter point by point, and keeps
them in its geometry with flags marking control points and corners
(`sue_paint::correct`). A line without flags finds its control points by
simplifying its path (Douglas and Peucker). Control point moves one (the
path to the controls either side follows smoothly), adds, deletes (the
neighbors are joined by a Catmull-Rom curve), switches corners (straight or
curved to the neighbors), widens and fades at one, and splits a line; Pinch
vector line pulls a stretch of a line within its effect range, sharper by
level, with its ends fixed or free; Simplify vector line smooths under the
brush and can delete short lines; Connect vector lines joins the nearest
ends; Adjust line width thickens, narrows, scales or fixes the width under
the brush or for the whole line; Redraw vector line replaces the traced
stretch with the trace; Redraw vector line width gives it the pen's
pressure. Each drag paints what the changed lines cover again and records
one step. Remove dust clears specks no larger than the dust size from a raster
layer of either depth, in a dragged box or all of it. `correct::specks` finds
them in one pass over the rows, joining stretches of a row to those above, so
a huge layer takes no more memory than its specks; on a large canvas it runs
beside the interface like a fill (`SuePaint::later`), as do Fill leftover and
Select garbage.

**Selections.** Beside rectangles, ellipses and lassos, the Selection tool
has Polyline (clicked corners, closed on the first or with Enter), Selection
pen and Erase selection (soft discs painted into or out of the mask along
the drag). Expand and Shrink Selected Area grow the mask (or what is not
selected, counting past the canvas edge as unselected) by an exact distance
transform; Blur Border runs three box blurs. Select Color Gamut selects the
pixels near the drawing color, of the layer or of the picture as shown.
Convert to Selection Layer keeps the selection as a green draft layer, and
Add Selection and Remove Selection take a layer's alpha back into it. Quick
Mask turns the selection into a red draft layer to paint on, and that layer
back into the selection. The Selection Launcher, under any selection, holds
Deselect, Invert, Expand, Shrink, Clear, Clear Outside, Fill, Scale/Rotate
and Crop. On a desktop its grip parks it in the view (`launchers/grip.rs`);
changes of the selection leave it there, and a new selection, a
double-click or Esc with the grip held puts it back.

**Timeline audio.** File, Import, Audio decodes a sound file into an audio
entity (`sue.audio`) and puts it on a track of kind `sue.paint.audio` in the
picture's shared `Sequence`, a clip from the frame shown. The timeline
draws each audio track as a bar to drag (one step on release) with Mute and
Delete Audio Track in its menu. When the animation plays, every unmuted
audio clip is mixed into one stereo `Shared` buffer at 48 kHz (mixed again
only when the clips change) and the shared Transport plays it from the
frame shown, again at each loop, and stops with playback.

A track holds any number of clips, and clips that overlap add up. A clip is
named by its track and its id. `anim::audio::clips::shaped` gives what one
gesture (move, trim, fade, split, delete) makes of a clip, for the preview
under the pointer and for the edit alike, and `change` returns the new
`Sequence` for one `SequenceEdit`. A split never copies samples. When it
goes through a fade, each half keeps its place on the same ramp in
`audio.fade_in_from` and `audio.fade_out_to`, and resampling reads across
the cut, so the halves mix to the very samples of the uncut clip. Playback,
export, the waveform and lip cues all read a clip through `audio::Window`.

**3D layers.** A 3D layer (`sue.paint.layer3d`, Layer, New Layer, 3D Layer
with a cube, sphere, cylinder, cone or plane, or File, Import, 3D Data for an
OBJ model through `sue_io::ObjFormat`) links by `sue.ref` to a model entity
whose shape is the shared `Geometry`, and keeps its camera (angle, height,
distance, field of view, pan), light, look (shaded, line art or both),
line width and fold angle as properties (`sue_paint::three`). Its pixels are
the model fitted to a box 2 wide and drawn by a small software renderer:
triangles projected with perspective into a depth buffer (depth
interpolated as its inverse), flat lighting, and lines where the outline
is, where the depth jumps, or where neighboring normals differ by more than
the fold angle, widened by a distance transform. Every view change redraws
the layer and is one step (properties with `ReplaceComponent`); the Object
tool turns the camera by dragging (Shift pans, Ctrl zooms) and Tool
Property sets each value, shown live and kept when let go. Convert to Lines
and Tones on a 3D layer takes the lines from the model and its shading as
tone (Clip Studio Paint's LT conversion of 3D). Pens refuse 3D layers.

**Webtoons and timelines.** New has a Webtoon canvas (800 by 12800
pixels); Export Webtoon scales the flattened picture to an output width and
cuts it every split height into numbered pictures, top to bottom. Edit
Timeline changes the frame rate and length, keeping every key on its frame
(`anim::retimed`) and dropping keys past the end, as one step; Enable
Timeline turns the frame view off and on; First and Last Frame jump; Export
Animation Cels writes each cel as a picture named for it.

**Line extraction and books.** Filter, Line Extraction turns a photo or scan
into black line art on clear: where the picture is darker than its
surroundings (a fine gaussian against a coarser one), stronger the higher
the sensitivity, with areas darker than the black level filled. Convert to
Lines and Tones puts that on a Lines layer over a Tones layer (the shading
as ink by darkness, with the Tone effect on) and hides the layer, as one
step. Export as PDF and Export as EPUB write every page of a story, or the
picture alone, through `sue_io::publish::PictureBook`: a PDF page a
picture at its size on paper with a bookmark each, or a fixed-layout EPUB 3
(`rendition:layout` pre-paginated, a JPEG and an XHTML page each, the spine
right to left for manga). `lettering::places::of_page` gives the lines of
the text layers that show, from the caret places, in reading order. A PDF
in RGB gets them as `PdfItem::Unseen`: text in render mode 3 over the
picture, stretched to the line, in Type 3 fonts of one empty glyph with a
map to Unicode, so no font file is embedded. An EPUB page has them in its
picture's `alt`.

**Colors and layers.** The color palette has Clip Studio Paint's
Intermediate Color (a grid blending four corner colors, each set to the
drawing color by a click, in 2 to 24 steps) and Approximate Color (a 9
by 9 grid round the drawing color, changing hue, saturation or
brightness across and down, over a range). The Shading Ramp palette is
Sue's own and has its own part below. Set as Reference Layer marks a
layer (`layer.reference`) that the fill and auto select can refer to
alone (the Refer row's Reference layer, rendered with every other layer
hidden). Rasterize swaps a vector layer for a raster layer in its place
with its pixels, name, properties and folder, as one step.

**Layer effects and right-click menus.** Layer Property has Clip Studio
Paint's effects, each a layer property the compositor applies as it draws,
leaving the pixels alone (`sue_paint::effects`): Border effect (a rim of
its thickness and color round where the layer is at least half opaque,
from an exact Euclidean distance transform over the rectangle being drawn,
widened by the rim so a part sees the layer outside it), Tone (halftone dots
on a turned grid, as large as the gray is dark, at the screen frequency over
the picture's resolution), Layer color, and Expression color (gray, or
monochrome at a threshold). Right-clicking a layer picks it and opens the
Layer menu (drawn by the shared `sue_wm::context_items`, grayed and
checked as the menu bar is); sub tools offer Duplicate, Delete and Reset to
Initial Settings; canvas tabs Save, Save As and Close; materials Paste and
Delete; swatches Add, Replace and Delete. A right-click on the canvas picks
a color, as in Clip Studio Paint.

**Materials.** The Material palette (a tab beside Color Set and Color
History, or Window, Material) lists Sue Paint's own screentones (dots on a
45 degree grid of 8 pixel cells sized to their share, lines, sand) and
patterns (crosshatch, grid, checker, bricks, stripes, speckles), drawn at
any size from a function a pixel, the pictures registered with Edit,
Register Material, Image (the current layer cut to what it covers, kept as
a PNG in the materials location's `materials/` so every project has it)
and the brush tips made from pictures (`tips/`). The kinds are not a fixed
list: each registers in `sue_paint::materials::MaterialKinds` with an id
under `sue_paint.`, a name, a glyph, a placement (`Cover` or `Fit`) and a
scan that finds its materials, and the palette's tabs and Sue START's
Materials place's tree come from the registry. The palette's thumbnails are
drawn on workers of their own (`panels/material/thumbs.rs`). The materials
location is
`sue_paint.materials_dir`, or Sue Paint's folder when empty. Double-clicking
one, or Paste to Canvas, puts it on a new layer above the current one:
tones and patterns cover the canvas in the drawing color, pictures sit in
the middle, shrunk to fit.

The materials found are entities of a `materials::Library`, an arena of its
own beside the project: class `sue_paint.material` with the properties
`sue_paint.material.{kind, source, favorite, used, added}`. Favorites and
use change through `SetProperty` on the library's own `UndoStack`, and the
arena is kept in the materials location as `library.sue` (the `.sue`
container), so ids and favorites survive a restart and a material that
comes back keeps its entity.

**No canvas, and Sue START** (`hub.rs`, `mobile.rs`). Sue Paint has no
launcher of its own (removed in 0.0.8, owner note 11). With no canvas
open it draws its workspace as with one: the menu bar, the dock and, in
the canvas area, `sue_wm::ui::empty_state` with New and Open (New is the
New dialog on the desktop, the New canvas page on a touch screen). The
New dialog opens with the last canvas it made, kept as one preset line
(`CanvasPreset`) in `last_canvas.txt` in Sue Paint's data folder, not a
setting. A
button that runs a command shows its key in its tooltip
(`IconButton::shortcut`, `Button::shortcut`), read through
`SuePaint::command_keys`: what the menus show (the shell's own key for
Open, Save, Undo), else the registry's chord as Shortcut Settings has
it. File,
Sue START is `file.leave`; `file.start_page`, the name shortcuts
saved for the old Start Page, now does the same and is the palette's
entry. The Hub's Materials place went with the Hub in 0.0.9; `hub.rs`
keeps the material `Library` the Material palette reads
(`MaterialsPlace::library`) and the old cache's clean-up.
`SueApplet::thumbnail` gives Sue START Sue Paint's
`Thumbnailer` (a project's first picture flattened, a `.clip` or `.psd`
composite) for files without a `THMB` preview. What the launcher's popups
held: Help is the Help menu's `help.tips`, `help.online_guide`,
`help.faq`, `help.contact` and `help.feedback` (each an `open-url:`);
its Settings are the rice keys `sue_paint.materials_dir` and
`sue_paint.pen_pressure` in Settings, Sue
Paint; its Maintenance is the Files place's menu and the Materials
place's. The place opens by name for scripts and snapshots
(`navigate("materials/menu")`, `materials/close`).

`mobile.rs` is the New canvas page of phones and tablets: the categories
as `start::tabs`, their templates as `start::tile`s in a row that scrolls
sideways, Import and Advanced Settings (the New dialog on the category's
work). It opens by name too (`new-canvas`, `new-canvas/<category>`,
`new-canvas/close`).

**Canvas templates** (`templates.rs`). `CanvasTemplates` registers
categories (`sue_paint.illustration`, `webtoon`, `comic`, `animation`) and
templates: an id, a category, an English name (empty for one named by its
size), how it makes its canvas (`Make::Size` in px or mm at a resolution,
`Screen` for the device's pixels, `FromImage`, `FromMovie`, `Custom`) and
its work (`Work::Illustration`, `Comic`, `Animation`, which pick
`make_picture`, `make_story` or `make_animation`). Adding one is a line in
`builtin` or a `register` call.

**Simple Mode** (`simple.rs`). On phones and tablets with
`sue_paint.touch_mode` = `simple` (the default; `studio` is Studio Mode),
`simple_bar` puts back, Undo, Redo, the reference pictures and "..." in
Sue's top bar, and `simple_frame` lays out the canvas bare (`bare`: no tabs
or status strip), the size and opacity sliders of the current sub tool,
and a bottom bar (swap with the eraser, the pens as `phone::Sheet::Pens`,
the sub tools, the color, the layers). Its sheets are the phone's
(`phone_sheet`), plus `Reference` (the Sub View) and `More`, whose rows run
Sue Paint's own commands.

**Studio Mode** (`studio_mode.rs`, `touch_mode` = `studio`). Auto uses
the desktop body when the safe content area is at least 720 by 520
points. The layout choice is a session override. Window commands,
desktop menus, workspace files, the dock and the 25 palette renderers
are shared. A small workspace shows a requested palette in a sheet.
When a user places a palette or chooses a workspace, Studio reveals
the dock. A resize alone preserves the stored columns and manual widths.
The top bar and sheets keep touch targets. An explicit
`Density::desktop_workspace` subtree lets dock tabs fit their own metrics.
New roots such as sheets and modal dialogs still default to Touch.

The action row reserves space in `launchers/touch.rs` before canvas
input runs. A sheet uses its measured bounds to keep a fitted document
visible. Tool search and naming run once per frame in all layouts.
A canceled gesture restores the previous layer offsets, selection,
pins and other live previews in `canvas/input/cancel.rs`. A box transform
on a vector layer maps whole paths, retaining packets, brush parameters
and replay seeds. A textured approximation can stay visible until Apply
when the layer must grow. Mesh and Pins still need raster input.

Set `SUE_SNAPSHOT_ONLY` to `gauntlet-touch`, `gauntlet-studio-touch` or
`gauntlet-touch-actions` for the screen checks. The desktop shell accepts
`SUE_MOBILE_PREVIEW=phone` or `tablet` to choose a starting window size.
The actual layout still comes from `display.interface`. Android trial
packages use a separate application ID and signing key. The Android
adapter is applied to a build copy of the locked winit sources.

**Camera folders.** A camera folder (Animation, New Animation Layer, Camera
Folder) is a layer folder flagged `folder.camera` whose camera keyframes are
the shared `Animation` on it, a curve each for `camera.x`, `camera.y` (the
middle of its view), `camera.scale` and `camera.angle`, keyed linearly
(`sue_paint::camera`). At each frame the frame view carries every camera's
affine map from the canvas to what it sees, and the compositor samples the
folder's layers through it (bilinear, premultiplied; masks to the nearest
pixel), on screen and in every animation export. With the Object tool on a
camera folder, the layers show as they are with the camera's frame over
them: dragging inside moves it, a corner zooms, outside turns it, and Tool
Property sets position, scale and rotation and adds, updates or deletes the
keyframe at the frame shown.

**Timelapse.** A picture that records (`timelapse.record`, set from New or
File, Timelapse) keeps a frame each time its composite settles after a
change, between strokes: a JPEG at most 1280 pixels on its longest side in
Sue Paint's folder (`timelapse/<picture id>/`), so recording adds nothing to
the undo history or the project (`sue_paint::timelapse`). Export Timelapse
lays the frames over white in one size (the last frame's shape at the long
side chosen), every frame at 30 a second or as many a second as fit the
length (skipping frames past 60 a second), holds the last frame a second,
and writes a Motion JPEG AVI (`sue_io::MjpegAvi`, every frame a JPEG and a
key frame, with an index) or an animated GIF. Export Animation, Movie writes
the timeline the same way.

**Rulers.** A picture keeps its rulers as text properties
(`sue_paint::rulers`): `ruler.linear` (two ends), `ruler.special` (parallel
lines at an angle, radial lines or concentric circles about a center),
`ruler.perspective` (one to three vanishing points, the first two on the eye
level), `ruler.symmetry` and `ruler.paths` (curve, figure and pen rulers: open
or closed paths sampled every 2 pixels), so each is undone, saved and opened
with the picture. The Ruler tool has Clip Studio Paint's sub tools: Linear
Ruler, Curve Ruler (clicked points joined by a Catmull-Rom curve, laid with
Enter or a click on the last point), Figure Ruler (a rectangle or ellipse),
Ruler Pen (drawn freehand), Special Ruler, Perspective Ruler (Add vanishing point: two dragged lines
cross at the new point; Delete vanishing point; Fix eye level) and
Symmetrical Ruler; dragging a vanishing point, the eye level or a linear
ruler's end moves it, shown live and recorded as one `SetProperty` on
release. Create Perspective Ruler lays one, two or three points as Clip
Studio Paint does (the middle, the left and right edges at mid height, and
one far below). A stroke follows them through `rulers::Snap`: one near the
linear ruler or a path ruler goes onto the nearest at once (Snap to Ruler); otherwise the guides
through its first point (toward each vanishing point, level and upright
for one point, upright for two, the special ruler's line or circle) wait
until the pen has moved 4 screen pixels, the one running most like the pen
is chosen, and every sample, stabilized point and catch-up point after is
projected onto it, with post correction and flicks off so the line stays
exact (Snap to Special Ruler).

**Text.** A text layer (`sue.paint.text`) keeps its words, font, size, ink,
placement, centering and vertical setting and draws them again after every
edit with `sue_type::raster::draw_text`, which lays lines across or columns
down and right to left and fills glyph outlines (read with ttf-parser from
the shared font library) with an accumulation rasterizer after font-rs.
Words lettered apart (`lettering::words`) are `TextMarks` on the layer that
hold only what differs from it: `draw_runs` gives each run its own font,
style, color and size, and a line the room of its largest letters. Their
size is a multiple of the layer's (`mark_kind::SCALE`), so scaling the
layer or fitting it to a balloon keeps the proportions. With the Text tool
and nothing being typed, Tool Property follows the picked text layer
(`lettering::follow`): a change there opens the words quietly, without a
caret, and closes them as one undo step when the drag or click ends.
Clicked inside a balloon, the Text tool centers the words in it.

**Fit Text to Balloon.** `lettering::fit` turns what the words sit on into
one grid of inside cells: the `manga::Shape` of a Sue balloon under them,
else the smallest area `fill::flood_closed` finds in one layer's ink or in
the whole picture. It measures the words once as one long line, then for
each size from the one asked for down to the smallest picks the breaks
that fill every line about as well for its place in the shape. The breaks
are ordinary line breaks in the words, so typing, the Story Editor and
exports need to know nothing of it. `text.fit` (`Fitted`) records which
breaks were put in, the spaces they replaced and the size asked for; the
next fit takes them out and starts again. An edit moves them with the
words as it moves readings. Spaces, hyphens and dashes break, Japanese
breaks by its line rules, and a word or a reading never does.

**Figure kinds and pose materials.** A drawing figure model's
`figure.kind` makes it a body, a hand (`figure::HAND`) or a head
(`figure::HEAD_JOINTS`); `Body` carries the kind and answers its joints,
framing and presets, so posing, drawing, joint picking and Tool Property
work the same for all three. Pose materials are files in the materials
location's `poses/` (the kind, then `Pose::to_text`), a registered
material kind (`materials::POSE`) whose thumbnail renders the pose and
whose placement poses a figure of its kind.

**Figure meshes, posing and imported models.** A figure's body is a
skinned mesh with morph targets, `crates/sue-picture/assets/figures/
human.sfig`, converted from MakeHuman's CC0 base mesh, rig and targets by
`convert_makehuman.py` beside it (`figure::human`). `Body` shapes it
(type, chart, `figure.parts` sliders, head to body ratio, height); the
hand and head figures are cut from it and subdivided; the hands' veins,
tendons and knuckles are a relief (`three::Relief`) raised in the mesh
and lit per pixel. Poses stay what they were: one turn per joint in
degrees, measured from a stance with the arms straight down, though
the mesh is bound with its arms out (each joint keeps the turn between
the two). The first seventeen body joints are the old ones, so old pose
texts load; shoulders, toes, fingers, jaw and eyes follow. `figure::
posing` has the joint limits, the limb that follows a dragged hand or
foot (`reached`), `aimed_at`, pins (`held`), the hand setup and hand
poses carried onto a body's hands. `three::Surface` and
`render_surface` draw smooth meshes: normals per point, a soft wrapped
key light, a finer picture brought down for soft edges, occlusion from
the depth buffer, guide lines, and a floor shadow (`view3d.floor_shadow`,
`view3d.light_height`). `model3d` imports glTF, GLB and OBJ: the file
is kept as the model's `Encoded` bytes, a skinned glTF becomes a figure
of `Kind::Imported` whose bones are its joints, and imported files are
copied to the materials location's `models/`.

**The 3D drag preview (0.0.9).** While a figure's joint, the object, a
body shape or the camera is dragged (on the canvas or in Tool Property),
Sue Paint draws the 3D layer quickly into its own pixels, in place, and
draws it finely only when the drag is let go. The quick drawing
(`three::Quick`) has no finer picture and no occlusion (`View3D::fast`)
and, on a canvas longer than `quick::LONGEST` (2000 pixels), is drawn
`View3D::shrink` times smaller each way: the camera sees the canvas
whole (`Camera` takes the fractional size, so a small pixel covers
exactly `shrink` of the canvas's and the canvas's edge may fall inside
one), the lines are as many times thinner, and `Quick::put` brings it up
to the layer with a bilinear filter over opacity weighed colors,
writing only where the last preview drew and where this one draws (the
first preview of a drag looks for the part of the layer that is not
clear) and answering the rectangle that changed for the compositor. On
release the layer, its model and its pixels go back to how they were
before the drag and the fine render at full size is recorded as one step,
so the stored pixels are exactly what drawing without a preview gives.
A drag ends only through `finish_drag_3d` (let go, a command or key,
Sue Paint left, Sue quitting through `SueApplet::settle`) or
`cancel_drag_3d` (Esc, a second finger: everything back as it was,
nothing recorded); while one is held the shell takes no undo, save or
quit keys (`captures_keys`) and Sue keeps no work by itself
(`SueApplet::holds_preview` defers the autosave), so a preview is never
saved, exported or undone into. At 4000 by 3000 a drag frame costs about
11 to 13 ms instead of about 50 (`crates/sue-picture/tests/
figure_drag_costs.rs`).

When the GPU compositor shows the picture, the drag is drawn on the GPU
instead, at the canvas's full size, and the layer's pixels are left
alone (`SuePaint::show_on_gpu`): `three::gpu::Kept` turns the
layer's model (`three::shape_of`, which the software renderer draws
from too) into a `composite::gpu::LayerMesh` of plain data: its `Solid`
(points in the world the camera orbits, normals, colors, relief, guide
lines) and the camera, light and shadow map's frame. The solid is made
once while the model stays as it is (its id, revision and place), a model
that is only moved is the same solid seen from elsewhere (`Kept::moved`),
and the GPU keeps the last one by its number (`MeshJob::solid`), so
turning a model of 100,000 triangles sends a few hundred bytes a frame.
The quick drawing uses the same kept shape. Then
`GpuCompositor::set_preview` shows it in place of the layer: the
platform's mesh passes (`CanvasGpu::draw_mesh`, in
`sue-platform/src/gpu_canvas/mesh.rs`: a shadow map, the surface into
half float, float and byte targets, guide lines, edges, finish) draw
`three/mesh.wgsl` into pages of the layer's own squares with nothing
read back, and the composite program reads them as any layer's. The
shader draws what the quick drawing draws, as it draws it (the same
perspective, both light models, self shadows from the 512 cell map,
fog, own colors, pictures read at each point, relief, guide lines,
outline and fold lines grown by the exact distance, the floor shadow
softened from nine points), plus what the fine drawing adds: shading in
hollows, and shadow looked for at four points a pixel and averaged (the
quick drawing's one point speckles where the light grazes the skin). So
letting go changes little: inside a figure the shading differs from the
fine render by 0.7 to 1.6 of 255 on average, with shadows or without,
where the quick drawing differs by 15 to 17. Left out: the fine drawing's soft edges (four samples a
pixel), which the outline covers when lines are on. `three::gpu_tests`
holds it to the quick drawing (alpha in one only at most 0.5 percent of
either's, the silhouettes' middles within 0.25 px, the shading inside
within 1 of 255 on average and at most 0.2 percent of pixels off by
more than 24) and the preview as shown to the fine render (within 2.5
on average, at most 1 percent of pixels off by more than 24); `p9_figure_drag_gpu` runs the drag proofs again with the
canvas on a headless GPU. Until the GPU has shown the drag once (its
program is made beside the interface) the quick drawing goes on. A drag
frame costs the interface about 2.2 ms at 1600 by 1200 and 3 ms at 4000
by 3000 on an RTX 5070, the GPU's own part under 0.3 ms (`frame_costs`,
`3d`), against 6.5 and 11 ms for the quick drawing.

**Filter previews (0.0.9).** A filter's dialog never makes its preview
on the interface thread. When the GPU compositor shows the picture,
nothing is selected and `GpuCompositor::previews_filter` holds (the
tonal corrections the composite program does, Gaussian Blur, Smooth,
Sharpen, Unsharp Mask), `GpuShows::filter_preview` hands it a
`LayerFilter` and the layer's pixels are left alone: a correction
becomes a folder of the layer and the correction, and the blurs run
`sue-picture/src/filters.wgsl` through `CanvasGpu::draw_filter`
(`sue-platform/src/gpu_canvas/filter.rs`: the layer's pages gathered,
blur's three box passes each way over premultiplied colors kept as 16
bit fractions, mixed with the layer as `filters.rs` mixes, into pages
the composite program reads in place of the layer's). Otherwise
`filter_preview::Previewer` makes it on its own thread from the
layer's pixels as they were, the part of the layer on screen first
where `filter_preview::reads` says a crop gives exactly the same
pixels, then the whole layer; the dialog writes in the newest finished
result (only the squares it covers) and shows the last one meanwhile;
Sue keeps no work while a preview is in the layer. OK still runs
`Filter::apply` on the CPU and records it as before; Cancel writes the
layer's pixels back. `gpu_filter_tests` holds the GPU preview to
`Filter::apply` (corrections within 1 of 255; blurs within 0.05 on
average and 2 at most; Sharpen and Unsharp Mask within 0.05 on average,
at most 2 pixels in 1000 off by more than 1, beside clear pixels);
`p9_filter_preview` checks Cancel and OK byte for byte on the CPU and
on a headless GPU. At 4000 by 3000 a slider frame took the interface
150 to 400 ms (Motion Blur 12 s) and now about 2 ms on an RTX 5070
with the GPU drawing it, or about 48 ms (writing in and compositing
what changed) with the worker beside it.

**Filter previews on the GPU, more of them and with a selection
(0.0.9).** This updates the paragraph above.
`GpuCompositor::previews_filter_on` says what the GPU draws for a
layer of a size,
with or without a selection: the tonal corrections as before and,
through the filter programs, Gaussian Blur, Smooth, Sharpen, Unsharp
Mask, Motion, Radial and Zoom Blur, Lens Blur, Mosaic, Add Noise and
the distortions (Wave, Ripple, Twirl, Zigzag, Pinch, Fisheye, Polar
Coordinates, Curved Surface); with a selection also every tonal
correction: those that change each channel alone as a table of 256
values a channel, Hue/Saturation, Color Balance, Binarize and the
gradient maps worked as the composite program works them (a gradient
map read from 2048 of its colors). `filters.wgsl` is a
shared part and five programs (blurs, directional blurs, distortions,
sums, per pixel), small enough for every GPU's compiler. They work in
bytes as `filters.rs` does, sample between pixels as `warp::sample`
does and are handed what is the same for every pixel (a step's offset
or turn, Wave's sines) in `weights`; their own sines turn the angle
back into one round first. The blurs keep floats between their passes
(`across`, four 32 bit numbers a pixel, two of them, 36 bytes a pixel
with the layer's own bytes; see below for how little of the layer they
hold at a time); the 16 bit fractions they kept before made colors far off where
the blur's alpha was a hair above nothing, beside clear pixels, and
half floats (tried for 0.0.9) round values near 255 to an eighth, which
put the blurs a byte off in about a third of the pixels and Sharpen 2
or more off in 5 percent. Lens Blur and Mosaic add whole bytes in 32
bit sums and give the very same bytes as the CPU. The other programs
read the layer alone and do all their work in the finish (no passes,
no `across`): 8 bytes a pixel, about 100 MB at 4000 by 3000. A selection reaches the program as a byte a pixel of the
layer (`filter_preview::cover`, lent by `LayerFilter::lend_mask` under
a number the layer filter carries, so it stays `Copy`) and the finish
mixes by it as `apply` does. The dialog first asks the GPU only to get
ready (`LayerFilter::warm`): the worker's preview shows until
`filter_preview_shown` says every program is made, then the dialog
takes its pixels back and the GPU draws; the 120 frame wait is gone.
The canvas's compositor (`making_filter_programs`) starts the programs
beside the interface once the first picture shows, after its own
program, so a dialog finds them made. Every preview is drawn in parts
(`CanvasGpu::draw_filter_part`): bands of rows, pass by pass, each
submit at most `SUBMIT_READS` (100 million) pixel reads from the reads
a pixel the job names, a share of such submits a frame, doubled while
the GPU is done with them within 30 ms and halved past 70 ms, and none
sent while the last are still on the GPU. The layer's earlier preview
shows until the new one is all drawn, and a change of settings drops
a half drawn one. So no submit runs long enough for the system to
reset the GPU (Motion Blur 200 at 4000 by 3000 in one submit kept an
integrated GPU busy 2.8 s and had it reset), and long blurs over large
layers stay on the GPU: at 4000 by 3000 Motion Blur 200 shows after 3.4
s (Direct3D 12) or 4.1 s (Vulkan) on the integrated AMD, frames of at
most 63 ms meanwhile, against 8 to 14 s on the worker, and after 105 to
140 ms on an RTX 5070; Radial Blur 20 after 0.7 to 0.9 s on the AMD and
20 ms on the RTX (`frame_costs` with `SUE_FRAMES_GPU_ONLY`). A
program that fails to compile is an error the canvas catches (internal
errors too), not a lost device. `gpu_filter_tests` compare what shows
(a color's difference times the larger alpha) on the picture and on
the preview's own pixels: blurs within 1, Sharpen within 2 (3 at amount
3), Unsharp Mask's threshold tipping in a few pixels in 100000 (by the
threshold times the amount), the directional blurs and distortions
within 1, Lens Blur, Mosaic, Add Noise and the tables exact, with and
without a selection, the corrections that mix channels within 1 with
one, and a filter changed while drawn in parts shows the new one; `p9_filter_preview` drags Motion Blur and Mosaic
too, and two filters with a selection, on a headless GPU. On the CPU
`Filter::apply` runs the directional blurs, distortions, Lens Blur, the
box blurs, the per-pixel filters, Crystallize, Remove JPEG Noise and
Chromatic Aberration row by row on every core (`by_rows`; the box
blur's columns in bands), each row worked as before so the bytes are
the same (`filters_exact_tests` keeps the old loops to compare);
`filter_costs` times them (Crystallize from 1.55 s to 49 ms, Remove
JPEG Noise from 480 to 51 ms, Chromatic Aberration from 434 to 61 ms,
best of 5): at 4000 by 3000 Motion Blur 30 went from
15.4 to 2.1 s, Motion Blur 200 from 109 to 14 s, Radial Blur 20 from 36
to 3 s, Zoom Blur from 20 to 1.8 s, Lens Blur 64 from 9.5 to 0.4 s, the
distortions from about 600 to 50 ms and Add Noise from 240 to 15 ms (8
worker threads). On the GPU a frame of these previews costs the
interface about 1.3 to 3 ms (`frame_costs`, `filter`); the GPU's own
part is 14 ms for Motion Blur 30 and 87 ms for Motion Blur 200 on an
RTX 5070, and on the integrated AMD 500 ms for Motion Blur 30, 390 ms
for Zoom Blur, 240 ms for Lens Blur 20, 107 ms for Mosaic and 47 to 70
ms for Add Noise, Twirl and Wave (Gaussian Blur 50: 770 ms).

**Filter previews in strips, where the view is (0.0.9).** A
`FilterJob` names the part of the layer it draws (`area`), how far
round a pixel its passes read all told (`reach`, across and down) and
what its strips align to (`align`). The executor works the area in
strips of rows: a strip's `source` and `across` hold its rows and the
reach above and below (and the columns within reach), sized so they
take at most `strip_bytes` (128 MiB; 48 MiB on a phone, a budget of
`BUDGET_MOBILE` or less), and are given back as soon as the job is
drawn; `out` holds the area. The programs work in layer pixels:
`params[60]` says where the strip's textures sit in the layer,
`params[61]` where the texture drawn into does and the layer's size,
and every read is clamped to the strip (`kept`), which only pixels
beyond the reach would notice; `box_step` clamps once, in the strip's
own pixels, which reads what clamping to the layer and then the strip
reads (clamping twice made Gaussian Blur 50 four times slower on an
RTX). Reach: the blurs three box radii and one, Motion Blur half its
distance and two, Lens Blur whole rows and its radius down, Mosaic
none but its blocks, Add Noise and the per-pixel programs none; the
turning and scaling blurs and the distortions read anywhere (one strip,
the whole layer, 8 bytes a pixel as before). `LayerFilter::view` is
the part of the layer the canvas shows (`visible_in_layer`); the
compositor draws the page squares it needs and does not hold yet for
the filter and the layer's stamps, keeps those it holds while the view
moves, finishes a drawing under way before starting the next, and
shows the layer's own pages elsewhere. At 4000 by 3000 the blur,
Sharpen and Unsharp previews took 445 MiB of textures (40 bytes a
pixel) while drawing and kept them while the dialog was open; now
at most 173 MiB while drawing (a fresh Gaussian over the whole layer;
the result, 46 MiB, stays between changes) besides the 46 MiB of
preview pages, and about 64 MiB zoomed in to a sixteenth of the layer
(`frame_costs` with `SUE_FRAMES_GPU_ONLY` prints both). The strips
read their reach twice, so a whole-layer blur costs about 1.2 times
the GPU time it did (Gaussian Blur 50 on the integrated AMD 840 ms
before, 950 to 1020 ms now; on the RTX 5070 about 38 against 46 ms
back to back), while frames stay shorter (longest 75 against 145 ms
on the AMD) and a zoomed-in view shows in 30 to 110 ms on the AMD
instead of 125 to 840. A phone's GPU also gets submits of a quarter
of `SUBMIT_READS` (`submit_reads`). Unsharp Mask's threshold is
decided on two bytes, the pixel's and the blur's, as `apply` decides
it; `gpu_filter_tests` show the preview is exactly `apply`'s
threshold and push on the GPU's own blur, so it misses only where the
blur is a byte off (10 to 24 bytes of 1.4 million, against 44000 to
67000 bytes where the blur is). Making that blur exact would take the
CPU's running sums in the CPU's order, a sequential sum along every
row and column that a render pass cannot do. Gaussian Blur 50 reads
59 pixels a pass, six passes: the box radius is the CPU's, and pairs
read between pixels cannot halve it (the floats are not filterable,
and a filtered read rounds its weights). Smart Smoothing runs on every
core and blurs its gray once instead of in four alike channels (an
opaque gray is premultiplied by exactly 1, so the bytes are the same),
and the box blur's columns are written straight into place: Smart
Smoothing from 773 to 165 ms, Gaussian Blur 12 from 149 to 102 ms,
Sharpen from 169 to 112 ms, Unsharp Mask from 164 to 111 ms
(`filter_costs`, back to back, best of 5, same hashes). It has no GPU
preview: its fields (the blurred gray, the nearby peaks of it and of
the original, per channel) need more than the two textures of floats
the passes have.

**Figure skinning, whole body moves, faces and model looks (0.0.82).**
`figure::skin` bends the skin: the joints' moves are blended as dual
quaternions (a per joint share in `Shaped::dual` keeps the plain blend
where a ball joint swings far), the twist of the upper arms, forearms,
thighs and shins is spread along them (`Shaped::twists`, measured by a
swing and twist split of each joint's turn), helpers carry skin part of
the way between two joints (`Shaped::helpers`: the asset's joints named
`+...`, the side of the hip a third of the way with the thigh), and the
point of a folded elbow or knee is pushed out (`Shaped::hinges`). Skin
joints are numbered with `u16`. `posing::moved` moves the whole body by
a shift of its root: the limbs of the pins, and the feet of a body that
keeps to the ground, reach back for where they were on a copy that does
not keep to the ground, and the figure's `object.x`, `y` and `z` take
the shift (`set_pose_placed` is the one step); `leaned` bends the spine
and chest; `figure::arrows` are the translate manipulator's. Presets
whose hands rest on the body are settled by `posing::settled`. The face
is more of `figure::SLIDERS` (`FACE_GROUPS`, `Slider::suits`), kept in
`figure.parts` like the rest; `EXPRESSIONS` are sliders of their own;
`figure::gaze` and `with_gaze` turn the eye joints; irises are points
added on the eyeballs with a color (`Shaped::colors`). `three::Surface`
takes a color at each point, places on pictures and `Texture`s, and
`Buffers::color` carries them to `draw`. `model3d` reads a glTF's base
color factor, picture and point colors and its morph targets, turns an
OBJ and its material file into one GLB, and shows a model by its
`Look` (`model.colors`, `model.morphs`; another look is another cached
rig); `figure.limits` is an imported figure's own limits switch.
See-through materials are part of `three::Finish`: `Clear` says what the
clear parts of the base picture do (`Holes` from glTF's `MASK`, `Through`
from `BLEND`, `Pieces` for `VRM/UnlitTransparent`, whose triangles lie
over each other in their own order) and `opacity` is the base color
factor's alpha. A material marked see-through whose picture has no clear
pixel is `Solid`. `Surface::solidity` answers for a point of a triangle.
The rasterizer keeps solid points in its depth pass and lays half clear
ones over them from far to near; `Buffers::cover` is then how much of the
pixel the model fills and `Buffers::faint` marks pixels no outline
follows. A shadow map leaves out what is less than half solid. The drag
preview's one pass has no half clear points: `gpu::Atlas` keeps an alpha
plane behind the colors, and bits 18 to 23 of a vertex's `maps` hold the
alpha below which `mesh.wgsl` drops a pixel. A model with `Pieces` uses
the software's quick drawing instead.

**Exposure sheet, curved text, fog.** `anim::sheet` reads a folder's
keys as cels, blanks and holds a frame each; `sheet_csv` and
`from_sheet_csv` write and read it, cels named by their layers.
`sue_type::raster` lays text along `TextSpec::path` (`lay_out_on_path`),
each line on its own offset curve and each glyph turned by its outline's
`turn`. The 3D renderer turns the light with the camera's yaw when
`view3d.follow_light` is on and keeps a fog amount per pixel from its
height (`view3d.fog`, `view3d.fog_height`), which `draw` whitens toward.
`sue_io::encode_webp_animation` wraps each frame's lossless `VP8L` in
`ANMF` chunks behind `VP8X` and `ANIM`.

**Layer comps.** A picture keeps its comps as text in
`picture.layer_comps` (`comps::encode`): each comp names its layers by
`EntityId` with their visibility, opacity and blend. Showing one is one
`Batch` of `SetProperty` (`comps::apply`); exporting applies it, flattens
and reverts it, so the document is left as it was.

**Vectors out and corrections on many layers.** `sue_io::svg::write_svg`
writes an `SvgDrawing` that `parse_svg` reads back; `vector::svg_shapes`
turns each vector line into an outline as wide as its brush made it.
`keep_filter` keeps a filter's result as one `Batch` of `RasterEdit`s,
reaching every layer in the document's `picked` list when the filter is a
tonal correction (one `Filter::to_text` can keep).

**Smart Shape.** While a stroke's pen rests (`smart::HOLD_SECONDS` within
`smart::HOLD_REACH` screen points), `smart::recognize` reads the stroke's
samples and answers a line (the tenth of the samples that stray most is
left out, so a spike does not spoil it), arc (the least-squares circle,
fitted again over the samples that stayed with it),
ellipse or polygon (Ramer-Douglas-Peucker corners that every sample lies
near), densely; `Stroke::reshape` puts the pixels from before back and
draws the shape, which keeps it a single stroke for undo. Lifting is not
needed to adjust the result: while the pen stays down, `Shaping` (built on
`smart::pivot` and `smart::dragged`) keeps the figure under the pen, a line
stretched and swung from its first point, a closed figure rotated and scaled
about the middle of its box. Each redraw starts from the figure as recognized,
so dragging back and forth cannot pile up error. APNG export
(`sue_io::encode_apng`) writes each frame's PNG data as `IDAT` or `fdAT`
chunks behind `acTL` and `fcTL`.

**Folios and text layout.** A story's folio (`story.folio`, its size,
place and `story.first_number`) is drawn by `story::draw_folio` onto every
exported page and shown on the canvas; `story.start` pairs the first page
with the second in `story::spreads_from`. `sue_type::raster` lays text out
once (`lay_out`) for both drawing and carets, with letter spacing
(`tracking`), line spacing (`leading`) and `Justify`.

**Balloon shapes and effect lines.** A balloon layer's `manga::Shape`s are
ellipses, rounded rectangles, clouds (puffs round an inner ellipse),
flashes (uneven spikes) and outlines drawn with the Balloon pen, plus
tails; a thought balloon tail is three shrinking ellipses. Each shape is a
signed distance (a general even-odd polygon distance for spikes and drawn
outlines), so all of them fill white as one and share one outline. The
Figure tool's Saturated line and Speed line draw with Sue's pen onto an
effect line layer (`sue.paint.effect`) that keeps its `manga::EffectLines`
as text in `effect.spec` and draws again from it after every edit:
saturated lines stop at the ellipse dragged, full width until near their
point. Curve and polyline balloons and the polyline frame lay corners one
click at a time in the studio's `polyline` (with `polyline_for` naming the
sub tool), the curve through them a closed Catmull-Rom spline. Under the
Object tool a frame border or effect line layer is edited by
`comic::ComicEdit`, outlined while dragged and kept as one step on
release. Frames now take any simple polygon: their distance is the
even-odd one. Words are
typed on the canvas (`lettering::Typing`): a hidden egui text box takes the
keys (so the studio's shortcuts and the global undo stay away), the words
are drawn into a texture over the canvas as they change, and
`sue_type::raster::caret_slots` places the caret, which blinks with the
shared `sue_type::caret`. While letters are picked, Tool Property shows
and changes their look. An edited layer shows empty in place
while typed over, and gets its pixels back before the change is kept as
one transaction when typing ends.

**Tonal corrections.** Tone Curve (a `Response` for RGB and each channel, run
through a table per channel), Level Correction, Color Balance (shadows,
midtones and highlights weighted by brightness) and Gradient Map join the
filters, each previewed in place and recorded as one step.

**Correction layers.** A correction layer (`sue.paint.correction`) keeps
a correction as text (`Filter::to_text`, in `correction.filter`) and
changes everything composited under it without touching those pixels:
the compositor runs corrections that treat channels apart through a
table of 256 values a channel, others pixel by pixel, and mixes the
result in by the layer's opacity. Clipped to the layer below, it changes
only that layer. Its dialog writes the setting in place while it is
open; OK records it as one `SetProperty`, Cancel puts it back (and
undoes a layer just made).

**Blend.** The Blend tool reworks the pixels already on the layer
(`sue_paint::blend`): Blur averages around each pixel, Finger Tip drags color
along the stroke, and Liquify moves the picture (Push along the stroke,
Expand, Pinch and Twirl about the brush's middle). Dabs land every fifth of
the brush, each reading a copy of its patch from before it, weighted by a
smooth falloff and the strength; the drag is one `RasterEdit`.

**Puppet warp.** Edit, Transform, Puppet Warp puts pins on the current
layer: dragging one bends the layer around the others by rigid moving least
squares (`sue_paint::warp`, after Schaefer, McPhail and Warren, 2006), so
shapes turn and move without smearing; the preview is worked out on an 8
pixel grid and filled in between, OK bends it on a 2 pixel grid as one
`RasterEdit`, Cancel puts the layer back.

**Pigment pooling.** The zero default of `paint.watercolor_pooling` keeps
existing brush replay unchanged. The finish pass requests enough coverage
around tile edges to smooth the waterline and concentrates pigment inside
the painted area.

**Stories.** A comic or manga is an entity of class `sue.paint.story`
(`sue_paint::story`) whose pages are ordinary pictures, its ordered
`sue.child` relations, with its binding (`story.binding`, right for manga).
Pages are added, inserted, duplicated with their layers, deleted with their
layers and moved, each one undo step; the Page Manager lays them out as
spreads facing each other by binding, and Export All Pages writes them
numbered in any picture type.

The bounded CMC reader follows the story index by node id, resolves
local page names beside the index and prepares one reversible edit on a
worker. The operation accepts at most 120 pages of up to 128 MiB each
with a 1280 MiB shared estimate for encoded pages, raster data and masks.
The picture property `sue.paint.clip_import` records conversion facts for
the File menu. The META entry `sue.paint.open_canvas` restores the picture
in focus when a project was saved. Older files can lack this entry.

**Manga.** A frame border layer (class `sue.paint.frame`) keeps its panels,
convex polygons, in `frame.panels` with its border and gutter, and draws
them clear inside, inked at the edge and paper-colored in the gutters, so the
layers under it show only inside the panels; layouts make the panels, the
Frame Border tool adds rectangles and divides a panel along a dragged line
by clipping it with two half-planes a gutter apart. A balloon layer
(`sue.paint.balloon`) keeps ellipses and tails in `balloon.shapes` and draws
their union white with one outline. Each edit is one step that holds the
shapes and the drawing together (`SetProperty` with `ReplaceComponent`).
Focus lines, speed lines and screentone are filters; the lines are inked with
the brush engine itself as pressure-tapered pen strokes.

**Animation tools.** Graph handles, repeated ranges and reusable motion
use the layer and camera tracks. `anim::motion::batch` edits several keys
of one curve: `Selection::fit` shortens a gesture at the keys, frames and
values it may not pass, and `edit` makes it one undo step. The Graph
Editor and `sue_motion` share it. Pin bindings live on the affected layer.
Storyboard cards reference source timelines and keep separate durations.
See [animation data](docs/animation-data.md) for storage and preview
limits. Movie exports stream interleaved audio and video into a seekable
temporary file on desktop. A failed write leaves the destination intact.

**Animation.** A picture's timeline is the shared `Sequence` on the picture
(`sue_paint::anim`): its rate is the frame rate, each track of kind
`sue.paint.cels` is an animation folder, and each clip is a key that shows
one cel, a layer of the picture by id, until the next key (a blank key shows
nothing); `anim.length` holds the length in frames. At a frame the
compositor takes a `FrameView` that hides the cels no folder shows and draws
the cels before and after tinted blue and green at a third of their opacity
(onion skin). Onion Skin Settings (`anim::Onion`, kept on the picture as
`anim.onion`) choose how many cels show before and after, Clip Studio
Paint's color modes (Color, Half color, Monochrome: how far each cel's color
gives way to its skin color) and an opacity that starts at a level and drops
a step per cel. The light table is a `sue.paint.light_table` relation from a
cel to each layer registered to it; while that cel is drawn the frame view
shows them in their own colors at the light table's opacity. Playback
advances by the frame rate, and moving to a frame makes its cel the current
layer. Animations export as an animated GIF
(`sue_io::encode_gif_animation`) or a numbered picture sequence.

Each animation folder is also a layer folder in the picture's stack, as in
Clip Studio Paint: a `sue.folder` flagged `folder.animation`, its cels the
layers in it by the same `sue.paint.member` relation every layer folder
uses, and its track names it by `EntityId` in the track property
`anim.folder`. New Animation Cel makes the cel inside the folder picked
(or the one the picked cel is in) as its top layer; a folder's track shows
only its own cels, and every cel in it that the track does not show at the
frame is hidden. Dragging a layer onto a folder in the Layer palette puts
it in; a cel dragged out leaves the folder's timeline (its keys go blank),
all in one transaction. Deleting or ungrouping an animation folder takes
its track too. Projects from 0.0.74 and before, whose tracks name no
folder and whose cels sit loose in the stack, still open and play as they
did; when Sue Paint first shows such a picture, `anim::gather` puts each
track's cels into a new animation folder named as the track, one undoable
step (a test loads that older layout).

**Other edits.** Fill floods the current layer or all layers within a
tolerance and grows one pixel under anti-aliased lines; Close gap floods as
if the lines were a few pixels thicker, so small breaks hold the fill in,
then grows back out to the lines (`fill::area`, tile by tile), and Area
scaling spreads it further under them (`fill/scale.rs`): by a square, a
disc, or up the ink to its darkest pixel, in steps to a darker neighbor
only, filling specks of up to four pixels left between two such climbs
(not a dot of ink). Fill narrow areas gives back the corners the thicker lines
swallowed, which lead neither to another area nor to the picture's edge.
What lines close off in a loop (Close and fill) or under a swept pen (Paint
unpainted area) is the clear part no way leads out of
(`fill::enclosed_area`, `fill::unpainted_area`, `fill/closed.rs`), looked at
only round that shape. A fill up to the darkest pixel keeps the ink seen:
above the ink it stops one pixel before the crest, and on the ink's own
layer it goes behind the line. Each of them is tested against a version
written pixel by pixel over the whole picture (`fill/plain.rs`). Gradients
run linear or radial, drawing color to transparent or main to sub; figures
draw lines,
outlines and filled shapes; selections are coverage masks (rectangle, ellipse,
lasso, auto select; new, add, subtract, intersect) that every edit stays inside,
drawn as an outline. Edit and Filter commands (clear, fill, flips, recolor,
brightness to opacity, reverse gradient, brightness and contrast, hue,
saturation and luminosity, posterization, binarization, blurs, sharpen, mosaic,
noise) rewrite a copy of the layer and record the smallest changed rectangle;
dialogs preview in place and undo nothing until OK. Layer changes use the
generic edits, named the way people say them ("Hide Layer", "Move Layer").

**Compositing.** Layers composite bottom to top with `BlendMode::composite`,
clipping to the nearest unclipped layer below, over a checkerboard where the
picture is clear. The screen image recomposites only the painted rectangle
while a stroke is drawn and everything when the arena changes behind it (undo,
a property, a new layer), detected by the layers' revisions; large areas are
split into bands of rows on every core. Exports (PNG, JPEG over white, JPEG XL)
flatten the paper and leave draft layers out.

**Every menu item works** (a test fails if one is left grayed). The last ones
built on shared pieces: `sue-io` gained a layered Photoshop codec (`psd`: PSD
and PSB, PackBits, folders as section dividers, blend keys, opacity,
visibility, clipping, Unicode names, layer masks, print resolution,
layer locks and conversion flags). A native canvas can retain the original
conversion report in `sue.paint.psd_import`. Sue also has an SVG shape reader (`svg`: every path
command, the basic shapes, transforms and the view box) and `decode_frames`
(animated GIF, PNG and WebP, Motion JPEG AVI), each with round trip or read
back tests. Clip Studio Paint files have their own codec (`clip`), on a
small SQLite reader and writer in plain Rust (`sqlite`: table b-trees,
overflow chains, records; no C, so it builds for every target, the browser
included). A `.clip` is chunks: `Head`, one `Exta` per bitmap (256 pixel
tiles, each zlib'd as an alpha plane then BGRx), the `SQLi` database (canvas,
layer tree by first child and next index, mipmap, offscreen) and `Foot`.
`decode_clip` answers the same `Psd` records, so Sue Paint opens it through
`psd_io`; `encode_clip` writes the tables Clip Studio needs (checked by
opening the files in Clip Studio Paint 5) plus a `SueProject` table holding
the picture's own `.sue` bytes, which `clip_io::embedded` spawns back with
the same entity ids. Sue Paint saves `.sue` (`sue_paint.save_format`
picks the type Save As offers first) and converts `.clip` through
`ClipDocument` (below). Neither format has a World Space: both writers
work on a copy of the scene (`three::world::still`) in which each camera
is a raster layer of what it sees at the playhead and its sources are
hidden layers. Sue Paint maps them onto layers (`psd_io`), vector lines
(`vector::from_svg`, with what is filled on a raster layer under them,
`vector::fills`) and animation cels (`anim::import_frames`). Convert Layer
traces raster pixels to vector center lines (`vector::trace`: Zhang and Suen
thinning, chains walked between ends and joins, widths from a chamfer distance,
Ramer, Douglas and Peucker simplification). Brush tips can be pictures
(`brush::TipShape`, registered by name so a vector line keeps its tip).
Rotating the canvas a quarter turn moves rasters, masks and vector lines
together in one edit; Merge Selected Layers composites the picked layers with
their blend modes into the lowest. Story gained Combine and Separate Pages
(re-parenting layers between page pictures), page settings, story
information, the Story Editor and batch text import; View gained page frames,
a ruler bar, snap to grid, the tone area and a CMYK soft proof (`proof.rs`:
separation with an ink limit, dot gain and inks laid over the paper's color).
Print lays pages on paper as a PDF (`print.rs`) handed to the system viewer
through `sue_platform::open_document`. For desktop image paste, the platform reads RGBA from arboard on an
interactive paste. Recording, action replay and headless runs use only
the internal copy. External pixels land untrimmed via `doc::landed`.

Windows OLE drops use a thread-bound target in `sue-windows`. The
platform owns the position and question for each viewport. After
explicit acceptance, a single HTTPS fetch can return an image to a
transient handle. Canvas routing records the request, view, picture
and document point together. A delayed response cannot take a new
tab index as its destination. Memory-backed paths are never save paths.

Compact bar settings reuse the desktop command and slot editors. Only
the narrow layout scrolls to a newly inserted row. Hand focus saves a
drawing view per canvas tab and leaves the figure and camera unchanged.
The pressure hold option uses the last sampled pressure on pen-up only.

The stroke worker separates projected tip positions from committed
samples. Apply velocity and taper limits through the shared brush
response data. Vivid watercolor uses the same preset path for live
ink and replay. Native touch cancellation also restores dock drags.

The figure renderer keeps up to eight imported skin weights and a
per-material finish. Both render paths use the same surface factors.
The GPU preview packs filtered maps into an atlas and falls back to
vertex samples when too many maps are present. Only one UV set is read.

Paint text marks use UTF-8 byte offsets internally. Native Clip Studio
range lengths are UTF-16 units after restoring the original newline
convention. The rasterizer resolves faces, glyphs and advances together
for drawn letters and caret slots. Mixed family and size are stored but
approximated on screen. Opaque mask and text records need preservation
when editing adjacent metadata.

PCM snapshots share their backing storage until mutation. The transport
requests bounded blocks from an indexed mixer. Animation encoders write
frames sequentially and quantize cumulative frame boundaries. Audio
export uses bounded resampling for WAV and AIFF and shares the same
worker cancellation and atomic replacement path as the movie exports.

The preview's `batch` module scopes repeated filters to a single story
and builds one reversible edit. It checks the source revision, resolves a
unique matching raster and applies each page to a separate scratch
buffer. Aggregate source bytes are bounded before patch generation.
No additional files are opened or overwritten by the batch.

Auto Action previews use a bounded
layer sample and canvas selection coverage. Apply checks the target again
before building a single undo transaction. The offline
[script compiler](docs/paint-action-scripts.md) writes ordinary action
sets and accepts only known steps with validated parameters.

When build or publication dates are missing, the update check uses
the [package version mapping](packaging/package-version.md) for the
one public label whose order changes. Ordinary semantic version
comparison stays independent. The offline packaging check requires
the full list of outputs including the optional systems.

Auto Actions, the Item Bank and
registered workspaces are plain text files in Sue Paint's data folder.

The `.clip` codec is a folder, `crates/sue-io/src/clip/`: `container` (the
header and the chunks; `layout` lists every chunk that can be walked and
says where a broken file breaks), `offscreen` (bitmaps, tiles and the
`Attribute` blob; `attribute_parts` and `survey_bitmap` describe one
without building a picture), `schema` (table and column names, blend mode
numbers), `read` and `write`. `sqlite::Database` opens a database and
reads only its schema; `lazy_table` answers rows whose blobs stay places
in the file until `blob` or `blob_range` asks for one. On these stands the
survey tool for the converter's work, `sue-cli clip dump <file>` and
`sue-cli clip diff <before> <after>` (`bins/sue/src/bin/sue-cli/clip.rs`):
chunks, bitmaps block by block, every table with its `CREATE` text, row
count and rows, known blobs by their parts and unknown ones by their
bytes. It only reads.

`clip::read` and `clip::write` go through `ClipDocument` (`clip/model.rs`),
a neutral tree: the canvas, the root folder and its layers with their
columns as the file has them (type, folder bits, lock bits, clip,
opacity 0 to 256, the blend number, so Glow Dodge and Add Glow keep
theirs, visibility and mask bits, offsets, the paper color), each layer's
pixels and mask as `ClipBitmap`s (the attribute by parts, the blocks
still compressed, any size and place, off the canvas included; `decode`
unpacks color or one channel, `color` and `gray` pack), draft and
reference marks in Sue's own `SueLayer` table until the survey finds
Clip Studio's columns for them, and `ClipForeign`: chunks, tables, rows
and columns the model does not name, the shapes of the tables it does,
and the bytes around the chunks. A file Sue wrote, read and written
again, gives the same bytes; a file from Clip Studio keeps its data but
not its byte layout (rows and chunks are laid out as Sue writes them).
Ids that are missing or repeated are made from a fingerprint of the
document, so two pictures never share them.
`decode_clip` and `encode_clip` stay for Sue Paint as the `Psd` records
it opens and saves today, through the same model (`write::document_of`).
`clip::testkit` builds the documents the tests run over, with foreign
data under names no code knows.

Sue Paint converts a `.clip` to and from its picture model without the
`Psd` records (`crates/sue-paint/src/clip_io/`): `to_sue` makes a picture
of the canvas and an entity of each layer and folder (masks as masks,
paper as paper, folder blend and clipping, draft and reference, pixels
off the canvas), `to_clip` writes a picture back. On every entity it
makes, `to_sue` puts a `clip.foreign` component (`sue_model::Foreign`,
`docs/clip-foreign.md`): the layer's row, bitmaps and unknown columns as
read (`keep`), or, on the picture, the canvas row, the `Head` chunk and
`ClipForeign`, each with a SHA-256 fingerprint of the entity as made
(`print`: name, class, properties, pixels and mask; not its place in the
stack). `to_clip` writes the kept layer back whenever the fingerprint
still matches, so a layer not changed in Sue round-trips exactly, across
a save and reopen of the `.sue` too (revisions are not saved, a hash
is); a changed layer is written from the model and loses only its own
kept data. Both directions fill a `Report` (exact, approximated, kept,
flattened, left out) that a notice says in one line. A `.clip`
always opens from its layers; a hidden `SueProject` copy is neither
written nor read. A Clip Studio text layer can hold several texts: the
first in its own columns, the others in the `TextLayer...Array` columns.
`clip/native/boxes.rs` splits such a row into a closed folder, which
keeps the whole row in its `clip.foreign`, and one ordinary text layer
per text, which keeps its own records. So the Text tool, the Story
Editor, Fit Text to Balloon and the local tools need nothing of their own
for them. `to_clip` joins the folder into one row again: an untouched
folder gives back the row byte for byte, an edited one keeps the records
of the texts that did not change, the ids Sue does not know and every
other column. A folder whose texts have settings one layer cannot hold
(opacity, mask, blend mode, cels, a track) is written as a folder. Arrays
that do not read as such leave the layer whole. Save in
Sue Paint (`studio/saving.rs`) writes the project unless the canvas was
opened from a `.clip` (asks once: export back or a project beside it) or
from a flat picture Sue writes (writes it back, asks once before merging
layers).
The model types every other kind a `.clip` carries (`clip/kinds.rs`):
`ClipLayer::content` is a fill, a gradient, a correction with its
settings, text, vector lines, a frame border folder, a balloon, a 3D
layer, an animation folder with its cels or the 2D camera, beside the
layer's effects, palette color, rulers and thumbnail; the document has
its layer comps, the timeline (tracks, keyframes, sound) and the canvas
preview. Layers elsewhere are named by `ClipLayerPath`, never a row id.
Until the survey shows how Clip Studio stores these, they live in Sue's
own `SueLayerPart` and `SueDocumentPart` tables, one versioned part per
row (`clip/parts.rs`, described in `docs/clip-sue-tables.md`); Clip
Studio sees each layer's pixels. A part of an unknown kind or a newer
version, or one that does not decode, stays as it was and is written
back. `ClipNative` points at the two blobs of Clip Studio's own
generated layers Sue can find (`FilterLayerInfo`, `GradationFillInfo`)
without reading them. A test reads and rewrites every `.clip` under the
folder `SUE_CLIP_CORPUS` names, when it is set, and prints what the
model does not type yet.

Sue Paint maps those kinds to its own models both ways (`clip_io/layers.rs`
for a layer, `clip_io/extras.rs` for the picture): fill, gradient and
correction layers, text (`Lettering`), vector lines (`Geometry`), layer
effects, palette color, the picture's rulers (hung on the layer they
belong to), layer comps, and the timeline: each animation folder's cels,
layer and camera keyframes, the camera folder, sound (a float WAV) and
where a layer shows. Clip Studio is given each such layer's pixels (a
fill or gradient as `rasterize_any` draws it, a correction empty) and the
layer color effect in its own `DrawColor` columns. Each mapping says
what had no place on the way, and the `Report` grows "live" (Clip Studio
sees pixels, Sue reopens it live), "Sue only" and a line per picture
part. So that an untouched import still writes back what the file held,
the open applies its edit to a scratch arena once, fingerprints what
`extras::parts` makes of the comps, rulers and timeline there, keeps
that print with the canvas (`keep` version 3) and hands out the settled
entities as one undoable edit; an export that makes the same print
writes the file's own parts back, and the preview is drawn again only
when a layer changed.

Since the survey of Clip Studio's own files (2026-11-16), the writer
also puts fill, gradient (linear, ends held), text and vector layers,
palette color and the layer color's sub color into Clip Studio's own
storage (`crates/sue-io/src/clip/native.rs`): `GradationFillInfo` with
`LayerType` 2 and a white mask, the text's records with `LayerType` 0,
and for vector lines a `VectorObjectList` row whose strokes sit in an
`Exta` chunk, drawn with a plain pen added to the document's brush
tables (found again, never added twice). So Clip Studio opens them live.
Sue's own parts are still written beside them, for what Clip Studio has
no place for. The reader decodes the same columns: a file Clip Studio
saved (it drops Sue's tables) opens live in Sue, and where Sue's part and
Clip Studio's columns disagree (the layer was changed in Clip Studio),
Clip Studio's columns win. A kept layer whose columns already say what
its content says keeps them byte for byte. Gray layers (an alpha and a
gray plane) decode as color; block checksums are Adler-32 as Clip Studio
writes them; a kept `ElemScheme` has its `MaxIndex` raised past every id
Sue wrote. Corrections, rulers, comps and the timeline stay in Sue's
tables until their storage is observed. The report's `Native` outcome
names the layers written this way.

`.clip` and `.psd` are in the `FormatRegistry` as `LayeredFormat`
(`crates/sue-io/src/layered.rs`): import gives a layered picture with
folders folded into their layers and the original file kept as
`Encoded`, and export gives that file back while the layers' fingerprint
(`import.fingerprint`) still matches, otherwise writes the layers. The
`.psd` codec reads 8 and 16 bits a channel (raw, RLE, zip), layer masks
(`PsdMask`) and the resolution (`psd_info`), and writes masks and, with
`encode_psd_at`, the resolution.

---

### 3.8 The writing engine (`sue-writer`) and typography (`sue-type`)

Sue Writer is no longer a studio. What it was built from stays, for Sue
to use for writing elsewhere (story boards, lettering, scripts): rich
text, fonts, styles, layout and typesetting in `sue-model` and
`sue-type`, and in `sue-writer` the templates, manuscript projects and
compiling to publishing formats, with no interface of their own.

**Rich text (`sue-model::text`).** A document is a `StringBuffer` with
`TextMarks`. Paragraphs end with a newline, and that newline carries the
paragraph's own marks (`style`, `heading`, `list`, `level`, `align`, indents,
spacing, `page_break`), as a word processor's paragraph mark does: a
paragraph mark covers its whole paragraph, newline included, so an empty
paragraph keeps its style, and a rich text ends with a newline.
`TextMarks::insert_text` and `delete_text` keep them right through typing,
pasting (pasted text brings its own marks, `source`) and joins (the joined
paragraph keeps the first's marks, unless the deletion took that one from its
very start). Character runs are read once for every view and format
(`runs`, `CharFormat`, `marks_by_paragraph`). New kinds: `align`, `indent`,
`indent_right`, `first_indent`, `line_spacing`, `space_before`, `space_after`,
`page_break`, `level`, `highlight`, `script`, `small_caps`, `endnote` (as
`footnote`, printed at the end), `caps` (all
capitals: shown and printed upper case, kept as typed), `footnote` (the
note's text, on the words it follows) and `embed` (an entity shown on an
object replacement character).

A line break inside a paragraph (`Shift+Enter`) is `LINE_BREAK`
(U+2028): the layout breaks the row there (one character for one, so caret
places hold), the typesetter ends the line unjustified, and the formats
write `w:br`, `text:line-break`, `br`, `\line` or a Markdown hard break and
read the first two back.

**Tables in the text (`sue-model::table`, `sue-type::tables`).** A word
processor's table is an entity of class `sue.text_table` holding the shared
`Table`, shown where an `embed` mark names it, on an object character in a
paragraph of its own (as a picture is). `Table::grid` makes every cell an
empty text so a new table's size is its shape; `sue.table.header_rows`
(`Int`) and `sue.table.widths` (shares of the line) are properties of the
entity. `Reshape` inserts and removes rows and columns as one undo step
with its exact inverse (removed cells and column definitions come back).
`sue-type::tables` lays a table out as one block whose rows are the block's
rows, so page view breaks it between rows, and repeats the heading rows at
the top of each later page; the editor paints it and hit-tests cells, and a
caret in a cell (`CellCaret`) types there in place, recorded with
`Typing::hold` so a burst in one cell is one undo step that the shell's
`Ctrl+Z` sees like any other typing. `Tab` moves on and adds a row in the
last cell. A copied document, a snapshot and a restored snapshot get copies
of their tables, so they never share one. The typesetter sets tables for
print with ruled cells and repeated heading rows; Word (`w:tbl`, a repeated
`w:tblHeader`), OpenDocument (`table:table` with header rows and column
widths), HTML and EPUB (`thead` and `tbody`), RTF (`\trowd` rows, `\trhdr`),
Markdown (pipe tables) and plain text (tab-separated rows) write them.
`sue-io::publish::read_docx` reads a Word file's top-level `w:tbl` back as
a table entity (`sue_model::text_table`, with `w:tblHeader` rows and the
`w:gridCol` widths) set in the text, handing the entities back in
`Imported` for the importer to spawn in the same step; `from_docx` keeps
reading tables as words for callers that want text alone. `read_odt` reads
OpenDocument text the same way: named and automatic styles (with their
parents) for headings, alignment, page breaks and character formatting,
nested lists numbered or bulleted by their list styles, links, footnotes,
tables with their header rows and column widths, and a table of contents
as a contents entity; frames and annotations are left out. The registry
reads OpenDocument now too. `from_pdf` (`publish/pdf_read.rs`, written from
ISO 32000-1) reads a PDF's text: every `n g obj` and object streams, Flate
with PNG predictors, the classic trailer or a cross-reference stream, the
page tree in order with inherited resources, fonts through their ToUnicode
CMaps (`bfchar`, `bfrange`, one or two byte codes) or the Windows encoding,
and the text operators (`Tf`, `Tm`, `Td`, `TD`, `T*`, `Tj`, `TJ`, `'`).
Lines on one baseline join, a pen shift back of an eighth of the size is a
space, lines join into paragraphs by their gaps, the body size is the one
most text is set in and bigger lines become title and headings; lone
page numbers and running heads repeated on most pages are left out.

**Spelling (`sue-type::spell`).** Every studio that sets text checks
spelling the same way. English ships inside Sue: the public-domain Moby
word list (deflated and front-coded, about 165,000 words with their break
points, which hyphenation can use) and a supplement of modern words, both
by way of WordCraft (`crates/sue-type/data/spelling/ATTRIBUTION.md`), whose
reader and inflection rules (plurals, `-ed`, `-ing`, doubled consonants, a
few prefixes) are adapted from its MIT or Apache 2.0 proofing crate.
`is_correct` takes numbers, abbreviations and hyphenated compounds of known
words, and a caller's own words (`sue.spelling.words`, a project's
dictionary); `misspelled` lists a text's wrong words, `suggest` the nearest
words by edit distance, inflected like the word asked about. The editor
draws a red wave under each wrong word but the one being typed
(`EditorView::spelling`), and a secondary press opens a menu of
suggestions, Ignore All and Add to Dictionary (`EditorOutput::learn`).

**Comments (`sue-model::comments`).** A comment is an entity of class
`sue.comment`: its text in its `StringBuffer`, `sue.comment.author`,
`sue.comment.date` and `sue.comment.resolved` as properties; a `comment`
mark names it over its words (`CharFormat::comment` is now the comment's
entity). Replies are comments too, related in order by `sue.comment.reply`,
and `thread` reads a comment with its replies. `Editor::add_comment` spawns
one and marks the selection in one undo step, `remove_comment` takes the
marks off and despawns the thread (undo restores both), `comments` lists
them in order. Word gets `w:commentRangeStart`, `w:commentRangeEnd` and a
`comments.xml` part (replies as named paragraphs), OpenDocument
`office:annotation` and `office:annotation-end`, HTML a `mark` with the
thread as its title.

**Tracked changes (`sue-model::changes`).** Two mark kinds record changes:
`inserted` over typed text and `deleted` over text kept until accepted
(not extended by typing next to it), each holding a `Change` (author and
date) as a map. `changes` lists them; `accept` and `reject` settle the ones
a range touches into new text and marks (a kept deletion and a rejected
insertion lose their text), and `accepted` gives the final text. While
`Editor::set_tracking` holds a change, `replace_selection` marks typed text
inserted and strikes deleted text through as a formatting step, taking out
text a change inserted for good; typing without it clears `inserted`. The
layout draws insertions underlined in blue and deletions struck through in
red. A document or project records while `sue.track_changes` is `true`.
Word writes `w:ins` and `w:del` (`w:delText`) with author and date, HTML
`ins` and `del`; the compile gives the other formats the accepted text.

**Tables of contents (`sue-model::contents`, `sue-type::contents`).** A
table of contents is an entity of class `sue.text_contents` shown by an
`embed` mark; it keeps only its settings (`sue.contents.title`,
`sue.contents.levels`), and its entries are the headings of the text it is
in, made at every layout, so it never goes stale. The editor lays it out as
a read-only `TableBlock` with a `Listing` (each entry set in by level, its
page at the right, a dotted leader): once to paginate, then again with each
heading's page; a press on an entry moves the caret to its heading. The
typesetter sets the book twice when it holds contents (`Embeds`), the second
time with the pages the first found. Word gets a `TOC` field over the
headings with `w:updateFields`, so Word fills in the pages on opening;
OpenDocument a `text:table-of-content` over the outline levels; HTML and
EPUB a `nav` list; RTF, Markdown and plain text the headings, set in.

**Running headers and footers (`sue-model::layout`).** `Running` holds a
header's or footer's left, middle and right parts, stored as one text parted
by tabs; each part is text with fields in braces (`FIELDS`: `{page}`,
`{pages}`, `{title}`, `{author}`, `{date}`). `fill` sets them for one page
(`PageFields`), and `running_pieces` hands formats the fields to write as
their own live ones. `sue-type`'s `PageSetup` carries a header, a footer
(the page number in the middle by default), `different_first` and the
document fields; `PageSetup::furniture` gives each page what its margins
show, which the editor paints and the typesetter sets. A `Book` carries the
same: Word writes a header and a footer part with `PAGE` and `NUMPAGES`
fields at a centered and a right tab stop (`w:titlePg` for a title page),
OpenDocument a master page's `style:header` and `style:footer` with
`text:page-number` and `text:page-count` (and `style:header-first`), RTF
`\header` and `\footer` groups with `PAGE` and `NUMPAGES` fields
(`\titlepg`). A writing project keeps them on the project
(`sue_writer.header`, `sue_writer.footer`, `sue_writer.different_first`).

**Manuscripts (`sue-model::manuscript`).** A long work is an entity of class
`sue.manuscript` whose ordered `sue.child` relations make a binder of folders
and documents. Its top folders have a `manuscript.role`: `draft` (what is
published), `research` (any entity: pictures, sounds, web pages) and
`trash`. Documents carry `doc.synopsis`, `doc.notes`, `doc.status`,
`doc.label`, `doc.include`, `doc.target_words` and `doc.keywords` as shared
properties. `walk`, `publishable` and `total_words` read it.

**Fonts (`sue-wm::fonts`).** A background scan of the folders the OS keeps
fonts in (`sue_platform::system_font_dirs`) reads only each file's name, OS/2
and post tables and groups the faces into families with their weights and
italics. `fonts::resolve` installs a face into egui the first time it is
drawn (answering with the bundled family until egui has it) and says when
bold or italic must be faked. `fonts::face_bytes` hands exporters the file.
The two bundled fonts are always there under their own names: `Inter`
(the interface font, in Regular, Medium and SemiBold; bold text uses
SemiBold, never a faked bold) and `Hack`.
Every font menu is `fonts::menu_ui`: a search, the last five families
picked while Sue runs, then every family, its name drawn in itself. It
lays out only the rows on screen, loads just their regular
faces (`fonts::preview`) and keeps the newest few dozen.

**Styles (`sue-type::style`).** A `StyleSheet` holds named paragraph styles
(font, size, weight, alignment, indents, spacing, line spacing, page break,
keep with next, outline level, the style Enter goes on with, and the one Tab
turns it into). Three ship: Standard (body text, a title, four headings,
quotes, code, scene breaks, captions), Manuscript (double spaced, indented
paragraphs, chapters on a new page) and Screenplay (scene headings, action,
characters, parentheticals, dialogue and transitions at their standard
indents). `paragraph_look` resolves a paragraph's style and its own marks;
every view and exporter reads that.

**Layout and the editor (`sue-type::layout`, `editor`).** Each paragraph is
one egui galley, shaped with the fonts it asks for, with lists numbered
across their run. In page view the galleys are broken across pages between
their rows, headings kept with the line after them and no lone first line at
a page's foot; in draft view they stack in one column. The `Editor` shows one
document or several in a row and draws its own caret, selection, lists and
pictures; it takes keys (words, rows, pages, `Home`, `End`), the mouse (one,
two and three clicks, dragging past the edge scrolls), input methods and the
clipboard, keeping formatting between Sue's own documents. Edits go through
`sue-type::edit`: typing edits the `StringBuffer` in place and moves the
marks, and `Typing::record_with` makes each burst one undo step for both;
formatting is a `SetExtension` transaction. The editor registers as a text
field, so the shell's keys (the command palette) leave typing alone.

**The caret (`sue-type::caret`).** The editor's caret jumps to its new
place. Each frame the editor hands `CaretBlink` the caret's bar and a
fingerprint of what put it there (the caret and its document's revision).
At rest the caret blinks at egui's text cursor timing
(530 ms), lit first after each move, and after 10 s
without one it stays lit. The blink is pure and tested apart from egui (lit
after each move, the blink, no frames at rest).

**Find and case (`sue-type::find`, `case`).** `Finder` searches plain
text (case folded unless asked, whole words) or a regular expression (the
`regex` crate; case and whole words apply to it too, no empty matches), and
fills a regular expression's replacement with what its groups caught (`$1`,
`${name}`). `case::change` turns text into upper, lower, sentence or title
case or swaps it; `Editor::change_case` does it to the selection or the
word at the caret as one undo step, keeping the marks.

**Typesetting and PDF (`sue-type::typeset`, `sue-io::pdf`).** For print, the
same styles and marks are set from the font files themselves (`ttf-parser`
widths): lines broken at spaces, justified, paginated with the same rules,
lists, pictures, links, footnotes at the foot of the page that calls them
(the room they need kept free as each line is placed, under a short rule),
endnotes gathered as notes at the end, page numbers
and a running head. `sue-io::pdf` writes it: fonts embedded whole as
CID-keyed fonts (a collection's face pulled out on its own), text that copies
out as Unicode, pictures, links and bookmarks, every stream deflated.

**Publishing formats (`sue-io::publish`).** A `Book` (sections of rich text
with the paragraph styles they use, pictures as PNG, the page) is written as
Word (Word's own style names, so its navigation and contents work; lists,
footnotes, links, pictures, page numbers), OpenDocument, EPUB 3 (a file per
section that starts a page, a navigation document and an NCX), HTML, RTF,
Markdown and plain text; Word, HTML and Markdown read back into rich text.
The registry offers Word (both ways), OpenDocument, EPUB and RTF for any
text entity (`PublishFormat`). `zip` writes and reads the archives.

**Templates are data** (`sue-writer::templates`). Each is a `.template`
file: a header of `key: value` lines (name and about, `tr:key` for the
language database; `group: template` for a start page card or `preset` for
the Presets list; `order`; and project settings: `sheet`, `page` (`auto` is
A4 or Letter by the language's region), `orientation`, `margin`, `font`,
`size`, `header`, `footer`, `different-first`, `target`, `session-target`,
`binder`), then `draft:` and `research:` trees of `folder`, `document`,
`synopsis` and paragraphs (`style.mod text`, mods `bullet`, `number`,
`center`, `right`, `justify`, `bold`, `italic`, `break`; `{date}` filled in).
`crates/sue-writer/templates/README.md` is the reference. `build.rs` embeds
every file in `crates/sue-writer/templates`, so no list names them;
`Templates::load` adds the files in `PlatformPaths::templates_dir()/writer`,
where one with the same key replaces Sue's and `.docx`, `.dotx`, `.odt`,
`.ott`, Markdown, HTML and text files are one-document templates read
through the importers. `project::create(&Template, ...)` makes the project
as one undo step and records its key (`sue_writer.template`);
`Template::from_project` and `to_text` write a project back as a template
and the tests check that a project saved and made
again comes out the same. Projects made before keep every property they
had, and the old keys (`novel`, `blank`, ...) still name templates, so
nothing about opening them changed.

### 3.9 Languages (`sue-lang`)

Every string Sue shows lives in one language database, `sue-lang`: Project
Fluent messages (plurals, variables, selectors) under
`crates/sue-lang/locales/<tag>/`, one `.ftl` file per namespace. Each part of
Sue reads its own namespace: `wm` (the shell), `sue` (the window, files and
projects), `settings` (the Settings pages), `rice` (the settings themselves),
`type` (the text editor), `writer`, `paint`, `model`
(blend modes) and `io` (codecs). The build script finds the language folders
and embeds them, so no list in the code names a language; plug-ins add their
own namespace, or a whole language, at runtime with
`sue_lang::add_resource`. Each language describes itself in
`language.ftl`: its name in its own script, `language-status = draft` until
a native speaker has reviewed it, and how it writes numbers.

```rust
macro_rules! tr {                       // one line per crate (or module)
    ($($arg:tt)*) => { sue_lang::tr!("paint", $($arg)*) };
}
ui.button(tr!("save-project"));
cx.notify(tr!("files-converted", count = done, folder = name));
sue_lang::translate("paint", &sub.name)  // English kept in data or a table
```

English is the source and the fallback: a lookup tries the language asked
for, then any other of the same language and script (`pt-PT` reads `pt-BR`;
Chinese in Taiwan, Hong Kong and Macau never reads simplified Chinese), then
English, and never shows a blank or a raw key. Numbers in messages, and
`sue_lang::number`, use the language's separators. Bidi isolation marks are
off; no right-to-left language ships until the layout mirrors.

**Which language.** Lookups read the thread's current language: the global
one (`sue_lang::set_language`), or the innermost `sue_lang::scope`. Sue's
language is the rice key `general.language` (`system`, the default, takes the
first of the system's languages Sue has, read by
`sue_platform::system_languages`). Every studio and tool also gets
`<section>.language`, declared by the Launchpad: `sue` follows Sue, a tag
sets it apart. The shell opens a scope around every call into an applet
(`page_ui`, `bar_ui`, `tick`, `commands`, `sue_actions`, requests), so a studio
set apart speaks its own language inside the same window, and Sue's own
parts (Sue START, the Sue menu, Settings) speak Sue's. The Sue menu has a
Language submenu, Settings a Language page, and each studio's section in
Settings its own Language choice ("Follow Sue" plus every language). A
change is an undoable rice edit and shows at once: applets that keep text
(menus) rebuild it when `sue_lang::Watch::changed` says the language moved,
manifests read their name and summary from their namespace
(`AppletManifest::localized`), and the catalog is rebuilt.

**What stays English.** Rice keys and their descriptions in
`default.suerice`, stored names (Writer's statuses and labels, Paint's sub
tools, materials and papers, blend modes in files) and technical error
details from the backbone crates. Stored names are shown through
`sue_lang::translate`, which finds a message by its English, so a name
someone typed stays theirs. The window title is always `Sue`, and the
command line and the self-check speak English.

**Fonts.** The bundled fonts cover Latin, Greek and Cyrillic.
`sue_wm::fonts::cover` reads every installed face's OS/2 Unicode ranges
during the font scan and adds the fewest system faces that draw the
characters of the languages in use and of every language's own name (so the
language lists read correctly) to every family's fallback chain.

**Checks.** `sue-lang`'s tests parse every file, require every language to
name itself, forbid keys English lacks and variables English does not use,
and scan the workspace's source for every `tr!` key, which must exist in
English with the same variables. `bins/sue` tests that every setting has its
English in `rice.ftl` (and prints the lines to add), Paint that every name it
keeps in English has a message. `sue-cli lang list` and `sue-cli lang check
[tag]` show how a language stands: missing messages ready to translate,
stale ones and mismatched variables (CONTRIBUTING.md, "Adding or updating a
language").

---

### 3.10 The video engine (`sue-ve`)

Sue VE is no longer a studio. Its engine stays, for Sue's animation
timeline to take on video editing later; it has no interface of its own.
Where it sits on the backbone:

| Part | On the backbone | Where |
| --- | --- | --- |
| A project | an entity of class `ve.project` whose `CHILD` tree is the media pool (bins are `sue.folder`); a Sue Paint picture sent in, which has a parent already, is linked by `REF` | `sue-ve/src/model.rs` |
| A movie or a sound | a kept encoded file: `sue.video` or `sue.audio` linking to its file by `media.path`, with `Encoded` bytes when the project embeds it (`sue_ve.embed_media`); what probing found in `media.*` properties | `media/import.rs` |
| Stills, titles, solids, adjustment clips, image sequences | a raster `sue.image`; `ve.title` (its text is the entity's text), `ve.solid`, `ve.adjustment`, `ve.image-sequence` | `media/import.rs` |
| A sequence | `sue.sequence` with the shared `Sequence` (version 2): video tracks first, top track first, then audio tracks; its frame size and marks in its properties | `model.rs` |
| Every edit | a pure function of the edit algebra on a copy of the sequence (`model::plan`), turned into one `SequenceEdit`; a value dragged in the inspector changes the sequence in place and is recorded with `UndoStack::record` when the drag ends | `edit.rs`, `studio.rs` |
| Decoding | `sue_platform::video`, over the audited `sue-windows` module `decode` (Media Foundation's Source Reader, Direct3D 11 for the graphics card); a worker thread per movie decodes into one frame cache with a memory budget (`sue_ve.cache_mb`) | `media/frames.rs` |
| Sound | decoded once per source to 48 kHz stereo (Symphonia through `sue-io`, or the system's decoder) with its waveform; derived data, not in the arena | `media/sound.rs` |
| Pictures on screen | `render::layers_at` gives the layers at a time (placement, opacity, tints of dips, dissolves); the program monitor draws each as a textured quad through Sue's painter (`TextureUpload`), the export with `render::composite` on the processor | `render.rs`, `ui/monitor.rs` |
| Playback | `playback::Clock`: the sound device's played frames are the clock while playing at normal speed; the wall clock while shuttling | `playback.rs`, `mix.rs` |
| Export | a `Transfers` job on a clone of the arena (no pixel copied), with progress and Cancel; MP4 through `sue_platform::movie` (now with a bit rate), WAV, PNG, JPEG, PNG runs | `export.rs` |
| Effects | a clip's stack is a list in its properties (`ve.effects`), the serial form of a chain of registered effect kinds (`fx::register`, rule 3); number parameters keyframe on the clip's `Animation` (`fx.<id>.<param>`), so the sequence's `SequenceEdit` undoes them; masks (`ve.masks`), blend mode, anchor point, motion blur and time remapping (`ve.remap`) likewise; presets are Sue's `Preset` in a `.sveffect` file | `fx/`, `keys.rs`, `layers.rs` |
| Pixels of effects | Sue's own filters from `sue-picture` (blur, sharpen, tone, levels, curves, color balance, drop shadow), run in strips on every core; video's own (keys, glow, stroke, vignette, grain, crop, mirror); one implementation of picture adjustments (`sue-io` `picture_ops`) through them | `fx/pixels.rs` |
| Compositing | `compose::frame` draws a frame on the processor: effects, grade, masks, track matte, motion blur, blend modes (`sue_model::BlendMode`), adjustment clips, nested sequences, wipes; the export's `Renderer` and the program monitor's worker both call it, so the preview is the export; frames kept in the render cache by `compose::frame_key` | `compose.rs`, `preview.rs` |
| Color | a clip's grade is a list of correctors (`ve.grade`); a grade (and a run of color effects before it) bakes into a 33 point 3D table; LUTs are entities of class `ve.lut` in the pool, named by `EntityId`; scopes worked out on their own thread | `grade.rs`, `scopes.rs` |
| Sound | the `Mixer` carries each track's equalizer, gate and compressor (`ve.audio_fx` on the track) across blocks, pans, and meters each track (peaks, BS.1770 loudness); the microphone through `sue_platform::AudioInput` | `mix.rs`, `audio.rs` |

The edit algebra (insert, overwrite, razor, lift, extract, ripple delete,
trims, roll, slip, slide, moves, speed, frame holds, keys, links,
transitions, marks, snapping) is adapted from FilmCraft's
(`crates/edit/src/lib.rs`, MIT OR Apache-2.0) onto Sue's `Sequence`.

## 4. Introspective rice engine (`sue-rice`)

### 4.1 File format

A `.suerice` file is a TOML subset: `[table]` headers (dotted names allowed),
`key = value` lines (bare and dotted keys), and comments. Values are booleans,
integers (decimal with `_` separators, `0x`, `0o`, `0b`), finite floats, and basic
(`"…"`, with escapes) or literal (`'…'`) strings. Arrays, inline tables,
multi-line strings, dates and arrays of tables are rejected with a line-numbered
`RiceError::Unsupported`. They are never silently misread.

**Metadata** lives in the trailing comment of each key. Tokens come first, in any
order, and whatever text follows them is the tooltip:

```text
metadata := { range | choices | tag } [ description ]
range    := "[" [number] ".." [number] "]"           e.g. [0..64]  [0.0..1.0]  [1..]
choices  := "{" ident { "|" ident } "}"              e.g. {auto|balanced|legacy-low-spec}
tag      := "@color" | "@keybind" | "@shader" | "@text"
```

### 4.2 Type inference → `RiceParameter` → widget

| Literal | Metadata | `RiceParameter` | `Control` |
| --- | --- | --- | --- |
| `true`/`false` | n/a | `Bool` | `Toggle` |
| integer | `[a..b]` (integer bounds) | `IntRange` | `Slider` (step 1), or `NumberField` if a bound is missing |
| integer or float | float bounds, or a float literal | `FloatRange` | `Slider` (step = span / 100), or `NumberField` |
| string | `{a\|b\|…}` | `EnumChoice` | `Dropdown` |
| string | `@color`, or matches `#rgb`/`#rgba`/`#rrggbb`/`#rrggbbaa` | `ColorHex` | `ColorPicker` |
| string | `@keybind`, or `Mod+…+Key` with at least one modifier | `Keybind` | `KeybindRecorder` |
| string | `@shader`, or ends in `.wgsl` `.glsl` `.hlsl` `.spv` `.metal` `.frag` `.vert` `.comp` | `ShaderPath` | `ShaderPicker` |
| string | `@text`, or nothing else matched | `Text` | `TextField` |

Metadata that does not fit the literal, such as a range on a boolean or an
unknown tag, is a hard error, because it is a mistake in the schema. An
out-of-range value or an unlisted choice is a **user** mistake. The engine clamps
it, or falls back to the first choice, and records a `RiceDiagnostic`, so a typo
never stops Sue from booting.

### 4.3 Two-way binding

- **File to GUI:** `RiceSchema::parse` builds the schema, and
  `SettingsTree::build(&schema)` turns it into sections and widgets. Labels come
  from keys with known acronyms and units spelled out (`border_width` reads
  "Border width", `ui_scale` reads "UI scale", `settle_grace_ms` reads "Settle
  grace (ms)"), and descriptions come from the trailing comments. Each widget's
  `binding` is its dotted path.
- **GUI to file:** a widget edit becomes `SetRiceValue { path, value }`, a
  `ReversibleTransaction<RiceSchema>`, so Settings changes are undoable.
  `SetRiceValues` sets several values as one step (a theme preset, a reload from
  disk), all or none. `RiceSchema::set` type-checks and range-checks the value
  (an int is accepted for a float), then bumps `revision()`.
- **Format-preserving write-back:** `to_suerice()` reproduces every unchanged line
  byte for byte, comments and spacing included. For a changed key it splices
  only the new value into the original value span. Defaults registered at runtime
  are inserted at the end of their section, or in a new section.

**Settings.** Preferences open as a floating window over the page (the Sue
menu's Settings, or `keys.open_settings`, `Ctrl+,`). A
category sidebar (190 px) lists the pages; the
right pane shows only the chosen page, under a "Filter settings..." field.
While a filter is active, matching parameters from every page are listed.

The sheet takes its size from `sheet_rect` (`sue-wm` `layout.rs`), by the
screen's real width, height and shape (less its safe area): a phone's fills
it; a tablet's is the whole width less a margin and 82% of the height when
upright, 80% of the width (at most 1180) and the whole height less a margin
on its side; a desktop's is the window less a margin, at most 980 by 720.
Its title bar is 36, 44 or 52 points tall, with a finger-sized close button
on touch. Inside, an upright phone (or any sheet under 560 points wide) shows
the pages as a list that opens one page at a time behind an "All settings" back
row, with each control under its name across the full width and choices
that do not fit as a list; a tablet, or a phone on its side, sizes the
sidebar to 30% of the sheet (180 to 300 points). Rows and controls are at least 44 points tall on a
phone and 36 on a tablet.

The pages are data registered in the `Catalog`: Sue's own come from the
engine, and each studio or tool hands its own through
`SueApplet::settings_page` (with its keyboard shortcuts as a `KeyMap`
grouped by its menus) and the drop-downs of its rows through
`setting_choices`, so the engine names no studio. A group may be
`advanced` (closed until opened) or shown only `when` a setting holds a
value. A page may carry `aliases` (old deep links: `studios` opens Sue
Paint's page) and `search` words (Clip Studio's option names).

| Page | Holds |
| --- | --- |
| General | Where Sue opens (`launchpad.open_at_launch`), how often unsaved work is kept, and updates (version, check automatically, Check for Updates, Save My Things, generation and rollback) |
| Language | Sue's language and each studio's and tool's |
| Appearance | Theme presets; interface font and interface scale; rounded corners; motion; Icons (packs, a sheet of each, install, remove, single icons replaced, Sue's set as a template); closed: every color, sizes and spacing |
| Display and Performance | The interface (device layout); the graphics card, the GPU drawing, every GPU found and Restart Sue; the mouse wheel step |
| Sound | Output device, volume, and the live stream and real-time status |
| Files | The export folder and JPEG quality; the built-in formats |
| Sue Paint (`sue-paint`) | Layout, Saving, Pen and Tools (Pen Pressure and Command Bar buttons), Phones and Tablets (Studio Mode keys as command drop-downs), Layers, Colors (Adjust density), closed: the pressure curve as text |
| Keyboard Shortcuts (`keymaps`) | Sue's own keys, then a group per studio: one closed group per menu (and Tools), every command that can take a key, search by name or key, a mark on both rows of a key held twice with an offer to take it from the other |
| Packages (`packages`) | The optional downloads (`SettingsItem::Packages`: a card per package, Install with progress, speed and Cancel, Uninstall, Install from a File), the signature policy, the studios and tools installed, the parts of Sue |
| Advanced | The settings file with Reload, Export and Open Folder; any setting no page claims, one closed group per section (tested: every setting has exactly one row) |

| Parameter | Control |
| --- | --- |
| `Bool` | A black and white switch |
| `IntRange` / `FloatRange` | Slider with a 4 px track, a filled part and a round thumb, its value on the right |
| `ColorHex` | A swatch that opens the shared color wheel (`sue_wm::color_button`: a hue ring around a saturation and value square, an opacity bar, HSV numbers and a row of grays) in a layer over every window; dragging previews, release commits |
| `EnumChoice` | A segmented control for up to five short options, else a compact drop-down |
| A text parameter with live choices (output device) | A drop-down |
| `Keybind` | One key cap per chord: click one and press its new chord, x takes one away, + adds another, as many as wanted (`Esc` cancels; global shortcuts are held back while recording) |
| `ShaderPath` / `Text` | Text field |

Text fields commit when they lose focus. A slider or color wheel drag
previews live: it sets the schema directly, so the whole UI follows the value as you
drag. On release the preview is reverted and one `RiceEdit(SetRiceValue)` is
recorded, so a whole drag is one undo step. After any change (an edit, a
preview, an undo or a redo) the runtime re-reads `WmConfig`, the
`HardwareProfile`, the `Theme`, the UI font, the audio stream settings and,
when they changed, the catalog. Once no drag is in progress, it writes the rice
back with `write_atomic` to `<config>/rice/default.suerice`. A test edits a
value, persists it, checks that exactly one line changed, undoes the edit, and
checks that the file is identical to the original again.

**Theme presets.** Gray (the default) and Dark Gray ship as `.suerice` files
with a `[colors]` section (`rice/presets/`). Both are pure grays; a test
checks that every shipped color, preset or default, is achromatic. Applying
one is a single `SetRiceValues` step; the switcher marks the preset whose
colors are all in effect, or none for custom colors.

The file is read at boot (and by Reload from Disk), and is not watched yet. An
edit made in a text editor while Sue runs is overwritten by the next change made
in Settings; Reload from Disk applies the file's differences as one undoable
step first.

### 4.4 Registration and format

Subsystems and applets declare their riceables as `RiceDeclaration { path,
default, description }`. `RiceSchema::register` inserts a missing key, or keeps the
user's value when its type is compatible (re-clamping it to the declared range).
An incompatible user value is replaced and reported. `sue_wm::register_rice`
declares the window manager's constants and `shell_declarations` the shell's.
Tests check that the shipped `default.suerice` matches the declarations key for
key, description included, and that it holds no undeclared key.

**Format.** The shipped file declares its format in its header
(`# sue-rice format 8`). Sue reads only this format: at boot a file of an
older format (`sue_rice::check_format`), or one that does not parse, is
moved to `default.suerice.broken` and the defaults are used, so neither
stops Sue from starting. There are no migrations and no frozen old
defaults.

---

## 5. Atomic self-updater & package manager (`sue-pkg`)

### 5.1 Packages and content addressing

`PackageManifest { id, version, kind, summary, payload, payload_size,
dependencies, delta_base }` describes one package. `kind` is one of `Applet`
(including hot-loadable WASM plugins), `Codec`, `AiModel`, `RiceTheme` or
`CoreUpdate`. Payloads are **content-addressed** by SHA-256 (`ContentHash`,
displayed as `sha256:<hex>`). `ContentStore` deduplicates identical payloads
across packages and generations, and `verify_payload` checks both the hash and the
size before anything is installed.

### 5.2 Trust: Ed25519

`SignedManifest` pairs a manifest with an Ed25519 signature (`ed25519-dalek`,
`verify_strict`, which rejects malleable and small-order signatures). The signed
message is `canonical_bytes()`: a deterministic, domain-separated
(`sue-manifest-v1`) serialization, with dependencies sorted and the summary
escaped. `TrustStore` maps publisher key ids to verifying keys.
`PackageIndex::add_verified` is the only way a remote manifest enters the
resolver, so **an unverified manifest can never be resolved or installed.**
Locally built packages go through the explicitly named `add_local`.

### 5.3 Dependency resolution

Versions and requirements use Cargo's SemVer semantics (`semver` crate: `^`, `~`,
`=`, comparison operators, comma-separated sets). `resolve(&index, &requests)` is a
complete backtracking search. It tries candidate versions newest first, so the
first solution it finds is the most up to date one. Every requirement placed on a
package is checked against every candidate version for it, and a conflict
backtracks to the most recent choice point. The result is ordered topologically
(dependencies before dependents, deterministic ties). A cycle is reported as
`DependencyCycle`, naming the packages caught in it.

### 5.4 Generations and atomic rollback

The installed set is a sequence of immutable **generations**. Updates never edit
the live generation:

```text
        stage(plan)          verify()            activate()           confirm()
 Idle ─────────────► Staged ─────────► Verified ──────────► Activating ─────────► Idle (committed)
   ▲                   │                  │                      │
   └──── abort ────────┴──────────────────┘                      └─ rollback() ─► Idle (previous generation restored)
```

- `stage` builds the candidate generation from the resolved plan and checks that
  every payload is present in the store.
- `verify` re-hashes every payload in the candidate. Any mismatch aborts back to
  `Idle`, and the live generation is never touched.
- `activate` switches the active-generation pointer in one assignment. On disk,
  `persist_active_pointer` writes the pointer through write-temp, `fsync`,
  `rename`, so a crash leaves either the old pointer or the new one, never a torn
  one.
- `apply_with_health_check` runs the whole pipeline. If the post-activation health
  check fails, it **rolls back automatically** and reports
  `UpdateOutcome::RolledBack`.
- Invalid transitions (for example `confirm` while `Idle`) are typed errors, not
  panics.

`CoreUpdate` packages MAY name a `delta_base`. The payload is then a binary delta
against that generation's binary, signed like any other payload.

### 5.6 Optional packages

Files Sue can use but does not ship (the first: the Hand Scanner's hand
tracking models) are optional packages. `OptionalPackage`
(`sue-pkg/src/optional.rs`) is a text manifest people can write and share
(`docs/packages.md`): id, name, version, kind, licence, author, and each
file with its size, SHA-256 and source, a link or a path next to the
manifest. `PackageHome::install` is all or nothing: every file goes to
`.staging/<id>/<name>.part`, is checked against its size and SHA-256, and
only then is the staging folder moved to `<id>/`. A `Progress` shared
with the interface carries the bytes had and the cancel flag; a cancelled
install removes its staging folder, a failed one keeps its parts and the
next try carries on (`Fetch::fetch(url, from, sink)`, with
`Chunk::Restart` when the source cannot). `sue-pkg` does no networking:
`sue_platform::packages::HttpsFetch` is the `Fetch` over `ureq` (a
`Range` request to carry on), and `PackageCenter` runs installs on a
`sue-core` `JobPool`, reports `PackageState` (`Available`, `Installing`
with bytes and speed, `Installed`, `Failed`), cancels and uninstalls.
There is one center per packages folder (`PackageCenter::at`), so
Settings, Packages and a studio's dialog show and cancel the same
install; both draw Sue's one card, `sue_wm::packages::package_card`. The
manifests of the packages Sue names itself are files in
`crates/sue-platform/packages/`. A package from a file is unsigned and is
refused while `packages.require_signatures` is on.

Every download in Sue can be cancelled: packages (above), an update of
Sue (`update::Download::cancel`, Cancel Download in the update window)
and the photo scanners' models (`update::download_link` takes a
`cancelled` test; their transfer has Cancel).

## 6. Zero-copy offline AI engine (`sue-ai`)

Until Sue updates itself through `CoreUpdate` packages, it updates from the
GitHub releases of MagiGun/sue. The OS side lives in
`sue-platform/src/update.rs`; the window in `bins/sue/src/update.rs`.

- **Checking.** `check_latest` asks
  `api.github.com/repos/MagiGun/sue/releases/latest` on a thread (`ureq`
  with rustls, ring and Mozilla's roots from `webpki-roots`, so no system TLS
  library; not in the browser) and reads the tag, notes, page and files into
  a `Release`. `is_update(release, SUE_VERSION, built)` decides: the same version
  (build metadata dropped, so `0.0.4+dev.3` is not offered 0.0.4) is never
  an update, and otherwise a release published after this copy was built
  (`SUE_BUILD_DATE`, noted by `bins/sue/build.rs`) is one, whatever its
  number: 0.0.8 sorts below 0.0.75 as a semantic version, which hid it
  from 0.0.75. Without a date `is_newer` compares with `semver` as before.
  At startup the runtime checks, every start, when
  `updates.check_automatically` is on; Check for Updates
  (`app.check_updates`) is in the Sue menu and in Settings.
- **Choosing.** `Install::detect` tells how this copy was installed: Program
  Files (setup or .msi, winget's too), a portable folder or Scoop on
  Windows; `$APPIMAGE`, Flatpak, dpkg, pacman (`sue-bin`) or rpm on Linux;
  the app on macOS; the APK, iOS, the browser, or a tarball elsewhere.
  `SUE_UPDATE_AS` overrides it for testing. `plan(release, install, ARCH)`
  is a pure function naming the file by the release workflow's names:
  `Run` (the `-windows-<x64|x86|arm64>-setup.exe`, the
  `-macos-universal.dmg`, the `-android.apk`), `AppImage` (the new
  `-linux-<arch>.AppImage`), `Package` (the `.deb`, `.rpm`, `.pkg.tar.zst` or
  `.flatpak` with the command that installs it), `Command`
  (`scoop update sue`), `Page` (portable zip, tarballs, iOS, or a missing
  file) or `Current` (the browser). Tests cover every system against
  v0.0.4's file list.
- **Saving the person's things first** (`sue_wm::keepsakes`, the step in
  `bins/sue/src/keep.rs`, `bins/sue/src/runtime/keep.rs`). Rule 4 lets a
  new version refuse old files, so on a computer the update's own button
  first asks (`Action::OfferToKeep`) unless the person has nothing. A
  `Parcel` holds the projects of the `WorkList`, the open work (a snapshot
  of the arena over a shared `SueFile`, as a recovery point takes it), the
  work other runs kept, and what `SueApplet::keepsakes` hands over.
  `Parcel::save` writes it on a transfer into a new folder. Files are made
  there too (`KeepsakeSource::Make`), so the interface never waits.
  `SueApplet::open_copies` writes a project as files every version reads
  (Sue Paint: a `.clip` a page, a PNG for one `.clip` cannot hold). One
  thing that fails is named in `Saved::left` and stops
  the update, not the copy. Cancelling, or closing Sue, removes the new
  folder. `PlatformPaths::documents_dir` and `downloads_dir` give the
  system's own folders. `app.save_my_things` (Settings, General) is the
  same step by itself. Android, iOS and the browser do not have it.
- **Downloading.** `download` streams the file on a thread into Sue's cache
  (beside the running AppImage for an AppImage, the Downloads folder for a
  package) as a `.part` file, hashing as it goes, and keeps it only when its
  SHA-256 is the one `SHA256SUMS.txt` lists; a file the sums do not list is
  refused. Progress is two atomics the window reads between frames, waking
  every 250 ms while a check or download runs.
- **Handing over.** `run_update` starts the setup program on Windows (Sue
  keeps the unsaved work for Sue START and closes; the MSI's MajorUpgrade
  replaces the old install), opens the disk image on macOS, and on Android
  writes the APK into a `PackageInstaller` session through `SueActivity`
  (`REQUEST_INSTALL_PACKAGES`), whose confirmation comes back to
  `onNewIntent`. `replace_appimage` makes the new AppImage runnable, renames
  it over the old one and starts it, and Sue closes.

---

## 6. Zero-copy offline AI engine (`sue-ai`)

### 6.1 Model formats

| `ModelFormat` | Identified by | Header facts parsed |
| --- | --- | --- |
| `Gguf` | magic `GGUF` | version (1 to 3), tensor count, metadata key/value count (32-bit counts in v1, 64-bit after) |
| `Safetensors` | 8-byte LE header length (≤ 100 MB) followed by `{` | header length |
| `Onnx` | `.onnx` extension (protobuf has no magic) | n/a |
| `Magic` | `.magic` extension: Sue's native serialized compute graph | n/a |
| `Builtin` | compiled into the engine | n/a |

### 6.2 Compute backends

| `ComputeBackend` | Available when | Rank |
| --- | --- | --- |
| `Cuda` | Windows/Linux with an NVIDIA GPU | 4 |
| `Metal` | macOS / iOS | 4 |
| `VulkanWgpu` | Vulkan or DX12 graphics API present | 3 |
| `AndroidNnapi` | Android | 2 |
| `CpuSimd` | always (auto-vectorized Rust) | 1 |

`ComputeBackend::detect_available(os, &caps)` returns the usable backends, best
first.

### 6.3 Local model registry

`LocalModelRegistry` holds `ModelDescriptor { id, task, format, size_bytes,
quantization, min_memory_bytes, backends }`. `select(task, &available,
memory_budget)` picks the best model and backend pair: the highest-ranked backend
the model supports, then the largest model (as a proxy for quality) that fits
the memory budget. Nothing in `sue-ai` opens a network connection. Models arrive
as `AiModel` packages through `sue-pkg`.

`OnnxModel` runs an ONNX model on the processor through `tract` (pure Rust,
so it builds for every target, the web included): `load(bytes)` plans it once,
`run(inputs)` takes `OnnxInput::{F32, I32}(shape, values)` and gives each
output as floats. Sue Paint's Pose Scanner and Hand Scanner use it with
MoveNet SinglePose Lightning and MediaPipe's hand landmark model (both
Apache 2.0). Those two files are fetched the first time they are needed
(`sue_platform::update::download_link` into `Paths::models_dir()`, the
applet's `models` folder) and kept only when their SHA-256 matches the one
Sue Paint carries; after that the scanners work offline.
Hand tracking for the live Hand Scanner is `sue_ai::hand`:
`OnnxHandTracker` runs MediaPipe's palm detector (192 pixels square, 2016
anchors) and hand landmark model (224 pixels square) and gives a
`HandObservation`: the 21 points in the picture and in meters, left or
right, and the box around them. A hand found is followed from picture to
picture (the next cut comes from the points just read), so the detector
runs only when it is lost: about 60 ms to find a hand and 19 ms to follow
it on a desktop processor. The models are the optional package Hand
tracking (§5.6), not part of Sue. `HandTracker` is the trait the scanner
works with, so tests give it a tracker that needs no model.
`sue_picture::hand_scan` turns the points into joint turns (the contract
"Hand joints" in `figure.rs`): `to_model` (camera space to the hand
figure's, a right hand mirrored), `Smoother` (a one euro filter per
coordinate), `solve` (the palm's turn, each finger's curl and spread, the
thumb's turns, inside the joint limits), `pose_hand` and `pose_body`
(a body's finger joints are found by name). The camera is
`sue_platform::camera`: `cameras()`, `CameraStream` (a thread of its own
that keeps the newest picture, shared), with Windows implemented through
the Media Foundation Source Reader in the audited crate
`crates/sue-platform/windows` (`camera`), and `CameraError::Unsupported`
elsewhere. Sue Paint's dialog (`dialogs/hand_scanner.rs`) runs tracking
on another thread, shows the pose live without touching the history and
applies it once on OK with `figure::set_pose`.

`figure::aimed(joints, base, root, targets)` turns a figure's joints so
each bone lies along a target direction (the least turn from its rest
direction in its parent's frame), which is how found points become a
pose.

### 6.4 `ZeroCopyTensorTask`

```rust
pub trait ZeroCopyTensorTask: Send + Sync {
    fn name(&self) -> &str;
    fn task(&self) -> AiTask;                       // fixes input/output component kinds
    fn supported_backends(&self) -> &[ComputeBackend];
    fn compute(&self, input: &ComponentData, output: &mut ComponentData,
               backend: ComputeBackend) -> Result<TaskReport, AiError>;
    fn run(&self, arena: &mut Arena, input: AssetHandle, output: AssetHandle,
           available: &[ComputeBackend]) -> Result<TaskReport, AiError> { /* provided */ }
}
```

`run` takes the input and output `AssetHandle`s, borrows both entities at once
with `Arena::split_pair` (one shared, one exclusive), and passes the components
to `compute` as borrowed tensor views. **No buffer is copied and nothing touches
the disk.** Stem separation, OCR, inpainting, shader generation and AST
refactoring all read from and write to the same memory the studios display.
`TaskReport::bytes_copied` is part of the contract and is `0` for conforming
kernels.

The reference kernel is `MidSideStemSplit`
(`AiTask::StemSeparation`, `CpuSimd`). It splits stereo into a center stem
$M = (L + R)/2$ (lead vocal, bass, kick) and a side stem $S = (L - R)/2$
(ambience, wide instruments). The split is exactly invertible ($L = M + S$,
$R = M - S$). It needs no model, it is the classic baseline that learned
separators are measured against, and it exercises the full zero-copy path.

---

## 7. Implementation status

| Spec | Status | Where |
| --- | --- | --- |
| §1.2 Arena, handles, split borrows | **Implemented** (single-writer; lock-free arena planned) | `sue-core/src/arena.rs`, `handle.rs` |
| §1.2 Stable `EntityId`s, id lookup, revisions | **Implemented** | `sue-core/src/id.rs`, `arena.rs` |
| §1.3 Entities: class, optional base, properties, extensions, metadata | **Implemented** | `sue-core/src/arena.rs` |
| §1.4 Seven frozen built-in components with validated encodings | **Implemented** | `sue-core/src/component.rs` |
| §1.4 Projections, mask, pointer stability | **Implemented** | `sue-core/src/projection.rs`, `arena.rs` |
| §1.5 Open components, registry, opaque round trip, binary codec | **Implemented** | `sue-core/src/registry.rs`, `codec.rs` |
| §1.6 Relations, trees, fractional order keys | **Implemented** | `sue-core/src/relation.rs` |
| §1.7 `Value`, `Properties`, `PropertySchema` | **Implemented** | `sue-core/src/value.rs` |
| §1.7 Units and quantities | **Implemented** (one table; derived units beyond the table are planned) | `sue-core/src/units.rs` |
| §1.7 Managed color | **Implemented** (matrix and transfer conversions; ICC profiles and gamut mapping planned) | `sue-core/src/color.rs` |
| §1.7 Time, rates, drop-frame timecode | **Implemented** | `sue-core/src/time.rs` |
| §1.8 Delta-tree undo, `checkout`, `record` | **Implemented** | `sue-core/src/undo.rs` |
| §1.8 Generic edits by id and `Batch<T>` | **Implemented** | `sue-core/src/txn.rs`, `format.rs` |
| §1.8 A history per document (and Sue's own) for arena and rice edits | **Implemented** (`UndoStack<World>` per `HistoryKey`) | `sue-wm/src/world.rs` |
| §1.9 `.sue` container, `ARNA`, `META`, `PRST`; an old `SCNE` kept untouched | **Implemented**; save with `Ctrl+S`, open like any file; compressed chunks planned | `sue-core/src/file.rs`, `sue-wm/src/world.rs`, `bins/sue/src/runtime.rs` |
| §1.10 Format registry, bundles, copy with fresh ids | **Implemented**; opened and dropped files still go through the ingest path (§2.2) and the `.sue` handler | `sue-core/src/format.rs`, `sue-io/src/formats.rs` |
| §1.11 Operators and presets | **Implemented** in the kernel; the palette and applets do not route through operators yet | `sue-core/src/operator.rs` |
| §1.12 Job pool and shared buffers | **Implemented**; no feature uses the pool yet | `sue-core/src/jobs.rs`, `shared.rs` |
| §1.8 `RasterEdit` (pixel rectangles before and after) | **Implemented**; Sue Paint records every stroke, fill and filter with it | `sue-core/src/txn.rs` |
| §1.13 Shared models (text marks, table, curves, sequence, notes, graph, geometry, layout, encoded) | **Implemented** as data with tests; no applet edits them yet | `sue-model` |
| §1.13 Layered pictures and blend modes | **Implemented**; Sue Paint makes and edits them | `sue-model/src/picture.rs`, `blend.rs` |
| §1.13 The brush model (`sue.brush`) | **Implemented** as data with tests (round trip, unknown fields); Sue Paint still paints from its own `Tip` until the 0.0.8 engine lands | `sue-model/src/brush.rs`, `sue-model/tests/brush.rs`, `sue-brush` |
| The brush engine's input pipeline (`sue_brush::input`) | **Implemented** with tests (smoothness of a jittered circle and line at stabilization 0, 10 and 50; stroke ends that never grow for a mouse and for pens that ramp, lift abruptly or stop sending pressure; the same points however the samples are split into frames); not yet wired to a canvas | `sue-brush/src/input/`, `sue-brush/tests/input.rs` |
| The brush engine's paint behaviours and papers (`sue_brush::paint`, `sue_brush::texture`) | **Implemented** with tests and a sheet of one row a behaviour (mixing and the blenders, build-up, blend modes, behind, lock transparent pixels, papers and their settings, color jitter, scatter, spray, several tips, flips, the dual brush, the watercolor edge, thickness and direction, sharp angles, tone scraping, the eraser on one layer or many, anti-overflow, gap presets, continuous spraying); stored on the brush as `docs/brush-behaviours.md` says; not yet wired to a canvas | `sue-brush/src/paint/`, `sue-brush/src/texture/`, `sue-brush/tests/paint.rs` |
| Deterministic replay and lines of the new engine (`sue_brush::replay`, `sue_brush::math`, `vector.rs`) | **Implemented** with tests (a stroke drawn live, kept, saved, read and painted again gives the same bytes for thirteen kinds of stroke; frames of any size give the same bytes; the engine's hash of a fixed stroke set is committed for engine 1, recorded on Windows; no system math function on the pixel path; "Update lines to the new brush engine" as one step undo takes back); the stored stroke is described in `docs/stored-stroke-format.md`; the action is not yet on a menu | `sue-brush/src/replay/`, `sue-brush/src/math.rs`, `sue-brush/tests/replay.rs`, `sue-picture/src/vector.rs` |
| The brush engine on Sue Paint's canvas (P4-1a, the Phase 4 finish) | **Implemented**: every brush sub tool draws through `sue_brush::worker` (a plain round tip as coverage on the pool's threads; every other brush through its paint behaviours on one worker, shown as the layer's pixels with the stroke laid on a snapshot of it, symmetry, the selection and locked pixels laid by that worker), on a layer or its gray mask, with rulers and the grid, Shift's line, flicks (in the engine's pipeline, `sue_brush::input::flick`), post correction, Smart Shape and ribbons; a new line on a vector layer is recorded and kept as a line of the engine that paints again to the bytes drawn; the figure tools, the sample picture and the focus and speed lines paint with the engine; the legacy engine only paints old lines again (and keeps the `Tip` the Tool Property palette edits). Runtime tests walk every built-in brush sub tool (painted by the engine, end no wider than the body, undo and redo), new vector lines, grid snapping, post correction, the mask, the selection, locked pixels, symmetry, the rulers, Shift's line and Smart Shape; an ignored test draws a sheet of every built-in brush | `sue-paint/src/canvas/engine.rs`, `canvas/lay.rs`, `sue-brush/src/worker/paint.rs`, `sue-picture/src/brush/engine.rs`, `bins/sue/src/runtime/tests/paint_brush.rs`, `paint_brush_engine.rs` |
| Built-in brushes, the brush library and `.sut` files (`sue_brush::presets`, `sue_io::brushes::{library, sut}`) | **Implemented** with tests: every built-in sub tool of the brush tools is a hand-written preset; the library as entities with stable ids, saved as `.sue`, every edit an undo pair; `.sut` import of every setting the model has and export that keeps unknown columns, each built-in round-tripping; described in `docs/brush-files.md`. Sue Paint's palettes do not show the library yet | `sue-brush/src/presets.rs`, `sue-io/src/brushes/`, `sue-io/tests/brushes.rs` |
| §3.8 Rich text with paragraph marks, manuscripts | **Implemented** | `sue-model/src/text.rs`, `manuscript.rs` |
| §3.8 Installed fonts | **Implemented** (a background scan; faces installed into egui on first use) | `sue-wm/src/fonts.rs`, `sue-platform/src/paths.rs` |
| §3.8 Rich text editor, styles, page layout, typesetting | **Implemented**; the caret blinks at rest (`sue-type/src/caret.rs`) | `sue-type` |
| §3.8 Publishing formats and PDF | **Implemented** (Word both ways; OpenDocument, EPUB, HTML, RTF, Markdown, text out; HTML and Markdown in; fonts embedded whole, not subset) | `sue-io/src/publish`, `pdf.rs`, `zip.rs` |
| §3.8 Writing engine (templates, manuscripts, compile) | **Implemented**, no interface: Sue Writer is no longer a studio | `sue-writer` |
| §2.1 Three-tier sniffer | **Implemented** | `sue-io/src/sniff.rs` |
| §2.2 JXL probe (boxes + `SizeHeader`) | **Implemented** | `sue-io/src/jxl.rs` |
| §2.2 JXL pixel decode and JPEG reconstruction | **Implemented** with `jxl-oxide` (no CMYK yet; the DC preview and pass targets come from a full decode until a streaming decoder lands) | `sue-io/src/jxl.rs` |
| §2.2 Lossless JXL encode | **Implemented** with `zune-jpegxl` (one `Gray8`, `Rgba8` or `RgbaF32` layer; multi-layer planned) | `sue-io/src/jxl.rs` |
| §2.2 Lossless JPEG → JXL recompression | Planned; returns `CodecUnavailable` | `sue-io/src/jxl.rs` |
| §2.2 PNG and JPEG decode, PNG encode | **Implemented** with `zune-png` and `zune-jpeg` | `sue-io/src/raster.rs` |
| §2.2 Audio decode (MP3, FLAC, WAV, AIFF, Ogg Vorbis, AAC) and WAV, AIFF and FLAC encode | **Implemented** with `symphonia` and `flacenc`; WAV in 16, 24 or 32-bit float, AIFF and FLAC in 16 or 24-bit | `sue-io/src/audio.rs` |
| §2.2 Ingest of opened and dropped files (sniff, then raster, audio, text or bytes entity) | **Implemented** (decoding runs on the UI thread; spawning the entity is not yet an undoable transaction) | `sue-io/src/ingest.rs`, `bins/sue/src/runtime.rs` |
| §2.3 Tile cache, byte map | **Implemented** | `sue-io/src/tile_cache.rs`, `bytemap.rs` |
| §3.1 `PlatformHost`, paths, `HeadlessHost` | **Implemented** | `sue-platform` |
| §3.1 Native desktop host (`winit` window, `wgpu` surface, egui input, IME, clipboard, file drops) | **Implemented** (one window; tested on Windows) | `sue-platform/src/desktop.rs`, `gpu.rs`, `paint.rs` |
| §3.1 GPU choice (`display.gpu_preference`: auto, integrated, discrete) | **Implemented**; `auto` draws on the display GPU, which a device test checks on Windows | `sue-platform/src/gpu.rs`, `bins/sue/src/desktop.rs` |
| §3.1 Frame pacing: application and egui repaint requests combined in `about_to_wait`, timed wakes, close confirmation | **Implemented**; the self-check asserts that neither the runtime nor egui asks for frames once idle | `sue-platform/src/desktop.rs`, `bins/sue/src/runtime.rs` |
| §3.1 Native open, save and folder dialogs, system browser, file manager | **Implemented** with `rfd` and `open` (web addresses limited to `http` and `https`) on desktops | `sue-platform/src/os.rs` |
| §3.1 The system's own file pickers on Android and iOS (staged copies handed back) | **Implemented**; the engine is tested headless with a stand-in system; Android's picker is tried on an emulator; the iOS picker is type-checked but not yet run on a device | `sue-platform/src/picks.rs`, `android.rs`, `ios.rs`, `crates/sue-platform/ios`, `packaging/android/java` |
| §3.1 Layout above the on-screen keyboard on Android and iOS | **Implemented**; Android reads the activity's content rectangle; iOS watches UIKit's keyboard notifications, type-checked but not yet run on a device (the geometry is tested on every system) | `sue-platform/src/desktop.rs`, `crates/sue-platform/ios/src/keyboard.rs`, `cover.rs` |
| §3.1 Native mobile hosts (Android, iOS) | Planned (the mobile topologies already run on `HeadlessHost`) | n/a |
| §3.2 to 3.4 Form factors, layout, scheduler | **Implemented** | `sue-wm` |
| §3.4 Painting with egui (`egui-wgpu`), arena images as native textures | **Implemented**; the self-check renders a frame on the GPU and counts tinted pixels (zero) | `sue-platform/src/paint.rs` |
| §3.4 Multi-pass shader effects | Planned (the `ShaderPath` parameter type exists; no shipped parameter uses it yet) | n/a |
| §3.5 Audio output (ring, atomic gain, real-time priority) and the shared transport | **Implemented** with `cpal`; the transport is tested headlessly with `NullAudio`, and a device test streams to the real output | `sue-platform/src/audio.rs`, `sue-wm/src/transport.rs` |
| §3.5 DAW audio graph | Specified; planned with the DAW studio | n/a |
| §3.6 Applets, Launchpad, Sue START (recent projects only), the top bar with the Sue button and the page's menus, palette, notices | **Implemented** (registered: one workspace, Sue Paint, and Settings; Sue Writer and Sue VE are engines only, see §3.6) | `sue-wm`, `bins/sue/src`, `sue-paint` |
| §3.6 Text editing over the arena with one global undo (`ArenaText`, `Typing`) | **Implemented**; the self-check types, undoes with `Ctrl+Z` and redoes with `Ctrl+Y` through egui events | `sue-wm/src/text.rs`, `sue-core/src/txn.rs` |
| §3.6 Timeline: lanes, projected blocks, playhead, playback of audio blocks | **Implemented** (blocks are moved, not trimmed; video lanes arrive with the video studio) | `sue-wm/src/timeline.rs`, `shell.rs` |
| §3.6 Studio role, data-driven menu bars with grayed items | **Implemented** | `sue-wm/src/applet.rs`, `shell.rs`, `menubar.rs` |
| §3.6 Studios beyond Sue Paint (DAW, video, 3D and CAD, IDE) | Planned; they arrive as studio applets, the way Sue Paint did | n/a |
| §3.7 Sue Paint: layout, every menu, tools and sub tools, brush engine with pressure and stabilization, fills, gradients, figures, selections, layers, 26 blend modes, edits and filters, open and export | **Implemented**; an end-to-end test drives it with egui events (New, a pressure stroke, a layer, undo, save and reopen), the self-check paints, undoes, saves and exports, and three snapshots show it | `sue-paint`, `bins/sue/src/runtime.rs`, `selfcheck.rs`, `snapshot.rs` |
| §3.7 Sue Paint: pen pressure curves and dynamics, starting and ending modes, color jitter, puppet warp, stories and the Page Manager, frame borders, balloons, focus and speed lines, screentone, animation timelines with onion skin and GIF export | **Implemented**; end-to-end tests drive puppet warp, stories, manga and animation with egui events, and snapshots show the pressure dialog, the Page Manager and the Timeline | `sue-paint`, `bins/sue/src/runtime.rs`, `snapshot.rs` |
| §3.7 Sue Paint: scale and free transform, layer folders, layer masks, canvas size, crop and resolution, the symmetrical ruler, text layers and balloon text, tone curve, levels, color balance and gradient maps | **Implemented**; end-to-end tests drive each with egui events (Ctrl+T, Ctrl+G and the folder moves, crop, a mirrored stroke, a mask erased, words written and edited) | `sue-paint`, `sue-type/src/raster.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: Close gap and Area scaling, the Blend tool (Blur, Finger Tip, Liquify) and correction layers | **Implemented**; unit tests for a fill held in a broken ring, every dab kind and every correction read back from its text; end-to-end runs that liquify a stroke and add, undo and cancel correction layers | `sue-paint/src/fill.rs`, `blend.rs`, `composite.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: rulers (linear, parallel and radial lines, concentric circles, 1, 2 and 3-point perspective, symmetry), saved on the picture | **Implemented**; unit tests for their text, the guide a stroke chooses, and vanishing points made and moved; an end-to-end run that creates a 2-point ruler, holds a drifting stroke upright (and not with snapping off), adds a third point from two lines, and deletes and undoes | `sue-paint/src/rulers.rs`, `canvas.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: Onion Skin Settings and the light table | **Implemented**; a unit test for as many cels as asked fading a step each, color modes and light table layers, and the animation end-to-end run keeps the settings and registers, refuses and undoes a light table layer | `sue-paint/src/anim.rs`, `anim_ui.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: vector layers with the Vector eraser (touched area, up to intersection, whole line) | **Implemented**; unit tests for a brush and lines read back, a line painted again to the same pixels, and each eraser mode; an end-to-end run that draws two crossing lines, undoes and redoes one, erases up to the crossing and undoes it | `sue-paint/src/vector.rs`, `brush.rs`, `canvas.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: Correct Line (control points, pinch, simplify, connect, adjust line width, redraw, redraw width) and Remove dust | **Implemented**; unit tests for every operation and dust removal, and the vector end-to-end run pinches a line and undoes it | `sue-paint/src/correct.rs`, `vector.rs`, `brush.rs`, `canvas.rs` |
| §3.7 Sue Paint: the Operation tool (Object for vector lines, Select layer), curve, figure and pen rulers | **Implemented**; a unit test for path rulers read back and holding strokes on a curve and round a rectangle's corner; the vector end-to-end run moves a line with Object, deletes and undoes it | `sue-paint/src/rulers.rs`, `canvas.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: timelapse recording and export, and movies of animations (Motion JPEG AVI) | **Implemented**; unit tests for the AVI's headers and index and for frames kept, fitted and timed; an end-to-end run records a frame a stroke, exports a video and stops | `sue-io/src/video.rs`, `sue-paint/src/timelapse.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: camera folders with keyframed position, zoom and rotation | **Implemented**; unit tests for the camera's map and frame, keyframes in between, deleted and undone, and a dot rendered four times larger through the camera | `sue-paint/src/camera.rs`, `composite.rs`, `anim_ui.rs` |
| §3.7 Sue Paint: the Material palette, built-in tones and patterns, Register Material, Image | **Implemented**; a unit test for a tone's coverage and color and a picture registered, cut, read back and placed; an end-to-end run registers a drawing and pastes it as a layer | `sue-paint/src/materials.rs`, `panels.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: Layer Property effects (border, tone, layer color, expression color) and right-click menus | **Implemented**; unit tests for the border's reach, rim and roundness, each effect's color, a tone's coverage, a border rendered round a dot with the pixels kept, and sub tools duplicated, reset and deleted | `sue-paint/src/effects.rs`, `composite.rs`, `panels.rs`, `tools.rs`, `sue-wm/src/menubar.rs` |
| §3.7 Sue Paint: Polyline, Selection pen and Erase selection; expand, shrink and blur selections; Select Color Gamut; selection layers; Quick Mask; the Selection Launcher | **Implemented**; a unit test for growing, shrinking, blurring, painting and picking colors, and an end-to-end run that shrinks a full selection, keeps it as a layer and turns Quick Mask on and off | `sue-paint/src/select.rs`, `canvas.rs`, `studio.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: 3D layers (shapes and OBJ models), their camera and look, and lines and tones from them | **Implemented**; unit tests for the renderer's coverage, outlines and folds (a sphere smooth inside), each look, and a layer turned and undone; an end-to-end run makes a cube, turns it with the Object tool, undoes, converts it to lines and tones and imports an OBJ model | `sue-paint/src/three.rs`, `canvas.rs`, `panels.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: audio tracks on the animation timeline, played in step | **Implemented**; a unit test for a sound imported, mixed from its frame, moved, removed and undone; the animation end-to-end run imports a WAV and plays and stops it with the animation | `sue-paint/src/anim.rs`, `anim_ui.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: no launcher (0.0.8); with no canvas the workspace with New and Open; File, Sue START; the launcher's Help in the Help menu (the Hub's Materials place went with the Hub in 0.0.9) | **Implemented**; runtime tests for the empty workspace and the Window menu (tutorial step B1), File, Sue START, the phone's New canvas page and back to Sue START, and the Help menu's pages; unit tests for the thumbnails and the old cache; the snapshot run shoots no canvas and the Help menu | `sue-paint/src/hub.rs`, `mobile.rs`, `materials.rs`, `sue-wm/src/start.rs`, `work.rs`, `transfers.rs`, `bins/sue/src/runtime.rs` |
| §3.7 Sue Paint: brush tip materials | Partly; brush tips made from pictures list as materials and can be added from PNG files; the Edit menu item is grayed out | `sue-paint/src/materials.rs` |
| §3.6 Embedded web view | Planned (a Browser drawer of earlier builds was retired) | n/a |
| §3.6 A bold typeface for documents | Planned; the bundled fonts have no bold weight, so bold spans show in full white with wider spacing | `bins/sue/src/document.rs` |
| §4 Rice parser, GUI descriptors, write-back, profiles | **Implemented** | `sue-rice` |
| §4.3 Settings window: categories, filter, segmented, slider, switch, color and keycap controls, presets, undoable edits, atomic persistence | **Implemented** (the file is read at boot and by Reload from Disk; watching it for outside edits is planned) | `bins/sue/src/settings.rs`, `runtime.rs`, `engine.rs` |
| §4.4 Rice format marker; an older format is set aside | **Implemented** | `sue-rice/src/format.rs`, `bins/sue/src/engine.rs` |
| §5 Hashes, Ed25519, resolver, generations, atomic pointer | **Implemented** | `sue-pkg` |
| §5.5 Sue's own updates from GitHub releases | **Implemented**: checked against the real release and run end to end on Windows; macOS, Linux and Android hand-overs are built and unit tested, not yet run on those systems | `sue-platform/src/update.rs`, `bins/sue/src/update.rs` |
| §5 Package download, binary deltas, WASM plugin loading | Planned (the signature policy is riced and shown; nothing installs packages yet) | n/a |
| §6 Formats, backends, registry, zero-copy tasks | **Implemented** (reference kernel on `CpuSimd`) | `sue-ai` |
| §6 GGUF/ONNX inference runtimes | Planned (`sue-ai` selects backends and models; its Settings page returns with the runtimes) | n/a |
| House style: no em dashes, en dashes or middle dots | **Checked** by a test that scans every text file | `bins/sue/src/style.rs` |
| §8 Features beyond today's applets | Ideas mapped onto the backbone; none is promised | n/a |

---

## 8. Feature map: how future features sit on the backbone

Sue aims to cover, over time, the work people do today in many separate
programs. Sue does not clone those programs: it has its own interface and its
own ways of working, and many ideas below may never ship. This section exists
so that whichever features do arrive, they arrive as parts of **one** app. For
each area it names the entity classes, the backbone pieces (§1) it builds on,
the formats involved, and what the feature itself must still add. Programs are
named only to say which kind of work is meant. Where a studio is catching up
with one of those programs, its parity list in `docs/` tracks the gap feature
by feature: [`docs/paint-parity.md`](docs/paint-parity.md) (Sue Paint against
Clip Studio Paint EX).

### 8.1 How a feature plugs in

A feature (built in, or a package later, §5) only ever does these things:

1. **Classes.** Picks namespaced entity classes for what it makes
   (`cad.part`, `bim.wall`), reusing the well-known ones in
   `sue_model::class` when the thing is the same thing.
2. **Data.** Stores data in built-in buffers, shared models (§1.13) or its own
   `ComponentType`s, registered in the `ComponentRegistry`. Links are
   `EntityId`s and `Relation`s, never handles or paths.
3. **Edits.** Changes data only through `ReversibleTransaction`s (generic ones,
   or its own delta transactions), so one undo history covers everything.
4. **Actions.** Registers `Operator`s with parameter schemas, so the palette,
   menus, shortcuts, presets, scripts and batch runs reach it at once.
5. **Formats.** Registers `FormatHandler`s that import to bundles and export
   entities, with options as `PropertyDef`s for presets.
6. **Nodes.** Registers `NodeType`s if it has a node graph, so its nodes can
   mix with other features' nodes in one `NodeGraph`.
7. **Interface.** Registers applets with the `Launchpad` (§3.6) that draw and
   edit entities of its classes, and riced parameters (§4) for its look.
8. **Heavy work.** Runs it on the `JobPool` over `Shared` buffers and applies
   the result as a transaction.

Because every step goes through a registry, a feature that is missing (not
installed, or not written yet) costs nothing and breaks nothing: its entities
still open, save and copy, with their components kept as `OpaqueComponent`s and
their files as `Encoded` bytes.

### 8.2 Documents, writing and knowledge

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| Word processing (Word, Pages) | `sue.document`: `StringBuffer` plus `TextMarks` (paragraph marks on the newline); pictures by `embed` marks | rich text edits and their undo, style sheets, pagination, footnotes, Word both ways, OpenDocument out (§3.8) | tables, comments, tracked changes (as transactions), spelling, footnotes at the foot of each page, OpenDocument and RTF in |
| Spreadsheets (Excel, Sheets) | `sue.sheet`: `Table`; several sheets as `CHILD` entities of a workbook folder | `Table`, `SetCell`, `Value`, `Quantity`, CSV and TSV handlers (done) | a formula engine with dependency tracking, charts (entities that `REF` a table), XLSX and ODS handlers |
| Slideshows (PowerPoint, Keynote) | `sue.slides`: `PageLayout` with slide-sized pages; frames show text, pictures, video | `PageLayout`, `Animation` (builds), `Sequence` (timed shows) | transitions, presenter view, PPTX handler |
| Long-form writing and manuscripts | a `sue.manuscript`: a binder of folders and documents (`CHILD`, ordered), research as any entity under its research folder | `sue-model::manuscript`, templates and compile to every format (`sue-writer`, §3.8) | keywords search, linked research (`REF`), revision marks, collections |
| Book publishing and ebook libraries (Calibre) | books as `sue.publication`; library metadata in properties; a catalogue `Table` | `PageLayout`, `Bundle` export, properties | EPUB and MOBI handlers, library index |
| PDF editing and signing | `sue.publication` holding `Encoded` PDF bytes today; later pages as `PageLayout` with frames | `Encoded` (done), `PageLayout`, a signature `ComponentType` | a PDF parser and writer, annotation and form models, signing through `sue-platform` key stores |
| Notes and knowledge bases (Obsidian, Notion) | notes as documents, links as `REF` relations (backlinks are `sources`), databases as `Table` with typed columns | relations, `Table`, `TextMarks` (`link` marks), Markdown handler (done) | graph view, templates, queries over properties |
| Markdown | `sue.document` with Markdown text | Markdown handler (done) | live preview that maps syntax to `TextMarks` and back |
| LaTeX and math | documents with `math` marks (LaTeX source); math solver results as values | `TextMarks`, `Value`, `Quantity` (units in answers) | a typesetter, a computer algebra operator set |

### 8.3 Code and tools

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| Code IDE | `sue.code` documents; syntax trees as `ASTNode` entities with `EntityId` children; projects as folders | text edits, `ASTNode`, relations, `JobPool` (indexing, builds) | parsers, language servers (through `sue-platform` processes), debugger |
| Terminal emulator | a terminal session entity; scrollback as text | `StringBuffer`, `JobPool` | PTY access in `sue-platform` (OS-specific, rule 6), escape sequence model |
| Web browser and rendering engine | page entities; a rendered page as a raster or a layout | `PageLayout`, `RasterTile2D`, `Encoded` (HTML) | an embedded engine behind `sue-platform` (system web view) or a native one |
| Local file transfer (LocalSend) | transfers as entities with progress properties; files arrive as bundles | `Bundle` (the unit that travels), `JobPool`, `.sue` and every `FormatHandler` | discovery and encrypted transport in `sue-platform` |
| Remote desktop and collaboration (RustDesk, Tailscale, AnyDesk, TeamViewer) | sessions as entities | `EntityId` (stable across devices), transactions as the unit of change, `OrderKey` (merge-friendly ordering) | screen capture and input injection in `sue-platform`, a sync protocol that ships transactions, conflict rules |

### 8.4 Design, photo and video

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| Raster painting and photo editing (Photoshop, Krita, Clip Studio) | a picture is a `sue.image` entity with ordered layer entities (`CHILD`), each a `RasterTile2D` with blend and opacity properties (§1.13); **Sue Paint (§3.7) works on exactly this** | `sue_model::picture`, `BlendMode`, `RasterEdit`, `CHILD` order, `style.*` properties, `Color` (managed), JPEG XL pipeline | brushes as operators, masks, adjustment layers as `NodeGraph`s, vector and text layers, PSD and KRA handlers |
| Vector design and UI design (Illustrator, Figma, CorelDraw) | `sue.vector` entities: `Geometry` with Bezier prims, fill and stroke properties, `Transform`; artboards as `PageLayout` pages | `Geometry`, `Transform`, `PropertySchema`, `REF` (components and instances) | boolean path ops, text on path, constraints and auto layout, SVG, AI and PDF handlers |
| Photo and RAW development (Lightroom, Topaz) | photos as `sue.image` with `Encoded` RAW bytes; develop settings as properties; a catalogue `Table` | `Encoded` (lossless original), `Color` (ACES and wide gamut), `Preset`s for looks, `JobPool` | RAW decoders, a develop pipeline as `NodeGraph`, AI enhance through `sue-ai` |
| Video editing (Premiere, Resolve, Final Cut) | `sue.sequence` with `Sequence` tracks; clips point at `sue.video` entities (`Encoded` today) | `Sequence`, `Clip` trims and splits, `Rate`, `Timecode`, `Time` | video decoding and encoding (behind a codec package), proxy media on the `JobPool`, export handlers |
| Motion graphics (After Effects) | compositions as sequences of layer entities with `Transform` and `Animation` | `Animation` on any property key, `Transform`, `NodeGraph` (effects) | expression language, rendering |
| Color grading and finishing | grade settings as `NodeGraph`s per clip; LUTs as entities | `Color` (ACEScg, Rec. 2100 PQ and HLG), `Animation` (keyframed grades), `Preset`s | scopes, a GPU grade evaluator, LUT and CDL handlers |
| Screen recording, streaming and transcoding (HandBrake, ffmpeg) | recordings arrive as `sue.video`; transcodes are export jobs | `FormatRegistry` (one export path for every format), `JobPool`, `Preset`s per format | capture in `sue-platform`, encoder packages |

### 8.5 Audio and music

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| Playback (VLC) | any audio or video entity | `PCMFloat1D`, the shared transport (§3.5), every audio `FormatHandler` (done for MP3, FLAC, WAV, Ogg, AAC) | video playback |
| DAWs (Ableton, Reaper) | a song is a `sue.sequence`: audio clips point at `sue.audio` entities, MIDI clips at `sue.notes` entities; mixer settings as track properties; automation as `Animation` | `Sequence`, `Notes`, `Animation`, `REF` relations for sends and sidechains, `Time` sample-exact | the real-time audio graph (§3.5), plugin hosting through `sue-platform` |
| Mastering, restoration and analysis (WaveLab) | audio entities; processing chains as `NodeGraph`s | `NodeGraph`, `Preset`s, `JobPool` for offline renders, `ZeroCopyTensorTask` for AI denoise (§6) | DSP node types, loudness meters |
| Sound design and patching (Pure Data, Reaktor) | patches as `sue.graph` entities | `NodeGraph`, `NodeRegistry` (typed ports: `audio`, `control`, `float`), `GraphEdit` | a real-time graph evaluator, DSP node library |
| Voice synthesis and singing (Vocaloid, OpenUtau, Synthesizer V, CeVIO) | a vocal track is `Notes` with `lyric` per note and phonemes, vibrato and expression in note properties; voicebanks as entities | `Notes`, `Sequence`, `Animation` (pitch and dynamics curves), `sue-ai` models | phonemizers, voicebank formats, a synthesis engine (offline AI through `sue-ai`) |

### 8.6 3D and animation

Sue Paint's 3D tools keep one model per 3D layer. The Object tool
projects the same posed joints for drawing and picking. Only the active
part gets rotation handles. A second touch or Escape calls
`cancel_drag_3d` before a new gesture can run. Partial pose transfer and
the pose strength pass touch only written joints and resolve planted ends
against the initial pose. The pose library never edits the arena during
a preview. It rechecks the target, pins, body and pose before one edit.
The local BVH reader caps the file at 16 MiB and only samples joint turns.
`bvh::open` takes FBX files as well: `model3d/fbx/motion` samples the layer
with the most bone curves at the file's frame rate, and each bone's turn
since its bind pose becomes a clip of the same kind. `figure::key_all` puts
a clip on the timeline, one key a frame, as one edit.
VRM imports keep the original binary. Humanoid slots in the loaded rig
map a body pose to its local turns. Both paths end in the ordinary
`figure.pose` property and do not introduce a new document format.

`three::paint` projects visible brush samples onto a chosen material.
Each used slot has a 512 by 512 RGBA paint tile on a
`sue.model.texture` entity. The surface and its rendered image change
in the same transaction. `RenderSource` carries shared model and tile
handles onto a worker for the inspector. `three::scene` selects layers
by visible surface, applies camera or lighting separately, and renders
depth snapshots in a cancellable job. A snapshot supports up to 16
consecutive layers with 12 million layer pixels and 320 MiB estimated
working memory. It hides the source layers only on acceptance. Individual
objects still supply their own lighting and shadows.

The standalone head's lip and lid vertices follow the mesh's subdivision
weights. A fitted iris, lid clearance, dark mouth lining, simple arch and
tongue follow the current proportions and pose. No new pose values are
stored. `three::paint::textures` builds a fresh ZIP on the export worker
from retained source buffers and overlays. It writes the unlit material
color, UV edges, and the separate paint and base when present, plus a
manifest of skipped slots. Image dimensions and aggregate pixel, triangle
and ZIP budgets bound the export. Nothing in this path replaces the
imported model or changes the arena.

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| 3D modeling (Blender) | `sue.model` entities: `Geometry` (attributes for normals, UVs, materials), `Transform`; scenes are `sue.scene` `CHILD` trees | `Geometry`, `Transform`, relations, OBJ handler (done), `MeshBuffer3D` for display | editing operators, glTF and FBX handlers, a viewport renderer |
| Sculpting and texturing (ZBrush, Substance) | dense meshes as `Geometry`; texture sets as `CHILD` image entities; material graphs as `NodeGraph` | `Geometry` attributes, `RasterTile2D`, JPEG XL pipeline, `NodeGraph` | multires and dynamic topology data, brush operators, bakers on the `JobPool` |
| 2D animation and rigging (Spine, DragonBones, Toon Boom, Moho, Synfig) | a character is a `sue.scene` tree of parts with `Transform`s; bones as entities; skins as `REF`s; poses and timing as `Animation` | `CHILD` trees, `Transform`, `Animation`, `Geometry` (meshes with weight attributes) | rig model (`ComponentType`), inverse kinematics, onion skin views |
| Compositing and VFX (Nuke, Houdini) | comps and procedural networks as `sue.graph` entities; outputs written to image or geometry entities | `NodeGraph` with typed ports (`image`, `geometry`), `Geometry` attribute domains, `Color`, `JobPool` | node libraries, a cooking engine with caches keyed by `Entity::revision` |

### 8.7 Engineering, architecture and manufacturing

| Area (for example) | Entities and data | Backbone pieces | Still to build |
| --- | --- | --- | --- |
| CAD drafting (AutoCAD, MicroStation) | drawings as `sue.vector` entities in double precision; layers as a `cad.layer` property and folder trees; dimensions and blocks as entities (`REF` for block instances) | `Geometry` (f64), `Quantity` (mm, in, ft, angles), `PageLayout` for sheets and title blocks, `Table` for schedules | constraint solver, DWG and DXF handlers, snapping |
| Mechanical CAD (Fusion 360, SolidWorks) | parts as `cad.part` with a feature history as an ordered `CHILD` tree of feature entities; assemblies as trees with mates as relations | `CHILD` order (feature history), relations with properties (mates), `Quantity`, `Geometry`, operators with parameter schemas | a B-rep kernel as a `ComponentType`, STEP and STL handlers |
| Architecture, civil and BIM (ArchiCAD, Vectorworks) | buildings as `CHILD` trees (site, building, storey, space, element); elements carry typed properties (fire rating, U-value) and `Geometry` | relations (`bim.contains` registered as a tree kind), `PropertySchema`, `Quantity` (area, volume), `Table` (schedules derived from properties) | IFC handler, parametric wall and slab types, plan and section views on `PageLayout` |
| HVAC, MEP and engineering drafting | systems as graphs: equipment, ducts and pipes as entities, connections as relations with flow data | relations with `Properties`, `Quantity` (cfm, L/s, Pa, inH2O, BTU/h, tons of refrigeration, kW), `Table` (equipment schedules) | sizing calculators as operators, routing, standard symbol libraries |
| Electrical, plumbing and piping | circuits and pipe runs as relation graphs; panels and fixtures as entities | relations, `Quantity` (V, A, ohm, W, gpm, psi), `Table` (panel schedules) | load and pressure calculations as operators, schematic and isometric views |
| Industrial design and manufacturing | products as assemblies; manufacturing data (material, tolerance, process) as properties; BOMs as `Table`s derived from the tree | `CHILD` trees, `PropertySchema` (`cad.material`), `Table`, `Quantity`, `Geometry` | CAM toolpaths as `Geometry` polylines, G-code export handler, render and simulation jobs |

### 8.8 What the backbone deliberately leaves to features

The backbone does not draw, decode video, evaluate formulas, solve
constraints, cook node graphs or run game loops. It gives every feature the
same entities, ids, relations, values, units, color, time, undo, files, formats,
operators, presets, jobs and models, and it guarantees that data made by one
feature stays intact, linkable and undoable in all the others. When a feature
needs something the backbone lacks, the change goes into the backbone (with
the rules in [`AGENTS.md`](AGENTS.md)), not around it.

### Closing work and timing drawings

The picture ID holds the close question across file picking, conversion
review and project saves. The first compositor version stays the reference
for every view even when the strip is hidden. A successful save clears
the modified mark. A later edit that survives the save keeps it dirty.

Cel creation checks the track before issuing the layer and exposure
transaction. Single-key deletion uses the existing assignment command.
A moved layer can retain its independent clip timing while that track is
dormant inside an animation cel. Export renders the cel into transparent
pixels and uses exclusive writes for generated names. Movie export keeps
one prepared image while consecutive frame views match. Each output
frame still advances audio.

Surrounding cel preview owns its two number keys only while armed. It
previews temporary frame views and releases on Escape or focus loss.
Auto Action creation only selects and names an entry. Recording owns
its own start and stop commands and can append to an existing entry.

### Drawing controls and workspace preferences

The shortcut editor keeps a sparse draft and submits changed bindings in
one history transaction. The appearance preference resolves old automatic
settings to 100 percent and keeps native display density separate.

Windows clipboard access stays in sue-platform. Bitmap decoding belongs
to sue-io and layer placement uses the existing document transaction.
The selected brush mask supplies the tip cursor. Puppet Warp triangulates
the coverage mask and propagates pin influence along the connected mesh.
The same vertices drive the guide, preview and committed pixels. High
coverage complexity can reduce the resolution of the generated mesh.

### Posing and camera controls

FigureControls keeps per-session folds and searches in Paint and writes
only stable section names to 3d_favorites.txt. The panel scopes closed
dropdown wheel events to focus or a modifier. Camera handles reuse the
orbit gesture and commit a single edit on release. The temporary pose
preview uses reduced geometry, with a fresh destination check before
commit. No preview becomes part of the saved picture.

The built-in MakeHuman conversion stays in place. Proportion corrections
account for chin clearance on short builds. Flexion adjusts the upper
arm and wrist, and finger curls drive the tendons on the back of the
hand. No rig indices or saved poses change. To compare builds, set
SUE_FIGURE_PREVIEW to a scratch directory and run the ignored
proportion_and_hand_sheets test in sue-picture.

Imported pose materials retain all finite triples and add a rig-v1 line
describing the ordered skeleton. Reading a legacy file uses the stored
rotation count. The release path and the preview check compatibility
before changing the selected model. Short builds gain torso and limb
width below six heads, with the same adjustment on joint endpoints.

### Animated model lighting

The six lighting channels use project time, including for World members
and actors sampled on a slower clock. The model owns its lighting. The
World camera overrides the member lens. Evaluate both at their intended
times before comparing render keys. A held pose can still change shading.

Use `anim::motion::light` to capture the sampled values in one edit.
For a simultaneous camera and light gesture on a standalone model, use
`key_with_camera`. Two independent edits built from the same starting
animation could overwrite each other's channels. An existing key keeps
its outgoing interpolation and handles on replacement.

### Animating a 3D view

The existing Animation component stores seven 3D camera channels on
the layer. Add Keyframe to Layer writes them together with the 2D
motion channels. Camera gestures commit only their camera changes,
anchoring the starting view at frame zero for a first timed move.

FrameView carries evaluated 3D cameras. The compositor gathers the
corresponding raster before applying masks, effects and 2D transforms.
The screen cache retains the last view and watches model and texture
changes. Comparing frame views for movie reuse includes camera state.
A live draft can supply a lower-resolution view before release. Static
rasters and camera properties remain available with animation disabled.

Graph controls use the same channel names and respect track locks.
The 2D transform handles call key_transform so they do not insert an
extra camera sample. Picture clips in Sue Video use the same frame
evaluation, with per-picture model and texture revisions in the cache.

### Image sequences, pencil texture and Curve

SequenceForm holds the Paper and crop choices. Frames renders an immutable
snapshot. Its image-sequence loop compares the entire FrameView, including
camera and motion channels, before reusing the last encoded image. Each
frame still uses a distinct staged write. Movie and animated image output
retain their own settings.

Curve captures the bend mode on the first drag. Preview and committed
stroke share one quadratic. The default through-point rule preserves old
presets. Only the factory Pencil's texture settings changed.

### Joint limits and short figures

Body::limits_enabled and Pose::set_turn keep numeric and direct angle
edits consistent. Solvers for pinned joints and fingertips keep their
chain behavior. A pose preview includes both source revisions and the
evaluated camera in its cache key. The target silhouette uses a bounded
render when the saved camera differs from the key.

For short bodies the mesh expands across each arm segment. Skin weights
blend the displacements around the elbow. Neck depth follows the neck
weights. Wrist correction spreads strong bends over the outer contour
without changing topology.

### World Space for painted scenes

A 3D layer marked view3d.world owns the shot. A sue.paint.world relation
links each source to the camera by ID. Placement belongs to the source
layer, so the shared model and its pose remain independent. Camera keys
extend the existing layer motion channels with travel. The render uses
one shared projection with three world units visible vertically at home.

CameraRasters retains the projected shot through the same source
revision checks used for preview. Drawing planes use inverse perspective
sampling and premultiplied filtering at grazing angles. Model passes
keep at most 2.5 million intermediate pixels each and aim for a combined
12 million pixel budget. Per-pixel depth sorting preserves translucent
hits and keeps layer order for ties.

Only a canvas FrameView requests source isolation and the optional
guide. To align it, the inverse plane mapping sends a drawing position
back to the camera and samples other members there. Local layer color
and tone are applied before projection. Effects that need neighboring
pixels belong on the composited shot. Complete-world merges render
the scene first. Partial destructive operations leave the sources
available for editing.

### Pencil grain and repeat strokes

The shared brush engine derives one paper placement from the selected
layer-space diameter and recorded seed before dab planning. Screen-sized
tips use the zoom recorded for the stroke. Two optional preset fields
control scaling and variation. Both default to off for older strokes.
On Sue's grain, the shifted deposit combines with a finer paper pattern.
Picture textures use an offset without blending in another copy. A
press counter distinguishes marks started during the same frame.

The pencil tests in sue-paint compare blank-canvas passes at seven
widths, check continuity and pressure, and replay the original pixels.
Set SUE_PENCIL_SHEETS and run the ignored pencil_scale_and_repeat_sheets
test for comparison images. The 0.0.81 Pastel fixtures retain their
original paper settings and byte hashes. The current preset is checked
separately with one and four workers.

### Safer animation export and browser drawing

Frame and cel delivery share the Pictures writer. The archive writer
drains each image to the selected atomic output, including nested cel
names. In the browser the platform keeps a complete file in memory, so
archive size checks include headers and the central directory. Native
ZIPs use ZIP32 limits. A separate-file batch checks final names both
before encoding and before exclusive creation.

The browser matches asynchronous drops to per-batch capture IDs.
Each view records its transform and picture identity without retaining
pixels. Browser pen moves use coalesced samples when available and the
original event as fallback. The navigation listener is active only
while an applet has unsaved work or an edit preview. The trial server
remembers a loopback port outside the served site to keep browser
storage available across restarts.

At startup the web host reads the document's focus once. The canvas
can gain focus while the GPU is still opening, before egui exists.
The Chromium input check measures ink from the first mouse and pen
drags without forcing a focus change. An invalid animation form now
keeps its dialog open even if the shared footer reports OK or Enter.

### Pen handoff, portable model materials and touch camera controls

A confirmed stylus can revoke earlier touch contacts before dispatch
to both egui and the sample stream. The canvas pairs the tip or eraser
with each press so a cancellation in the same batch cannot leave the
old tool active. The touch camera strip tracks the initiating contact
and checks cancellation before routing the next canvas event.

The Materials library registers the resolved model bytes and checks
for unresolved companion resources before writing a new file. Identical
bytes reuse the existing path. Separate frame exports publish staged
files under unused names via hard links on compatible desktop volumes.
The stream fallback uses exclusive creation and drops each staging
name before writing the next frame. Cleanup only removes empty folders.

### World Space from the camera and the timeline

A placement gesture samples the composited camera and source at the
playhead. The drag uses picked depth and inverse camera motion, keeps
a single draft, then records one edit. Placement keys use the existing
layer animation and graph channels. The camera and object tracks stay
separate. Per-plane overrides are optional. Absent overrides inherit
the original project setting.

Rendering, picking and projected brush packets share a camera model.
Projection holds a stroke map until release. Raster previews come from
the same live brush worker as flat editing. The renderer skips invisible
passes with conservative tile coverage, keeping a fallback for warped
sources. Its last shot depends on the relevant layers and folder motion.
Run the ignored world_many_planes_timing test to compare the optimized
and full paths for pixel equality and measure both on the same scene.

### Cel animation and image placement in World Space

World Space uses the existing CELS track and raster layers. A single
edit wraps a free drawing in an animation folder, moves its camera
relation and placement curves, and keeps the original drawing as the
first exposure. The exposed child's pixels come from the native timeline.
The folder remains the target for placement, graph curves and timeline
key commands. A blank exposure has no projected ink target.

World plane conversion first validates every active and stored sequence.
A row uses the frame starts inside each clip. Round both edges up to a
sample time, preserve clip metadata and fill uncovered intervals with
explicit blank assignments. A missing row shows the original drawing for
the whole take. An empty row stays hidden. Move keys and camera relations
to the folder once. A multi-layer drag changes only linked source rows,
recording a single sequence delta per take. Unlinked rows can still
reference those drawings.

For the local MCP, Paint records the exact main input surface after the
focused view settles. Check the pass, tab, playhead, picture, revision
and clip before exposing a pair of affine transforms through sue_state.
A popup, a mismatched camera or a detached window can invalidate them.

A single picture dropped on a selected world camera uses the evaluated
shot and drop coordinates. The source image keeps its own pixels. A
standalone file command or multi-file import retains its prior behavior.

Set SUE_LANTERN_TRIAL to an output directory and run the ignored
write_lantern_trial test to create the editable example, three frame
checks and a silent H.264 export.

For playback, a separate preview lens limits the sampling grid on large
pictures. Sustained late frames lower its resolution, and sustained
on-time frames raise it again. Stopping restores the normal camera.
A projected stroke stops the playback clock and binds a stable plane
until pen lift. Movie export always uses the project camera.

### Selecting a drawing in a crowded shot

The canvas and inspector share one member picker and the same
transaction handlers for orientation. The camera bar reports its bounds
during layout so the picker can move above the lower controls on small
screens. The compact strip promotes the current transform while keeping
the other modes available in the overflow menu.

### Camera keying and World Space playback

Only the final opaque alpha of a front sample can reject deeper plane
samples. The renderer keeps testing nearer crossings and retains layer
order at equal depth. The unoptimized reference and hit testing remain
independent. The interior RGBA sampler handles constant neighborhoods
directly and retains the premultiplied boundary filter.

Run benchmark_lantern_tide with SUE_THREADS=1 and SUE_TIDE_BENCH
pointing to a scratch directory. Set SUE_TIDE_SHRINK to 1 or 2. The
first run records 96 frames per grid. Later runs time projection and
require byte-for-byte agreement with that grid before reporting.

### Drawing with a local agent

`sue-cli mcp --workspace DIR [--cpu]` starts the stdio service in
`bins/sue/src/mcp`. The server boots a temporary headless Runtime on its
first tool call. The command catalog reads the Paint registry, applet
palettes and START templates. The UI driver resolves AccessKit labels
and invalidates handles after edits. Structured ink, canvas and World
Space tools use AppletContext, the existing arena, undo and rendering
paths. Tool contracts are cached and batches are bounded. Each session
isolates the standard desktop helpers in sue-platform, stages copies
and publishes new files with create_new. This is for trusted clients.
The [protocol and example](docs/local-mcp.md) cover setup and limits.
The integration test in `bins/sue/tests/mcp.rs` starts the real CLI
twice to compare rendered pixels across a project save and reopen.

### World Space commands and small Navigators

The layer registry supplies both World Space command icons. The
Navigator accounts for its separator before sharing height between
thumbnail and dials. Tutorial tests expand 3D sections, dwell beyond
the diagonal submenu delay and drag actual pivot and pin locations.
The brush reference checks retain the original fixed paper. Only the
oil reference changed for the earlier first-contact pigment fix.
The ignored full-size test accepts SUE_PERF_CASES for targeted runs.

### Brush testing and dry materials

A material is an optional paint.dry_medium field on the brush. With
varying built-in grain, StrokeTexture derives a deposit from the recorded
seed and the effective scale once per press. The worker and replay sample
the same coordinates. Untagged presets, fixed grain, and picture textures
keep the previous path. The .sut reader retains the same paper's native
controls across edits to its public fields.

Sub Tool Detail owns a lazily allocated 640 by 128 RGBA test surface and
one undo snapshot. It uses the canvas's source detection, resources and
pressure curve, with Stroke::on in replay mode and dirty-tile updates.
There is no arena edit. Run the sub_tool_detail::pad tests and
brush_test_paper_keeps_ink_and_undo_out_of_the_project. The ignored
pencil_scale_and_repeat_sheets test writes paired marks and pressure
ramps to SUE_PENCIL_SHEETS.

### Duplicate a drawing and mark key poses

anim::cels::duplicate_cel returns the copied entity and actual frame
together with a single reversible edit. It checks track locks and refuses
nested timelines and world links. World Space reuses this transaction and
routes further ink into the new drawing. The role property belongs to the
top cel and moves to its wrapper on folder conversion. It stays separate
from track labels, exposure notes, and motion keys. The local world tool
exposes the same operations through duplicate_cel and mark_cel.

### Attach a prop to a figure

A sue.paint.world_parent relation links direct members of a single
camera. Its optional joint index is checked against rig kind, count,
name and parent index. Local channels and child animation curves retain
their existing storage. Rendering, picking and drawing share the same
world transform resolver. An iterative traversal and a per-pass rig cache
bound work and handle cycles without recursion. Hidden parents still
drive children. PlacementFrame freezes the parent transform for a gesture
and converts the changed world channels back to local values.
The desktop MCP world tool exposes rig, pose, bind and release. See
[the agent guide](docs/local-mcp.md) for the numeric coordinate convention.

### Save a shot and cut between camera views

three::world::shots keeps up to 64 named eight-channel camera snapshots
on the camera layer. The versioned property round-trips with the picture.
Recall combines the stored channels with the current rendering settings.
Camera-only cuts preserve the prefix of smooth curves at the last frame
before the cut and preserve unrelated channels. The layer search keeps
only row metadata and lays out visible results. Fully opaque spans of an
unmodified top raster skip lower layers. Translucent pixels, masks,
clipping and transforms still use compositing. Finished tiles are owned
by the cache and borrowed when copying to the display.

### Moving animation between applications

The native Clip Studio timeline reader verifies one constant exposure
track per supported folder before applying any changes. The foreign data
survives even when the conversion skips a timeline. See
[the format notes](docs/clip-sue-tables.md) for the limits. Frame imports
stream into one transaction and allocate a balanced series of layer order
keys. Poster exports share the animation frame view. Nonintegral raster
transforms are sampled at canvas size for Photoshop, with masks kept in
their own channels. Source keys and hidden drawings stay in the project.
The local agent accepts import_frames and export through sue_file.

### Previewing layer modes and switching screens

A blend choice under review is held in the canvas frame view. The
compositor clears it on dismissal or when a different view takes focus.
Exports use the document. Repainting the view preserves a clean tab only
while the document signature also matches. Dock target indices refer
to the actual visible tabs. Contact release coordinates are sampled
together when a gesture ends. See the viewport and hover commands in
[the local agent guide](docs/local-mcp.md) for testing layouts.

### Light and color on separate layers

sue_picture::shading estimates surface distance, gradients and light
occlusion on straight RGBA. It treats the outer paper separately when
corners agree. Brightness values, reach and flat color boundaries affect
the relief. The reduced review uses the same kernel with scaled reach.
Full output uses the original, a u16 field and scanlines. The raster
limit is 32 Mi pixels. Shading captures shared pixels, aligned selection
and mask, then checks the source again before one history edit. A direct
cel is wrapped once and references are remapped together. Motion on the
source, locked hierarchies, World Space and orphan cels are refused.
See docs/paint-auto-action-files.md for settings and docs/local-mcp.md
for sue_canvas shade. Isolated flats use four-way connectivity. Close
and fill samples the current frame when the underlying art is animated.

### Brush sets and shared project saves

The .suebrush container uses a version 1 BRSH chunk, one record per
painting sub tool and content-addressed artwork. Exchange strips profile
IDs. The private shelf preserves them to follow palette moves and local
defaults. Lookup separates display labels from the engine identity. Shared
assets stay pinned while a saved default or registered shape needs them.
Limits are 32 MiB per file, 512 brushes, 512 assets, 128 tips per row and
4,194,304 unique samples. See brush_rows/share for the decoder and tests.

Desktop .sue saves stage the output first. The saved stamp comes from
the bytes written. Replacement checks the previous content under a file
lock, and an absent target uses exclusive publication. Save As captures
the chosen file handle or missing name at selection. A worker reads the
original file and computes its fingerprint. Another application
that ignores locks can still race the last replacement. Browser and mobile
project paths remain owned by their existing providers. Browser shelf
checks use the current page's virtual filesystem, without cross-tab locks.

Headless drops that open a brush review set pending_review. The agent
reads the error serial from Shell for each operation, independently of
notice expiry or repeated copies of the same message.

### Use a phone or a second window as a controller

Companion is opt in. Opening the panel lists addresses. Start pairing
creates one temporary host. The installed host binds one loopback or
private IPv4 address, serves a fixed localized page and takes a bounded
set of taps. Headless sessions use loopback only. A phone submits a
six-digit code and the studio checks a four-digit approval identifier.
The controller receives no document or project path. LAN traffic is
unencrypted. Use a trusted private network.

Web uses a Blob and BroadcastChannel in the same storage partition.
A visibility change clears the queue and advances a dispatch cutoff.
The invitation rotates after five minutes. Pending approval times out
after one minute. The host expires after ten idle minutes. A tap expires
after one second. The studio maps fixed words or a six-digit RGB color
to local operations. Other commands, filenames and shortcuts are not
accepted. Sessions are bound to one picture and end on project or page
replacement. The controller does not mirror the desktop or confirm
that a delivered command changed the document.

### Oil and watercolor on paper

The optional paint.wet_deposit flag selects stationary paper with two
seeded pigment bands. It requires varying texture on the built-in canvas
or cold-press papers. Wet oil uses its own cross section of bristle gaps
oriented by consecutive dab centers. The provisional tail shares this
load. Turning variation off returns to the previous sampler. Old textures
that varied paper coordinates retain that behavior when the flag is absent.

The optional paint.watercolor_follow_size flag scales the finish by the
smaller dimension of the tip in layer pixels. The maximum range and blur
are 48 and 12 px. A local slope limit protects the inner color of fine
tapers. The standard edge softens the pigment mask within the stroke.
Vector geometry, shared brushes and Sue's own fields in SUT round-trip
these choices. An imported tool uses its stored behavior when the shipping
defaults have changed. No third-party interpretation of these fields is
assumed. The ink tool exposes a 32-bit seed independent of the layer when
explicitly supplied.

### Fast successive brush strokes

The raster lane holds compatible starts on one unmasked target. Each
pending stroke captures its input and settings at contact, then reads the
layer after the preceding patch lands. At 32 waiting starts or 65,536
queued samples the next press can wait for space. Commands and changes of
target settle the lane. Cancellation discards only the live contact.

Preserve the last partial preview through pen lift. The worker skips a
redundant last preview and merges the dirty tiles, including any former
preview tail. Shared workers assemble independent patches in tile order.
Threadless workers prepare up to 64 merge tiles per poll. An expensive
sample or the final atomic patch can still take more than a frame.

When digitizer transitions match the window's primary contact edges, use
those edges to map packets onto each stroke. Keep the continuous mapping
for partial packets. Test paired pen downs with test_canvas_input.py and
run the ignored rapid_brush_frames test in sue for latency and completion
times. Set SUE_BRUSH_BENCH_HZ to 60 for paced input.

### Timing and exposure sheets

The timeline editing target lives in each open document. Explicit layer
choices survive studio frame synchronization. Scrubbing resolves locked
drawings by entity and checks track, owner and effective locks. The
playback view still follows the requested time. The copied range command
resolves all destinations first and remaps cloned cel trees and links in
one edit.

The exposure grid creates widgets for the visible intersection and seeks
into sorted keys for the hold at the top edge. The CSV and XDTS codecs in
sue-picture build validated edits before writing. Both limit input to
16 MiB and 100,000 frames. Sue CSV switches to sparse records for large
grids and retains the final frame. XDTS accepts a single timesheet, uses
zero-based records and reports unsupported marks on output. Both import
paths leave omitted folders, the frame rate and longer timelines intact.
The picker and sue_file use the same codecs. See docs/local-mcp.md.

### Animating a drawing figure

Figure keys use the native Animation on the 3D layer. A complete sample
stores local joint turns and model placement. The channel prefix identifies
the figure type or the ordered names and parents of imported bones. The
model remains the source for shape, the rig and the resting pose. Camera
and World placement channels stay separate. The motion graph offers a
joint at a time. An individual curve can add intermediate keys. Removing
the last full pose while a joint key remains fills missing axes from the
surviving pose. The final pose deletion restores the unanimated model.

FrameView carries sampled actors even when hidden behind a World camera.
The mesh, projector, picking, hand sockets and layered export read the same
sample. A drag overlays a draft until release and checks the selected
layer, model, time and revisions. Invalid active samples cannot fall back
to changing the still model. Whole-layer timing operations follow the
graph's visible actor and respect the model, folder, camera and track locks.

Animation frame boundaries use the nearest flick. The frame index accounts
for rounding at nonintegral flick counts. Edit Timeline maps each key and
manual handle to the corresponding frame interval at the new rate. Manual
handle time scales with the segment while the vertical offset stays in its
native units. A sample on an exact interior key returns the stored value.
The World MCP actions and examples are documented in docs/local-mcp.md.

### World Space model drops and 3D playback quality

The frame view indexes animation folders in painting order. Avoid
materializing names and brush state on every frame. A moving 3D view
gets a temporary camera scale during playback or a pose drag. Keep
this separate from saved keys, paused views and export. Camera rasters
are shared for sampling and reused only while their evaluation matches.
A CPU fallback must honor a pending edit even after a GPU preview.
The export renderer bounds retained projections. The local MCP sequence
writer drains the ZIP one PNG at a time and can reuse identical holds.

Use the ignored timing tests in anim::index, composite::scene,
three::surface::normals, three::world::render::upscale and
sue_ve::render::reduced to compare work on the same machine. Pixel and
normal comparisons are enforced independently of wall time. Check
camera and layer keys, cels, preview resolution changes, stop and
export on the same picture. A direct model drop uses the sampled view,
its current transforms and the same transaction as the World layer
and track. Keep the unowned model route for an ordinary canvas.

### Exchanging animation timing and layered color

Clip links follow native layer identity. Validate the final tree,
mixer layouts, checksums, drawing order, precision and playback bounds
before publishing a native time edit. Use the versioned annotation
part for Sue-specific timing notes. See docs/clip-sue-tables.md and
docs/clip-foreign.md for the exact limits. The editor remembers the
input file stamp outside the arena. Existing approved destinations
are checked again at publish time. New copies use exclusive creation.

The seekable Photoshop reader shares the signed layer-count and
transparency-tag logic with thumbnails. It removes the white matte
on merged colors before profile conversion. Layers keep straight RGB.
Color resources 1039 and 1041 follow the Adobe Photoshop File Formats
Specification. The writer stores RGB over white only for the merged
preview. Tests compare the editable result with straight pixels and
the merged image with its separately quantized representation.

### Touch Studio and the playhead

The main canvas stage reserves space for World controls before fitting
the view or mapping pen input. Short landscape screens can put controls
at the sides. Temporary pointer gestures keep the same drawing rectangle.
The handheld Studio column reads figure timing from the current playhead.
The timeline reveals a requested destination even after a manual pan.
The editor and local MCP session use the same frame change path. MCP
frame indices remain zero based. The dialog displays one based numbers.

### Drawing with the phone timeline

The handheld Studio timeline and the desktop dock use the same toolbar,
track renderer, curve editor and actions. Studio partitions the viewport
before mapping input. A sheet gets sole ownership of track widget IDs on
the opening frame as well as later frames. Modal overlays disable the dock.
The small World layout shares the same camera handles and gesture path as
a large viewport. The picker, active camera mode and overflow trigger have
separate hit areas. The pose key and frame jump both use the displayed time.

### Quiet confirmations

`display.show_notifications` defaults to false on new and existing profiles. The shared shell records its last status before deciding whether to queue a passive card. Turning it off prunes queued confirmations, including file shortcuts. Turning it on only affects future messages. The shell test `routine_notifications_start_off_and_the_switch_works_without_a_restart` covers saves, material notices and errors together.

### Editable Shading Assist

The versioned lighting recipe links a clipped shadow layer to its source: Multiply for one shadow color, Normal for each color's own. A pixel stamp protects local edits and a bounded coverage mask preserves the selection. The compositor mixes against the isolated source, then applies its original alpha once. The editing transaction also preserves the exposure when shading an animation cel. The CLIP reader reconnects a recipe only after validating its owner, mapped layer, stamps and decoded coverage. The PSD and PSB conversion reports flag the lost recipe. See [the local MCP guide](docs/local-mcp.md) for commands and state fields.

### Shading ramps

`sue_picture::ramp` works out the colors a painter shades one color with
(the idea is kurohe's). A `ShadingRamp` is a base color, a `Look` of three
values (light from cool to warm, the most a shadow's hue turns, depth) and
0 or 2 to 8 steps. The colors are found in OKLCh. A shadow's hue turns the
short way toward a blue violet in warm light or a red orange in cool light.
Chroma is fullest in the half tone. The highlight takes a little of the
light's own color, which is also the only hue a gray gets. A color no
screen can show loses chroma until one can, so its hue and lightness stay.
The base color is on the ramp exactly, at 0.6 of the way up. The text form
`rrggbb/light/turn/depth/steps` reads back exactly.

Two colors on either side of the hue opposite to where shadows turn
would turn away from each other, so there the turn fades out and
neighboring colors keep neighboring shadows.

Everything uses this one ramp. The palette (`panels/ramp.rs`) draws it.
It is not in the default layout, where a seventh color tab would hide
others; the Window menu adds it to the color tabs. Shading Assist keeps
a look at the end of its recipe and works out a small table of shadows
for each distinct color of the drawing (`shading/own.rs`), not one for
each pixel. Such a shadow layer is a clipped Normal layer rather than
Multiply, and goes through the same isolated compositing, so soft edges
stay clean.

Color Grays (`doc::color_grays`) adds a gradient map correction clipped
to the layer, with the selection as its mask. A correction clipped to a
drawing goes through that isolated compositing too, so it changes only
that drawing. The correction keeps the ramp in the property
`ramp.recipe`, so pressing the button again for the same place changes
that layer. A gradient the artist edited is left alone. For agents,
`sue_canvas` shades with a ramp and reads a ramp's colors.

### Material packs and controller feedback

The material pack reader limits file size, decoded area, item count and
metadata before installation. It uses the existing PNG decoder and
material registries. Pack entries have no absolute paths. Conflicting
names get fresh filenames. Metadata changes go through the library
history with guarded writes. Removal checks the reviewed files again
and stages them during the metadata commit. The hub reloads a stale
library instead of overwriting changes from a different window.
Automation can open or drop a pack and inspect pending_review.

Companion waits for the editor to report the result of a command. Its
bounded readout contains tool settings and playback state. It excludes
file names, layer names and pixels. It is available only after approval.
The network transport is local HTTP. The browser version uses a second
window in the same browser profile. The controller never retries a press
automatically when the response is missing.

### Brush flow and pen direction

The sub tool keeps engine bindings that the legacy text form cannot
describe. The stroke planner shares the same discharge calculation
between tip pictures, dry strips and wet strips. Stroke texture uses
a sparse, bounded field for driven strength and a replaceable tail.
Unbound papers need no field. If it fills, new tiles fall back to the
paper's fixed strength. Very long wet strips can finish their preview
when the pen lifts.

The optional pen controls on sue_ink are generated from the brush
registry. A per-stroke override replaces that parameter's bindings
for the replay only. The schema excludes controls that could expand
the declared diameter or increase scatter. Time sampling has a lower
speed bound. Tilt travels in two axes and barrel rotation follows the
shorter arc across zero degrees.

### Drawing with a nib, paper or both

The preset catalog supplies named tip metadata. The picture engine constructs each coverage mask once on demand and registers it through the same tip store as other materials. The mask travels with the tool. Dry media add a stationary paper coordinate and seed-dependent deposits at a scale derived from the diameter. Maximum coverage keeps a pass from turning opaque simply because the tip moved slowly.

The stamp planner joins nearby samples for simple flat pens at continuous spacing. It preserves separate stamps for textured tips, spray, scatter and intentional wide spacing. Historical recording tests keep the exact prior preset geometry and their original checksums. The drawing contact proof renders a tap, a pass without paper and a pressure arc from each built-in preset through the live brush conversion.

### Drawing and checking artwork with a local agent

The tool registry lists `sue_path`, `sue_layer` and `sue_inspect`.
Command discovery, brush metadata, the focused layer and visible
controls are read from the running app. Curve batches validate before
painting. Fill contours use even-odd coverage and outline samples
follow the arc length of each path. A successful batch makes one
raster edit. Pinholes count only an isolated transparent pixel whose
four neighbors are opaque inside the crop.

Layer reads use source coordinates. Canvas inspection uses the current
playhead unless a frame is supplied. Preview keeps its existing default
of frame zero. Pass the same frame to compare. A reduced preview with
`paper=false` samples the requested frame view into straight RGBA.
Window inspection uses the offscreen image only when available.
The command, input and file boundaries of the private session still
apply. Tests cover locked ancestors, stale revisions, ambiguous names,
atomicity and transparent PNGs.

### Protecting drawings and checking imports

Picture edits check the selected layers, enclosed layers and the
Merge Down target before constructing a destructive transaction. This
also protects actions played from the palette. Locks on a drawing,
a parent or an associated timing row are checked at edit time.

The session keeps import notes for up to 24 recent groups, grouped by
destination picture, and separately records issues with brush imports.
The project replacement path clears the old picture references. The
existing report and copy action include these details even when routine
notifications are hidden.

### Reusing drawings and checking a camera move

The playback buffer renders in slices before the audio and transport
clock start. Shared prepared frames stay within an 80 MiB desktop or
20 MiB mobile and web budget. The remainder composites on demand. A playback
session belongs to one document, view, range and sampling step.

The render-ahead compositor uses time slices even below the editing
tile threshold. The last slice releases it. The next repaint starts
the playhead and audio at the same time. A pause can retain one
completed preview on the current tab. Render state, arena revision,
tab identity, range, palette, device budget and playhead must still
match to resume. The compositor also checks the frame view, source
revisions and linked artwork when presenting a prepared frame.

Each strip is stored verbatim, as pixel runs or as a reversible RGB
stream. A difference strip points to one independent source. There
are no chains to replay after a seek. A shared hold costs one index
entry. The budget covers the frame index and charged frame storage.
The live document, rendering workspace and display need their own
memory. Nothing from the cache is serialized.

The ignored native test `prepared_playback_from_project` reads the
60 fps project named by `SUE_PLAYBACK_FILE`. It compares CPU playback
and restored frames to the compositor, then measures wall-clock
delivery after pausing and resuming. It excludes GPU upload and
display refresh.

Export resampling uses integer ratios and samples the source exposure
at each output timestamp. Round duration once. For zip sequences,
write every numbered image and reuse the encoded pixels of adjacent
unchanged views. Frame and camera toggles are independent. The local
file tool reports source and output frame rates and the cropped size.

Cycle copies preserve the exposure references. Sparse key selections
are checked as a group. A newly created 3D drawing samples the current
camera and rig before removing the source animation channels.

### Auto Paint Frames

`sue-picture::anim::color_pins` holds explicit marks against ink
identities on the animation folder. A bounded review resolves unique
drawings incrementally. It reads connected transparent spans, follows
shape and movement, checks conflicting claims and expands paint under
antialiased lines. Repeated regions can use corroborating pairs of
details or distinct moving landmarks. Later explicit observations can
disambiguate an earlier prediction. A repeated exposure contributes
timing without duplicating paint. Tracking uses a separate budget for
32-bit targets.

The paint edit wraps bare ink where needed, preserves source identities
and creates cropped fill masks. Repainting and clearing check the saved
ownership and content before touching an existing result. A clear also
checks for locks, references and manual changes. Saving instructions
alone bypasses tracking. Preview textures cover the visible crop with a
small border for panning.

The Paint dialog, `sue_cel`, `sue_color_pins` and `sue_camera2d` use
native animation transactions. English command aliases help searches
from other painting programs without registering duplicate actions.
See [Local MCP](docs/local-mcp.md) for revision checks and examples.

### Checking an animated drawing in the full stack

The Layer palette resolves top, middle and bottom targets to DropPlace. The animation module calculates sibling positions in the bottom-first picture stack, keeps subtrees contiguous and combines order and membership into one edit. A move cannot put a track inside a drawing. Relative Auto Action drags within a folder count sibling rows. Explicit reparenting and multi-row moves need a separate check when recording. The local tools check drawing locks and every take before reparenting a track.

Auto Paint Frames can render a proposed fill in a transient composite using the frame view, including held drawing IDs. The still cache holds one frame and playback limits the longest edge to 512 pixels. The compositor bounds intermediate masks, checks generated layers for edits, and rejects unsupported stacks. Changing only a paint color can reuse region spans. The tracker checks a nested pair against a separate landmark. For separately moving shapes it compares local transforms from bounded neighbor pairs, requires independent supporting contours and rejects competing predictions. Anchor marks retain priority.

The MCP proof action returns sampled colors and an optional image. Its frame refers to the requested exposure, even when the same drawing first appeared earlier. Pagination limits individual report sizes. Modal control discovery uses the current egui widget layers and accessibility hierarchy to filter blocked controls.

### Make, time and check a shot

The animation folder owns the keys. A generated drawing has its own
vector lines and raster cache. The matcher reads through an ordinary
Auto Paint Frames wrapper to the original ink. It rejects ambiguous
stacks and leaves linked masks on their original drawings. Generation
uses a bounded request, a stroke pairing and the source revision. The
first application checks the revision again before committing the
group. The local MCP entry points are `sue_vector` and `sue_between`.
An MCP `sue_file` drop may also take a group of workspace pictures.

Cel ranges use the same frame rounding as playback. Holds span the
difference between successive boundaries, including at rates where
one frame is a fractional number of flicks. Timing changes and newly
imported sequences can extend a full-length parent. A trimmed or locked
parent is protected. Drawing substitutions preserve the hold following
the clip. Shift and Trace changes registration of references without
rewriting the cel. Auto Paint Frames uses local motion to distinguish
moving neighbors and requires more support for a distant match after
a disappearance.

The saved playback setting `real_time` defaults to true. When false,
the player advances by at most one frame per presented UI pass.
It keeps fractional time but drops debt after a stall. It mutes
only the preview transport. Switching back rejoins the sound at the
displayed frame. The menu command for clearing the markers keeps
its original ID.

`Playback.preview_divisor` is 1, 2 or 4. Other values read back as 1.
Only the temporary prepared display changes resolution. The source
composite still runs at full size. Reduced frames hold averaged
strips and restore to the display without supplying authoritative tile
hashes. A live edit, color pick or full sync must consult the original
picture. Neither timelapse nor output should consume a preview buffer.

### Actor timing and movement samples

Track properties `anim.track.cadence.drawings` and
`anim.track.cadence.motion` are independent integer lists. Version 1
stores sorted nonoverlapping records (start, exclusive end, local fps,
anchor) in zero-based project frames. Preserve the anchor across trims
and move it with a surviving suffix during ripple edits. A partial first
hold never reaches across the cut. Sample against the rational project
rate using integer arithmetic, including 24 on 60 and 12 on 60000/1001.

The drawing grid is an authoring aid. Only an explicit respace request
moves assignments. Validation includes incoming holds, blanks, planned
names, locks and the available range before a single sequence edit.
Motion is sampled when building the frame view for the relevant take.
An animation folder supplies the movement time of its drawings. Camera,
opacity and effects use the master time. A live transform edit uses the
displayed tick, while the graph and explicit motion batches retain raw
project times. A graph belongs to the layer and can be shared by takes.
Verify both the displayed sample and the untouched keys after undo,
save and reopen. The [local MCP guide](docs/local-mcp.md) includes a shot.

### Character animation and timed color

The pose solver samples sibling layers in parent space. Standalone layers and folders retain their own drawings. The form previews an isolated draft and the regular compositor evaluates it for playback and export. Time is shared between color keys and held cels. Both the frame cache and the Auto Paint Frames preview account for sampled colors. Palette history validates the set of links at transaction time, including hidden layers in closed pictures and other timelines. Timeline effects are ordered curves with bounded radii and padded render regions. Newly added layer paint and effect parameters must participate in frame equality and display when scrubbing, rendering and exporting.

The three local tools share native drafts and transaction boundaries. See docs/local-mcp.md for numerical and preview workflows. A client must handle rejected or stale edits without using a new revision to force its first attempt. The compact layout tests run with the embedded dialog's clip bounds. The layer drag regression recognizes an indented line by its end cap and checks that a nested drop lands between the named rows.

PNG export uses fast compression and the horizontal predictor. Regression tests cover malformed dimensions, gray data and RGBA values under fully transparent pixels. Tests compare decoded pixels because valid encoders may produce different bytes.

### Select overlapping artwork and protect exposed drawings

Use the normal composite hit test for both canvas input and agent point queries. Exclude onion skins. A click can keep all painted layers, take just the first or find the next after the active layer. Empty areas follow the ordinary selection rules. Palette expansion is independent of paint visibility, clipping, masks and exposure.

When a layer changes identity, update the physical layer tree and its dependent timing in the same transaction. Check rows on every stored timeline before editing. A single replacement keeps the appropriate row and its source exposures. A merge into a surviving base removes tracks of the retired layers. Do not silently detach a direct cel from its track, rewrite blank frames or delete off-frame sources in Merge Visible.

For MCP, sue_layer at is a non-mutating lookup in front-to-back order. Use samples_only with sue_inspect for sparse colors. The CPU compositor gathers the view once, prepares the border effects near each group of points and returns straight RGBA8 bytes in the requested order. Projection and timeline effects may still need a full render surface.

### 2D avatar authoring and playback

The picture property `paint.avatar.rig` is a versioned list of layer IDs, roles, normalized anchors and keyform offsets, control samples and named expressions. Keep Rig sets that single property in a reversible transaction. Mesh data and player textures are derived from the raster and its masks. Untouched excluded layers take no additional storage. The editor and local MCP share the validation, bounds, movement, CPU rendering and export code in `sue-picture::avatar`.

The illustrated VRM writer builds one ordered transparent primitive from a single packed atlas. The 21-joint VRM 0.x skeleton drives a curved bust. Eye masks become moving surface strips, and facial blend shapes keep the player's left and right conventions. Verify with the 3D importer and a separate runtime. Check diagonal gaze during a partial blink, smile over lip sync and the position of the neck when the head turns.

A speech role uses the union of its painted crops when generating mouth
motion. The pressed lip line and the origin for VRM vowels are shared
within one state. Individual pivots remain available for manual keyforms.
Automatic iris masks score overlapping alpha in picture coordinates. The
VRM eyelid follows the bound eye through the last clipped iris highlight.

Inochi export keeps the UVs and mesh scale when it filters individual crops to a texture limit. The Session controls and animation keys share one iterator. Idle and full performances force every lane so stale input cannot hold a smile after a disconnect. Optional live clips use additive brow, smile and blink lanes, leaving the mouth and head to tracking. Export options do not change the stored rig.

The Inochi writer uses the 0.8 INP layout. Scalar axes have normalized stops and UUID-linked offsets. Its PNGs are premultiplied for the reference runtime. The browser player uses straight-alpha source art and a self-contained renderer with optional voice and local tracking. Test all three renderers against the same poses, including a combined blink and mouth change. Check the tracking and event extensions separately from the SDK. A model can render even when a player discards its controls.

Use `sue_avatar` with picture and revision guards. Inspect returns layer IDs and mesh positions for clients without vision. See [MCP](docs/local-mcp.md#rig-a-2d-avatar) and the [player guide](docs/avatars.md). Keep the external SDKs, development probes and built avatars outside the source tree.

The rig stores an optional performance in picture animation curves. Exporters share the sampled pose. The Inochi clock uses sparse ticks to reduce the effect of SDK loop rounding. A veadotube mini animation includes four synchronized image streams. The Cubism archive maps motion and expressions onto conventional parameter IDs for an existing model.

The optional local source owns one encoded player snapshot and a short-lived loopback address. The avatar review or the avatar-live CLI process holds its handle. Dropping the handle stops the worker. The VMC option adds a loopback UDP receiver. It maps OSC bones and completed expression batches to a small server-sent event, with absent values distinct from zero. No listener is needed to save a file. Keep avatar export, local hosting and control of a loaded VTube Studio item separate opt-ins.

### Separate bristle contacts and imported brush materials

The brush planner interpolates arc, tilt and pressure into the primary
non-spray dab. The optional `paint.bristles` share enables a seeded fan on
a mask tip. Stamp samples the same filtered profile in single-threaded
and worker coverage, wet paint and color paths. Existing recorded presets
without the parameter keep their original contact. Brush tip settings and
the local ink tool both feed this path.

The SUT reader resolves requested material paths before decoding. It
uses one budget across sub tools for retained source archives and encoded
copies. See [brush files](docs/brush-files.md) for the limits and for
external reset settings.

### Extra strokes in Generate Inbetweens

For keys with one-sided ink, `sue_picture::anim::between` reserves unique
matches with the same path and brush in either direction. A single exact
translation of the entire smaller drawing wins over incidental overlap
between repeated motifs. Ties favor stationary ink. The rectangular
assignment weighs stroke shape and line weight along with position. With
unequal counts, a poor match can leave both details free for review. Manual
matches can override the initial choices. Equal stroke counts can include
a dot giving way to a line while preserving the recorded and legacy stroke
counts. Fully pairable keys keep their original matching rules.

Follow mode probes both tips and the midpoint against native segments.
A temporary tree of path bounds prunes distant sections. The plan keeps
ranked stroke indices and arc fractions for rematching, reversal, seam
alignment and bends. Paint, MCP and generation ease the frame ratio in
double precision before rounding once for the ink and stacking switch.
The generated cel takes the active key's order and preserves the originals.

### Manual stroke separation

`Plan::unpair` removes a match by its native first-key index.
`Plan::rematch` can join two free ends in first-key order. At least one
real pair must remain. A private count distinguishes deliberate edits from
a truncated public pair list. `replace_pairs` checks a whole list before
restoring it, including distinct endpoints, compatible strokes and guides.

The two drawings share a revision-checked lookup across plan clones. A
side with complete matches skips the native contact search until a manual
split needs it. Each side caches its ranking once. Rejoining, undoing and
resetting use the same lookup. Review history stores the changed guides or
matches with the previous selection. Timing and follow settings survive.

### Keep Clear across changing outlines

On a closed exclusion, the tracker stores four local distances to walls
and a surrounding region descriptor. When a larger landmark still matches,
the next pass checks the outline near the predicted detail. Enough
surviving walls can reserve a merged area before resolving color claims.
The last trusted closed observation remains available for recovery. A
missing detail by itself cannot veto a whole iris.

An unresolved hit can carry the affected exclusion's ID. The review
selects it first and exposes the same ID in MCP. No additional project
fields or stored frame buffers are required. This local test can miss a
rapid jump, a missing surrounding contour or a large change of shape.

### Exact timing in the editor and exchange

The shared rate picker passes a reduced `sue_core::Rate` from New, the
timeline forms, movie import and export. Broadcast decimals are labels for
the standard ratios. Custom input validates both positive components and
checks the upper bound in integer arithmetic. The playback range has the
same 100,000-frame limit as the editor. Key and clip boundaries use
integer time conversion, including subframe edges.

Motion JPEG AVI carries the rational rate in the video stream header.
Windows can round the MP4 stream clock even when the sink receives
precise timestamps. Before moving the MP4 index, Sue checks the encoded
picture count and retimes the constant-rate sample tables and any
composition offsets. Unsupported layouts fail before publication. The
AAC track can end with a padded packet. Source sampling and the
selected audio range follow the two actual rates.
The local movie writer uses the regular Paint export path, stages output
and checks the workspace again when publishing it. MCP limits a request
to 4,096 source and output frames. Animated pictures with uneven delays
still use an average duration for a new fixed-rate timeline.

### New project form and frame rate keys

The New dialog measures localized tabs in its available space. Compact
forms split compound rows, keeping the same project choices, validation,
preset data and scroll host. The optional `Dropdown::enter_accepts_form`
allows a closed rate selector to yield Enter to the containing form.
Other dropdowns retain their ordinary keyboard controls.

### World Space render windows

The full-quality projection splits work when model buffers exceed the
2.5 million pixel working grid or 12 million retained color and depth
pairs. Source windows include sampling overlap for outlines, occlusion
and filtering. If the model has no floor shadow and stays in front of
the near plane, the renderer trims its working area to the projected
geometry with room for ink and interpolation. Ray positions, ties and
sample coordinates stay in the full frame. The limits apply to the
intermediate grids. Final images, materials, lighting and other caches
require additional memory.

Normal rays can stop at opaque samples. A blend mode that depends on
its backdrop still sees farther hits. The painter applies masks and
projected opacity first, then resolves modes back to front with
`BlendMode::composite`. Folder masks and mode previews participate in
the camera cache key. A change in the Layer palette invalidates the
affected view even during a hold.

The CPU clips partially visible faces before bounding them and uses
weights on the original triangle for depth, material and brush hits.
The GPU preview includes clipped endpoints when bounding its target.
The distance transform for outlines uses midpoint intersections to
keep a one-pixel distinction at large coordinates.

### Exposure sheet cues and selected XDTS import

The active sequence holds sparse dialogue and camera fields in
`anim.xdts.cues`. Cue columns use their numeric slots, including blank
and repeated headings. A drawing assignment does not reindex them.
The sheet caches visible rows by arena revision. Paint and the local
MCP submit a validated heading or instruction edit through the same
document history. Inserting or deleting frames across tracks repairs
the surviving continuation. Column moves retain sparse records and
track metadata. Duration checks prevent silent cue loss.

One selected XDTS table can update the current timeline. Unsupported
field or instruction IDs and extra root, table or drawing metadata
stop the import before mutation. Cue metadata survives as JSON values.
Export writes one table and reports omitted drawing marks. The CSV
writer counts omitted cue columns before it opens the destination.
Use `sue_sheet` for local inspection and edits and `sue_file` for
previewing or exchanging a sheet. Imports can guard the source stamp
along with the session revision.

### Live sources for a camera

The camera relation lives on one existing layer or folder. A visible
child resolves to its owner for placement and facing. Rendering uses
the ordinary compositing stack for live art, including child masks
and effects. The edit view isolates the source at picture coordinates.
It removes that same stack from the guide. Cache invalidation follows
the edited child as well as the camera.

An existing exposure folder retains its sequence rows and drawing
identities. Each timeline needs a unique matching row with supported
raster children. A drawing at the playhead may be absent. Placement
edits target the root. Ink edits target a held drawing. Detaching a
member preserves its dormant placement curves.

The Paint lettering facade shares native rendering, history and lock
checks with the editor. The MCP bounds are in source space. A guarded
edit keeps the layer identity, including attachment to its camera.

### Storyboard cuts and sound windows

The existing six panel fields remain readable. A transition or an
independent sound cut extends the saved board. The overlap belongs to
the incoming cut. Panel moves keep transitions at the edit positions
and sound offsets with their source panels. A transition sampler drives
preview and delivery. The full-size path draws the second image in
strips. The camera and effect caches have separate working budgets.

The score uses source and board sample boundaries. A still image can
carry a running recording. Reversed panels reverse the sound too.
The mixer sums simultaneous sources and clamps at the output. AVI
exports keep the exact rate and PCM timing. The Windows MP4 sink
uses the actual count of submitted samples for the audio edit and
last packet duration. Decoders that ignore presentation timing may
still return a complete last AAC block.

A cue column keeps its own index of explicit starts, independent of
the drawing selection. Previous can resolve a continuation. Next skips
to the following start. The editor protects dirty text and displays
the source row separately from per-frame camera values.

### Movie layers

An MP4 or MOV on the timeline is an image material layer whose image
entity also carries the file (`Encoded`) and its facts
(`movie.rate_numerator`, `movie.rate_denominator`, `movie.frames`). The
image is the movie's first picture. Placement, masks, copies, saving and
Rasterize are those of a material layer. The layer's clip says where the
movie starts: `anim::movie` turns the clip's source time into a movie
frame at the movie's own rate, and `FrameView::movies` names that frame
for the compositor.

`sue_picture::movie` decodes. Sue VE uses the same cache and workers.

- The canvas calls `movie::resolve` before it sets its view. It never
  waits: a worker per movie decodes the frame and a few after it into
  one cache of 128 MB, and until it is there the view carries the
  nearest picture. Two views are equal when they show the same picture,
  so a late one repaints the canvas and never marks the file changed.
- A view left unresolved (an export, a flattened copy, Rasterize) makes
  the compositor wait for the exact frame from a decoder of its own.
  Frames rendered ahead of playback resolve first and wait a pass.
- System decoders want a path. The bytes are written to
  `<cache>/movies` on the decoder's thread when first needed and removed
  with their last user.
- A movie side under 144 pixels is decoded by the processor. A card's
  decoder does not refuse a picture below its least size, it loses some.
- `movie::read` also decodes the sound, cut to the pictures' length. It
  becomes an ordinary audio entity and track (`Sound::Kept`), so it can
  be trimmed, muted or deleted apart from the layer. Sound is kept as
  floats, 23 MB a minute, so a movie over ten minutes leaves it out
  (`Sound::Left`) and Sue says so.
- `movie::take_trouble` tells once a layer why it stays empty: no
  decoder on this system, or a file that will not decode.

### Movie range review

The movie dialog keeps one snapshot of the enabled audio clips.
It checks the same half-open sample range as the writer. The source
frame interval, retimed frame count and padded dimensions come from
the functions used for export. The clock rounds the complete output
duration to the nearest millisecond for display only. Encoder
discovery runs when the dialog opens.

A device with an H.264 encoder and no AAC encoder can still render
silent video. If a cut includes enabled audio, start on AVI and
require an explicit sound change to use MP4 without that recording.
Use the playback and exact frame ranges to verify both boundaries.

The interface falls back to the original M PLUS 1p Regular font after
the existing faces in every weight and the monospace family. M PLUS
is a fallback for the interface. It does not replace a missing typeface
in a drawing. The font comes from google/fonts, ofl/mplus1p. Its
SHA-256 is 2f294ad496432b1608f070d310e3aa2adcf1de4af429f4901df97ec4bd361ed1.
The offline license viewer includes the text for M PLUS and Inter.

### Interface and device coordinates

The default display.ui_scale remains 100. The scale in sue-wm multiplies
the saved percent by 90 / 10000 before applying native display density.
A fixed profile keeps its percentage. The 110% step is 0.99 system
points per interface point. Ctrl+Alt+0 still belongs to Paint.

A host gives egui the available rectangle in layout points. Window
previews, control lists and all MCP pointer positions use preview
pixels. Cross that boundary once with the active pixels per point.
A detached window inherits native density and applies the same UI
factor. System bars and the software keyboard arrive in device logical
pixels, so remove their overlap in the matching units. Defer changes
until the last touch and the primary pointer both release.

Use the boot configuration to set zoom before the host reads the
first input. For detached native viewports, reapply requested sizes
and limits on density changes even if the dimensions in points
have not changed. Honor manual sizing. Measure space for wrapped
answers at the actual client width and let the dialog body scroll
within the remaining bounds.

### Raster registration

Paint and `sue_raster_between` use the same checked exposure, paired
polygon masks, motion guides, timing and one document transaction.
Each endpoint maps into the proposed drawing separately. The rear
region owns remaining pixels. The frontmost covering region wins where
outlines overlap. One silhouette controls coverage to avoid double ink.
The mesh must stay oriented throughout each generated drawing. Keep
both key layers, shared masks and unchanged child rasters editable.

Preview caches the per-key masks and mesh, keyed to source revision
and the active guide plan. It borrows the source pixels to render each
requested frame. The common affine motion goes through a direct sampler
when possible. Local deformation keeps disconnected components separate.
For four or more guides on one surface, a bounded grid interpolates the
residual and each vertex carries an endpoint and midpoint trajectory.
Check contractions and folds in the same way on both paths.

Use a native-size preview for fine lines. Small previews reduce coverage
and can hide defects. An optional turn_about fits the
half-angle about a moving pivot and returns explicit offsets.
A successful preview of a frame does not establish
that every other projection will fit or stay inside the work limits.

### Pen pressure at contact

Each new line brush opts into `input.confirm_landing` at creation.
The lower of two actual contact readings confirms a firm landing
without promoting a single spike. Replaying a preset without the
field must retain the original pressure response. Keep the existing
stroke checksums. Compare a fast burst with a paced sequence that
uses the same positions and device timestamps after release.

### Matching grain and mixing across input paths

Factory Pencil stores a stationary paper sampling flag. Old strokes
keep their original spatial frequency. A new stroke varies the lead
deposit separately from the underlying paper. Wet wash carries RGB or
an approximate pigment mixture on the active layer. Cold press paper
modulates the mark before the separate final edge pass.

The local ink tool lists supported medium controls for each preset.
Individual strokes inherit their parent batch values. Inspect the whole
batch before applying it. A disabled edge cannot have explicit pooling
in that same stroke. The medium paper setting gives an exact strength
and cannot be combined with a driven texture strength.

Preserve the public SUT image references, including unknown entries,
while editing unrelated settings. A changed tip or texture must replace
its own selection. Retained catalog identity is charged to the material
budget. See [Brush files](docs/brush-files.md) for the opaque cases.

### Touch launcher and Simple Mode controls

The touch launcher uses shell form factor and the safe page for
placement. It shares command dispatch, presets and the projects library
with desktop. Each tab keeps its own scroll position. Templates carry
an optional icon, supplied by the owning applet. The location of the
navigation row is also excluded from the notice area. See the hub
and paint_touch::launcher runtime tests. The Simple Mode strip uses
the same tools and sheets as before and adapts to available width.

### Mobile text entry and system navigation

The Web platform uses a temporary editable element for a finger tap on
a text control and relays composition, editing and paste to egui. The
document stays in Sue. Serve the JS snippets directory generated by
wasm-bindgen alongside sue.js. The main canvas stays at the origin.
Inset measurements include the visual viewport and share the native
mobile scale calculation.

Android system Back arrives through winit as BrowserBack. The platform
takes the event only on Android. The shell lets the top control, page
or launcher handle the request before the normal quit flow. The trial
manifest requests legacy key delivery on SDK 35. Gesture animations
are not part of that route.

### Touch controls and layer navigation

Simple Mode on phones and tablets uses a larger touch header.
Resize by tapping the heading or dragging the handle. The command and
palette captions use the same responses as their icons. Preserve full
control names and checked state for keyboard and accessibility clients
when a translation needs an icon alone. The active START page marker
stays inside the keyboard focus outline.

### Brush import receipts

The Paint library increments its receipt serial on an immediate import.
Compare the receipt name and serial before accepting a brush drop with
no project revision. Count previews, missing materials and temporary
resources independently. Material packs keep the existing review path.
See docs/local-mcp.md for the result fields.

### Brush history and saved drawings

Track ordinary direct raster strokes with a per-picture revision pair
attached to the reversible pixel transaction. Its visit moves on undo,
redo and branch checkout. A return to a saved revision only clears the
display mark when the compositor has caught up and no gesture or preview
is active. Intervening writes, linked artwork, timelines, books and
other untracked edits keep the conservative display check. No raster
snapshot is stored. The touch launcher and Web navigation checks cover
both the visible stroke and its unsaved state. New Window follows the
original view's saved generation even when tabs move. Keep the hidden
original in step without drawing it. A save completed after another
edit can never adopt the old display as clean by reordering views.

### Catalog studies

Studio applets supply stable keys and localized names through
`SueApplet::start_samples`. A single example still works through
`start_sample`. Discover these through MCP with the template catalog.
Examples use the regular template action to create editable layers.

The eight plates of Last train home are drawn from the same source
at preview and canvas size. The named layers are fresh RGBA rasters.
The initial undo marker identifies the unopened version of the study.
A plain stroke and undo can return it to clean state.

### Touch tool and launcher state

The touch layouts share one return slot for Eraser. Match a promoted
preset by slot, tool, name and source identity. Recheck the slot on
return in case the artist changed the palette. The compact Studio
sliders use the same lock test as the Simple controls.

The Projects list was built before the current text input. Recompute
it when the same event batch changes the filter and submits it. Keep
the same reference time as the visible list and skip missing entries.

### Layout and accessibility in Sue START

Use the space below the header and current project row to size touch
presets. The hit rectangle includes the icon and both measured labels.
Keep compact rows in a short viewport. Page selection and keyboard
focus have independent cues. Home has no example shelf.

The MCP control list forwards selection, toggles and disclosure states
from visible AccessKit nodes. Focus follows the same tree after clipping
and modal filtering. Absent states remain absent. Never expose an input
value as a side effect of reporting a state.

### Directional illumination in World Space

One camera owns the common light and ten animatable channels. Resolve
the camera and sampled view at the cut's exact project time. Shared
mode overrides model lighting before fog and ink. Plane shadows modify
RGB before the normal blend. Coverage and picking remain independent.
The mode and per-member cast and receive switches are static.

Each cell stores the nearest three distinct casters. Only a fourth
overlap allocates storage for the next two and the strongest deeper
one in short runs of cells. Up to six members can contribute separately.
An exhausted spill allocation keeps the nearest three. Mesh triangles
never count a second face from the same member. Coverage uses eight
substeps per byte of alpha.

Filtering follows the receiving plane's angle. Smooth surfaces use
nearby depths and fall back to the center near edges and depth breaks.
Final maps fit 768 pixels on each side. Reduced previews fit 256. At
reductions above 1.25 source pixels per light cell, average up to 17
samples over the footprint of painted marks. Very thin strokes, large
scenes, steep angles and deeper stacks can still lose shadow detail.
One camera supplies one directional light.

For exact model output, estimate and refine object windows until they
fit the working and retained budgets. Keep contours and filters in the
padded area. Membership, projected bounds and the selected window
affect rasterization. Offscreen casters still belong to the light pass.

### 16 bits a channel

`RasterTile2D` keeps its 8-bit bytes as they are. A raster of a 16-bit
picture is marked deep and may hold a second shared buffer, the fine
part: one `i8` a sample, `value = byte * 257 + fine`. So the bytes are
always the rounded 8-bit look and everything that shows or reads bytes
needs no change. No buffer means every fine part is zero. The `.sue`
codec stores the fine part as tiles of its own (one byte for a tile of
zeros), a `RasterPatch` carries it before and after, and `==`,
revisions, crops and clones take it along.

The picture's property `image.color_depth` (8 or 16, absent is 8)
decides. `sue_picture::depth` has the helpers: `is_deep`, `convert` (one
undo step either way), `fitting` for a raster that comes into a picture,
`patch` for an edit between two rasters, `Samples` and `at_depth!` to
run one generic function on `u8` or `u16`, and `float_rows` for a
picture or a layer as `f32` rows. `sue_core::Depth` is the trait of a
sample type; brushes, filters, gradients, fills, transforms and the
exact compositor are generic over it, so 8 bits run the same code as
before with the same results.

A tool that only knows bytes needs nothing: when its edit is applied or
recorded, `RasterEdit` sets the fine part to zero wherever a byte
changed (`settle`), in that one place, and undo restores the old fine
parts exactly.

For agents: `sue_canvas` with `action: new` takes `color_depth` (8 or
16) and reports it. `sue_preview` shows 8 bits, and writes 16 when it is
given a file `name` and the picture has them.

A cropped or scaled frame of an export (`anim::setup::cropped`, `scaled`
in the timeline's export) keeps the fine part, ProRes is encoded from
`samples16`, and OpenEXR is read into and written from 16-bit samples.

### Movie formats and the render queue

`docs/movie-export.md` has all of it.

- `sue_io::ProRes`, `ProResMov`: the encoder and the MOV writer, pure safe
  Rust, 8-bit, 16-bit and float rows. `FrameEncoder` and
  `MovieFile::write_packet` split a movie into frames that stand alone, so
  they can be kept and joined later.
- `sue_io::Mp4Packets`: an MP4 around packets another encoder made.
- `sue_platform::movie`: `formats()`, `open()`, and `Mp4` with `run()` for
  code that must also work in a browser, where the encoders answer between
  frames of the page.
- `sue-paint` `panels/timeline/export/job.rs`: `Export` is an export with
  everything but the picture, and has a text form. `studio/queue.rs` is
  the queue.
- `JobHandle::elsewhere` and `Transfers::watch`: a job a future does.

### Audio mixer and edit lists

`docs/animation-data.md` has all of it.

- `sue_picture::anim::audio::Mixer` is the one place where sound is mixed.
  `mix.rs` has the strips and their edits, `limit.rs` the safety limiter.
  Level and pan are channels on an entity of their own, so the timeline's
  keys, the graph editor and `motion::key` work on them as on a layer.
- `anim/audio/effects.rs` has the effects of a strip (`Strip::effects`,
  `Strip::set_effect`) and what they do to the sound, `rack.rs` runs them
  so that `Mixer` stays a pure function of the place on the timeline: the
  timeline is cut into parts, and each begins from silence long enough
  before it. `Mixer::keep` takes over what the last mixer worked out for
  the strips that did not change, so a dragged value is cheap.
- `sue_wm::transport`: a clip that is playing can get a new source without
  a gap (a fader that is dragged is heard at once).
- `sue_io::cut`: the plain model of an edit list with `read_otio`,
  `write_otio`, `read_edl`, `write_edl`. No Sue types in it.
- `sue_picture::anim::storyboard::exchange`: a board to a cut and back
  (`Board::to_cut`, `Board::revise`).
- `sue-paint` `panels/timeline/storyboard/cut.rs`: the two dialogs and the
  files. It writes the shots with the movie export's own `run_export`.
- Storyboard panels have an `id` now. The saved map is version 3; boards
  saved by earlier versions do not open.

### OpenEXR

- `sue_io::openexr` is the codec: `read`, `write`, `size`, `File`, `Part`,
  `Channel`, `Samples`. Any packing but HTJ2K, scan lines or tiles, half,
  float and whole numbers, several parts, data windows of their own. Deep
  data and channels of a smaller size are refused with a sentence. Sides,
  parts, channels and bytes are held against limits before memory is
  taken. Built on the `exr` crate (BSD-3). Written files are one part,
  ZIP, half (ids, depth and motion are float).
- `openexr::pixels` is the one place where Sue's pixels become linear
  premultiplied floats, `openexr::picture::tile` the one where a file's
  become Sue's.
- `File::picture(name, exposure)` makes layers of a file, `File::flat` one
  picture. `OpenExrFormat` is in the format registry.
- `sue_picture::exr::encode(arena, picture, &Export)` makes the file of one
  picture at one frame: finished, layers, world passes, a part of the
  canvas, a scale. Every frame of a timeline has the same channels. All
  pixels are read in `Shot::pixels`.
- `three::world::render::passes`: `FrameView::world_stage` says how much of
  a World Space picture is drawn (color, light, shadow, ink), so the
  ordinary compositor makes every stage with the camera's opacity, mask,
  effects and folders. `passes::surfaces` traces the same rays for depth,
  Cryptomatte ranks and motion.
- An image sequence calls the same `encode` for each frame, with the
  dialog's Layers and World passes. A held drawing is written again,
  because a file names its frame and what moves next.

### Files for a printer

`sue_io::press::Separation` is the one place that decides which inks a color
prints with. The proof, the plates, the ink limit, the C, M, Y and K
sliders, the CMYK PDF, TIFF and Photoshop files all use it, so what is shown
is what is written. It is built from a `PressProfile`, the black only
setting and the exact colors of the picture, and looks at an RGB value in
this order: an exact color gives its own inks; a pure gray gives black alone
(when asked); a color on the straight line between two exact colors, white
or black gives the inks between them; everything else goes through the
profile. It works on values, not on pixels, so undo, merging, copying a
layer inside the picture and saving need nothing.

The picture's property `print.exact_inks` holds the exact colors
(`sue_picture::inks`): 11 bytes a color, the RGB it is painted with and its
four inks in 16 bits, at most 1024. A color set by its inks gets an RGB no
other exact color of the picture has, near to what it looks like on paper.
It is stored with the first edit made with it, as part of that undo step.

The profile is run in floating point for 16 bits
(`BarycentricWeightScale::High`), as the 16-bit integer path of moxcms keeps
only 8.

CMYK Photoshop files (color mode 4) hold the inks inverted, one alpha
channel, and layers in the inks as well; the merged picture is laid over
white in ink. `encode_psd_for` takes the separation, `Psd::inks` has the
profile and the flat colors of a file that was read. CMYK TIFF is written
and read with the `tiff` crate that `image` already uses.

`press/test-press.icc` is a small profile made by `press/test-press.py` from
a made-up ink model, only for tests and snapshot pictures.

### Review notes and shared folders

- `sue_picture::review`: a note is an entity on its picture (author, time,
  text, answers, done, a drawing sheet), tied to a cel, else to a frame.
  Notes merge by entity id (`review::merge`), one undo step. The sheet is no
  layer; only the view on screen composites it. A sheet is always 8 bits (it
  hangs on its note, not on the picture), and so is the copy that is sent.
- `sue_wm::shared`: the shared folder store. `.sue-shared/versions/` has
  every save whole under a name nobody else uses; `.sue-shared/open/` says
  who has which page open.
  - A save writes its version first, then takes the page's place only if the
    page still holds what the save was made from (`fs::project::replace`),
    else it goes beside the page.
  - Which save was made from which is a version vector in the project's META
    (`shared.version`, `shared.history`). Clocks are shown, never decided
    by.
  - `SharedFolder::round`, once a minute on a job, puts right what a cloud
    folder did: a save that lost its place gets a file of its own, and a
    page thrown back to an older version gets its newest one again. It waits
    two minutes before it does so.
  - A claim counts up once a minute. One that stands still for ten minutes
    by the reader's own watch means nothing any more.
  - A page that is half a file is never replaced by itself, as the rest may
    still be coming. Earlier Versions has what it was before.
  - Pages travel as whole `.sue` files, so a 16-bit layer keeps all of its
    bits in the page, the copy beside it and the earlier versions.
- `bins/sue/src/runtime/shared.rs` is the part that runs it. The window
  opens at once; the last shared folder is looked for in the background, as
  it may lie on a drive that does not answer.
- Work kept after a crash is not thrown away any more when its project lies
  in a shared folder and changed since (`WorkList::refresh`): that was
  somebody else's save.
- Nothing of this is on phones, tablets and the web, where a file has no
  folder that others see.

### Node Compositor

- `sue_picture::nodes` is the engine. A picture's graph is an entity of its
  own with a `sue-model` `NodeGraph` (the picture names it), so undo, saving
  and copying a page work as for everything else. `Nodes::of` reads it, or
  stands in the Canvas > Output it starts as, and makes every edit. A layer,
  a camera or a picture file is named by EntityId, and `Nodes::problem` says
  what is missing. Its keys are the motion channels of the timeline.
- `Plan` is the graph at one time with everything looked up, `Renderer`
  draws it in float with the compositor, the corrections, blur and World
  passes that are there, and `nodes::flatten` gives a finished picture with
  the rounding and dither the compositor uses.
- `FrameView.graph` carries the plan. `nodes::finish` puts it there for
  everything that leaves Sue: `Frames` of the timeline export (movies,
  sequences, GIF, WebP, EXR, the render queue), stills, the storyboard film,
  playback that is rendered first and the MCP sequence. The canvas never
  sets it, so drawing takes the same path as before.
- `nodes::Setup` (`nodes/setup.rs`) is a graph with its keys and files by
  value. `Nodes::replace` makes it the graph of another picture with new
  EntityIds and looks its layers and cameras up by name.
- `nodes/group.rs`: a group is a node of type `comp.group` that is no
  `Kind`, so nothing evaluates it. It keeps its place, size and name and not
  its nodes: the window takes what lies in the box (`NodesUi::inside`). A
  node with `skip` set stays in the graph, and `Nodes::plan` goes past it
  (`feeding`) by the wire that would take its place if it were deleted.
- The window is `sue-paint` `panels/nodes`: the nodes lie on an egui
  sublayer with a transform, so the widgets in them are the usual ones.
  `sue_wm::ui::{within, on_screen}` turn the pointer and a popup's place
  over to such a layer.

- A Merge with one of its two pictures missing gives the other one. Any
  other node with nothing joined to it, or whose layer, camera or file is
  gone, gives an empty picture, and so does a Mask by depth without a depth.
  The graph never fails.
- Without a graph, or with it off, `nodes::finish` leaves the `FrameView`
  alone, so the exports take the path they took before. The graph's own
  tests hold this against `render`, and `export/node_tests.rs` for every
  format.
- To add a kind of node: a `Kind`, its ports and values in `nodes.rs`, its
  picture in `nodes/render.rs`, its rows in `panels/nodes/card.rs` and its
  name in `paint.ftl`.

### Sorting materials, characters of a font, tools in a workspace

- Materials: `sue_paint.material.uses` beside `used` counts how often a
  material was put on the canvas. `Library::used` writes both in one step of
  the library's own history; a material used before the count counts as one.
  Packs carry neither. The palette's order is the word in
  `material_sorting.txt` in Sue Paint's data folder.
- `sue_wm::fonts::characters` reads every character a face draws, once per
  font (the last one stays in memory), and `characters_ui` is the list with
  its search for any place that types text. Only the rows on screen are laid
  out. `symbol_glyph` finds the characters of a Windows symbol font at U+F000
  to U+F0FF; `sue-type` draws them with it.
- Workspaces: the lines `tools` and `tools <line of a tool layout>`
  (`docs/paint-workspace-files.md`).
  `Toolbox::rearrange` is `arrange` that keeps the sub tool picked in each
  tool. Shared `.sueworkspace` files still hold only the layout.
- `Nodes::set_file` exchanges the picture of a Picture File node in one undo
  step.

### Pages for a printer and tones that join

- `sue_picture::story`: `numbers` and `folios_for` count two pages combined
  as two; every place that shows a page number reads them.
- `sue_io::printing`: pages for a printer in color, gray or one bit a pixel,
  PNG and TIFF with their resolution (black and white is one bit in PNG and
  PDF; TIFF keeps 8-bit gray with only black and white in it). `PdfDocument::ink` and
  `PdfDocument::right_to_left` do the same for PDF; the defaults write the
  same bytes as before.
- `sue_picture::doc::same_tone`: whether two layers of tone can be one. It
  compares the composited picture with and without, pixel by pixel, and how
  strong the tones are at 16 bits a channel where a picture has them.
- `sue_picture::doc::resize_canvas` moves vector lines, words and effect
  lines with their pixels.
- No stored format changed and no new stored values.

### The Cut List

- `sue_picture::cuts` reads a story as cuts. A cut is a page; it keeps
  `paint.cut.stage` (`layout`, `keys`, `inbetweens`, `color`, `composite`,
  `done`), `paint.cut.retake` and `paint.cut.artist` on the picture itself,
  each absent when empty. A stage of a later version reads as none and stays
  in the file until it is changed. No format version.
- `panels/cuts.rs` is the palette (`cut_list`). It keeps the list it read
  until the project's revision changes, lays out only the rows on screen, and
  has the small pictures made by a worker (`cuts/thumbs.rs`).
- `panels/timeline/export/cuts.rs` sends several cuts to the Render Queue. It
  wraps the export dialog a single picture has. Size and frame rate are kept
  for each cut unless they were changed in the dialog; then every cut changes
  by as much. `Queue::add` stores for each of them only that page and the
  pages its linked layers take their picture from (`cuts::alone`).
- In a shared folder `Runtime` looks at all its files while the list is open
  (`Applet::shows_shared`) and hands them over (`Applet::see_shared`,
  `sue_wm::shared::Pages`). Every save there has a card of its cuts in the
  file's properties (`shared.cuts`, written by `cuts::card`, read by
  `cuts::of_card`), so no drawing is read. The small picture is the file's
  own preview. Rows of other files have `Cut::file` and only show; only
  `List::own` is changed, moved and exported.
- One movie of several cuts is one job: `Export::after` names the pictures
  that follow the first, and `Frames::after` holds their timelines.
  `movie_frames` retimes each of them by itself, and `Sound` mixes the part
  the movie is at, so a cut begins with its own picture and its own sound.
  The project is stored once and shared by all parts.

### Building brushes and flipped tips

- `sue_brush::paint::Flip::Reversed` (`paint.flip_x`, `paint.flip_y` =
  `reversed`) flips a dab while `TipOrder::BackAndForth` takes the pictures
  back. An older Sue reads it as off.
- `.sut`: `BrushPatternReverseHorizontal` and `BrushPatternReverseVertical`
  are 0 off, 1 always, 2 random, 3 on reversed strokes (docs/brush-files.md).
- `TipShape::long`: how many squares a tip is long. A band's repeat can be
  longer than it is high; everything else is 1 and paints as before. A shared
  brush keeps it in the high half of the tip's side.
- A band (a tip longer than it is high) starts and ends square: the brush
  engine leaves out the hook of a few pixels a pen makes as it lands and
  lifts, and a rest on the last place
  (`crates/sue-brush/src/paint/stroke/ribbon.rs`, `straight_end`). Ribbons
  with a square picture end as they did, byte for byte; a rest on the last
  place still rounds their end.
- `Ribbon` (`crates/sue-brush/src/raster/ribbon.rs`) finds a pixel's nearest
  segment among boxes around pieces of the path, four segments at a time, and
  big pieces are worked out on the job pool (`Section::cover_shared`). The
  answer is the one a look at every segment gives, to the last bit; tests hold
  it to that, and `strips_benchmark` in `crates/sue-brush/tests/perf.rs`
  prints what a frame costs.
- The registry of tip shapes draws a shape when it is first asked for
  (`register_shapes_later`), so the building and
  texture tips cost nothing at the start.
- Building art: `crates/sue-picture/src/decoration/drawing.rs` (a sheet to
  draw on with a pen), `building.rs` and `texture.rs` (what is drawn).
- `SUE_SNAPSHOT_ONLY=brushes` draws a street with them and shows their groups.
- `crates/sue-picture/tests/brush_ledger.rs` compares every built-in brush
  between two builds and draws sheets of decorations (both ignored).
