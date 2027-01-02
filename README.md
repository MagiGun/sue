<p align="center">
  <img src="docs/media/banner.webp" alt="Sue, professional tools for artists: brushes, color, layers, comics and animation around a painting of a whale" width="100%">
</p>

<p align="center">
  <b>Professional tools for illustration, comics and animation.</b><br>
  Free, offline, and together in one place.
</p>

<p align="center">
  <a href="https://github.com/MagiGun/sue/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/MagiGun/sue?include_prereleases&label=release&color=111111"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20Android%20%7C%20Browser-333333">
  <img alt="Works offline" src="https://img.shields.io/badge/works-offline-444444">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-555555?logo=rust">
  <a href="LICENSE"><img alt="License: AGPL 3.0 or later" src="https://img.shields.io/badge/license-AGPL--3.0--or--later-666666"></a>
</p>

<p align="center">
  <a href="https://github.com/MagiGun/sue/releases"><b>Download</b></a>
  &nbsp;|&nbsp;
  <a href="https://magigun.github.io/sue/try/">Try it in your browser</a>
  &nbsp;|&nbsp;
  <a href="https://magigun.github.io/sue/">Website</a>
  &nbsp;|&nbsp;
  <a href="https://discord.gg/h4Hp2bKrHd">Discord</a>
  &nbsp;|&nbsp;
  <a href="HUMANS.md">User guide</a>
</p>

## What Sue is

Sue is a studio for people who draw. Sketch an idea, paint it, lay it out as a
comic or bring it to life, all in the same window. Drawing always comes first,
and everything else is there when you want it.

If you have used Clip Studio Paint you will feel at home: the tools, palettes
and menus sit where you expect them. Sue opens your `.clip` files, brings in
Clip Studio Paint and Photoshop brushes, and saves `.clip` and Photoshop
documents.

The name is short for **Singular Unified Environment**: one window, one
project file and one undo history for everything you make.

> "A jack of all trades is a master of none, but oftentimes better than a
> master of one."

## What you can do

### Draw and paint

<img src="docs/media/paint.webp" alt="A lake at dusk being painted, with brushes, colors and layers around it" width="100%">

- Pens, pencils, chalk, watercolor, oils, airbrushes and blenders that answer
  to pressure, tilt and speed, with stabilization for clean lines.
- Ink that keeps up with your hand. Start the next stroke while a wet brush is
  still finishing the last one.
- Layers with 28 blend modes, folders, clipping, masks and locks.
- Selections, smart fills, gradients, rulers, figures and vector lines you can
  correct after drawing them.
- Shading Assist, which turns a movable light into a shadow layer you can edit.

### Draw a world without an edge

<img src="docs/media/endless.webp" alt="One drawing at four depths: a house, a flower in its window, a ladybug on the flower and a night sky in one of its spots" width="100%">

- An Endless Canvas that you zoom into for as long as you like. Every line
  stays sharp, and what you drew is still there when you come back out.
- Every brush draws there with its own tip and texture, and you can move,
  recolor and correct every line later.
- Vector layers keep lines. Raster layers keep pixels, as fine as the zoom
  you paint them at.
- Places to return to, and a movie of the flight from one to another.

### Draw pixel art

- Pens, figures, fills and selections of whole pixels, with clean thin lines,
  dithering and shading along your palette.
- A view that repeats the picture around itself, for tiles without a seam.
- Aseprite files open and save with their layers, frames and tags. Sprite
  sheets for a game go out and come in.

### Make comics

<img src="docs/media/comic.webp" alt="A comic page with frames, balloons, tones and text" width="100%">

- Frames, balloons, tones and lettering that stay editable.
- Stories of many pages in one project, with templates for new pages.

### Animate

<img src="docs/media/animation.webp" alt="A bouncing ball with onion skin and the animation timeline" width="100%">

- A timeline with cels, onion skin, a light table and an exposure sheet.
- Draw the key poses, then let Sue suggest inbetweens you can edit.
- Paint a color once and carry it through the drawings that follow.
- Move layers, effects and a 2D camera with keyframes, and plan the whole
  piece in Storyboard.
- Export a movie with sound, an animated GIF or an image sequence.

### Finish it for print or for the screen

- Work in 16 bits a channel, and hand on TIFF, Photoshop and OpenEXR files.
- Make a CMYK PDF with your printer's profile, a booklet or an EPUB. Letter
  with your own fonts, and scan drawings from paper on Windows.
- Give a cut its last look in the Node Compositor: glow, fog, blur and color
  over your layers, which stay as you drew them.
- Mix dialogue, music and effects in the Audio Mixer.
- Send a movie and an edit list to Premiere, Resolve or Avid, and take the
  changed cut back. The Render Queue makes long exports while you draw on.
- Work with others: review notes on pages and frames, and a Shared Folder
  that keeps both versions when two people save.

### Add depth when you want it

<img src="docs/media/depth.webp" alt="The whale painting with its layers standing at different depths and casting shadows" width="100%">

- Place your drawings nearer or farther away, light them and move a camera
  through the shot. They stay normal layers you can paint on.
- Pose a body or a hand as a reference to draw over. The Hand Scanner can read
  the pose from your own hand through the camera, on your computer only.

### Draw on any screen

<img src="docs/media/devices.webp" alt="Sue on a phone and on a tablet" width="100%">

- On a phone, the pen, eraser, sizes, colors and layers stay under your thumb.
- On a tablet, use the same simple view or the whole studio.
- In the [browser](https://magigun.github.io/sue/try/), draw without
  installing anything.

### Make it yours

<img src="docs/media/layout.webp" alt="The same painting with the palettes arranged another way" width="100%">

- Drag any palette anywhere: a side, the top bar, a tab beside another
  palette, or floating.
- Every command can take a key, and `Ctrl+Enter` finds any command by name.
- The interface scales to your monitor and stays sharp at any size.
- Two quiet themes, Gray and Dark Gray, so your picture is the only color on
  screen.

### Pick up where you left off

<img src="docs/media/start.webp" alt="Sue START with recent projects and new canvas sizes" width="100%">

Sue START shows your recent projects and the canvas sizes you need for a new
one. Work that was never saved is kept and waits there too.

## Why one place for everything

Most creative suites are several programs that pass files to each other. In
Sue every picture, page and cel lives in the same project. A drawing placed on
a timeline is not exported and imported again. It is the same drawing, and
undo works across all of it.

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
version may not open in a newer one, and some features are rough.
[`docs/paint-parity.md`](docs/paint-parity.md) tracks, feature by feature, how
close it is to Clip Studio Paint EX. [`CHANGELOG.md`](CHANGELOG.md) says what
changed in each release.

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
| [`docs/avatars.md`](docs/avatars.md) | Artists who want to turn a layered drawing into a talking avatar |
| [`docs/local-mcp.md`](docs/local-mcp.md) | People who want an AI agent on their own computer to work in Sue |
| [`docs/development.md`](docs/development.md) | Developers: the crates and the commands |
| [`HUMANZ.md`](HUMANZ.md) | Systems engineers: the full architecture |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | New contributors: setting up, where a change goes and the checks to run |
| [`CONTRIBUTORS.md`](CONTRIBUTORS.md) | Everyone who helped make Sue |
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
