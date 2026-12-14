# Sue, in Plain English

> "A jack of all trades is a master of none, but oftentimes better than a master of one."

This guide is for people who want to *use* Sue: listeners, writers, artists,
musicians, filmmakers, makers and coders. It has no technical jargon. When a term
needs explaining, it is explained the first time it appears.

> **Where things stand:** This guide describes the experience Sue is built for.
> Sue already opens its own window on Sue START, the list of your recent
> projects (or straight in the workspace when there are none). You can
> paint in Sue Paint, where any picture file opens as a canvas; writing
> and video editing are disabled for now, to be folded into Sue. Everything you change can be undone, and
> `Ctrl+S` saves everything you made as one project file. The big studios
> (music, video, 3D) are added in the releases that follow. Sue reads your
> `.suerice` file when it starts (or when you press Reload in Settings), so
> close Sue or reload after you edit the file by hand.

---

## What Sue is

Sue is **one application with different layouts**: a Blender for
drawing in the spirit of Clip Studio Paint, for writing and for editing,
before 3D. There are no separate studios any more. For now the one
workspace is Sue Paint's (draw, paint, ink comics and animate). Sue Writer
and Sue VE are no longer studios: their writing and video engines stay, for
Sue's story boards and its animation timeline to use later.

| Part | What you do there |
| --- | --- |
| The workspace (Sue Paint) | Draw, paint, ink comics and animate |
| Music, CAD and 3D, code, games | Planned |

Everything works on **the same files at the same time**: nothing is
exported, imported or converted between the parts of Sue.

---

## How the screen works

