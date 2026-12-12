# Developing Sue

How the code is laid out and the commands to build, check and render it.
[`CONTRIBUTING.md`](../CONTRIBUTING.md) says where a change goes and how to
set up the fast test tools; [`HUMANZ.md`](../HUMANZ.md) is the architecture.

## Crate map

| Crate | Role | Key types |
| --- | --- | --- |
| [`sue-core`](../crates/sue-core) | The backbone: arena, stable ids, entities, open components, relations, values, units, color, time, undo tree, `.sue` file, format and operator registries, presets, jobs | `Arena`, `Entity`, `EntityId`, `ComponentRegistry`, `RelationStore`, `Value`, `Quantity`, `Color`, `Time`, `UndoStack`, `SueFile`, `FormatRegistry`, `OperatorRegistry`, `JobPool` |
| [`sue-model`](../crates/sue-model) | Shared data models every feature can read | `TextMarks`, `Table`, `Animation`, `Sequence`, `Notes`, `NodeGraph`, `Geometry`, `Transform`, `PageLayout`, `picture`, `BlendMode`, `Encoded` |
| [`sue-platform`](../crates/sue-platform) | The only place OS-specific code may live: hosts, the egui window and frame pacing, GPU choice, painting, audio output, clipboard, dialogs | `PlatformHost`, `DesktopHost`, `run_desktop`, `FramePacing`, `EguiPainter`, `TextureUpload`, `AudioOutput`; its small crates `sue-android`, `sue-ios` and `sue-wayland` hold the only audited `unsafe` |
| [`sue-lang`](../crates/sue-lang) | Every string people read, English first, in every language Sue speaks | `tr!` |
| [`sue-rice`](../crates/sue-rice) | `.suerice` parser, Settings descriptors, monochrome presets, format check, hardware profiles | `RiceSchema`, `RiceParameter`, `SetRiceValues`, `ThemePreset`, `check_format`, `HardwareProfile` |
| [`sue-io`](../crates/sue-io) | Magic-byte sniffer, JPEG XL, PNG, JPEG and audio codecs, every format handler, ingest, tile cache, byte map | `sniff_stream`, `formats`, `ingest_bytes`, `NativeJxlPipeline`, `decode_audio`, `encode_jpeg`, `TileCache` |
| [`sue-pkg`](../crates/sue-pkg) | Content-addressed packages, Ed25519 trust, resolver, atomic generations | `PackageManifest`, `ContentHash`, `TrustStore`, `PackageIndex`, `resolve`, `AtomicUpdater` |
| [`sue-ai`](../crates/sue-ai) | Offline, zero-copy AI substrate | `LocalModelRegistry`, `ComputeBackend`, `ZeroCopyTensorTask`, `OnnxModel` |
| [`sue-wm`](../crates/sue-wm) | The shell: Sue START, the top bar with the Sue button and menus, studios and tools, palette, theme | `SueApplet`, `Launchpad`, `Shell`, `MenuBar`, `DockLayout`, `Typing`, `Transport` |
| [`sue-picture`](../crates/sue-picture) | The picture engine every studio uses: layered pictures, compositing, the brush engine, selections, fills, filters, transforms, animation; no interface of its own | `doc`, `Compositor`, `Stroke`, `Selection`, `Filter` |
| [`sue-paint`](../crates/sue-paint) | Sue Paint: the painting studio (canvas, palettes, tools and commands) on the picture engine | `SuePaint` |
| [`sue-type`](../crates/sue-type) | Typography for every studio that sets text: paragraph styles, the rich text editor, page layout and typesetting | `Editor`, `StyleSheet`, `PageSetup` |
| [`sue-writer`](../crates/sue-writer) | The writing engine: templates, manuscript projects and compiling to publishing formats; no interface | `create`, `compile`, `import`, `templates` |
| [`sue-ve`](../crates/sue-ve) | The video engine: timeline and clips, playback, audio and its mix, effects, grades, render cache and export; no interface | `model`, `edit`, `playback`, `mix`, `export` |
| [`bins/sue`](../bins/sue) | The executable: runtime, built-in applets, self-check, snapshots | `Engine`, `Runtime` |

