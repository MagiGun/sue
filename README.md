<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/banner-dark.png">
    <img src="docs/media/banner-light.png" alt="Sue, the Singular Unified Environment" width="100%">
  </picture>
</p>

<p align="center">
  <b>One environment for drawing, comics and animation.</b><br>
  Free, offline, and built to grow without turning into a pile of separate apps.
</p>

<p align="center">
  <a href="https://github.com/MagiGun/sue/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/MagiGun/sue?include_prereleases&label=release&color=111111"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android-333333">
  <img alt="Works offline" src="https://img.shields.io/badge/works-offline-444444">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-555555?logo=rust">
  <a href="LICENSE"><img alt="License: AGPL 3.0 or later" src="https://img.shields.io/badge/license-AGPL--3.0--or--later-666666"></a>
</p>

<p align="center">
  <a href="https://github.com/MagiGun/sue/releases"><b>Download</b></a>
  &nbsp;|&nbsp;
  <a href="https://magigun.github.io/sue/">Website</a>
  &nbsp;|&nbsp;
  <a href="https://discord.gg/h4Hp2bKrHd">Discord</a>
  &nbsp;|&nbsp;
  <a href="HUMANS.md">User guide</a>
</p>

<p align="center">
  <img src="docs/media/workspace.png" alt="The Sue workspace with a painting open" width="100%">
</p>

## What Sue is

**Sue is the Singular Unified Environment:** one window, one project file and
one undo history for everything you make. Drawing comes first. Illustration,
comics and animation work today, and each new ability (lettering, storyboards,
video editing, 3D) arrives as a feature of the same workspace, never as
another program to install and learn.

If you have used Clip Studio Paint you will feel at home: the tools, palettes
and menus sit where you expect them. Sue opens your `.clip` files, brings in
Clip Studio Paint and Photoshop brushes, and saves `.clip` and Photoshop
documents.

> "A jack of all trades is a master of none, but oftentimes better than a
> master of one."

## What you can do today

### Draw and paint

<img src="docs/media/paint.png" alt="Brushes, layers and color palettes" width="100%">

- Pens, pencils, brushes, airbrushes, blenders and erasers with pen pressure,
  tilt and stabilization.
- Layers with 28 blend modes, folders, clipping, masks and locks.
- Selections, fills, gradients, rulers, figures and vector lines you can
  correct after drawing them.
- Tonal correction and a full set of filters.

### Make comics

<img src="docs/media/comic.png" alt="A comic page with frames, balloons and text" width="100%">

- Frames, balloons, text and tones.
- Stories of many pages in one project, with templates for new pages.

### Animate

<img src="docs/media/animation.png" alt="The animation timeline with cels" width="100%">

- A timeline with cels, onion skin and a light table.
- Export a movie, an animated GIF or an image sequence.

### Pose 3D reference

<img src="docs/media/figure-3d.png" alt="A 3D body posed on the canvas" width="100%">

- Put a 3D body or hand on the canvas and pose it to draw over.
- The Hand Scanner reads a pose from your own hand through the camera. It
  runs on your computer and nothing is sent anywhere.

### Arrange it your way

<img src="docs/media/layout.png" alt="Palettes arranged in a different layout" width="100%">

- Drag any palette anywhere: a side, the top bar, a tab beside another
  palette, or floating.
- Every command can take a key, and `Ctrl+Enter` finds any command by name.
- The interface scales to your monitor and stays sharp at any size.
- Two quiet themes, Gray and Dark Gray, so your picture is the only color on
  screen.

### Start where you left off

<img src="docs/media/start.png" alt="Sue START with recent projects" width="100%">

Sue START shows your recent projects and nothing else. Work that was never
saved is kept and waits there too.

## Why one environment

Most creative suites are several programs that pass files to each other. In
Sue every picture, page, cel and clip lives in the same project and is the
same data everywhere. A drawing placed on a timeline is not exported and
imported again; it is the same drawing, and undo works across all of it.

- **One file.** A `.sue` project holds everything you made, and JPEG XL,
  PNG, JPEG, WebP and more go in and out.
- **No account, no cloud.** Sue runs on your computer. Its AI features run
  offline too.
- **Light.** Written in Rust and drawn on the GPU; it draws nothing when
  nothing moves.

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

## Where Sue stands

Sue is young and moves fast: the version is still 0.0.x, files from an older
version may not open in a newer one, and some features are rough. It is
already a real drawing program, and
[`docs/paint-parity.md`](docs/paint-parity.md) tracks, feature by feature, how
close it is to Clip Studio Paint EX. [`CHANGELOG.md`](CHANGELOG.md) says what
changed in each release.

Next on the way: writing and lettering tools for storyboards, and a video
editing mode for the animation timeline.

## Build it yourself

Sue needs a current [Rust](https://rustup.rs) toolchain and a graphics driver
with Vulkan, DirectX 12, Metal or OpenGL ES.

```bash
cargo run -p sue --release
```

[`docs/development.md`](docs/development.md) has the crate map and the
commands for checking and rendering Sue.

## Community

- Discord: <https://discord.gg/h4Hp2bKrHd>, for questions, ideas and showing
  what you made
- Website: <https://magigun.github.io/sue/>
- Problems and wishes: <https://github.com/MagiGun/sue/issues>

## Read next

| File | For whom |
| --- | --- |
| [`HUMANS.md`](HUMANS.md) | People who use Sue: what it is and how the screen works, in plain English |
| [`docs/development.md`](docs/development.md) | Developers: the crates and the commands |
| [`HUMANZ.md`](HUMANZ.md) | Systems engineers: the full architecture |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | New contributors: setting up, where a change goes and the checks to run |
| [`AGENTS.md`](AGENTS.md) | Contributors and AI agents: the rules that protect the shared foundations |
| [`SECURITY.md`](SECURITY.md) | Reporting a security problem privately |

## License

Sue is free software under the **GNU Affero General Public License,
version 3 or any later version** (`AGPL-3.0-or-later`). The license text is
in [`LICENSE`](LICENSE); the copyright notice and one additional term are
in [`NOTICE`](NOTICE). In short:

1. You may use Sue for anything, study it, change it and share it.
2. If you share Sue or a version you changed, or let people use your
   version over a network, you pass on the same freedoms: the same
   license, and the complete source code of your version.
3. **Every version of Sue shows the attribution `Sayn was here` in its
   legal notices on screen**, such as its About or Settings screen. This
   is an additional term under section 7(b) of the license. Keeping the
   line only in a text file is not enough for a program people can see.
   Sue shows it under **About Sue**, in the Sue menu and in Help.

This summary is not the license; `LICENSE` and `NOTICE` are. Sue 0.0.83 and
the releases before it were published under the Sayn License (MIT with one
more condition), and copies of those releases stay under it.

Contributions to this repository are made under the same license and the
same additional term.

Sue is built on open source libraries, fonts and models, each under its
own license (`deny.toml` lists the ones allowed for libraries). This
software is based in part on the work of the Independent JPEG Group.