Sue's window has a **bar along the top** and the **page** under it. What
Sue has to tell you (a file saved, something that went wrong) shows as a
**notice** at the bottom of the page: each wears a sign of what it is (news, done, mind
this, failed), stays a few seconds (longer while the pointer is over it)
and has a button that closes it; the notice of a saved file has **Show in
Folder**. Something that went wrong says what happened and what to do
in plain words ("The disk is full. Free some space, or save somewhere
else."), not the system's code; a save that failed adds that your work is
unchanged and still open, and offers **Save As...** to keep it elsewhere. New notices stack under the older ones. Out of the box Sue is black,
white and grays only, so your own pictures and words are the only color you
see (you can color it yourself in Settings).

Notices stay few: at most three show at once (one on a phone), and a
newer one sends the oldest away. A notice never covers a dialog: while one is open the notices wait under it
with their clock stopped, and come back when it closes. On Sue START
the page leaves room at its end, so you can always scroll past them.

```text
┌──────┬────────────────────────────────────────────────────────────┐
│ Sue  │                                                            │
├──────┴────────────────────────────────────────────────────────────┤
│  Sue START                                                        │
│  ┌──────────────┐ ┌──────────────┐ ┌──────────────┐               │
│  │  (picture)   │ │  (picture)   │ │   (greyed)   │               │
│  │ album     [x]│ │ photo     [x]│ │ old     [x]  │               │
│  │ 5 min ago    │ │ yesterday    │ │ File not...  │               │
│  └──────────────┘ └──────────────┘ └──────────────┘               │
├───────────────────────────────────────────────────────────────────┤
│ Sue START                              0 entities  Undo 0  Idle   │
└───────────────────────────────────────────────────────────────────┘
```

### Sue START

**Sue START** is the page Sue opens on when you have work to go back to.
It shows your **recent projects**, newest first, as cards with their
pictures, and nothing else. Click a card to open it where it belongs.

- A project whose file is gone (moved, renamed or deleted) stays on the
  list **greyed out**, with **File not found** under its name. It cannot be
  opened.
- Under each name is the picture's size in pixels, when Sue knows it,
  and when you last opened it ("1600 x 1200, 2 hours ago").
- A card shows an **x** at the end of its name while the pointer is on
  it: **Remove from the List**. It goes at once, with no question, and
  the notice that says so has **Undo**, which puts it back where it
  stood. Only the list forgets it: the file itself is never touched.
- Work Sue kept for you that was never saved (Sue keeps it a minute after
  you change it, and again when you quit, so a crash loses nothing) shows
  among the cards too, as **Not saved**. Click it to bring it back. Its
  **x** (or **Discard** in its right-click menu) throws it away at once;
  the notice that says so has **Undo**, which brings it back until Sue
  starts again.
- With nothing on the list, Sue START says so ("No recent projects").

**The side bar.** Down the left of Sue START runs a plain side bar of
buttons, each with its icon, its name and its keys dimmed at its right:

- at the top, what makes something: **New** (`Ctrl+N`: it goes into the
  workspace and opens the New dialog for the canvas) and **Open**
  (`Ctrl+O`: the system's open dialog);
- at the bottom, Sue's own: **Command Palette** (`Tab`), **Settings**
  (`Ctrl+,`) and **About Sue**.

Each does exactly what its key and its menu item do, and its tooltip
says what that is. In a window narrower than about 720 points, and on a
phone, the bar shows only the icons (each as large as a finger needs on
a touch screen), and the tooltips still name them. A button whose
command is not there (Settings, if nothing provides it) does not show.
The keys the buttons name are no longer repeated in a line under the
cards.

**How you make and open files.** When there is nothing recent, Sue does
not open on an empty Sue START at all: it opens straight into the
workspace, whose empty page ("No canvas is open") offers **New** and
**Open** and says the keys: "Ctrl+N new, Ctrl+O open, or drop a picture
here". A picture dropped there opens as a canvas. The workspace's File
menu has New, Open and Open Recent as always. On Sue START itself the
side bar's New and Open (or `Ctrl+N` and `Ctrl+O`) make and open files,
and the command palette (`Ctrl+Enter`) finds everything.

The Sue menu goes back to Sue START from the workspace. In Settings,
General, **Open At Launch** can send Sue straight into the workspace
every time instead; `Ctrl+Z` undoes that like any other change.

The arrow keys walk the cards (up and down by a row), `Enter` opens the
one in focus, `Delete` takes it off the list, and the Menu key or
`Shift+F10` opens its right-click menu.
Left from the first column goes into the side bar, where Up and Down
walk the buttons, `Enter` or `Space` presses one and Right goes back to
the cards. With no cards, focus starts on New.

### The Sue button and its menu

At the very top left of the window, always in the same place, is the **Sue**
button (Sue's silhouette). Right after it come the menus of whatever is open:
Sue Paint's File, Edit, Story and the rest. On Sue START the bar holds only
the Sue button.

On Sue START the button opens the **Sue menu** with exactly five things:

- **Command Palette** (`Tab`), **Check for Updates**, **Settings**
  (`Ctrl+,`), **About Sue** and **Quit Sue** (`Ctrl+Q`; on a computer:
  phones and tablets leave Sue as they leave any app, so their menus and
  command palette have no Quit).

**About Sue** (in the Sue menu, in Help, and in the command palette)
shows Sue's version, who made it (Copyright (C) 2026 Sayn, and "Sayn was
here"), and that Sue is free software under the GNU Affero General
Public License, version 3 or later, with no warranty. **License** shows
the full license text, built into Sue so it works offline; **Source
code** opens Sue's source on GitHub in your browser.

In the workspace the Sue menu also has:

- **Sue START**: back to Sue START;
- what the workspace adds to it.

Where the workspace keeps a key for itself, the menu shows none beside
that item. Files and projects are the workspace's own File menu's. The
language Sue speaks, the interface and what Sue opens at launch are
chosen in Settings (General, Language, and Display).

When you quit with work not saved, Sue asks in a dialog: **Save** (or
`Enter`), **Do Not Save**, or **Cancel** (or `Escape`), which keeps Sue
open. With several pieces not saved it asks once, listing them: **Save
All**, **Do Not Save** or **Cancel**.

The Sue menu and the menus along the top work from the keyboard too: Up and
Down walk the items, Home and End jump to the first and the last, Right
opens a nested menu and Left leaves it (on the bar they go to the menu
beside), Enter or Space runs the item and Escape closes. Typing the start of
an item's name goes to it. A menu taller than the window scrolls instead of
being cut off: with the wheel, by resting the pointer on the arrow at its
top or bottom, or by itself as the keys move.

### Keeping Sue up to date

When Sue starts it looks for a newer release, every time, without
getting in your way: if there is one, a small window in the bottom right
corner says so and shows what is new. **Check for Updates** in the Sue menu
(or in Settings, under Packages & Updates) looks right away. Turn **Check
automatically** off in Settings and Sue only looks when you ask.

Updating follows how you installed Sue:

- **Windows**, installed with the setup program, the .msi or winget:
  **Install and Restart** downloads the new setup program, closes Sue and
  starts it; it replaces the old version in place. Scoop shows its command
  (`scoop update sue`) to copy. The portable zip opens the release page.
- **macOS**: Sue downloads the disk image and opens it; quit Sue and drag
  the new one into Applications.
- **Linux**: an AppImage replaces itself and starts again. The .deb, .rpm,
  Arch package and Flatpak are downloaded to your Downloads folder, with
  the command that installs them to copy. The tarball opens the release
  page.
- **Android**: **Download and Install** fetches the new APK inside Sue and
  hands it to Android's installer, which asks you first and puts the new
  version over the old one, keeping your work. The first time, Android
  asks whether Sue may install apps: turn it on and come back, and the
  update goes on by itself.
- **iOS** opens the release page, and the **browser** version is always
  the newest already.

Everything is downloaded in the background while you keep working, and
checked against the release's list of checksums before it is used.
**Release Notes** opens everything that is new in the release inside Sue,
on a phone as on a computer.

### Sue's windows

On Windows and Linux, Sue draws its windows' frames itself: a dark title
bar with the title in the middle and minimize, maximize and close at the
right, on the main window and on every dialog and floating palette. Drag
the bar to move a window, double-click it to maximize, and drag an edge
or corner to resize. In Sue Paint the title tells what is open, as in
Clip Studio Paint: the picture's name (with `*` while it has changes not
saved), its size, resolution and zoom, and the print profile while View,
Color Profile, Preview is on. macOS keeps its own frame.

### Opening and saving files

Whenever Sue needs a file, or a place to save one, it shows your system's own
Open, Save or folder window, the one every other app uses. Open File (in the
Sue menu, or `Ctrl+O`) and dropping a file anywhere on the window both put
the file where it belongs: a picture opens in Sue Paint as a new canvas, a
brush file (`.sut`, `.abr`, `.gbr`, `.gih`) becomes sub tools there, a
sound file goes on the timeline of the canvas in front, and a `.sue` project replaces what is open.
A file nothing in Sue opens yet is left alone, and a notice says so.

Whenever Sue saves or exports a file (a project, a picture from Sue Paint,
an exported rice), a notice says the file's name and the folder it went
to. Its **Show in Folder** shows the file, selected, in your system's file
manager.

Every file you open and every project or picture you save goes first in
Sue's one list of recent files: Sue START and Sue Paint's File, Open
Recent (its pictures) show the same list.

**On a phone or tablet** the system's own picker slides over Sue: on Android
the Files picker, which also reaches Google Drive and other apps' storage,
and on iPhone and iPad the Files browser. Sue works on a copy of a file you
open. On Android, saving that file writes your changes back to the
original, and saving somewhere new asks where first, then every save
(`Ctrl+S` too) goes there. A folder you choose on Android works both
ways: Sue reads the files in it (Sue Paint's Batch import) and each
file Sue makes in it lands there (Android lets you choose any folder but
the top of Download). iPhone and iPad save
first and then ask where in Files the file goes, each time you save; a
folder you choose there is written to directly. Wherever Sue names such a
file (the "Saved" notice, Sue START's recent projects), it names what
you chose, such as "Picture.png in Download", with its folder where the
system says it. A phone has no file manager for Sue to show files in, so
those messages are not clickable there, and Show in Folder is left
out.

### The command palette

Press **Ctrl+Enter** for the **command palette**, anywhere in Sue: start
typing and it finds any action by a few letters, such as "new square" for a
new square picture. On Sue START `Tab` and `/` open it too; in the workspace
Tab hides the palettes and `/` is the Zoom tool, as in Clip Studio Paint.

Nothing in the interface animates: pages, menus and windows appear and go at
once. When nothing changes, Sue draws nothing at all.

### Text, everywhere

Every place you type (documents, search boxes, names) works the same: drag
to select, double-click a word, `Ctrl+A` to select all, `Ctrl+C`, `Ctrl+X` and
`Ctrl+V` to copy, cut and paste, and `Ctrl+Z` and `Ctrl+Y` to undo and redo.
Each document keeps its own history, as in Clip Studio Paint: undo in one
canvas of Sue Paint (or one story's pages) takes back only that canvas's
steps, never another's, and each studio and tool keeps its own for each file
it works on. Sue's own changes (Settings, Open At Launch, the language) have
their own history too, undone from Sue START. Sue Paint's Edit, Clear work
history, History forgets the steps of the canvas in front.
The Edit menu and the Undo and Redo buttons' tips name the step they take
back or bring again: Undo G-pen, Redo Fill, Undo Layer Opacity.

### Settings

**Settings, Packages** lists the optional downloads: files Sue can use
but does not ship, such as the Hand Scanner's hand tracking models. Each
is a card with what it is for, its size, its licence and where it comes
from. **Install** downloads it, showing how far it is and how fast, and
**Cancel** stops it at once and leaves nothing behind. If the connection
is lost, Sue says so and **Try Again** carries on from where it stopped.
**Uninstall** removes it again. **Install from a File** adds a package
someone shared with you (a `.suepkg` file with its files next to it);
while "Only signed packages" is on, such a package is refused, and the
page says so. Nothing is ever downloaded until you press Install.

The Sue menu's **Settings** (or `Ctrl+,`) opens Settings as a dialog over
the page (on a phone it fills the screen); `Escape`, its close button or a
click beside it closes it. A list of categories runs down the left
(General, Language, Appearance, Display and Performance, Sound, Files, a
page for each studio, Keyboard Shortcuts, Packages and Advanced), and
the right side shows only that category. Rows most people never need wait
under closed titles (the colors, sizes and spacing, animation details); a
click opens one. Type in "Filter settings..." at the top of the list to
search all of them; Clip
Studio Paint's names for an option find Sue Paint's setting too
("Brush-type cursor" finds Brush cursor). A setting you changed shows **Reset**
beside it to go back to how Sue comes; **Reset This Page**, at the top
right of each page, does the same for the page, and **Reset All
Settings** on the Advanced page (click it twice) for everything; each
reset undoes with `Ctrl+Z`.

Settings fits the screen it is on. On a phone it fills the screen: held
upright, the categories are a list, a tap opens one, and **All settings** at
the top goes back, with each setting's control under its name; on its side,
the categories run down the left. Everything is big enough for a thumb. On a tablet it is a large sheet with the categories at
the left, as wide as the tablet upright and as tall as it on its side. On a
computer it is a window that grows with yours up to a comfortable size and
shrinks into a small one.

Under General, **Open At Launch** is Sue START (Sue opens there when you
have recent projects, else in the workspace) or the workspace every time.
Sue START lists your 12 most recent projects. **Autosave Every** says how
soon after a change Sue keeps unsaved work that Sue START can bring back
(0 turns it off). Sue picks how smooth and how frugal to be for your
machine by itself. Under Display & Graphics, **GPU preference** chooses which graphics card draws the window:
Auto uses the one your screen is plugged into, Integrated the power-saving
one and Discrete the fast one. Sue shows which card it is drawing on and
every card it found; the choice takes effect when Sue starts, so press
**Restart Sue** after changing it. Packages & Updates shows the version you
have, **Check automatically** for new releases, and **Check for Updates**. **MCP** (connecting Sue to AI tools) is
not yet available.

### Languages

Sue speaks your language. English, Spanish, Japanese, Arabic, German, French, Italian,
Brazilian Portuguese and Simplified Chinese are available, with new
languages marked as drafts awaiting native-speaker review. The first time it starts it uses your system's language when Sue has
it, and English otherwise. To change it, open the Sue
menu and choose **Language**: pick a language by its own name, or
**System** to follow your system again. Every studio and tool changes at
once; nothing needs a restart.

A studio or tool can also keep a language of its own: say Sue in English
and Sue Paint in Japanese. Settings, **Language** lists Sue and every studio
and tool; each one is **Follow Sue** unless you choose a language for it.
Sue Paint's File, Preferences opens Settings on Sue Paint's own page.

Sue ships in English, with drafts in Spanish and Japanese so far, written
without a native speaker and waiting for one to review them. Anything a
language does not have yet shows in English. Names you type, such as layer
and tool names, stay as you wrote them, and the window's title is always
Sue. CONTRIBUTING.md explains how to add a language or improve one.

---

## Sue Paint: painting and illustration

Sue Paint is Sue's workspace: open a recent project on Sue START, or
start Sue with nothing recent, and the page becomes a painting studio. If you have used a painting app, it will feel familiar.
How close it is to Clip Studio Paint EX is tracked in
[`docs/paint-parity.md`](docs/paint-parity.md), a row for every feature,
with percentages and how to check and update it.

**With no canvas open** Sue Paint shows its workspace as it is: the menu
bar, the palettes and, where the canvas goes, **New...** and **Open...**.
Close the last canvas and nothing else moves; the Window menu still opens
any palette. Your recent pictures and projects are on Sue START, and
File, **Sue START** goes there (the command palette finds it too).
Materials are in the Material palette.

**Help** in Sue Paint's menu bar links to the basic tips, this guide
online, frequently asked questions, contact and feedback on the Sue
site and GitHub. Sue Paint's colors, where its materials are kept and the pen
pressure curve are rows of Settings, Sue Paint.

**Saving keeps a Sue project.** File, Save keeps a picture in a Sue
project (`.sue`), with everything Sue Paint knows about it. Clip Studio
Paint's `.clip` is a conversion both ways. Sue Paint opens `.clip` files
however they are opened (its own Open, the Sue menu's Open File, a drop on
the window, Sue START), with folders and their blend modes,
clipping, masks, paper, gray layers and pixels past the canvas's edges;
text and vector layers come in as the pixels Clip Studio last drew for
them, and correction, gradient and fill layers as empty layers in their
places, since Sue cannot redo those effects yet. What Sue cannot show is
kept with each layer: a layer you leave alone goes back into the file
exactly as it came, and a layer you change is written as Sue has it. The
notice says which layers did not convert exactly. On a canvas opened
from a `.clip`, the first Save asks once: export back to that file, or
keep working in a Sue project beside it. Sue never writes a file you did
not choose, and the window title names the file Save writes. File, Export
Back to the Same .clip writes the canvas into its `.clip` in one step, and
File, Save Duplicate, .clip makes a new one. A canvas opened from a PNG,
JPEG or another picture Sue writes saves back in its format, as in Clip
Studio Paint; once it has more than one layer, Save says the layers will
be merged into the picture (the canvas keeps them) and asks first. A
picture that holds more than Sue Paint shows (frames of an animation,
pages of a TIFF, more than 8 bits a channel, or float pixels) is never
written over: Save keeps it in the Sue project instead. File, Save As can
make a Sue project, a `.clip`, a Photoshop document or a flat picture;
with Settings (Sue Paint, Save format) on Clip Studio Paint, Save on a new
canvas asks where to write a `.clip` instead of a project. A `.clip`
always opens from its layers.

Sue reads only files of its own current versions: a settings file, project
part or data file written by an older Sue is refused with a clear message
(an old settings file is set aside as `default.suerice.broken` and the
defaults are used), never converted.

**On a phone or tablet** Sue Paint with no canvas shows its canvas area
with **New...** and **Open...**. New opens the **New canvas** page:
Illustration, Webtoon, Comic and Animation tabs, each with a row of
templates to swipe through (Create from image, Custom size, your screen's
size; 690 x 20000, 1380 x 20000 and 800 x 10000 px webtoons; A4, A5 and A6
color comics; an animation from a movie, 1:1 or 9:16). Tap one and draw.
**Advanced Settings** opens every setting and **Import** brings in a
picture. Your recent work is on Sue START.

**Simple Mode** is how Sue Paint draws on a phone or tablet at first: the
canvas alone, with the back arrow (to Sue START), Draw with Fingers, Undo,
Redo, your reference pictures and **...** along the top. Near the bottom
are the brush size and opacity sliders with their numbers; the bar under
them swaps brush and eraser, picks a pen, picks a brush and its settings, opens the
color and the layers. **...** has Export image, Export timelapse, Flip
horizontal view, See reference images, Create animation, Canvas setting,
Preferences, Draw with Fingers, Switch to Studio Mode and Help.

**Studio Mode** is closer to the desktop. A column at the left holds the
menu, the brush and eraser swap, your pen (tap it again for every tool),
the lasso and the object tool, then the brush size and opacity on
vertical sliders and your color. Along the bottom a row of palettes
(navigator, layers, layer property, tool settings, color, materials,
timeline, reference pictures) sits over a command bar: back, save, undo,
redo, Draw with Fingers, transform, select all, copy, cut, paste and
record timelapse. The button at the top right goes fullscreen. The edge
key bar comes in from either side of the canvas: swipe in from the left
or right edge (or tap the small tab there) and it comes in see-through,
over the picture; swipe in again and it is pinned beside the canvas,
which makes room for it; swipe it back out, or tap its arrow, to put it
away. On it, Esc, Ctrl, Shift, Alt and Space stay down until you tap them
again, and T1 to T7 run commands you choose in Settings (Sue Paint, Phones
and Tablets, Studio Mode key T1 and on); its last button opens that
page. The menu button opens Sue START, Switch to Simple Mode, App
Settings and every menu. Settings, Sue Paint, Touch mode switches between
the two modes too.

**Draw with Fingers** decides what a finger does on the canvas. On, a
finger draws with the tool. Off, a finger only moves the view and the pen
draws, so a stray finger never leaves a mark. Settings, Sue Paint, Phones
and Tablets also says what a two-finger swipe, pinch and rotation do (move,
zoom and turn the canvas, or nothing), next to the two- and three-finger
taps for Undo and Redo.

Once a canvas is open:

- **Menus along the top,** right after the Sue button: File, Edit, Story,
  Animation, Layer, Select, View, Filter, Window and Help. Everything Sue Paint can do is in them. Items shown
  in gray are planned but not built yet (correcting vector lines,
  materials and a few more), so you can see what is coming.
- **Tools on the left:** pen, pencil, brush, airbrush, eraser, fill bucket,
  gradient, shapes, selections, eyedropper, hand and zoom. Each tool has
  ready-made **sub tools** (a G-pen, a mapping pen, a watercolor brush, a soft
  airbrush) whose size, opacity, hardness, smoothing and pen pressure you can
  tune. Your changes stick to that sub tool. The small graph button beside
  **Brush Size** and **Opacity** opens their dynamics, as in Clip Studio
  Paint: pen pressure, the pen's speed, its **tilt** (how far it leans) and
  chance can each change them, down to a minimum you choose, along a curve
  you shape by dragging points (press an empty spot to add one, drag one
  out or double-click it to take it away). A mouse, or a pen whose tablet
  does not report tilt, counts as upright, so a setting that follows tilt
  stays at its minimum. Brush Size also offers **Specify by size on
  screen** and **At least 1 pixel**.
- **Pen Pressure Settings** (File menu, or Pen Pressure in the start
  page's Settings): draw on the pad the way you normally draw, choose
  **Check adjusted settings**, and Sue fits the pressure to your hand;
  **Stronger** and **Lighter** fine-tune it, or shape the graph yourself.
  **Done** keeps it for every tool. Out of the box the curve is already a
  little soft, as most hands press tablets, and the first time your pen's
  pressure shows up Sue says where to fit it.
- **Drawing tablets:** pressure works with Windows Ink and with WinTab, so
  Huion, XP-Pen and Wacom tablets work whether or not Windows Ink is turned
  on in their driver. In the browser version, a pen's pressure works too.
  On Linux, the pen draws with its pressure under Wayland (niri, KDE,
  GNOME, Hyprland and others) and under X11, and under Wayland it shows
  the same cursor as the mouse, answers at once even while you only
  hover or draw, and gives every point of a stroke the pressure it had
  there. If your Wayland compositor
  has no tablet support and a pen tablet is connected, Sue opens through
  XWayland so the pen still works. To choose yourself, start Sue with
  `SUE_DISPLAY_SERVER=wayland` or `SUE_DISPLAY_SERVER=x11`.
- **The pen's eraser end:** turn the pen over and Sue Paint picks the
  Eraser (the eraser sub tool you used last); turn it back and you have
  the tool you were drawing with. It switches between strokes, never in
  the middle of one, and if you pick another tool by hand meanwhile, Sue
  keeps your choice. This works where the tablet reports the eraser end:
  under Linux, both Wayland and X11.
- **Clean lines without lag:** pens smooth out the shake of your hand, and
  smooth less the faster you move ("Adjust by speed"). However fast you
  draw, the line never falls more than a short way behind the pen, and when
  you lift the pen it finishes along the way your pen went instead of
  jumping straight there. When you lift the pen, Sue tidies
  the line: it removes the little hook at the end, turns a few fast mouse
  points into a smooth curve, evens out wobbles while keeping sharp corners
  sharp ("Correction"), thins the end into a point ("Taper"), and lets a
  quick flick run out into a fine tail. Gouache, oil paint, pastel and the
  wet wash pick up the color underneath and drag it along ("Color
  mixing"); a light touch lays thin paint and a firm one covers. The
  watercolor brushes are transparent and their paint pools in a darker
  edge; pencils, crayons and chalk catch the paper's grain; the brush pen
  comes to a clean point at both ends, with a mouse too (the quicker the
  stroke, the longer the point). All of it is in Tool Property.
- **Colors:** a color wheel, sliders, color sets and the colors you recently
  painted with. `X` switches between your main and sub color, `C` takes the
  transparent color (brushes then erase); hold `Alt` and click, or
  right-click, to pick a color from the picture. The **Color Set** palette
  has several sets (Default, Grays, Skin Tones, Pastels and your own) in a
  drop-down; the wrench makes, copies and deletes sets and changes the
  swatch size; the arrows import a set (a GIMP palette or a list of color
  codes) and export one; and the buttons under the swatches add the drawing
  color, replace the swatch you picked with it, or delete that swatch. Your
  sets are kept for next time.
- **The canvas in the middle:** tabs for every open picture. The mouse wheel
  zooms, Space and drag (or the middle button) scrolls, and the Hand tool's
  Rotate turns the view. Tilting the view never changes your picture.
- **The navigator** shows the whole picture with the part on screen
  framed, and under it two dials, larger when the palette is wide. Drag the zoom dial up or right to zoom
  in (it never needs a circle); click its middle to fit the picture to
  the window, or, when it fits, to see it at 100%. Drag around the
  rotation dial to turn the canvas by just as much, from wherever you
  press, and click its middle to stand it upright again. Shift drags
  finely, Ctrl snaps (to 15 degrees, or to 25, 50, 100, 200% and so on),
  and the mouse wheel steps a dial once the pointer rests on it. Zoom
  out and in sit at the ends of the zoom dial's arc, the turns and the
  flips around the rotation dial, and each number under a dial can be
  typed in. The strip under the canvas has the same two dials, small,
  beside its numbers and buttons. While you turn the canvas with the
  Rotate tool, a compass in its middle shows the angle, and the turn
  settles on upright when it comes near; a turn by a key or a button
  shows the compass for a moment too.
- **On the right:** the navigator, then your **layers**: show or hide them,
  change their opacity and blend mode, clip one to the layer below, lock it,
  or lock its transparent pixels so you only paint over what is already there.
  Double-click a name to rename it. The navigator's **Sub View** tab holds
  reference pictures: import them, step through them or pick one from the
  list, zoom and turn the view of one, and click it to pick its colors.
- **Dialogs are windows:** on a computer, Sue Paint's dialogs (New,
  Preferences, the filters and the rest) open as windows of their own,
  which you can move anywhere, outside Sue's window too, and resize.
- **Tools as in Clip Studio Paint:** the tool palette at the left has
  Clip Studio's tools in its order; Comic holds the frame border and
  balloon tools and Move the hand, zoom and move layer tools (click again
  for the next). Below them are the main and sub colors, the transparent
  color and the swap, each big enough to hit with a pen (the main and
  sub squares 24 points, the transparent color and the swap a whole
  cell each, apart). A tap with a pen leaves a dot the size of the
  brush.
- **Palettes give their room away:** Brush Size (and Tool Sliders) with
  a tool that has no brush size (Operation, Hand, Text and the rest)
  keeps only its header, and the palette above it takes the height for
  as long as that tool is out; pick a pen again and both come back. A
  row's tip only says what its name does not, and a percent or pixel
  value carries its unit after the number, never in its name.
- **Layout Styles:** a layout style is which design Sue Paint's
  workspace follows: which palettes there are and where they sit until
  you move them. Choose it in Window, Layout Style (or Settings, Sue
  Paint). **Clip Studio** is the one built: it lays Sue Paint out as Clip
  Studio Paint does. **Sue Paint (Coming Later)** is listed grayed out for
  a design of Sue's own. A layout style is not a workspace (where you put
  the palettes inside a style, below), nor the interface (desktop, tablet
  or phone, in the Sue menu), nor the theme (colors). Each style keeps
  its own palettes and workspaces, so switching styles and back loses
  nothing.
- **Laid out like Clip Studio Paint:** in the Clip Studio style Sue Paint
  starts with the same frame: the command bar across the top; at the
  left the tools, then Sub Tool, Tool Property and Brush Size stacked as
  three palettes over the six color palettes (Color Wheel, Color Slider,
  Color Set, Intermediate Color, Approximate Color, Color History) as
  tabs; at the right Navigator (with Sub View, Item Bank and Information
  as tabs), Layer Property, and Layer (with History and Auto Action); the
  Timeline folded to an icon under the canvas (click it to open the
  Timeline); and a strip of folded palettes at the far right (Material,
  Animation Cels and Tool Sliders). Every palette is one of its own: the
  Window menu opens each as itself, and none shows in two places.
  Picking a sub tool leaves the Sub Tool list where it is. The arrows at
  the top of a column fold the whole column into that strip. The canvas
  has scrollbars (View, Scroll Bar hides them), with the zoom and turn
  controls beside the bottom one.
- **Launchers:** small bars of buttons under what you are working on, as
  in Clip Studio Paint. Under a transform's box: reset, flip, turn a
  quarter, cancel and OK. Under a text layer's words: edit, smaller,
  larger, vertical and centered. Under the layer's drawing with the
  Operation tool: scale and rotate, flip, its properties and delete. View
  turns each launcher on or off. Each button names itself and its key
  when the pointer rests on it, and is grayed while it cannot run.
- **Quick Filters and Quick Effects:** Filter, Quick Filters (colors such
  as Vivid, Sepia or Night) and Quick Effects (styles such as Glow,
  Halftone or Pixel art) show every look on a small copy of your layer;
  click one, set its strength and see it on the canvas. Apply to all
  works on a merged layer of everything shown, so the layers stay as
  they were.
- **Smart Smoothing:** Edit, Smart Smoothing smooths jagged, pixelated
  line art (a small scan, or lines drawn without anti-aliasing) while
  keeping each line as thick and as dark as it was. Works on a layer of
  lines on clear, or ink on white.
- **Advanced Fill:** Edit, Advanced Fill fills the selection, or the whole
  canvas, in one go: choose the color (main, sub, transparent or any),
  its opacity and blending mode, which colors it fills, and whether it
  fills only areas closed in by lines (with small gaps closed). Area
  scaling tucks the fill under the lines. It remembers its settings.
- **Align a layer:** Edit, Align/Distribute lines the layer's drawing up
  with the canvas's left, right, top or bottom edge, or its middle.
- **Arrange the palettes your way:** drag a palette by its title bar (or
  its tab, or its icon in the strip) and let go where it should be. Sue
  lights up the spot first: the middle of another palette stacks them as
  tabs (drag a tab along the tabs to reorder them), its top or bottom puts
  it above or below, a column's edge or the canvas's left or right edge
  gives it a column of its own, the canvas's bottom puts it under the
  canvas beside the timeline, its top puts it in the row at the top beside
  the command bar, the strip folds it into an icon, and anywhere else
  floats it over the canvas. Drag a tab such as Color Slider, Tool
  Property or History off its group to make it a palette of its own. The command bar (by
  the grip at its left end) and the tool palette move the same way. Drag
  the edge of a column to make it wider (the tool palette then shows its
  tools in several columns), the line between two palettes to share the
  room differently, and the edge of the row under the canvas or at the
  top to make it taller. Each palette's menu (the three lines at its top
  left, on floating palettes too) holds the palette's own commands (the
  Layer palette's new layers, for one), then docks it on either side, in
  a new column on the left or right, at the top or at the bottom, floats
  it over the canvas, pops it out into a window of its own that you can
  move anywhere (outside Sue's window too, onto another screen) and
  resize, or folds it into an icon in a strip at the far right (click the
  icon to see it); its last item, Hide (name) Palette, hides it. Hiding a
  palette, or the X of a floating one, hides it for good: only the Window
  menu shows it again, where it was. Double-click a floating palette's
  title to roll it up. Right-click an icon of the strip to choose Display
  Palette as Tab (it stays open until you click its icon again) or as
  Pop-up (a click elsewhere closes it). The row under the canvas has
  arrows at its right end: one folds it into icons, two close it to a
  thin bar. In a narrow window,
  the widest palettes fold into the strip by themselves and come back when
  there is room. Sue Paint opens with the palettes where you left them
  (Settings, Remember the palette layout, turns that off). Window,
  Workspace keeps layouts by name: Register Workspace saves the one you
  have, its name in the menu brings it back, Manage Workspaces renames and
  deletes them, Use Current Workspace as Default keeps the palettes as they
  are as your default, and Reset to Default puts everything back that way
  (choose it again to get the layout style's own layout, as it was at
  first). The workspace in use is checked, and Reload puts it back as you
  registered it. Illustration and Animation are workspaces Sue Paint
  ships (Animation opens the Timeline and puts Animation Cels beside the
  layers). A workspace keeps the command bar's buttons too. The layouts
  and workspaces are plain text files in Sue Paint's data folder, which
  you can copy, share and edit (`docs/paint-workspace-files.md`).
  `Tab` (Window, Hide All Palettes) hides every palette but the command
  bar, and shows them all again exactly as they were (the item then reads
  Show All Palettes); `Shift+Tab` hides the menus.
- **Moving the Tool palette:** drag it by its grip like any palette:
  to a side for a column, to the canvas's top or bottom edge for a row,
  into the top row beside the command bar (each takes its share, and
  what does not fit waits behind a "more" button), onto Sub Tool's top
  or bottom quarter to stack above or below it, or onto its middle to
  become a tab beside it. Its buttons reflow to the shape they get, the
  colors last. Window, Workspace, Reset puts it back. Alt+, and Alt+.
  (Previous Tool, Next Tool) step through its tools, wrapping round, as
  does the mouse wheel over it; Shortcut Settings changes the keys.
- **Buttons from the palettes:** drag a tool from the Tool palette, a sub
  tool from the Sub Tool palette, or a color from a color set or Color
  History straight onto the command bar or Quick Access, and it becomes
  a button there that picks it (Command Bar Settings adds the rest).
- **Quick Access at the pointer:** hold `Q` over the canvas and the
  first eight buttons of the Quick Access set showing open in a ring
  around the pointer, each the same short way off. Move (or flick)
  toward one and let go of `Q` to run it; let go in the middle, or press
  Esc, to close it. While it is open a click or a pen tap on a button
  runs it, `1` to `8` run the button of that number, and a click away
  closes it. Near an edge the ring moves in so all of it shows. Run
  from the command palette it stays open until you click. Shortcut
  Settings gives it another key; a pen's side switch can be set to that
  key in the tablet driver.
- **Notices** (Copied, a file saved, an export running) stand in the
  canvas's view, never over a palette or the Timeline, and never take a
  click from what lies under them: only their own buttons can be
  pressed, and a notice fades while a stroke or a drag passes over it
  (a pointer that only rests on it keeps it solid and its time stopped).
- **Button tips:** every button that runs a command (the command bar,
  Navigator, Timeline, Sub Tool palette, New and Open on the empty canvas)
  names itself and the key that runs it when the pointer rests on it, as
  Shortcut Settings has the key now.
- **Shortcuts:** Sue Paint uses Clip Studio Paint's default keys: the tool
  letters (`P`, `B`, `E`, `G`, `M`, `W`, `I`, `K`, `H`, `R`, `/` and the
  rest), `,` and `.` for the previous and next sub tool, `[` and `]` for the
  brush size, Shift and drag for a straight line, Ctrl, Alt and drag to size
  the brush (the outline and its size stay where the drag began; Shift
  sizes ten times finer), Shift and Space to turn the view, Ctrl and Space or Alt and Space
  to click-zoom, Ctrl, Shift and click to pick the layer under the pointer,
  and the usual menu keys (`Ctrl+T`, `Ctrl+U`, `Ctrl+G`, `Ctrl+E`,
  `Shift+Del` to fill and so on). Keys for things Sue Paint cannot do yet say
  so. `F1` or `Alt+I` lists them all. After `[`, `]` or the wheel changes
  the brush size, the outline and the size show at the pointer for a
  moment. Reduce Opacity and Increase Opacity step the tool's opacity by
  5 percent and show it there too; in Clip Studio they are `Ctrl+[` and
  `Ctrl+]`, which move layers in Sue, so they have no key until you give
  them one in Shortcut Settings (the command palette runs them). Picking a
  color (the Eyedropper, Alt and click, a right-click) shows a ring round
  the pointer: the color under it above, the one you had below; Esc
  before letting go keeps the one you had. Over a handle of the transform
  box, the camera frame, the light table's box or a puppet pin, the
  handle lights up and the cursor says what a drag does; a pen reaches a
  handle within 12 points of it, a finger within 22. In Sue Paint `Tab` belongs to the
  palettes, so `Ctrl+Enter` (or the search button on the command bar) opens
  the command palette.
- **Tabs** show a dot when a picture changed since it was opened or saved.
- **Starting and ending, color jitter:** under Tool Property, the start and
  end of a line can be in pixels, a share of the line, or a fade by a
  length, thinning the line, fading it or both, longer when you draw fast.
  Color jitter changes the color of every dab (brushes that stamp) or of
  each whole stroke.
- **Transform** (Ctrl+T, Ctrl+Shift+T, Edit, Transform): the selection,
  the whole layer, every layer of the current folder or the layers picked
  together, in a box. Drag a corner to scale (Shift frees the shape, or
  keeps it when Keep aspect ratio is off), an edge to stretch, inside to
  move and outside to turn around the cross in the middle: drag the cross
  anywhere, or put it on a corner or an edge from the bar. Ctrl on a
  corner moves that corner alone. The bar over the canvas also picks the
  mode (Scale/Rotate, Scale, Rotate, Free Transform, Skew, Distort,
  Perspective), keeps the original under it, and takes the size, angle and
  place as numbers. **Mesh Transformation** lays a lattice of as many
  points across and down as you ask for; drag them to bend the picture.
  Enter keeps it as one undo step, Esc puts everything back.
- **Vector layers** (Layer, New Layer, Vector Layer, or the button beside
  New Raster Layer): lines drawn on one are kept as lines. The eraser's
  **Vector** setting decides what it takes: only where it touches, the
  piece of a line up to where it crosses other lines (the Vector eraser
  does this, so cleaning up crossing lines is one tap), or whole lines.
- **Object** (O): click a vector line to pick it (Shift picks more), drag
  to move it, Delete to remove it. **Select layer** picks the layer under
  the pointer.
- **Select layer** (the Object tool's sub tool, or Ctrl+Shift+click from
  any tool) works like a selection tool on layers: click to pick the
  topmost layer painted there, or drag a box to pick every layer painted
  in it. Shift adds to the layers picked, Alt takes away, Shift and Alt
  keeps only the picked ones hit. Only paint that shows counts: a layer
  in a hidden folder, at no opacity, hidden by its mask or clipped to
  nothing there is passed over.
- **Picked lines** (Object on a vector layer): draw a loop round several
  lines to pick them all (Shift adds). One box goes round what is picked:
  drag its eight handles to stretch the lines (Mode: Scale, Shift keeps
  a corner in proportion) or to move each corner on its own (Mode: Free
  transform), and inside it to move them; Adjust line thickness when
  scaling widens the lines with the box. Tool Property recolors them
  from the color wheel or a hex code you type (they change as soon as
  the code is whole), and changes their brush size and brush shape (a
  pen, pencil, brush or airbrush sub tool's brush; each line keeps its
  size). The Figure tool's lines, rectangles, ellipses, polylines and
  curves become vector lines on a vector layer, with the sub tool's
  brush. With **Vector magnet** on (pen, pencil, brush and Figure
  tools), the ends of a line you draw on a vector layer join the ends
  of lines near them. Correct Line closes a shape when you drag a
  line's open end onto its other end. With several layers picked (Ctrl+click adds one, Shift+click a run), the
  Move Layer tool moves them all together and Duplicate Layer copies them
  all, each as one step; the
  Vector eraser erases on every picked vector layer at once. Fill's **Fill up to
  vector path** fills in under vector lines to their middle. Layer,
  **Update Lines to New Brush Engine** moves a layer's lines to the new
  brush engine in one step; lines with a flick or post correction stay as
  they were until the new engine draws those.
- **Correct Line** (Y), on vector layers: drag a line's control points to
  reshape it, or add, delete, corner, widen, fade them and split the line
  there; pinch a stretch of line into shape; brush over lines to smooth
  them, join their ends, or make them thicker or thinner; trace over part of
  a line to redraw it, or to give it your pen pressure. **Remove dust**
  clears the little specks left on a raster layer.
- **Folders** (Ctrl+G puts the current layer in a new folder): hide or fade
  a folder and everything in it follows; its arrow opens and closes it.
  Moving a layer up or down past a folder's edge takes it out or puts it in.
- **Masks** (Layer, Layer Mask): hide part of a layer without erasing it.
  Click the mask beside the layer to paint on it: the pen shows, the eraser
  hides.
- **Canvas** (Edit): change the canvas size around a reference point,
  change the image resolution, or crop to the selection.
- **Symmetry:** the Ruler tool's Symmetrical Ruler; everything you draw
  appears on the other side too, or turned around its middle as many times
  as you set. Ctrl+2 turns it off and on.
- **Rulers** (the Ruler tool, and Layer, Ruler/Frame): a **Linear Ruler**
  keeps lines that start near it straight along it, and **Curve**,
  **Figure** (rectangle or ellipse) and **Ruler Pen** rulers keep them on a
  curve you click out, a shape you drag or a line you draw (Ctrl+1 turns
  them off and on); a **Special Ruler** makes every line parallel, run toward a middle,
  or go round it in circles; a **Perspective Ruler** makes lines run toward
  its vanishing points. Create Perspective Ruler lays one with 1, 2 or 3
  points; or drag along two edges of your drawing that meet in the distance
  and Sue puts a vanishing point where they cross. Drag a point or the eye
  level to move it. Your line picks the direction it starts in, and stays
  exactly on it. Delete Ruler takes them away, Show Ruler hides them, and
  they are saved with the picture.
- **Text on Curve** (the Text tool's second sub tool): draw a curve, then
  type, and the words follow it, each letter turned with it; more lines
  follow it further down.
- **Ruby** (furigana): while typing, select some words, type their
  reading in Tool Property' Ruby field and press Enter (or Set ruby). The
  reading sits small over them, or to their right in vertical text, and
  stays with them as you type around them. Remove ruby takes it away.
- **Smart Shape:** hold the pen still for a moment at the end of a stroke
  and it becomes the clean shape you meant: a straight line, an arc, an
  ellipse or circle, or a polygon such as a rectangle or triangle. Lift the
  pen to keep it. Until then, moving the pen reshapes it the way Clip Studio
  Paint does: a line swings on its start, a shape spins and scales about
  its middle. Each pen and brush has it on or off in Tool Property. A slip
  of the hand (a spike in a line, a bite out of an arc) is read past.
  Settings, Sue Paint, Pen and tools has **Hold to create figures** (off:
  the pen never makes a figure by resting) and **Length of long-press**
  (0.1 to 5 seconds, 0.7 to begin with).
- **Text** (T): click and type right on the canvas, as in Clip Studio
  Paint, with a caret that follows the words; Enter starts a new line and
  Esc, Ctrl and Enter, or another tool keeps them as one step. Tool
  Property sets the font (any font on your computer), size, across or in
  vertical columns, centered, letter spacing, line spacing and how lines
  line up (start, middle or end), also for words being typed. Click inside
  a balloon and the words sit in its middle. Click the words again to type
  into them where you clicked.
- **Tone Curve, Levels, Color Balance, Gradient Map** (Edit, Tonal
  Correction): shape the curve by dragging its points, with a live preview.
  With other layers picked too (Ctrl+click in the Layer palette, or Layer,
  Change Selected Layer, Select All Layers), a tonal correction changes
  them all at once, as one step to undo.
- **Grayscale** (Edit, Tonal Correction): one click turns the layer, and
  every other layer picked with it, into grays of the same brightness,
  transparency kept and, with a selection, only inside it. One step to
  undo.
- **Correction layers** (Layer, New Correction Layer): the same corrections
  as a layer that changes everything under it while leaving those layers
  alone. Hide it or lower its opacity to weaken it, and double-click it to
  change its settings.
- **Fill that stays inside:** the fill bucket's **Close gap** keeps the paint
  inside lines with small breaks, and **Area scaling** spreads it a little
  under the lines so no white edge is left. **Close and fill** fills by
  drawing round instead of clicking: every area inside that the lines close
  off fills at once, and the Figure tool's **Lasso fill** fills whatever
  you draw round.
- **Fill by dragging, on frames and masks:** drag the fill bucket across
  the picture and every area the drag crosses fills, as one undo step;
  the lines crossed on the way are left alone (only areas like the one
  the drag started in fill). In an animation, fills and Auto Select see
  only the cels of the frame shown. While a layer's mask is edited,
  fills, gradients and Edit, Fill go to the mask: any color shows the
  layer there, the transparent color hides it. With the transparent
  color they clear instead of painting.
- **Shrink selection:** the Selection area tool's seventh sub tool. Draw
  round a drawing, roughly, and the selection shrinks to the drawing,
  keeping the holes it closes in.
- **Blend** (J): Blur softens, Finger Tip smudges the colors along your
  stroke, and Liquify pushes the drawing along, swells it, pinches it or
  twirls it under the brush. **Copy stamp** copies one part of a layer to
  another: Alt and click where to copy from, then paint.
- **Blenders:** the Blend tool also has Blend (smooths the colors under
  it into each other), Painterly blender (drags the paint in strokes that
  keep their marks), Wet bleed blender (bleeds colors together thinly),
  Textured blender (blends, broken up by the paper's tooth) and Soothing
  watercolor (a gentle wash). None lays a color of its own; on a layer
  mask they soften it as Blur does. Liquify has a Hardness: how far out
  from the middle it moves the picture whole.
- **More erasers and Tone scraping:** Multiple layers erases every
  shown, unlocked layer at once, as one undo step; Snap eraser takes a
  vector line away up to where it crosses another; the Airbrush's Tone
  scraping takes a screen tone away in dots.
- **Paper, watercolor edge and dual brush:** in Sub Tool Detail a brush's
  Texture can be none or one of Sue's papers (grain, canvas, cold press,
  rough), laid at a scale, turned, brighter or darker, with more or less
  contrast, inverted, emphasized where the stroke is light, in a texture
  mode, and on every dab or on the whole stroke. Watercolor edge gives a
  brush a darker rim (range, opacity, darkness, blurring width, and
  whether it is made only when the pen lifts); Dual brush lays the
  stroke through a second tip. Open a row's eye to see it in Tool
  Property too. Oil paint and the other mixing brushes carry the paint
  they pick up: white dragged out of black goes gray and takes the black
  along. A quick mouse draws smooth curves, and every stroke ends in a
  clean point or a clean round end.
- **Values you drag or type:** every number with a range is one bar
  with its number inside: drag it sideways and it moves from where it
  was (Shift for fine steps, Ctrl for round ones), click it to type, or
  type a small sum (`1920/2`, `*2` to double, `+10` to add). Ctrl+click
  or its right-click menu puts it back to its default, marked by a tick:
  a tool's row to the sub tool's initial setting, a layer's opacity to
  100 %, a filter's slider to what the dialog opened with. The rotation
  dial goes back to 0 degrees and the zoom knob to 100 % the same way,
  or with a double click on the ring. The unit stands after the number
  (degrees for every angle), never in the name. Ctrl with the wheel
  steps the value under the pointer while the wheel alone keeps
  scrolling. A number never shows cut off: it drops its decimals or its
  unit first. A layer has one opacity control, its bar.
- **Every brush setting, in its place:** Sub Tool Detail sorts a brush's
  settings into Brush Size, Ink, Anti-aliasing, Brush Shape, Brush Tip,
  Spraying Effect, Stroke, Texture, Watercolor edge, Dual brush,
  Starting and Ending, Erase, Color Jitter, Correction and Anti-overflow,
  with every slider, field and list lined up in one column. A brush has
  its own blending mode; a mixing brush its amount and density of paint,
  color stretch and blur. Its tip is round or a strip of pictures you
  pick from your brush tips, searching by name or tag, made thinner in
  one direction, flipped, and with a density of its own. The Spray
  sprays particles of a size, number, spread and direction you set, and
  keeps spraying while the pen holds still if you ask it to. Gap
  presets space the dabs; Sharp angles, post correction by speed, by
  scale or as Bezier curves, and Enable snapping shape the line; an
  eraser can erase every layer; anti-overflow keeps the paint inside a
  reference layer's lines. Save all settings as default keeps a sub tool
  as it is (Reset brings it back), and brush shapes you register, in a
  brush file you can share.
- **Selection pen and tones:** the Selection pen has hardness, density
  and stabilization; tones in Layer Property also come in ellipse, heart
  and flower dots, and Noise has a grain size and a factor.
- **Register Material** asks where to keep the picture, its search tags,
  whether it is also a brush tip and a paper texture, and how it pastes:
  scaled, tiled over the canvas, its layer at the top or above the
  current one.
- **Puppet warp** (Edit, Transform): click to put pins on a layer, drag one
  and the drawing bends around the others while keeping its shape; a part
  of the drawing that does not touch another bends only by its own pins.
  Shift and click picks several pins to move together, the ring round
  picked pins turns them and what is under them, Alt and click takes a pin
  away and Delete the picked ones. The bar has Keep original image, Show
  mesh, Click to add pins, Pick several pins, Correct pin rotation,
  Expansion and the interpolation. OK (or Enter) keeps it, Cancel (or Esc)
  does not.
- **Comics and manga:** File, New, Comic makes a story of pages, bound on the
  right for manga or on the left. The Story menu adds, inserts, duplicates
  and deletes pages and steps through them, and the **Page Manager** shows
  them side by side as spreads: click one to choose it, double-click to open
  it, move it earlier or later. Export All Pages saves every page. File,
  Import, **Batch import** brings every picture in a folder in, one a page
  in name order, such as a stack of scans. File, Import, Image lets you
  choose several pictures at once, and several dropped on the canvas
  together count the same: Sue Paint asks whether they become separate
  layers, the frames of a new animation folder or separate canvases, and
  brings them in by name the way people count (img2 before img10), as
  one step to undo. Story, Change Story Information
  numbers the pages (the folio), at their outer corners or centered, and
  sets whether page 1 starts alone or facing page 2.
- **The Page Manager and the bound book:** the Page Manager is part of
  the canvas area. It shows the spreads, read from the bound side, or
  (View, Webtoon columns, or Webtoon Reading Direction) the pages down
  columns. Double-click a page, or pick it and press Enter, and the page
  opens with the pages in a column beside it; the button at its top
  fills the area again. Drag a page onto another's place to move it.
  Right-click a page for everything the Story menu does to it, ending
  with **3D Preview for Binding**: the story as a printed book, cut at
  its bleed, the pages bending up from the spine. Zoom with the wheel or
  the buttons and turn the pages with the arrow keys.
- **Panels, balloons and effects:** Layer, New Layer, Frame Border Folder
  lays out panels with gutters; what you draw on layers under it shows only
  inside the panels. The Frame Border tool draws more panels, or divides one
  when you drag a line across it. The Balloon tool's sub tools, as in Clip
  Studio Paint, draw ellipse, rounded rectangle, cloud (thought) and flash
  (shout) balloons, curve and polyline balloons (click the corners, then
  Enter or click the first corner again), balloons in any outline with the
  Balloon pen, tails, and a thought balloon's trail of bubbles; touching
  balloons and tails join into one outlined shape. The Frame Border tool's
  Polyline frame makes panels of any shape the same way, and the Object
  tool on a frame border layer drags a panel's corner or the whole panel.
  Click a panel with the Object tool to pick it (Shift picks more):
  Layer, Ruler/Frame, **Divide Frame Border Equally** cuts it into panels
  across and down with the gutters you set, and **Combine Frames** makes
  the panels picked one. On a story's page a Rectangle frame snaps to
  the page's default border. A new balloon layer lines its balloons in
  the color you draw with and fills them with the other one.
  The Figure tool's Saturated Line (drag the clear middle) and Speed Line
  (drag the direction) each draw on an effect line layer that stays
  editable: the Object tool drags its ends, and Tool Property sets how many
  lines, how wide, a new scatter and the drawing color. Filter, Render has focus lines, speed lines and screentone, and
  Layer, New Layer, Tone makes a layer of tone.
- **Frames, balloons, text and rulers in Tool Property:** a frame drawn
  with the Frame Border tool lands in a frame folder of its own, masked to
  the panel, holding a paper background, a layer to draw on and the
  border (How to add can put it on the frame border layer instead); the
  Frame pen draws a frame round freehand, and Frame Border Division keeps
  the gaps across and down you set. Balloons take their Line
  color and Fill color from the drawing color, the other color or one of
  their own, and Edge line off draws them with no edge; a balloon of other
  colors gets a layer of its own. The Text tool's Style row makes words
  bold, italic, underlined or struck through (a font with bold and italic
  faces uses them). The Figure tool's rectangle, ellipse and polygon have
  Line/Fill, Roundness of corner and Aspect, and its saturated and speed
  line groups hold scattered, dense, dark, burst and rain lines whose
  count, length, curve, grouping and spread you set. The Ruler tool's
  Guide lays a level or upright guide strokes follow; Create at editing
  layer off lays a ruler on a layer of its own; the linear ruler can
  carry scale marks and the curve ruler can be a Bezier curve. In the
  Layer palette's ruler drop-down, Link Ruler to Layer moves the rulers
  with their layer and Link Guide to Ruler shows guides only where the
  rulers show. Correct Line's Pinch can hold the far end, add a control
  point and connect lines, Redraw can leave its end free, connect and
  simplify, and Fill leftover and Select garbage join Remove dust.
- **Animation:** File, New, Animation (or New Animation Cel on any picture)
  starts a timeline. The Timeline palette, laid out as Clip Studio Paint's,
  makes folders and cels, plays and stops (with loop), steps frame by frame
  and zooms; each folder's row shows its cels as pictures, every other
  second is a lighter band and the current frame is a red bar. Edit
  Timeline sets the frame rate and length. Click a frame to go there; double-click to show the current layer from
  there. Onion skin shows the drawing before in blue and after in green;
  Onion Skin Settings choose how many, their colors and how faint they
  get. The **light table** (Animation, Light Table, or the Animation Cels
  palette) shows other layers under the cel you are drawing, to trace
  from: pick the layer, then Register Selected Layer. The Light table
  tool moves what it shows without changing the layers: drag inside to
  move, a corner or an edge to scale, the handle on the stalk to turn
  around the centre of rotation, and Alt and drag to put that centre
  somewhere else.
  The Animation Cels palette lists the cel you are drawing first, then
  every layer on its light table and on the general one, each as a row
  with an eye, its picture, its name and how it shows ("100 %  As the
  light table"). The eye takes a layer off the light table for a while
  without removing it; click a row and set its own opacity and colors
  (as the light table, its own colors, or the light table's color) at
  the palette's foot. Drag a layer from the Layer palette onto the
  palette to register it there. Window, Animation Cels docks it beside
  the Layer palette so both stay in sight.
  Each **animation folder** is a folder in the Layer palette, with a
  strip of film for its icon, and its cels sit inside it, indented and
  folded away with it, as in Clip Studio Paint. New Animation Cel puts
  the cel in the folder you picked (or the one your cel is in). Drag a
  layer onto the folder to make it a cel; drag a cel out and it leaves
  the timeline. A layer that comes to be in an animation folder (imported or dragged there) shows on the timeline at once, from
  the frame shown. To put a layer you already have on a frame, drag it
  from the Layer palette onto that frame of the folder's row, or right
  click the frame and choose **Place Layer Here**. Animations made with Sue 0.0.74 or earlier get their
  folders the first time you open them; Undo takes that back.
  File, Export Animation saves an animated GIF, an animated sticker
  (APNG), an animated WebP, a movie or every frame as a picture.
  Animation, Timeline, **Exposure Sheet** shows the timing as a table, a
  row a frame and a column a folder: a cel's name where it starts, x for
  a blank, | where the one before holds; click a cell to change it. File,
  Export Animation, Exposure Sheet saves it as a CSV file to send or edit,
  and File, Import, Exposure Sheet reads one back.
- **Brushes you downloaded:** Add from downloads at the bottom of the
  Sub Tool opens a file you downloaded and makes its brushes sub tools
  of the tool out: Clip Studio Paint sub tools (.sut), Photoshop brushes
  (.abr), GIMP brushes (.gbr, .gih) or a picture. Size, opacity, spacing,
  spray, ribbon and turn come along; colored tips keep their colors, and
  a brush of several pictures uses them in turn. They are kept for next
  time.
  A Clip Studio Paint sub tool without a picture tip (a round pen, an
  airbrush) comes in too, painting with its own settings.
- **Decorations:** the Decoration tool lays shapes instead of a line.
  Stars, Hearts, Sparkles, Snow, Flowers and Bubbles scatter about the
  stroke at random sizes and turns; Leaves, Chain, Lace, Stitches, Dotted
  line and Dashed line run along it and turn with its curve. Tool Property
  sets how each shape turns, how far it scatters and how much its size
  and turn vary, for any brush with a shape. **Turn with pen tilt** turns
  each shape the way your pen leans, so a flat or chisel tip follows your
  hand as a real one would; with the pen upright, or a mouse, the shape
  turns along the line if that is on, and otherwise stays as set.
- **3D drawing figures:** Layer, New Layer, 3D Drawing Figure puts a
  posable figure on a 3D layer: a smooth body with the guide lines of an
  artist's mannequin. With the Object tool, drag a hand or a foot and
  its arm or leg follows; drag any other part and it follows the pointer
  (Shift twists it); drag anywhere else to turn the camera. The joints
  show as dots, the one you are posing lit, with three rings round it
  that turn it about one axis each. Tool Property has **Model** (male or
  female body, left or right hand, head, or **Import 3D file**), the
  poses, Flip pose, Reset pose and Reset part, **Joint angle limits**,
  **Pin joint** (a pinned hand or foot stays put while you pose the
  rest), the picked joint's Bend, Twist and Swing, and the **Hand
  setup**: a pad that opens the hand, makes a fist or folds the fingers
  flat, with a spread slider and a lock for each finger. A figure keeps
  to the ground when it sits or crouches (**Keep on the ground**).
  Drag the hips and the whole body moves: pinned hands and feet stay
  put and their limbs bend to reach, and a figure that keeps to the
  ground comes down on bent knees. With the hips picked, three arrows
  beside the rings move the body along one axis each; drag the spine
  or the chest to lean the trunk; Ctrl and drag bends and swings the
  hips. Joints keep their volume as they bend, and a twist runs along
  the whole limb. **Face** shapes the head and face part by part (with
  **Age**, **Face age** and **Drawn style**), wears an **Expression**
  or mixes several, and **Gaze across** and **Gaze up** turn the eyes.
  A model from a file shows its own colors and pictures (or plain gray,
  by **Show its colors and pictures**), has a slider for each of its
  morph targets, and keeps to **Joint angle limits** only when its own
  tick is on.
  Convert to Lines and Tones makes line art from the pose to draw over;
  Convert to Vector Lines and Tones makes those lines strokes you can
  reshape with the vector tools.
- **3D Tool Property:** with the Object tool on a 3D layer, Tool
  Property is in sections. **3D object**: drag its buttons to move the
  object, turn it, or slide it along the ground (or focus one and use
  the arrow keys); pick an angle such as Facing back or Lying face up;
  set its turns, position and Object scale; **Put on the ground**, and
  reset its angle, position or scale. **Camera**: drag buttons turn,
  move and bring the camera nearer, beside the view presets and
  sliders, and **Manga Perspective** makes what comes toward you
  larger. A drawing figure adds **Body shape**: Male or Female, Height,
  Head to body ratio (with **Adjust head to body ratio with height**),
  a body part and the **body shape chart** (thin to fat across, less to
  more muscle up), **Initialize**, and **Register body shape**, which
  keeps it in the Material palette's Body shapes. **Body shape by
  part** has a slider for each part: head width and length, neck,
  shoulders, chest and bust, torso, waist, hips, arm and leg length and
  width, hand size, finger length and thickness, foot size, and for the
  hands **Veins** and **Tendon and knuckle prominence**, and for a body
  **Anatomical detail** (off unless ticked: the body is a smooth
  mannequin, without nipples or a shape between the legs). **Light
  source** has the light's height and **Shadow on the floor**. Every
  drag is one step to undo.
- **3D hands and heads:** Layer, New Layer, **3D Hand** and **3D Head**
  pose the same way: drag a finger joint to curl it, or the neck or jaw
  to turn, tilt or open the mouth. The hand is a detailed model with
  knuckles, tendons, veins and nails, left or right. Sue has sixteen
  hand poses (a fist, pointing, a peace sign, thumbs up, holding, OK,
  pinch, claw and more) and twenty body poses; a hand pose dropped on a
  body closes its hands (the one whose arm is picked, or both). The
  head's poses are front,
  three-quarter, looking up or down, turned, tilted and an open mouth for
  the head. **Register pose as material** in Tool Property keeps any
  pose in the Material palette's Poses, with a picture of it; double-click
  one to pose the figure, hand or head you have picked, or to add a new
  one in that pose.
- **Pose scanner and Hand scanner** (Tool Property, with a 3D drawing
  figure or a 3D hand picked): choose a photo of a person or a hand, and
  the figure or hand takes the pose it shows, turned to face you as the
  photo did, in one step you can undo. The first time, Sue downloads the
  model that finds the body (MoveNet, 9 MB) or the hand (MediaPipe,
  4 MB) into its models folder; after that it works offline, on the
  computer itself. A whole person, clearly lit, scans best; arms and
  legs pointing at the camera are guessed from how short they look.
- **Hand scanner (camera)** (Tool Property, with a 3D hand or a 3D
  drawing figure picked): hold a hand up to your camera and the hand on
  the canvas follows it, live. The dialog shows the camera's picture
  with your hand boxed and its bones drawn, and beside it the 3D hand as
  it is posed. Hold your palm toward the camera, about an arm's length
  away, in good light. **Pause Capture** holds the picture and the pose
  still so you can put your hand down and look; the camera chooser
  switches cameras; for a hand figure, **Turn the whole hand too**
  decides whether the hand turns as yours does or only its fingers
  follow; for a drawing figure you choose its left or its right hand.
  Sue tells a left hand from a right one by itself; if it guesses wrong,
  say which under **Your hand**. **OK** keeps the pose as one step you
  can undo; **Cancel** puts the hand back as it was. The camera is on
  only while this dialog is open; its pictures are looked at in the
  computer's memory and are never saved and never sent anywhere. The
  first time, the dialog asks to install the **Hand tracking** package
  (7.6 MiB, see Settings, Packages); after that it works offline. If the
  camera cannot be used, the dialog says why (none found, in use by
  another program, not allowed by Windows' privacy settings, unplugged)
  and offers Try Again. Windows only for now.
- **3D layers:** Layer, New Layer, 3D Layer puts a cube, sphere, cylinder,
  cone, plane, prism or pyramid on the canvas, and File, Import, 3D Data brings in an OBJ
  model. With the Object tool (O), drag to turn the camera, Shift and drag
  to move it, Ctrl and drag to come nearer; Tool Property sets the camera
  (or picks Front, Back, Left, Right, Top or Bottom), the light, its
  intensity, ambient light and cast shadows, the light following the
  camera, fog rising from the foot, whether it draws shaded, as line art
  or both, and the lines' color and opacity. Layer, Convert to
  Lines and Tones makes clean line art and tone from it to draw over.
- **New:** File, New is laid out as Clip Studio Paint's, with its six
  projects as tabs: Illustration, Webtoon, Comic, Fanzine (A5 pages), Full
  comic and Animation, each starting at its usual size. The settings used
  less often (animated illustration, template, timelapse) are under More.
- **Webtoons:** File, New has a tall Webtoon canvas, and File, Export
  Webtoon cuts it into numbered pictures at the height and width you
  choose, ready to upload.
- **Sound for animations:** File, Import, Audio puts a sound on the
  timeline from the frame you are on. It plays along when you play the
  animation; drag its bar to move it, and right-click it to mute or delete
  it.
- **Timeline:** Animation, Timeline, Change Frame Rate changes the frame
  rate and length without moving your keys; Export Animation, Animation Cels
  saves every cel as its own picture.
- **Line art from photos and scans:** Filter, Line Extraction turns a
  picture into clean black lines; Convert to Lines and Tones also makes its
  shading into screentone, each on a layer of its own.
- **PDF and EPUB:** File, Export as PDF or Export as EPUB makes a book of
  every page of your comic (manga read right to left), or of one picture.
- **More color palettes:** **Intermediate Color** blends four colors you set
  at its corners, and **Approximate Color** shows the shades near your
  color, as in Clip Studio Paint.
- **Layer comps** (Layer, Layer Comps): set your layers as you want them
  (which show, how strongly, how they blend), then New Layer Comp keeps
  that as a named version, such as day and night or with and without the
  background. Choose one and Show to see it again (or double-click it);
  Update, Rename and Delete it; File, Special Export, Export layer comps
  saves each as its own picture.
- **Reference layers** (Layer, Layer Settings, Set as Reference Layer): the
  fill and auto select can look only at them, so you fill on one layer
  between the lines of another. **Rasterize** turns a vector layer into an
  ordinary one, and File, Special Export, **Export vectors** saves the
  lines of the visible vector layers as an SVG drawing, as wide as you drew
  them.
- **Selections:** the Selection tool also has **Polyline**, **Selection
  pen** and **Erase selection** (paint what to select or leave out). The
  Select menu grows, shrinks and softens a selection, selects by color,
  keeps a selection as a layer and takes it back, and has **Quick Mask**
  (paint the selection in red, then turn it back). A bar of handy buttons
  (the Selection Launcher) sits under every selection, as in Clip Studio
  Paint: Deselect, Crop, Invert, Expand, Shrink, Delete, Delete outside,
  Cut and Paste and Copy and Paste (to a new layer in the same place),
  Scale/Rotate, Fill and New Tone. Its last button, Selection Launcher
  Settings, adds any command of the menus (search for it by name), moves
  and takes off buttons, adds separators and restores the default; the set
  is kept in a file you can share.
- **Layer Property effects:** give a layer a **Border effect** (an outline
  of any thickness and color round what is on it), a **Tone** (halftone
  dots at the frequency and angle you choose), a **Layer color**, or show it
  in gray or monochrome (**Expression color**). The drawing itself is not
  changed, so effects can be turned off again.
- **Right-click** a layer for the layer menu, a sub tool to duplicate,
  delete or reset it, a canvas tab to save or close it, a material to paste
  or delete it, or a swatch to add, replace or delete a color. On the canvas
  a right-click picks a color, as in Clip Studio Paint.
- **Materials** (the Material tab beside Color Set, or Window, Material):
  screentones and patterns ready to use, your own pictures and your brush
  tips. Double-click one to put it on a new layer (tones and patterns in
  your drawing color). Edit, Register Material, Image keeps the current
  layer there for every project. Settings
  can keep them in a folder of your choice.
- **Camera folder** (Animation, New Animation Layer, Camera Folder): the
  layers in it are filmed by a camera that can move, zoom and turn over the
  timeline. With the Object tool (O) on it, drag its red frame (inside to
  move, a corner to zoom, outside to turn) or type its position, scale and
  rotation, and add a keyframe; between keyframes it glides. A keyframe's
  mark on the Timeline drags to another frame. Playback and exports show
  the animation through it. Tool Property lists Position X and Y, Scale,
  Rotation, Center of Rotation X and Y and Layer Opacity, each with a
  diamond key button beside it: press it to key that value alone at the
  frame shown (it fills while the value is keyed there), press it again
  to take that key away. A value you type or drag is keyed when you let
  go.
- **Edit Track, more:** Animation, Edit Track, Assign Multiple Cels...
  shows a run of cels from a frame: type their names (or 1-6 for six
  numbered cels), how many frames each shows and how many times the run
  goes. A name with no cel yet leaves its frames empty with the name
  grayed on the timeline; Create All Supported Cels makes those cels in
  the folder and shows them there. Edit Layers with Active Keyframes
  lets you draw on a layer whose keyframes are on: the stroke lands
  where the layer shows at that frame. The Timeline's ruler goes on left
  of frame 1 (0, -1 and on, shaded) when you pan there, and in-between
  marks sit with the track labels in the strip at the top of a track.
- **Timelapse** (File, Timelapse, or Record timelapse in New): while it
  records, Sue keeps a picture of the canvas after every change. Export
  Timelapse makes a video (MP4 where Windows has an encoder, AVI, or a
  GIF) of how you drew it, fitted to the length you choose or with every
  frame, in the shape you choose (the canvas's, 16:9, 9:16, 1:1, 4:5 or
  4:3, the drawing fitted on white). Its dialog plays a preview of the
  video first, at its speed and in its shape.
- **Exports in the background.** Movies, image sequences, animated
  pictures, cels and timelapses are made while you keep working: a
  notice at the bottom shows how far each is, with Cancel (which leaves
  no file, not even part of one). What is exported is the picture as it was when you started the
  export; what you draw meanwhile is not in it. When it is done the
  notice says where the file went and offers Show in Folder. Quitting
  while one runs asks first: Keep Exporting, or Stop and Quit.

`Ctrl+N` makes a new canvas: pick a preset or a paper size, a unit, a
resolution (type any, or pick a common one from the field's list) and a
paper color. The dialog opens with the last canvas you
made (its kind, size, resolution and the rest), so `Ctrl+N` then `Enter`
makes the same canvas again. `Ctrl+O` opens a PNG, JPEG or JPEG XL picture,
and File, then Export Single Layer, saves your picture as one again. **Save
As** (`Ctrl+Shift+S`) asks for a type too: a Sue project keeps every layer,
and PNG, JPEG XL, JPEG, WebP, TIFF, BMP, TGA, GIF or QOI saves the picture
flattened. Both
use your system's own Open and Save windows, showing only the pictures Sue
Paint can read. `Alt+I`
lists every shortcut as you have set it, and **Change Shortcuts** takes you
to Settings to set them.

Your pictures are part of your project: `Ctrl+S` saves them with everything
else, and every stroke can be undone with `Ctrl+Z`. File, **Sue START**
(or the Sue menu's Sue START) leaves Sue Paint; your pictures wait for you there
the next time you open it.

Each open canvas is a tab over the canvas. Drag a tab along the strip to
change the order; drag it down out of the strip to give that canvas a
window of its own, which you can move to another screen (Window, Canvas,
**Canvas in Its Own Window**, the tab's right-click menu and the button at
the end of the status strip do the same). Click in that window to work on
its canvas; close it to put the canvas back in the tabs. Drop a picture
file on the canvas to add it as a new layer; drop it on the tabs to open
it as a canvas of its own.

Going in and out is instant: opening Sue Paint shows its page and palettes
at once, and leaving shows Sue START at once.

**Materials, templates and file objects.** The Material palette has a
row of buttons, one per folder (Tones, Patterns, Effect lines, Balloons,
Templates, Poses, 3D backgrounds, 3D objects and your own pictures and
brush tips); Window, **Material Folders** opens the palette at each.
Everything in it Sue Paint brings is of its own making: drag a tone, a
pattern or focus lines over the canvas, a balloon (white inside) where it
goes, a room or a chair as a 3D layer (a room, street or corridor shows
from inside, at eye height, ready to draw over), a pose onto the figure
you want posed. Edit, Register Material, **Template** keeps the canvas's layers as
a template (a `.clip` file you can share), and File, New's **Template**
row starts a new canvas with one. Layer, New Layer, **File Object** shows
a picture file on a layer; **Update File Object** shows it as the file is
now, and Rasterize makes it a layer to draw on.

**Seeing your work as readers will.** Layer, Layer Settings, **Display
Palette Colors on Canvas** shows each layer's drawing in its palette color
(only on screen), and **in Parent Folder** shows a folder's colors on its
row. View, **Webtoon Display Settings** marks where each screen of a
phone, tablet or desktop ends down a webtoon, and View, **Fit Width**
fits the canvas's width to the window. Preferences' **Adjust density**
makes the interface color darker or lighter; text always stays readable.

**Auto Actions that remember your hands.** While an action records, a
layer you drag in the Layer palette and the strokes you draw are kept as
steps too, and a step keeps the settings its dialog had when you
recorded it. The second box of a step shows its dialog while the action
plays: the action waits for you to press OK, and Cancel stops it.

---

## Projects: one file for everything

Press `Ctrl+S` to save your work as a **project**, a single `.sue` file. It
holds everything you made in every studio and tool: your documents, pictures,
sounds and whatever else, and how they are linked. The first time, Sue asks
where to save (your system's own Save window); after that `Ctrl+S` just
saves. The Sue menu's Project, Save Project As picks a new file. Open a
project like any other file (Open File, `Ctrl+O`, or drop it on the window)
and everything comes back exactly as you left it.

A few things make projects safe to keep for years:

- **Nothing is lost.** If a project holds something this copy of Sue cannot
  show yet (made by a newer Sue, or by a feature you have not installed), Sue
  keeps it untouched and saves it back as it was. A project saved by an older
  Sue, with its infinite canvas, still opens: everything in it comes back,
  and the canvas layout is kept in the file as it was.
- **Links survive.** Everything has a permanent name inside the project, so a
  clip on the timeline, a picture on a page or a link in a note still points at
  the right thing after you save, reopen, copy or paste.
- **Damage is caught.** Each part of the file carries a checksum, so a damaged
  file says so instead of opening wrong.

---

## Not built on purpose

A few things Sue Paint's model program has are left out for good, or for
now, so nobody waits for them:

- **The material store and material downloads.** Sue shows no page of
  another program's material store, has no button that opens it and
  downloads no brush or picture from a link. Brushes, pictures and
  materials that are already on your device are imported instead (the
  Sub Tool palette, the Material palette).
- **Clip Studio account features.** Nothing in Sue signs in to a Clip
  Studio account, so its cloud files and anything tied to that account
  or to Clip Studio's own hardware have no menu item and no settings
  page.
- **Five menu entries no lesson Sue follows uses:** the three Toei
  exposure sheet entries of the Timeline menu, OpenToonz Scene File
  under Export Animation, and Edit, Shading Assist. Sue's own exposure
  sheet, as a CSV file in and out, is there.
- **The desktop layout on a phone, for now.** A phone gets Simple Mode
  and Studio Mode, whose palettes come up as sheets. The layout with
  docked palettes needs more room than a phone has.

The list for engineers, with every other row of Sue Paint's parity, is
`docs/paint-parity.md`.

---

## Where Sue is heading

Sue is meant to grow into the one app for nearly every kind of creative and
technical work: writing, spreadsheets, slides, books, PDFs and notes; design,
photos and video; music, sound and singing voices; 3D and animation; and engineering drawings for buildings,
machines, heating, plumbing and electrics. Many of these are only ideas today, and some
may never ship. What is already in place is the shared foundation they will
all stand on, so that whatever arrives works with everything else: one kind of
project file, one undo history, one way to open and save every format, one set
of presets, and units, colors and timing that every part of Sue agrees on. The
engineers' map of how each idea fits is in `HUMANZ.md` §8.

---

## One app on every device

Sue runs on **Windows, Linux, macOS, Android and iOS**, and you can **try it in
your browser**. It is the same app with the same files and the same tools on
each.

Everywhere it is laid out the same way: the Sue button at the top left with
the menus after it, and Sue START or the workspace filling the page.

- **On a computer**, you work with the mouse and keyboard.
- **On a tablet**, the top bar is taller, so its buttons are easy to tap, and
  a pen gets pressure-sensitive strokes.
- **On a phone**, the top bar is taller still, for your thumb, and Sue
  START shows its cards in smaller columns.

On phones and tablets the on-screen keyboard never covers Sue: when it comes
up, Sue fits itself into the space above it, and takes the whole screen back
when it goes away. On an iPad, a floating or split keyboard leaves Sue as it
is.

**Sue Paint on a phone or tablet** draws in Simple Mode or Studio Mode
(see Sue Paint, above). Palettes come up from the bottom as sheets, one at
a time; tap above a sheet to put it away.

Everywhere, **two fingers** move, zoom and turn the canvas, a quick
**two-finger tap undoes** and a **three-finger tap redoes**, as in Clip Studio
Paint. A pinch never paints and never undoes: if one finger began a line
before the second came down, that line is taken back, and a tap counts only
when the fingers stay still and the view does not move.

**Switching layouts.** Settings, Display, **Interface** chooses Automatic
(the device decides), Desktop, Tablet or Phone. Sue Paint's Window, Interface menu does the same, and on a phone the
row at the top of the menus does too. So a phone can use the full desktop
layout, and a computer can try the touch ones. With a mouse, the wheel
zooms, `Shift` and the wheel turn the canvas, and the middle button or
`Space` and a drag move it, just as two fingers do; `Ctrl+Z` and `Ctrl+Y`
stand in for the two- and three-finger taps.

**Getting Sue.** Each release has a package for every system: for Windows a
setup program (`-setup.exe`, the easiest), the same installer as an `.msi`
(for managed PCs) or a portable zip, for 64-bit, 32-bit and ARM PCs; a
`.dmg` for macOS; FreeBSD; for Linux (Intel, ARM and RISC-V) an AppImage
(runs almost anywhere), a
Flatpak, a `.deb` (Debian, Ubuntu, Mint), an `.rpm` (Fedora, openSUSE), a
`.pkg.tar.zst` (Arch, CachyOS, Manjaro: `sudo pacman -U` it) or a tarball;
one APK for every Android phone and tablet, and a package for iPhone and iPad
to sign with your own Apple account. Sue is not code-signed yet, so Windows
may warn before running a download ("Windows protected your PC"): More info,
then Run anyway; or install it with Scoop (`scoop install
https://github.com/MagiGun/sue/releases/latest/download/sue.json`), which
does not warn. Opening and saving on Android and iOS go through the
system's own picker, which needs no permission.

**Trying Sue in your browser.** Open https://magigun.github.io/sue/try/ in a
recent Chrome, Edge, Firefox or Safari: Sue downloads once (about 5 MB) and
opens with nothing to install. It is the same Sue, with Sue START and Sue
Paint.

- **The layout** follows your device: a computer gets the desktop layout,
  a tablet the tablet one and a phone the phone one. On a phone, turn on
  your browser's Request Desktop Site (or Desktop Site) and reload to get
  the desktop layout. Tablets keep the tablet layout, since their browsers
  ask for desktop sites by themselves. The Sue menu switches layouts too.
- **Opening** a file brings up the browser's own file chooser, or drop files
  from your computer onto the page.
- **Saving** asks where to save in Chrome and Edge, and later saves go to that
  same file. Other browsers save a download each time.
- **Settings and unsaved work** stay in the browser, for this site only, until
  you clear its site data; Sue START offers to recover unsaved work after
  a reload. Files you opened are not kept, so open them again.
- **Typing** works from a keyboard. Input methods that compose text (such as
  for Japanese or Chinese) do not reach Sue yet.

What the browser version leaves out, because a web page cannot do it, or
because it runs as plain files with no server behind it:

- **Your installed fonts.** Text uses the two fonts Sue carries, Inter
  and Hack.
- **Typing on phones and tablets.** The on-screen keyboard does not come up,
  so use a computer to write.
- **Work in the background.** Long jobs make the page wait until they
  finish.
- **Show in Folder and opening other programs.**
- **Files outside the browser.** Sue sees only the files you choose or drop;
  your other files and folders stay private, and anything you do not save
  or download stays only in the browser.
- **Updates and packages.** The page is always the newest Sue from `main`;
  reload to get it.

---

## Built-in package and offline AI manager

Sue has its own **app store**, called the package manager. From it you can add:

- **new tools and studios**,
- **file format support** (codecs: the code that teaches Sue to open a new kind
  of file),
- **looks and themes** (rices, see below),
- **AI models that run 100% on your own device**, for example:
  - voice-to-text transcription,
  - splitting a song into vocals, drums, bass and other instruments,
  - sharpening and enlarging images,
  - local helpers for coding and for understanding pictures.

**No cloud subscriptions and no uploading your files to someone else's
computer.** Everything runs on your machine, and works with the internet off.

Updates are **all-or-nothing**. If an update fails or doesn't work right, Sue
goes back to the version you had, as if nothing happened. Every package is
checked to make sure it hasn't been tampered with before it is installed.

---

## Interactive ricing (`.suerice`)

"Ricing" is the hobby of customizing exactly how your setup looks and feels.
In Sue you can change **colors, the font, the interface scale and every
keyboard shortcut**.

All of it lives in a plain text file ending in **`.suerice`**. You can edit it in
any text editor, but you never have to. Sue reads the file and builds the
controls for it in **Settings**:

- on/off options become **switches**,
- numbers with a range become **value bars**, the number inside the bar,
- colors become **swatches**: click one and a color wheel opens next to it.
  Turn the ring for the hue, pick in the square for how strong and how light,
  (the small button at the wheel's corner turns the square into a triangle
  of lightness and saturation in every wheel, and back again),
  slide the bar for how see-through, or click one of the grays below. You
  never type a color code. Letting go of a drag is one `Ctrl+Z` step,
- short lists of choices become **side-by-side buttons**, longer ones
  **drop-downs**,
- shortcuts become **key caps**, one for each set of keys: click one and
  press the new keys, `×` takes one away and `+` adds another, as many as
  you like. Sue's own shortcuts and every studio's (Sue Paint's, tools and
  brush keys included) are all under
  Keyboard Shortcuts, grouped as each studio's menus are, and the menus
  show what you chose. Every command can get a key, not only those that
  ship with one, and the search finds a command by its name or its key.
  A key that two commands hold is marked on both rows with a button that
  takes it from the other one.

**Appearance** also offers the two ready-made themes, **Gray** (the
default) and **Dark Gray**, that change every color at once, and one
`Ctrl+Z` brings yours back.

Every studio wears Sue's theme: Sue Paint is Gray, the mid grays
painting apps use so your colors read true, while Sue is Gray, and Dark
Gray when you pick Dark Gray. Both are
all black, white and gray: Sue's look stays out of the way of your work. A
color you pick yourself stays; only the tinted colors that very old releases
shipped with are reset to the monochrome default (Sue keeps a copy of your old
file).

A line like this in your `.suerice` file:

```toml
padding = 8   # [2..24] Space inside bars, pills and controls (px)
```

shows up in Settings as a slider from 2 to 24 labelled "Padding", with the
description "Space inside bars, pills and controls (px)" under it. Move the
slider and the file updates. Edit the file and the slider moves the next time
Sue reads it. You can share your `.suerice` file with friends or download other
people's looks from the package manager.

---

## Runs on anything

Sue is built to be **light when it can be and powerful when it should be**:

- When nothing on screen is changing, Sue **draws nothing**, so it uses next to
  no processor or graphics power. Old laptops stay cool and batteries last.
- On phones in battery-saver mode, Sue lowers its frame rate to save power.
- On high-end machines, Sue draws at the full refresh rate of your screen
  (120 Hz and faster) while you paint.
- On computers with two graphics chips, Sue draws with the one your screen is
  plugged into, so an idle window really stays idle. You can pick the other
  chip under **Display & Graphics** in Settings; the change applies the next
  time Sue starts.

Sue picks the right mode for your device by itself. You can always change it
in Settings.
