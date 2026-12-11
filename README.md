# Sue

> "A jack of all trades is a master of none, but oftentimes better than a master of one."

[![Latest release](https://img.shields.io/github/v/release/MagiGun/sue?include_prereleases&label=latest%20release&color=111111)](https://github.com/MagiGun/sue/releases)
![Rust](https://img.shields.io/badge/rust-2024%20edition-333333?logo=rust)
![MSRV](https://img.shields.io/badge/MSRV-1.95-555555)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20iOS-333333)
![Kernel](https://img.shields.io/badge/kernel-relational%20ECS%20%2F%20DAG-111111)
![Images](https://img.shields.io/badge/images-JPEG%20XL%20first-333333)
![AI](https://img.shields.io/badge/AI-100%25%20offline-444444)
![unsafe](https://img.shields.io/badge/unsafe-forbidden-111111)

**Sue, the Singular Unified Engine,** is one lightweight, endlessly expandable
creative environment: one application with different layouts, a Blender
for drawing in the spirit of Clip Studio Paint, writing and editing before
3D. Its one workspace today is **Sue Paint** for illustration, comics and
animation. Sue Writer and Sue VE are no longer studios; their writing and
video engines stay for Sue to use later.

Sue does this without a pile of separate apps or an N×N grid of file converters.
Every part works on the same data in one shared, generation-indexed
**Arena**; putting something on a timeline attaches a new *projection* to the
data that is already there. Nothing is copied or converted.

## Where things stand

Sue is made of the crates below and the `sue` executable. It opens a native GPU window drawn with egui in a pure monochrome
theme (black to white, nothing else), onto **Sue START** (or straight into
the workspace when there is nothing recent):

- **Sue START:** the recent projects as cards with pictures, newest first, and
  nothing else. A project whose file is gone stays greyed; Remove takes one
  off the list at once. Settings' Open At Launch (`launchpad.pinned`) can
  open the workspace every time instead.
- **The top bar:** the **Sue button** sits once in the top left corner,
  followed by the workspace's own menus. On Sue START its menu holds the
  command palette, Check for Updates, Settings and Quit Sue; in the
  workspace also Sue START and the Interface.
- **Sue Paint:** a painting studio with the usual menus (File, Edit, Story,
  Animation, Layer, Select, View, Filter, Window, Help), a command bar, tools
  and sub tools (pens, pencils, brushes, airbrushes, erasers, fill, gradient,
  figures, selections, eyedropper, hand, zoom, move layer) with pen pressure
  and stabilization, a color wheel and sets, canvas tabs with a turnable
  view, a navigator, and layers with 28 blend modes, clipping and locks. Its
  page comes in over Sue START and its palettes slide in from the edges.
- **The command palette:** `Tab` or `/` for a fuzzy search over every action
  and template.
- **Settings:** a dialog over the page (the Sue menu or `Ctrl+,`) with a list
  of categories, a filter box and a live control for every rice parameter.

Every text field selects with the mouse, double-clicks words, copies, cuts and
pastes, and `Ctrl+Z` and `Ctrl+Y` undo through the one global undo tree. Every
file Sue asks for goes through the system's own open, save and folder dialogs.
Drop any file on the window and it opens in the studio or tool that takes it.
`Ctrl+S` saves everything as a `.sue` project; opening a project brings it
back.

Under the shell sits the **backbone** every future feature will share
(`HUMANZ.md` §1): stable entity ids, typed and ordered relations, open and
versioned component types that survive round trips through builds that do not
know them, one value, unit, color and time vocabulary, generic undoable edits,
the `.sue` container, one registry each for file formats and operators,
presets, a background job pool, and shared data models for rich text, tables,
animation curves, timelines, note events, node graphs, geometry and page
layout.

The large studios (DAW, video, 3D and CAD, IDE, the Noelle game engine) and
the AI model runtimes come in later releases. `HUMANZ.md` §7 lists, part by
part, what is implemented today and what is only specified, and §8 maps every
feature Sue may grow into onto the backbone.

## Crate map

| Crate | Role | Key types |
| --- | --- | --- |
| [`sue-core`](crates/sue-core) | The backbone: arena, stable ids, entities, open components, relations, values, units, color, time, undo tree, `.sue` file, format and operator registries, presets, jobs | `Arena`, `Entity`, `EntityId`, `ComponentRegistry`, `RelationStore`, `Value`, `Quantity`, `Color`, `Time`, `UndoStack`, `SueFile`, `FormatRegistry`, `OperatorRegistry`, `JobPool` |
| [`sue-model`](crates/sue-model) | Shared data models every feature can read | `TextMarks`, `Table`, `Animation`, `Sequence`, `Notes`, `NodeGraph`, `Geometry`, `Transform`, `PageLayout`, `picture`, `BlendMode`, `Encoded` |
| [`sue-platform`](crates/sue-platform) | The only place OS-specific code may live: hosts, the egui window and frame pacing, GPU choice, painting, audio output, clipboard, dialogs | `PlatformHost`, `DesktopHost`, `run_desktop`, `FramePacing`, `EguiPainter`, `TextureUpload`, `AudioOutput`; its small crates `sue-android`, `sue-ios` and `sue-wayland` hold the only audited `unsafe` |
| [`sue-lang`](crates/sue-lang) | Every string people read, English first, in every language Sue speaks | `tr!` |
| [`sue-rice`](crates/sue-rice) | `.suerice` parser, Settings descriptors, monochrome presets, format check, hardware profiles | `RiceSchema`, `RiceParameter`, `SetRiceValues`, `ThemePreset`, `check_format`, `HardwareProfile` |
| [`sue-io`](crates/sue-io) | Magic-byte sniffer, JPEG XL, PNG, JPEG and audio codecs, every format handler, ingest, tile cache, byte map | `sniff_stream`, `formats`, `ingest_bytes`, `NativeJxlPipeline`, `decode_audio`, `encode_jpeg`, `TileCache` |
| [`sue-pkg`](crates/sue-pkg) | Content-addressed packages, Ed25519 trust, resolver, atomic generations | `PackageManifest`, `ContentHash`, `TrustStore`, `PackageIndex`, `resolve`, `AtomicUpdater` |
| [`sue-ai`](crates/sue-ai) | Offline, zero-copy AI substrate | `LocalModelRegistry`, `ComputeBackend`, `ZeroCopyTensorTask`, `OnnxModel` |
| [`sue-wm`](crates/sue-wm) | The shell: Sue START, the top bar with the Sue button and menus, studios and tools, palette, springs, theme | `SueApplet`, `Launchpad`, `Shell`, `MenuBar`, `DockLayout`, `SpringDamper`, `Typing`, `Transport` |
| [`sue-picture`](crates/sue-picture) | The picture engine every studio uses: layered pictures, compositing, the brush engine, selections, fills, filters, transforms, animation; no interface of its own | `doc`, `Compositor`, `Stroke`, `Selection`, `Filter` |
| [`sue-paint`](crates/sue-paint) | Sue Paint: the painting studio (canvas, palettes, tools and commands) on the picture engine | `SuePaint` |
| [`sue-type`](crates/sue-type) | Typography for every studio that sets text: paragraph styles, the rich text editor, page layout and typesetting | `Editor`, `StyleSheet`, `PageSetup` |
| [`sue-writer`](crates/sue-writer) | The writing engine: templates, manuscript projects and compiling to publishing formats; no interface | `create`, `compile`, `import`, `templates` |
| [`sue-ve`](crates/sue-ve) | The video engine: timeline and clips, playback, audio and its mix, effects, grades, render cache and export; no interface | `model`, `edit`, `playback`, `mix`, `export` |
| [`bins/sue`](bins/sue) | The executable: runtime, built-in applets, self-check, snapshots | `Engine`, `Runtime` |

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

## Install

Every [release](https://github.com/MagiGun/sue/releases) has a package for
each system. On Windows the `-setup.exe` is the easiest (the `.msi` is the
same installer for managed PCs, and the `-portable.zip` runs from any
folder), or install with [Scoop](https://scoop.sh):

```bash
scoop install https://github.com/MagiGun/sue/releases/latest/download/sue.json
```

Sue is not code-signed yet, so Windows may say "Windows protected your PC" or
"Unknown publisher" for a download. Choose **More info**, then **Run
anyway**. Before extracting the portable zip, right-click it, choose
**Properties** and tick **Unblock**, or Windows asks again for every program
inside. Scoop installs without the warning, and `scoop update sue` keeps Sue
current.

## Quick start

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
a copy of the shipped defaults. A file from an older release, or one with any
color that is not a gray, is migrated on the next start: Sue keeps the values
you changed (except tinted colors) and saves the old file beside it as
`default.suerice.v6.bak` (the number is the format the old file had, `v1` to
`v6`).

`--self-check` boots every subsystem headlessly and prints a diagnostics log:
the Arena, the rice introspection, the sniffer, the package manager, the AI
registry and the shell working together through real egui frames (where Sue
opens, Sue START's four-item Sue menu, Open At Launch with `Ctrl+Z` and
`Ctrl+Y`, the workspace gliding in (and snapping on legacy hardware), the Sue
menu in the workspace, a PNG opened in Sue Paint and saved as JPEG XL, its
card greyed on Sue START once the file is gone and removed, the palette and
Settings, then 0 FPS), the workspace (a painting made, undone,
redone, saved and exported), and the backbone (the project saved and opened
again, pictures and tables through the format registry, an operator run with
a preset and undone, a background job). When a GPU is available it also
renders a frame and checks that not one pixel is tinted. The process exits
non-zero if any check fails. `--snapshot <dir>` renders the main scenes into
PNG files in `<dir>`, from a fresh temporary profile: Sue START empty and
with recent projects, the Sue menu, the palette, Settings, Sue Paint and its
menus and dialogs, and Sue START and Sue Paint on a phone and a tablet
(`SUE_SNAPSHOT_ONLY=start` shoots Sue START alone at 1366 by 768 and 1920 by
1080).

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

## Community

- Website: <https://magigun.github.io/sue/>
- Discord: <https://discord.gg/h4Hp2bKrHd>, for questions, ideas and showing what you made
- Downloads: <https://github.com/MagiGun/sue/releases>

The website lives on the `gh-pages` branch, and GitHub Pages publishes it
again on every push there.

## Read next

| File | For whom |
| --- | --- |
| [`HUMANS.md`](HUMANS.md) | Everyday users and creators: what Sue is and how the screen works, in plain English |
| [`HUMANZ.md`](HUMANZ.md) | Systems engineers: the full architectural specification |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | New contributors: setting up, where a change goes, the checks to run, and how AI assistants find the rules |
| [`AGENTS.md`](AGENTS.md) | Contributors and AI agents: the backbone rules (they bind only the shared foundations) |
| [`CLAUDE.md`](CLAUDE.md) | The same rules, mirrored for Claude-based agents |
| [`SECURITY.md`](SECURITY.md) | Reporting a security problem privately |

Agents commit only when asked and never push unless asked (rule 8 in `AGENTS.md`).

## License

Sue is under the **Sayn License** ([`LICENSE`](LICENSE)). It is the MIT
License with one more condition, so please read it before you use Sue:

1. Keep the copyright notice and the license text in every copy or
   substantial portion of Sue, as with MIT.
2. **Any distribution, modification or project that uses Sue must include
   the exact string `Sayn was here` in at least one file.** A line in your
   README or your own license file is enough.

Contributions to this repository are made under the same license.

Sue is built on open source libraries, each under its own license
(`deny.toml` lists the ones allowed). This software is based in part on
the work of the Independent JPEG Group.
