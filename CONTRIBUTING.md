# Contributing to Sue

Thank you for helping. Sue is one creative environment that grows feature by
feature on a shared backbone, so the most useful thing to know before you
start is which part of the code you are touching. This file is the practical
guide; [`AGENTS.md`](AGENTS.md) holds the rules that bind every contributor,
human or AI. Read it once before your first change. It is short.

## Set up

1. Install Rust with [rustup](https://rustup.rs). The repository pins the
   toolchain the checks pass with (and `rustfmt` and `clippy`) in
   `rust-toolchain.toml`, so `cargo` fetches it by itself. Sue builds with
   Rust 1.95 or newer.
2. Install what your system needs to open a window and play sound:
   - **Windows**: nothing more (the MSVC build tools rustup asks for).
   - **macOS**: the Xcode command line tools (`xcode-select --install`).
   - **Linux** (Debian or Ubuntu names; other distributions have the same
     libraries):

     ```bash
     sudo apt install build-essential pkg-config libasound2-dev libudev-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev libgtk-3-dev
     ```

3. Build and run:

   ```bash
   cargo run -p sue
   ```

   A graphics driver with Vulkan, DirectX 12, Metal or OpenGL ES is needed for
   the window. Everything else (the tests, `--self-check`) runs without one.

## Where your change goes

| You are changing | Where | How strict |
| --- | --- | --- |
| The kernel: entities, components, relations, values, undo, the `.sue` file, registries, jobs | `crates/sue-core` | Backbone: every rule in `AGENTS.md` |
| Shared data models (text, tables, curves, sequences, node graphs, geometry, pictures) | `crates/sue-model` | Backbone |
| File formats (import and export) | `crates/sue-io` | Backbone |
| Anything that talks to the operating system | `crates/sue-platform` | Backbone; the only place for OS code and `unsafe` |
| The shell, studios, panels, tools, themes | `crates/sue-wm`, `crates/sue-paint`, `crates/sue-writer`, `crates/sue-type`, `bins/sue` | Feature code: the guidelines are advice |

[`HUMANZ.md`](HUMANZ.md) explains the architecture (section 1 is the
backbone; section 8 maps every feature area onto it).
[`HUMANS.md`](HUMANS.md) describes what people should experience.

## The ten things to remember

1. **One data model.** User data lives in the `Arena` as entities. Studios
   read and write it there and link by `EntityId`; they never keep their own
   copy of a document.
2. **Every change is undoable.** Edits are `ReversibleTransaction`s applied
   through the `UndoStack` (or recorded with their exact delta when they
   already happened, such as a brush stroke).
3. **Register, do not list.** New file formats, operators, node types and
   component types register at runtime. Nothing in the backbone names a
   feature.
4. **Files stay readable.** Every encoding is versioned and has a round trip
   test. A new version reads every older file.
5. **No hidden copies.** Large buffers move by handle or as `Shared`.
6. **OS code only in `sue-platform`.** No `cfg(target_os)`, `windows-sys`,
   `libc` or `objc` anywhere else. Safe Rust is the default and `unsafe`
   is forbidden everywhere but in small audited sub-crates of
   `crates/sue-platform` (such as `android`, `ios`, `wayland` and
   `windows`), where it gives a real benefit (an operating system API,
   or measured speed), with a `// SAFETY:` comment on every block and
   tests. The maintainer approved this ahead on 2026-11-13.
7. **Studios share features.** Use the shared color picker, file dialogs,
   fonts, text editor, exporters and models; give a shared feature a new mode
   instead of copying it.
8. **Tests with every backbone change**, and runtime tests (in
   `bins/sue/src/runtime.rs`) for user-facing flows where you can drive them.
9. **House style.** Docs, interface text and comments use no em dashes, en
   dashes or middle dots (a test scans for them, translations included). The
   window title is `Sue`, or what an open studio has open in the form its
   model program uses (Sue Paint's ends `- Sue Paint`). The default look is monochrome. Text
   people read comes from the language database (`tr!`), never a string
   literal in the code.
10. **Docs move with the code.** Update `HUMANZ.md` for how a feature is
    built and `HUMANS.md` for how people use it, and say what changed for
    them under Unreleased in [`CHANGELOG.md`](CHANGELOG.md).

## Before you open a pull request

All four must pass with zero warnings:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
cargo run -p sue -- --self-check
```

`cargo test` runs the tests that boot a whole Sue one at a time (they share
the language, the fonts and the job pool inside one process), which takes
about half an hour. [cargo-nextest](https://nexte.st) gives each test a
process of its own, so they run side by side on every core and the same
tests pass in a few minutes. It does not run doctests, so add them:

```bash
cargo nextest run --workspace
cargo test --workspace --doc
```

Builds also go faster with [sccache](https://github.com/mozilla/sccache)
as `RUSTC_WRAPPER`, which shares compiled dependencies between checkouts,
and with the toolchain's own linker on Windows (`linker = "rust-lld.exe"`
under `[target.x86_64-pc-windows-msvc]` in your own `.cargo/config.toml`).

Many people draw on computers with two or four cores. `SUE_CORES=4` has
Sue (and its tests) believe the machine has four, so you can see what a
change costs there. Nothing the interface waits for may take longer
because a picture is large.

The CI workflow runs the same four on Windows, macOS and Linux, in parts
side by side: a part compiles only the crates it tests, and the app's own
tests are shared out over two or three machines. Started by hand it also
builds every package, without link-time optimization unless you tick
`release_like`. It also checks every dependency with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny)
by the rules in `deny.toml`: no known security problem, a license Sue can
ship, and crates.io as the only source. Run it yourself with
`cargo install cargo-deny` and then `cargo deny check`. A new dependency
with a license `deny.toml` does not list needs a look at what that
license asks before it joins the list.

## Building packages

Each system has a script in `packaging/`, and the Release workflow runs
them all when a `v*` tag is pushed or when it is run by hand with a
version. Every package lands in `dist/`. The version comes from
`SUE_VERSION` when it is set (the workflow sets it from the version typed
or the tag), else from `Cargo.toml`; Sue reports the same one. The CI
workflow's builds between releases are named after the latest release and
the commits since it, such as `0.0.1+dev.4`. Started by hand (Actions, CI,
Run workflow) it also builds what only a release makes otherwise: the
Windows installers, the macOS packages, FreeBSD's and Linux's for ARM. Do
that a day or two before a release.

To make a release: in `CHANGELOG.md`, turn Unreleased into the new
version's section (`## [0.0.4] - <date>`, with a fresh empty Unreleased
above it and the compare links at the bottom updated), set `Cargo.toml`'s
version to it, run `python packaging/contributors.py` (it brings
[`CONTRIBUTORS.md`](CONTRIBUTORS.md), the list of helpers About Sue shows,
up to date from GitHub), push, and run the Release workflow with the
version. Its
notes are that changelog section followed by how to install
(`packaging/release_notes.py`). Push nothing under `.github/workflows`
while it builds, or publishing fails. It makes a draft; publishing the
draft creates the tag.

| System | Command | Makes |
| --- | --- | --- |
| Windows | `powershell -File packaging/windows/build.ps1 -Arch x64` (or `x86`, `arm64`) | a setup `.exe`, an `.msi` and a portable zip, with `Sue.exe` (no console) and `sue-cli.exe` (for a terminal); the installers need WiX 5 (`dotnet tool install --global wix --version 5.0.2`, then `wix extension add -g WixToolset.UI.wixext/5.0.2` and `wix extension add -g WixToolset.BootstrapperApplications.wixext/5.0.2`) |
| Linux | `packaging/linux/build.sh` | `.tar.gz`, `.deb`, `.rpm` and an AppImage with its `.zsync` (for AppImage updaters); for another CPU set `SUE_TARGET`, `SUE_ARCH` and `STRIP` (the Release workflow builds RISC-V this way) |
| Linux from any system | `docker build -t sue-linux packaging/linux`, then `docker run --rm -v "$PWD:/src" -v sue-target:/target sue-linux` | the same, built in Debian 12 |
| Arch Linux, CachyOS, Manjaro | `packaging/arch/build.sh` (on Arch, after the Linux script) | a `.pkg.tar.zst` and the AUR's `PKGBUILD` for the release |
| Flatpak | `packaging/flatpak/build.sh` (needs `flatpak-builder`, after the Linux script) | a `.flatpak` bundle |
| macOS | `packaging/macos/build.sh` (on a Mac) | `Sue.app` for Apple silicon and Intel in a `.dmg`, and `sue-cli` zipped |
| FreeBSD | `packaging/freebsd/build.sh` (on FreeBSD, with `pkgconf` and `alsa-lib`) | a tarball for `/usr/local` |
| iPhone and iPad | `packaging/ios/build.sh` (on a Mac with Xcode) | an unsigned `.ipa` and a simulator build |
| Android phones and tablets | `python packaging/android/build_apk.py --release` | one APK for arm64, armv7 and x86_64 |
| The browser | `packaging/web/build.sh` (needs the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` of the version in `Cargo.lock`, and `wasm-opt` from binaryen to make it smaller) | `dist/web/`, static files for any web host; the Web workflow publishes it into `try/` on `gh-pages` on every push to `main` |

Windows calls unsigned programs "Unknown publisher" and warns before
running them. `build.ps1` signs every program and installer it makes when
`SUE_SIGN` holds the `signtool` arguments that pick a certificate (a
`.pfx`, one on a token, or Azure Artifact Signing; the top of the script
shows each), and the Release workflow does when the repository has the
`WINDOWS_CERTIFICATE` (the `.pfx` in base64) and
`WINDOWS_CERTIFICATE_PASSWORD` secrets. A signature names the publisher
right away; SmartScreen's "Windows protected your PC" fades as the
certificate builds a reputation through downloads.

Two Windows package managers install Sue without that warning. Every
release carries `sue.json`, a Scoop manifest
(`packaging/scoop/manifest.py` writes it), so `scoop install` from the
latest release's link always gets the newest Sue. The winget workflow
sends each published release to `microsoft/winget-pkgs` as a pull request
(`packaging/winget/manifests.ps1` writes the manifests) when the
repository has the `WINGET_TOKEN` secret; the top of
`.github/workflows/winget.yml` says what token it needs.

Flathub and the AUR are hosted, so publishing there is a step of its own.
Flathub reviews a pull request to `flathub/flathub` with a manifest that
builds from source (`packaging/flatpak/io.github.MagiGun.Sue.yml` is the
start; Flathub wants the cargo crates vendored with
`flatpak-cargo-generator`). The AUR takes the `PKGBUILD` a release writes,
pushed with an AUR account to `ssh://aur@aur.archlinux.org/sue-bin.git`.

Android needs the SDK with the NDK, a Java development kit (`javac` and
`keytool`), `cargo install cargo-ndk` and the Rust targets
`aarch64-linux-android`, `armv7-linux-androideabi` and
`x86_64-linux-android`; `--abi x86_64` builds just what an emulator runs.
Sue starts there as a native activity from `crates/sue-platform/android`,
the one place that exports a symbol for the system to call; its one Java
class, `packaging/android/java/com/magigun/sue/SueActivity.java`, adds the
system's file pickers. On iOS the Objective-C calls for the picker and
the on-screen keyboard live in `crates/sue-platform/ios`. These, like the
other audited sub-crates of `crates/sue-platform`, relax `unsafe` item by
item, each with a `// SAFETY:` comment, under the maintainer's standing
approval of 2026-11-13.

## Branches and commits

- Work on a branch, never directly on `main`.
- Commit messages read `<type>(<scope>): <summary>`, at most 72 characters,
  with a body wrapped at 72 columns that says what changed and why. Types:
  `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
  Scopes are crate or studio names: `core`, `model`, `io`, `platform`, `wm`,
  `paint`, `writer`, `type`, `rice`.
- Never force push a shared branch or rewrite history someone else made.
- In the pull request, say in plain words what changed, why, and how you
  checked it.

## Working with an AI assistant

Sue is built with AI assistants as well as by hand, and the same rules apply
to both. Every common assistant finds the rules on its own:

| Assistant | Reads |
| --- | --- |
| Codex, Jules, Amp and most agents | `AGENTS.md` |
| Claude Code | `CLAUDE.md` (an exact copy of `AGENTS.md`) |
| GitHub Copilot | `.github/copilot-instructions.md` |
| Cursor | `.cursor/rules/sue.mdc` |
| Windsurf | `.windsurfrules` |
| Aider | `.aider.conf.yml` (loads `AGENTS.md`) |

All of them point back to `AGENTS.md`, so there is one source of truth.
`AGENTS.md` and `CLAUDE.md` must stay identical: change both or neither.

You are responsible for what your assistant writes. Read the diff, run the
four checks, and make sure it did not touch the backbone without tests.

## Adding common things

- **A filter or adjustment in Sue Paint**: a `Filter` variant in
  `crates/sue-picture/src/filters.rs` (its label, its `apply`), its sliders in
  `crates/sue-paint/src/dialogs/filter.rs`, the command in
  `crates/sue-paint/src/commands/filter.rs` (its arm and its entry in the
  table, which names its label and key) and its place in `menus.rs`. Add a
  test in `filters.rs`.
- **A file format**: a handler in `crates/sue-io` registered in the
  `FormatRegistry`, with a round trip test, and a decoder that refuses bad
  input with a reason instead of panicking.
- **A studio or a tool**: an applet implementing `SueApplet` in its own
  crate, registered with the Launchpad, with the role `Studio` or `Tool`. It
  gets a box in the Hub (with its pin) and a place in the Sue menu by
  itself, draws its page in `page_ui` and its menus after the Sue button in
  `bar_ui`, works on arena entities, asks for files with
  `ShellRequest::PickFile` (the system's dialogs answer) and offers its
  actions through `sue_actions`.
- **A setting**: a `RiceDeclaration` in the applet and the same key in
  `crates/sue-rice/rice/default.suerice` (a test checks they match), and
  its name and description in `crates/sue-lang/locales/en/rice.ftl` (a
  test prints the lines to add).
- **Text people read**: an English message in the crate's namespace,
  `crates/sue-lang/locales/en/<namespace>.ftl`, read with the crate's
  `tr!("key")` (or `tr!("key", name = value)` for variables). A test checks
  every key the code reads exists in English with the same variables.

## Drawing an icon

Every picture on a button in Sue is one `Icon` of `sue_wm::icons`
(`crates/sue-wm/src/icons/`), written as SVG path data and drawn by
`icons::paint`. The module's own documentation is the full rule; this is
the short form.

The legal rule comes first. Every icon is drawn from scratch from a
written description of what it means: the doc comment of its line in the
icon table. No icon is traced from, copied from, drawn while looking at,
or matched side by side against the artwork of Clip Studio Paint or of
any other program, icon set or web site. Pictures everybody uses for an
idea (a magnifier for search, a bin for delete, a folder) are fine,
drawn our own way. Where an idea has no such picture, invent one and let
the tooltip carry the name.

The grid and the pen:

- The canvas is 24 by 24 units. Nothing, the width of the pen included,
  comes nearer than 2 units to its edge.
- Fit the icon to one of four keyline shapes, centered: a circle 20
  across, a square of 18, a wide box of 20 by 16, a tall box of 16 by 20.
- One pen: 1.5 units wide, round caps, round joins. The pen belongs to
  the engine, not to the drawing; never draw a second weight.
- Outer corners have a radius of 2 units, corners of details 1. Keep
  1.5 units of clear space between two strokes.
- Put straight stems on x.75 left of or above the middle and on x.25
  right of or below it (a test holds this), the tops of curves too
  wherever the picture allows, and other points on the quarter unit grid
  unless the geometry decides them.
- An icon is a line, with at most one small solid accent (a dot, an
  arrow head, a folded corner). No second tone. Only the "on" half of an
  on and off pair (a pin, a heart, an eye, a lock, a star) gets a solid
  twin.
- Path data uses `M L H V C Q A Z` only.

To add one: write its art in the file of its group, add one line to the
table at the end of `icons/mod.rs` (description, name in Rust, name as a
string, art), and name it after what the picture is or does (`Layer`,
`LayerNew`, `layer-new`), never after where it is used. Then look at it:

```bash
SUE_ICON_PROOFS=<folder> cargo test -p sue-wm proofs -- --ignored
```

writes every icon at 16 to 48 pixels, with the small sizes enlarged so
that each pixel shows, and as SVG files. `sue --snapshot <folder>` draws
the contact sheets (`27-icons-reference`, `27a-icons-all`) with the real
painter; add `--scale 1.5` or `--preset paper` to see other displays and
themes. The tests of the module hold the rest: every icon parses, stays
inside its keyline, gives a tile at 16, 24 and 48, and no two icons are
the same picture at 24.

## Adding or updating a language

Every string Sue shows lives in `crates/sue-lang/locales/`, one folder per
language (named by its tag: `es`, `pt-BR`, `zh-Hans`), one
[Fluent](https://projectfluent.org/fluent/guide/) file per part of Sue.
English (`en`) is the source; anything a language lacks shows in English.

**Add a language.**

1. Make the folder `crates/sue-lang/locales/<tag>/` and copy
   `en/language.ftl` into it. Set `language-name` to the language's name in
   its own script (`Deutsch`, `日本語`), `language-status = draft` until a
   native speaker has reviewed it, and how it writes numbers
   (`number-decimal`, `number-group`, and `number-group-min = 2` if it
   writes `1000` but `10 000`).
2. Run `cargo run -p sue --bin sue-cli -- lang check <tag>`. It prints every
   message the language lacks, grouped by file, in Fluent, ready to paste
   into `<tag>/<file>.ftl` and translate.
3. Translate the text after `=` only. Keep the keys and every `{ $variable }`
   as they are; move variables wherever the sentence needs them. Plurals
   use Fluent's selectors (`{ $count -> [one] ... *[other] ... }`), with the
   language's own plural forms.
4. Run the check again until it lists nothing stale and no mismatched
   variables, then `cargo test -p sue-lang`. Start Sue, choose the language
   in the Sue menu's Language, and look at the Hub, a studio and Settings.

Sue finds the folder when it builds; no code names the language. Only add
a right-to-left language once the interface mirrors. If its script needs a
font the system may not have, say so in the pull request.

**Update a language after English changed.** `sue-cli lang check <tag>`
lists what is missing (new English messages), what is stale (keys English
dropped or renamed: delete or rename them) and messages whose variables
differ. `sue-cli lang list` shows how far every language is.
`cargo test -p sue-lang` fails on stale keys, mismatched variables and
files that do not parse; missing messages only fall back to English.

**Review a draft.** Fix what reads wrong, then set
`language-status = reviewed` in its `language.ftl`.

## License

Sue is under the GNU Affero General Public License, version 3 or any later
version (`AGPL-3.0-or-later`, the text in [`LICENSE`](LICENSE)), with one
additional term under its section 7(b), in [`NOTICE`](NOTICE): every
version of Sue shows the attribution "Sayn was here" in its legal notices on
screen (About Sue), not only in a text file.

- By contributing you agree your work is under the same license and the
  same additional term, and that it is your own work or that you have the
  right to give it under them. Say in the pull request where anything you
  did not write comes from and under which license.
- Code from elsewhere may come in only under a license `deny.toml` allows
  or another one the AGPL accepts, with its notices kept. Code under a
  license the AGPL does not accept (GPL 2 only, for one) cannot.
- Keep `LICENSE` and `NOTICE` together in every package you build; the
  packaging scripts already put both in each one.
- Never remove or change the attribution or the About Sue screen's legal
  notices; a test (`bins/sue/src/legal.rs`) guards them.
- A manifest of a new crate takes `license.workspace = true`.

## Reporting problems

Open an issue with what you did, what you expected and what happened, your
system, and the output of `cargo run -p sue -- --self-check`. Security
problems go privately to the maintainers, not in a public issue (see
[`SECURITY.md`](SECURITY.md)).