```text
bins/sue      ──► every crate below                                        + egui
sue-writer    ──► sue-picture, sue-type, sue-wm, sue-io, sue-model, sue-lang, sue-platform, sue-core
sue-ve        ──► sue-picture, sue-type, sue-io, sue-model, sue-lang, sue-platform, sue-core
sue-paint     ──► sue-picture, sue-type, sue-wm, sue-ai, sue-io, sue-model, sue-rice, sue-lang, sue-platform, sue-core
sue-picture   ──► sue-type, sue-io, sue-model, sue-lang, sue-platform, sue-core
sue-type      ──► sue-wm, sue-io, sue-model, sue-lang, sue-platform, sue-core
sue-wm        ──► sue-rice, sue-model, sue-lang, sue-platform, sue-core   + egui
sue-ai        ──► sue-platform, sue-core                                   + tract-onnx
sue-rice      ──► sue-platform, sue-core
sue-io        ──► sue-model, sue-core          + jxl-oxide, zune-*, jpeg-encoder, symphonia, image, flacenc
sue-model     ──► sue-core
sue-pkg       ──► sha2, ed25519-dalek, semver   (no engine crates)
sue-lang      ──► fluent-bundle, fluent-syntax   (no engine crates)
sue-core      ──► nothing                        (leaf)
sue-platform  ──► sue-ios, sue-wayland          + winit, wgpu, egui, egui-winit, egui-wgpu, arboard, cpal, rfd, x11rb, wayland-client
```

## Commands

```bash
cargo run -p sue
```

```bash
cargo run -p sue -- --self-check
```

```bash
cargo run -p sue -- --snapshot target/snapshots
```

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

`cargo run -p sue` opens the window, titled `Sue`. It needs a graphics driver
with Vulkan, DirectX 12, Metal or OpenGL ES; playing audio needs an output
device. Your settings live in `default.suerice` in the `rice` folder of your
config directory (`%APPDATA%\Sue` on Windows, `~/Library/Application
Support/Sue` on macOS, `~/.config/sue` on Linux). The first launch creates it as
a copy of the shipped defaults.

`--self-check` boots every subsystem without a window and prints a
diagnostics log: the Arena, the settings, the file sniffer, the package
manager, the AI registry and the shell working together through real egui
frames, a painting made, undone, redone, saved and exported, and a project
saved and opened again. When a GPU is available it also renders a frame. The
process exits non-zero if any check fails. `--snapshot <dir>` renders the main scenes into PNG files in `<dir>`, from a
fresh temporary profile (`SUE_SNAPSHOT_ONLY=start` shoots Sue START alone).

A snapshot run takes options, and two runs can be compared:

```bash
cargo run -p sue -- --snapshot target/snapshots-dark --scale 1.5 --preset dark-gray
```

```bash
cargo run -p sue -- --snapshot-compare target/before target/after --changed "04-*"
```

`--scale <n>` draws at `<n>` pixels per point (0.5 to 4), as a display set to
150 % or 200 % does: every scene keeps its size in points, so the pictures get
larger. `--preset <id>` applies a theme preset (`gray` or `dark-gray`) before the
first scene. `--profile <dir>` puts the temporary profile in
a folder you name instead of `<dir>/profile`; a few scenes draw a path inside
the profile, so two runs that are to be compared need the same one (a folder
that does not exist yet; it is removed again at the end).
`--snapshot-compare <before> <after>` prints, for every scene, how many pixels
differ between two snapshot folders and the box they lie in. It exits with 1
when a scene differs that no `--changed <scene>` names (a scene's name, or the
start of one followed by `*`), so a change to how Sue looks can be checked to
have touched the scenes it was meant to and no other. The scenes live in
`bins/sue/src/snapshot/scenes/`, one file per area of Sue.
