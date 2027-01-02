# Sue, in Plain English

> "A jack of all trades is a master of none, but oftentimes better than a master of one."

This guide is for people who want to *use* Sue: listeners, writers, artists,
musicians, filmmakers, makers and coders. It has no technical jargon. When a term
needs explaining, it is explained the first time it appears.

> **Where things stand:** This guide describes the experience Sue is built for.
> Sue opens on Sue START. Choose Draw to enter the workspace, or open
> a recent project or a new canvas directly. You can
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

**Sue START** opens the first time you run Sue. Press **Draw** to enter
Sue Paint. If you already have work open, Draw brings you back to the
same canvas. The Sue menu and File menu both return to Sue START.

The **New canvas** choices make common
sizes immediately. For a custom page, choose **New** or press `Ctrl+N`.

**Recent projects** starts with twelve pictures and projects, newest
first. Use **Show more** for older work. Select a card to open it. Press
`Ctrl+F` or tap the search box to find a name, folder or label. Press `Enter` to open the first available match.
The button beside search switches between large pictures and a compact
list. The list opens by default on a small screen. Drop a picture on
Sue START to open it as a canvas. Drop it on a canvas to add a layer.

Use the star on a project to keep it in **Favorites**. The star beside
the heading switches between recent and favorite projects. Press the tag
beside the heading to filter by label. Press a project's tag to edit
its labels. These changes stay on this device. Removing a favorite leaves
the file and the recent list alone.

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
  you change it, and again when you quit) shows
  among the cards too, as **Not saved**. Click it to bring it back. Its
  **x** (or **Discard** in its right-click menu) throws it away at once;
  the notice that says so has **Undo**, which brings it back until Sue
  starts again.
**Open** (`Ctrl+O`) asks for a file. **Recovery Points** lists saved
versions on this device and lets you save one as a separate project.
**Command Palette** (`Tab`), **Settings** (`Ctrl+,`) and **About Sue**
are at the foot of the side bar. On a phone or a narrow window the
icons take less room. Scroll the bar if the screen is short.

To open straight in Paint next time, clear **Show Sue START at launch**.
You can change this again on Sue START or in **Settings**, **General**,
**Open At Launch**.

The arrow keys walk the cards (up and down by a row), `Enter` opens the
one in focus, `Delete` takes it off the list, and the Menu key or
`Shift+F10` opens its right-click menu.
Left from the first column goes into the side bar, where Up and Down
walk the buttons, `Enter` or `Space` presses one and Right goes back to
the cards. With no cards, focus starts on Draw.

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
Public License, version 3 or later, with no warranty. Under it stand the
**Contributors**: everyone who wrote code for Sue, reported a problem or
had an idea, by the name they use on GitHub. **License** shows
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

**Save your things first.** Until 1.0, a new version of Sue may not open
what an older one made. So on a computer Sue asks before it updates, when
there is something of yours to save. **Save and Update** puts a copy into a
new folder in Documents, in Downloads or in a folder you choose, then the
update goes on. **Update Without Saving** skips it. If something could not
be saved, Sue names it and waits for you. **Save My Things** in Settings,
General does the same at any time.

In the folder you find:

- **Projects**: every project Sue remembers (up to the last 100 files you
  opened or saved). Each one is there as the `.sue` file and as a `.clip`
  for every page, which every version of Sue and Clip Studio Paint open.
  `.clip` has no World Space cameras: there, a layer shows what the
  camera sees, and its drawings are beside it, hidden.
- **Unsaved work**, in the same two forms.
- **Brushes**, **Materials**, **Color sets**, **Auto Actions** and
  **Workspaces** you made. Drop the brush and material files on Sue to
  bring them back, and use Import in the palette for the others.
- **Settings**, only to look things up.
- **About this folder.txt**, which says all this again.

Projects Sue does not remember, and pictures you saved somewhere yourself,
stay where they are and are not in the copy.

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
typing and it finds everything the menus can do, by the words of its name in
any order ("delete layer", "new square") or by a few letters. Each result
says which menu it lives in and shows its key; one that cannot run right
now is gray. On Sue START `Tab` and `/` open it too; in the workspace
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
history, History forgets the steps of the canvas in front. Undo stops at
the canvas as you made or opened it and never closes it.
Should all steps together take a third of your computer's memory (large
edits of a huge canvas), Sue lets go of the oldest; the last two always stay.
The Edit menu and the Undo and Redo buttons' tips name the step they take
back or bring again: Undo G-pen, Redo Fill, Undo Layer Opacity.

### Settings

Open **Settings > Appearance > Icons** to change the app icon. Choose
Plume, Single Turn, Nocturne or Daybreak. Try the small preview next
to each name to see how the shape reads on the toolbar. Reset returns
to Plume. This preference belongs to your profile and leaves drawings
and tool icon packs alone.

The Sue button, Sue START, About, browser tab and supported window icons
follow the choice. The icons have no background. Phones, tablets and
Macs place a plate behind every icon, so Sue brings a dark one there. A pinned shortcut, the phone's home screen and other
launchers that use the installed package can still show Plume.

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

### What Sue sends

Your drawings, projects and settings stay on your computer. There is no
account, and Sue counts nothing and reports nothing about you.

Sue uses the internet only for these:

- **A newer version.** When it starts, Sue asks GitHub which release is the
  newest and says which version it is itself. Turn off **Check automatically**
  in Settings, under Packages & Updates, and it asks only when you do.
- **What you install.** An update or a package is downloaded when you press
  the button for it.
- **A picture dropped from a browser.** Sue asks first and then fetches that
  one picture.

A phone as a controller and a live avatar talk over your own network, and
only while you have them open. In the browser, Sue keeps your work in that
browser's storage.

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

Under General, **Open At Launch** chooses Sue START or the workspace.
Sue START lists your 12 most recent projects. **Autosave Every** says how
soon after a change Sue keeps unsaved work that Sue START can bring back
(0 turns it off). Sue picks how smooth and how frugal to be for your
machine by itself. Under Display & Graphics, **GPU preference** chooses which graphics card draws the window:
Auto uses the one your screen is plugged into, Integrated the power-saving
one and Discrete the fast one. Sue shows which card it is drawing on and
every card it found; the choice takes effect when Sue starts, so press
**Restart Sue** after changing it. Packages & Updates shows the version you
have, **Check automatically** for new releases, and **Check for Updates**.

An AI tool on your computer can draw with a copy of Sue of its own, without
a window (`docs/local-mcp.md`).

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

Sue Paint is Sue's workspace. Choose **Draw** in Sue START or open a
recent painting to enter it.
How close it is to Clip Studio Paint EX is tracked in
[`docs/paint-parity.md`](docs/paint-parity.md), a row for every feature,
with percentages and how to check and update it.

**With no canvas open** Sue Paint shows its workspace as it is: the menu
bar, the palettes and, where the canvas goes, **New...** and **Open...**.
Close the last canvas and nothing else moves; the Window menu still opens
any palette. Your recent pictures and projects are on Sue START, and
File, **Sue START** goes there (the command palette finds it too).
Materials are in the Material palette.

**Switching workspaces.** In Window, Workspace, choose Illustration,
Comics, Animation, Lettering or Concept Art. To try a different layout
without losing the one you arranged, choose **Back to Previous Workspace**
in the same session. Register a layout to keep a named version for later.
A palette menu's **Lock palette dragging** stops accidental drags of tabs,
palettes and dividers. You can still change tabs, open palettes or move one
deliberately from its menu. Use the chevron for a list of tabs when a group
runs out of room. Use the arrows on a long strip of collapsed palettes to
reach the rest.

**Putting a picture on a page.** Drop an image on the canvas where you
want it. It gets a new layer of its own. Drop it on the tab strip to open
a separate canvas. File > Place Image puts it in the middle. For several
pictures, choose layers, animation frames or separate canvases.

- Choose **Transform** to move, resize, turn, skew or adjust perspective.
  Drag inside to move the picture, drag a corner to resize it or drag
  outside to turn it. **Fit** scales the picture to fit your page.
- Choose **Mesh** to pull on a grid. Change the grid size before pulling
  points. **Pins** lets you hold one part still while moving another.
- Open the gear for exact numbers and settings on a small canvas.
  **OK** keeps the edit. **Cancel** restores the imported picture.
  The close button on the placement bar simply leaves the layer in place.
  Once the bar is gone, use Edit > Transform to change it again.

On a vector layer, pick paths with Object, select an area that crosses
the paths or leave everything unselected to transform the whole layer.
The box transform keeps strokes editable. Use the line width option to
scale the ink too, or keep its thickness. **Keep original image** makes
editable copies. Mesh and Pins need a raster layer.

Opening a photo applies its stored rotation and mirror direction. Sue
can read the print resolution and convert supported RGB profiles to sRGB.
Use a Sue project to keep layers when a flat file would lose information.
The original photo's location tags do not travel with the new project.

**Undoing a palette move.** Use Window, Undo Palette Layout after a
tear-off, resize, fold or close. Redo Palette Layout goes forward again.
A long drag counts as one step. Changing the selected tab costs no step,
and the drag lock stays as you set it. The last 32 steps belong to this
layout in this session. When switching workspaces, use Back to Previous
Workspace to get back to the one you left.

**Sharing a layout.** Use Window, Workspace, Export Current Workspace
to save a named `.sueworkspace` file. Import Workspace previews a file
before adding it. Use the same layout style on both computers. You can
register it without switching. Personal shortcuts and commands stay local.

**Working in Layers.** The three rows start with New, Lock and Mask when
there is room. Look in More layer controls when the panel is narrow.
Sweep the pen down the eyes to change several layers in one undo step.
Move out of the column to pass over a layer you want to keep.

**Reusing a drawing.** Select a color raster layer and use Layer, Linked
Artwork, Copy Layer Link. Use Paste Linked Layer on any canvas in this
project. Move, scale, rotate or mask a placement on its own. Use Go to
Source Layer to change the pixels everywhere. A missing source shows
the picture embedded at the time of linking. Relink to a new source or
choose Make Independent to keep one placement separate. Rasterize that
placement to paint directly on it. Keep a `.sue` copy for the links.

**Matching colors across a project.** Under Layer, Project Colors, add
a drawing color and use New Linked Fill. Edit the swatch to recolor
every fill tied to it. Existing brush marks keep their color. Use Undo
Project Color Change for a shared edit. Unlink Fill and Keep Color
lets one fill keep its current appearance when the swatch changes.

**Finding artwork.** Ctrl+F also finds canvases, layers, materials,
stamps and personal or project colors. Try a layer name or a hex color.
Choose a stamp to switch to its brush or make one from a tip.

**Finding a brush control.** In Paint, press Ctrl+F. Search for a brush
name, a setting or an input such as pressure. Use the arrow keys and Enter
to pick a match. The settings listed are for the tool you have selected,
including rows that are hidden from Tool Property. Esc returns to drawing.

**Making a chisel tip.** Open Sub Tool Detail, Brush Tip. Set Thickness,
then choose Thickness by. Choose Pen tilt to shade sideways, Pen pressure
for a flexible marker or Stroke speed to try it with a mouse. Adjust the
second slider for the thickness at full input. A flat tip can also turn
with your pen or the direction of a line. A custom imported curve keeps
its original shape.

**Painting with a color stamp.** In Brush Tip, Keep tip colors uses the
image's own colors. Turn it off to use your drawing color through the
same brush. A grayscale tip uses the drawing color. When a brush uses
a full-color picture with an opaque background, white paints white.
Drawing with transparent color uses the eraser mask. Sub Tool and
Tool Property show color stamps in their own colors. Use Add Sub Tool
under the brush list to load a file, or press Ctrl+F to find a brush
tip in the materials you already have. Checkboxes in the search results
show On or Off so you can check how a brush will paint before opening
the full settings.

**Typing a color.** Click the color chip in Color Wheel to open Color
Settings. Try `#f86`, `#ff8866` or `rgb(255 136 102)`. Where transparency
is available, add the alpha as the last hex pair. Click the current color
to restore it. A hue picked while the value is zero will show when you
raise the value. Main and sub colors remember separate hues.

**Finishing a pen line.** Lift while moving for a flick. To stop the line
at its tip, rest the pen for a moment before lifting. This also works
with a tablet that sends no more positions when the nib stops moving.

**Checking a script.** Open Story Editor. Select a line to see where it
sits on the page. Use Find exact text and Replace all to change matching
words. Check the draft on each page before using OK. In Language drafts,
export a sheet, keep its identifiers and source columns, and fill in the
language columns. Open the finished sheet in the editor, choose a
language and review its rows. Applying them keeps the original in the
Sue project. Undo takes back the edit. Make a copy before rasterizing
lettering, which turns the words and their drafts into pixels.

**Planning a print.** Files for a printer, further below, tells how to
load the printer's color profile and write CMYK. In Print Settings, check the paper preview, printed size and effective
resolution. Orange edges warn of clipping. This thumbnail shows placement.
Check color on the canvas. Export PDF keeps each page's own size.
For a story, tick **Print all pages**, and **Booklet** to lay them two
to a side in the order that reads right once the sheets are printed on
both sides, stacked and folded. The preview turns the sheets for you, and
a book read from right to left folds the other way.
Print prepares a PDF for your viewer. You can keep drawing while Sue
prepares a book, or cancel it in the progress notice.

**Editing a stroke.** Draw on a vector layer and use the Object tool
to pick the line. In Tool Property, adjust stabilization, the speed
response or Flick. A pressure curve is also available on recorded pen
strokes. You can return to a linear response or apply the pen curve you
use now. The original samples stay with the line. One undo takes back a
slider drag. Lines without the necessary recorded input stay as they were.

**Setting up a drawing session.** Drag a palette tab onto another header to
join its tabs, toward a panel edge to split the space, or onto the canvas
to float it. The highlight shows where it will land. Hold Ctrl to float
over a dock. Hold Shift while dragging to keep a group of tabs together.
Drag a tab onto a floating palette to share the same window. Drag just
one tab out to separate it. Choose **Pin to the left icon strip** in a
palette's menu to keep it beside the tools. Esc cancels a move or resize.
Drag the line between two
palettes to give one more room. The initial widths adapt to a laptop
screen and Sue remembers a width you choose yourself.

Try a soft landing and a slow lift in **Pen Pressure Settings**. Raw is
what the pen reports and Adjusted is what the curve sends to the brush.
The sample rate counts the packets arriving at Sue during the last half
second. A short tap may have too few packets for a reading. Imported
`.sut` tools show a warning when Sue needs to use a preview or cannot
find an image.

After you undo and try a different edit, open **View branches** in the
History palette. Pick a diamond to return to the split, or choose the end
of a branch to restore that version. Recent branches can show small
previews. The other paths stay available while you work on that canvas.

Try **Load both colors** under **Ink** on a mixing brush. Set your two
drawing colors, then change **Color transition** and **Load angle**.
Each side picks up paint independently. **Pigment mixing** lets you blend
yellow with blue to make green. Turn it off for ordinary RGB mixing.

To fill a shape with a repeat, make a selection and choose **Layer >
New Layer > Pattern**. Adjust the motif, colors, repeat size and seed.
Use **Edit Pattern** in Layer Property to change the tile later.
**Keep as Image Material** keeps the tile and removes its pattern
controls. You can undo that step.

The **Information** palette reports the renderer in use, canvas update
time, tile cache and estimated pixel memory. Canvas time includes the
CPU work to submit a frame. GPU execution takes additional time.

If an export to `.clip` would lose layers or change their appearance or
editability, check the review before writing. **Write a copy** creates
the named file alongside your export and leaves the Save destination as
it was. Keep your original until you have checked the result.

**Help** in Sue Paint's menu bar links to the basic tips, this guide
online, frequently asked questions, contact and feedback on the Sue
site and GitHub. Sue Paint's colors, where its materials are kept and the pen
pressure curve are rows of Settings, Sue Paint.

**Open a comic.** Choose File > Open comic pages and select one .cmc
with its .clip pages in the same folder, or select several .clip files.
A story index supplies reading order. Without one, check the order the
picker returned in Page Manager. Click a thumbnail in the dock to open its page. Use File > Import Report on each
page to check editable type, approximations and retained source data.
Copy the report to keep with your notes. Use File > Open for individual
pictures or native projects. A newly saved project remembers the current
canvas. A project from an older version can lack that information.

**Exchange Photoshop files.** Opening PSD or PSB brings over supported
groups, layer masks, locks, off-page pixels and print resolution. Use
File > Import Report to check live Photoshop features that can change
or flatten. A Photoshop copy can include rendered adjustments in the
merged image without preserving the live adjustments in the layers.
Check the review before replacing an existing file.

**Place an image.** Drop it on the canvas or choose Place Image for
one layer. To bring over the source layers, choose File > Import >
Image as Separate Layers. Open the file separately to start a new canvas.

**Scan a drawing.** On Windows, File > Import > Scan opens the scan window
of your system. Choose the scanner, color or gray, and the resolution (600
for line art), then Scan. Each page becomes a layer, or a canvas when none
is open. Edit > Convert Brightness to Opacity lifts the lines off the
paper.

**Prepare the book.** Save a lettering style for repeated dialogue, check
fit, then run Preflight on the whole story. Review type, page dimensions,
bleed and resolution before printing. The Webtoon export preview shows
where the phone screen ends and where files split.

**Saving keeps a Sue project.** File, Save keeps a picture in a Sue
project (`.sue`), with everything Sue Paint knows about it. Clip Studio
Paint's `.clip` is a conversion both ways. Sue Paint opens `.clip` files
however they are opened (its own Open, the Sue menu's Open File, a drop on
the window, Sue START), with folders and their blend modes,
clipping, masks, paper, gray layers and pixels past the canvas's edges;
recognized text and vectors can remain editable. Check mixed styles,
substitute fonts and line breaks. A text layer that holds several texts
opens as a closed folder with a text layer for each. Export joins them
into one text layer again and leaves the ones you did not touch as they
were, unless you gave one an opacity, a mask or another setting of its
own: then the folder stays a folder. What Sue cannot show is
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
pages of a TIFF, or float pixels) is never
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

**Studio Mode** uses the desktop workspace. On a tablet you can drag
tabs, resize the docks, float a group, work with more than one canvas
and use Window > Workspace. Choose **All palettes** to find a palette by
name, including one you closed. A palette in a group comes to the front.
The top bar also has a button for drawing fullscreen.

On a phone, tap the menu and use its search field to find any command.
Tap the brush again for the tools. Use **All palettes** to open a full
desktop palette, including its own menu. Pull the top of a palette up
to expand it, or use the arrow. Turn the phone sideways to keep it
beside the picture. Swipe through long lists or pan a wide dialog.

**Workspace layout** in the menu follows the available room in Auto.
Choose Desktop to use the docks even on a phone, or Compact to keep
the canvas clear even on a large display. Choosing a workspace or
moving a palette to a dock brings that layout into view. Switch back
to Auto whenever you like. A resize leaves your dock arrangement alone.

Tap the keyboard to bring up the modifier keys. On a wide display you
can also swipe in from an edge. Pin the keys to keep them in place.
Ctrl, Shift, Alt and Space stay down until tapped again. Esc releases
them. Choose the actions of T1 through T7 under Settings > Sue Paint >
Phones and Tablets.

**Editing on a touch screen.** Place an image with File > Place Image.
Use the row above the bottom tools to move it, fit it, bend a mesh or
set pins. **Settings** holds exact scale, position and rotation, including
the pivot. **OK** keeps the change. **Cancel** restores the picture.
Selecting an area brings up a different row. Use More to read the
commands and choose which buttons you want there. A tap on these rows
cannot start a stroke. The same rows work in Simple and Studio modes.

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
  on Windows, with Windows Ink and with the tablet maker's own driver
  (Wacom, Huion, XP-Pen and others), on Linux (Wayland and X11), on
  Android and in the browser.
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
  scaling tucks the fill under the lines. With **Refer multiple** it
  looks at every layer, less the kinds you exclude (drafts, text, paper,
  locked), and **Fill up to vector path** stops at the middle of vector
  lines. It remembers its settings.
- **Work on many pictures at once:** File, Batch Convert Pictures takes a
  folder or a pile of files and gives each a new format, size or turn. It
  can also play one of your **Auto Actions** on every one, such as cleaning
  up, turning and flattening a stack of scans. Your open canvases stay as
  they are. Actions with recorded strokes, copied parts or a step set to
  ask are not offered.
- **Align a layer:** Edit, Align/Distribute lines the layer's drawing up
  with the canvas's left, right, top or bottom edge, or its middle.
- **Arrange the palettes your way:** drag a palette by its title bar (or
  its tab, or its icon in the strip) and let go where it should be. Sue
  lights up the spot first: the middle of another palette stacks them as
  tabs (drag a tab along the tabs to reorder them), its top or bottom
  puts it above or below, a column's edge or the canvas's left or right
  edge gives it a column of its own, the canvas's bottom puts it under
  the canvas beside the timeline, its top puts it in the row at the top
  beside the command bar, the strip folds it into an icon, and anywhere
  else floats it over the canvas. Drag a tab such as Color Slider, Tool
  Property or History off its group to make it a palette of its own. The
  command bar (by the grip at its left end) and the tool palette move the
  same way. Drag the edge of a column to make it wider (the tool palette
  then shows its tools in several columns), the line between two palettes
  to share the room differently, and the edge of the row under the canvas
  or at the top to make it taller. Each palette's menu (the three lines
  at its top left, on floating palettes too) holds the palette's own
  commands (the Layer palette's new layers, for one), then docks it on
  either side, in a new column on the left or right, at the top or at the
  bottom, floats it over the canvas, pops it out into a window of its own
  that you can move anywhere (outside Sue's window too, onto another
  screen) and resize, or folds it into an icon in a strip at the far
  right (click the icon to see it); its last item, Hide (name) Palette,
  hides it. Hiding a palette, or the X of a floating one, hides it for
  good: only the Window menu shows it again, where it was. Double-click a
  floating palette's title to roll it up. Right-click an icon of the
  strip to choose Display Palette as Tab (it stays open until you click
  its icon again) or as Pop-up (a click elsewhere closes it). The row
  under the canvas has arrows at its right end: one folds it into icons,
  two close it to a thin bar. In a narrow window, the widest palettes
  fold into the strip by themselves and come back when there is room. Sue
  Paint opens with the palettes where you left them (Settings, Remember
  the palette layout, turns that off). Window, Workspace keeps layouts by
  name: Register Workspace saves the one you have, its name in the menu
  brings it back, Manage Workspaces renames and deletes them, Use Current
  Workspace as Default keeps the palettes as they are as your default,
  and Reset to Default puts everything back that way (choose it again to
  get the layout style's own layout, as it was at first). The workspace
  in use is checked, and Reload puts it back as you registered it.
  Illustration, Comics, Lettering, Concept Art and Animation come with
  Sue Paint. Animation opens the Timeline and puts Animation Cels beside
  the layers. A workspace keeps the command bar's buttons too. Tick
  **Keep the order of tools and sub tools** when you register it, and
  picking the workspace also puts the Tool and Sub Tool palettes in that
  order. Tools you made since go to the end of their group; nothing is
  lost, and no brush setting changes. The layouts and workspaces are
  plain text files in Sue Paint's data folder, which you can copy, share
  and edit (`docs/paint-workspace-files.md`). `Tab` (Window, Hide All
  Palettes) hides every palette but the command bar, and shows them all
  again exactly as they were (the item then reads Show All Palettes);
  `Shift+Tab` hides the menus.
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
  Closer than 100 % the lines turn as sharp as the screen a moment after
  the view rests, with everything else in the picture in its place. The
  picture itself, what you save and export and the colors you pick stay
  as they are. To see the real pixels, turn off View, **Sharp Vector
  Lines**.
- **Endless Canvas** (File, New, Endless, or its card on Sue START): a
  canvas with no edge and no deepest zoom. Zoom into a line you drew,
  draw something small there, zoom into that and go on, or zoom out and
  draw the world around it. Lines are kept as lines and are sharp at any
  zoom. A brush is as large on the screen as its size says, however
  close you are. The zoom reads in percent, then as x 1.2 million (or
  1 : 1.2 million, further out), then as x 10^12.
  - **One line through any zoom:** zoom while you draw, with the wheel or
    Ctrl and + or -, and the line goes on. It stays as wide on the screen
    as the brush is, so what you draw closer in gets finer and what you
    draw further out gets larger: a spiral that winds down into a point
    and out again on the other side is one stroke. Undo takes it back as
    one, and the Object tool and the eraser for whole lines treat it as
    one line.
  - **What works there:** pens, pencils, brushes, airbrushes, the Eraser
    (set to Whole line it takes the lines it touches; set to Erase up to
    intersection it takes a line away between the lines that cross it on
    either side, and a filled shape, which has no line to cut, stays),
    Correct Line (all of it but Remove dust, Fill leftover and Select
    garbage, which are for pixels), the Figure tool
    with Lasso fill, the Eyedropper, Object, and the Hand, Zoom and Rotate
    tools. Every brush draws with its own tip, texture, scatter and pen
    settings, and its lines can still be moved, scaled and turned later.
    Brushes that mix paint lay their color without mixing it with what is
    there. Layers have an opacity, a blending mode, a lock and Clip to
    Layer Below.
  - **Raster layers:** New Raster Layer adds a layer that keeps pixels,
    New Vector Layer one that keeps lines; a new canvas starts with a
    vector layer. On a raster layer every brush draws as always and the
    erasers erase where they touch. What you draw has the detail of the
    zoom you drew it at: zoom in and draw again for finer detail. Pixels
    get soft when you look at them from much closer, lines do not, and
    only what is drawn on takes room (about 1 MB for 512 by 512 pixels).
    **Rasterize** (Layer menu) turns a vector layer into a raster layer.
    Object and Correct Line need a vector layer. Fill, selections and
    filters do not work on an endless canvas.
  - **Lines you drew:** with the Object tool (Operation), click a line or
    draw a loop around some. Shift adds more or takes one away, Select
    All takes the whole layer. Drag the box to move them, a corner to
    scale them, the round handle to turn them (Shift keeps to steps).
    What is drawn deep inside them goes along. Delete, Cut and Copy work
    on them, and Paste lays them in the middle of the view as large as
    you saw them, so a tree from far out can be planted inside a window.
    An eraser line that touched only those lines goes along, and takes
    away what is under it in its new place too.
  - **Other settings for lines you drew:** pick them, then see Tool
    Property: Main color and Sub color (the wheel, or a code), Brush Size
    (how wide the line is on the screen now, where it is widest), Opacity
    and Brush shape. With several lines, In proportion keeps the thick
    ones thicker than the thin ones; off, all get the same size. Turn off
    Adjust line thickness when scaling to make lines larger without
    making them thicker. The Edit menu's Flip Horizontal, Flip Vertical
    and Rotate 180 Degrees turn the picked lines about the middle of
    their box.
  - **Lines you want to correct:** take Correct Line. Adjust line width
    makes them wider or thinner where you brush over them, and Redraw
    vector line width gives a line the pressure of a second stroke along
    it. Simplify vector line calms a shaky hand. Connect vector lines
    joins two ends that are both under the brush. Pinch vector line pulls
    a line from wherever you take hold of it. Redraw vector line takes a
    line along a new way: begin on it, and end on it or past its end.
    Control point shows the points of the lines around the pen: drag one,
    or set Process to add or delete one, to make a corner, to split the
    line there, or to drag up and down for its width or opacity. All sizes
    are in pixels of the screen as it is now, and a line drawn through a
    zoom is corrected as one. A filled shape has no line to correct. A
    line that was drawn more than 4000 times farther out can only be
    corrected from farther out, and Sue says so.
  - **What does not:** what needs pixels or a size, such as filters,
    selections, Fill, text, pasted pictures, timelines and comic pages.
    Those commands are gray, and say why.
  - **Getting around:** Fit shows all of the drawing, 100 % is the zoom
    you began at, and the Navigator shows where you are. What you drew
    very deep in is less than a dot from further out. To find it again,
    keep the view: **Places** (View, Places, or the pin under the
    canvas), then Keep This View. A double-click on a place, or Go
    There, takes you back to it. Places are saved with the drawing.
  - **Saving:** Save makes a Sue project. File, Export, PNG saves what
    the canvas shows now, at 1, 2 or 4 times its size on the screen.
  - **Zoom Movie:** keep two places or more, then Places, Zoom Movie. It
    flies from one to the other at a steady pace and saves it as a movie:
    wide, tall (for phones) or square, as long as you say.
- **Pixel art** (File, New, Preset: one of the Pixel Art sizes, at the
  end of the list): the canvas fills the window, every pixel has hard
  edges from twice the size on, and the Pixel pen is in hand.
  - **Drawing:** the groups named Pixel in Pen (Pixel pen, Dither pen,
    Shade pen), Eraser, Figure, Fill and Auto Select lay whole pixels and
    never half transparent ones. Pixel-perfect (Tool Property) takes the
    corners out of a line of one pixel. Shift draws straight lines that
    keep to even steps. Exact pixels makes one of any figure or fill.
  - **Dithering:** the Dither pen and the Dither fill lay a pattern, as
    full as Density says; Other color between puts the sub color in its
    gaps. Dither in the Gradient tool and in a gradient layer makes every
    pixel one of the two colors, never a mix.
  - **Palettes:** the Shade pen steps the colors under it to the next
    lighter one of the open Color Set, once a stroke; with the sub color
    (X) to the next darker one. A row of shades ends where the colors
    stop getting lighter, or at an empty cell. Edit, Pixel Art, Reduce
    Colors gives a layer, a selection or the whole picture only colors of
    the Color Set, or the best few there are in it. Color Set from Layer
    and Color Set from Picture go the other way. Replace Main Color with
    Sub Color Everywhere changes that one color in every layer and cel.
  - **Shapes:** Edit, Pixel Art has Outline and Enlarge 2x, 3x and 4x, for
    what is selected or the picture. When you turn a part (Ctrl+T),
    Interpolation, Pixel art keeps its pixels hard and its lines whole;
    Change Image Resolution has Keep pixels hard for the same. With Move
    Layer in hand the arrow keys move by a pixel, with Shift by ten.
  - **Tiles:** View, Tiled (Across, Down or Both) shows the picture
    around itself. Strokes, fills, Lasso fill and figures that leave one
    side come in at the other. Selections, text and gradients do not.
  - **Aseprite files:** open one like any other picture. An animation
    comes in as a timeline with a track for each layer, and its palette
    becomes a Color Set with the file's name. Save writes the same file
    again. If the canvas has something the format does not know (text,
    masks, clipping, effects), Save says what becomes pixels and what is
    left out, and asks once. Over half transparent pixels, layers with a
    blend mode other than Normal look a little different from Aseprite;
    over solid ones they are the same.
  - **Tags:** pick frames on the timeline and choose Animation, Tag. Give
    the tag a name, a color and a way to play. Double-click a tag in the
    ruler to change it; empty its name to take it away. Every export of
    an animation has the tags in its Frames list.
  - **Sprite sheets:** File, Export Animation, Sprite Sheet. Choose how
    the frames lie, the scale and the kind of data file. A drawing that is
    held is one frame with its full time. To go the other way, use File,
    Import, Sprite Sheet: set the size of a cell, or how many columns and
    rows there are, and look at the grid over the picture. Empty cells
    are left out. Each frame shows 100 ms unless you choose another time.
  - **Larger without blur:** in Animated GIF, Animated PNG and Animated
    WebP, Hard pixels makes every pixel a block, 1 to 16 times as large.
    An image sequence has it when its scale is a multiple of 100 %. For
    one picture choose Nearest (pixel art) in the export settings.
  - **Palette files:** the Color Set palette's Import and Export read and
    write `.gpl`, `.hex`, `.pal`, `.act`, `.ase` and `.aco` files. You can
    also drop one on Sue. Only a GIMP palette keeps empty cells.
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
- **Symbols:** while typing, Symbols in Tool Property types a heart, a
  star, a note, an arrow or a Japanese mark where the caret is. **All of
  This Font** under them lists every character of the font you type in.
  Type a character or its code, like U+2764, and the list jumps to it;
  Enter or a click types it. The list stays open for more. Japanese words
  show in any font: what the font lacks comes from Sue's own.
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
  a balloon and the words sit in its middle. Click any words you can see to
  type into them where you clicked; their layer becomes the current one.
- **Your own fonts:** File > Manage Fonts > **Add Font** keeps a TTF or
  OTF file in Sue, or drop the file on Sue. It is in every font menu at
  once, also on a tablet and in the browser. Remove takes it out again.
- **One word larger, bolder or in another font:** while typing, drag over
  some letters to pick them, or click twice for a word and three times for
  its line (Shift and the arrows, or `Ctrl+A`, work too). The font, size,
  style and drawing color you choose then are theirs alone; with nothing
  picked they are the whole layer's, and the layer's size takes the picked
  words along. `Ctrl+B`, `Ctrl+I` and `Ctrl+U` make them bold, italic and
  underlined. A line makes room for its largest letters. Text of several
  fonts and sizes in a Clip Studio Paint file looks as it did there.
- **Change a text layer without typing:** pick the layer and the Text tool.
  Tool Property shows its font, size and style, and what you change there
  changes the words, one undo step a change.
- **Fit Text to Balloon** (Story menu, and the Text tool's Tool Property):
  wraps the words to the shape of the balloon they sit on, centers them and
  makes them smaller when they do not fit. It works on Sue's balloons and
  on any area that inked lines close off. **Fit margin** and **Smallest
  size** in Tool Property set the limits. After changing the words or the
  balloon, run it again: line breaks you typed yourself stay.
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
  change its settings. Clip it to the layer below to change only that one.
- **Fill that stays inside:** the fill bucket's **Close gap** keeps the paint
  inside lines with small breaks, and **Area scaling** spreads it a little
  under the lines so no white edge is left. **Close and fill** fills by
  drawing round instead of clicking: every area inside that the lines close
  off fills at once, and the Figure tool's **Lasso fill** fills whatever
  you draw round. **Paint unpainted area** is a pen: brush over the small
  gaps your flats left and each spot it covers fills, soft edges
  included, up to the lines and never over what is painted.
- **Fill into the corners:** with Close gap on, **Fill narrow areas** also
  fills the pointed corners between lines that lie close together. Area
  scaling has a **Scaling mode**: Rectangle, Round, or **To darkest
  pixel**, which goes up a soft line to its darkest pixel and stops there,
  so a wide setting never shows on the other side of a thin line.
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
  whether it is made only when the pen lifts). Raise Pigment pooling to
  concentrate the brush color around the rim. Zero keeps the old edge.
  Dual brush lays the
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
  Spraying Effect, Stroke, Texture, Watercolor edge, Dual brush, Starting
  and Ending, Erase, Color Jitter, Correction and Anti-overflow, with
  every slider, field and list lined up in one column. A brush has its
  own blending mode; a mixing brush its amount and density of paint,
  color stretch and blur. Its tip is round or a strip of pictures you
  pick from your brush tips, searching by name or tag, made thinner in
  one direction, flipped, and with a density of its own. A tip of three
  or more pictures that go **Back and forth** (Repeat method) can also
  **Flip on reversed strokes**: it shows its other side while the
  pictures go back. The Spray sprays particles of a size, number, spread
  and direction you set, and keeps spraying while the pen holds still if
  you ask it to. Gap presets space the dabs; Sharp angles, post
  correction by speed, by scale or as Bezier curves, and Enable snapping
  shape the line; an eraser can erase every layer; anti-overflow keeps
  the paint inside a reference layer's lines. Save all settings as
  default keeps a sub tool as it is (Reset brings it back), and brush
  shapes you register, in a brush file you can share.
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
- **Make and cut comic frames:** Layer, New Layer, **Frame Border Folder**
  starts with one frame on the page's inner border (or over the whole
  canvas) and hands you the cutting tool: drag across the frame to divide
  it. Tool Property's **Dividing line** cuts along a straight line, a
  polyline or a curve. For the last two click the points, and finish with
  Enter or a second click on the last point; Backspace or the right button
  takes a point back, Esc gives up. **Dividing method** keeps both panels
  in one folder, makes a second folder with a copy of the layers, or makes
  an empty one. The gutters are those of Settings, Layer/Frame, until you
  change them in Tool Property. Rectangle Frame also draws ellipses and
  polygons, and **Adjust angle after fixed** lets you turn the frame before
  you click to fix it. Polyline frame has a smooth **Curve**.
- **Change frames later:** click a panel with the Object tool (O). Drag a
  border and the panels beside it follow, with the gutter kept; **Keep
  gutters aligned** in Tool Property says which ones. Drag a corner to move
  it, the handle above the panel to turn it, or one of the small handles
  outside its corners to resize it. The triangles extend the panel to the
  next one or the edge of the page.
  Tool Property has the line's width, color and anti-aliasing for the panels
  picked.
- **The inner border of a page:** View, **Crop Marks/Inner Border
  Settings** sets the bleed, and the size and offset of the inner border,
  with the lines shown on the canvas as you type. The same rows are in New
  (Show all comic settings) and in Edit, Canvas Properties.
- **Balloons with their words:** type in a balloon, or draw a balloon round
  words that are there, and the two stay together. The Object tool moves a
  balloon with its words and tails; drag a handle to resize the balloon, the
  tip of a tail to point it elsewhere, or hold Shift to move only the words.
  While you type, the buttons under the words open their settings, keep
  them or drop them.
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
- **Plan a shot.** On a page with a timeline, choose Animation >
  Timeline > Add Selection to Storyboard. Without a selection the
  current drawing holds for a second. Use Storyboard to reorder panels,
  edit notes, preview timing with sound or export a PDF or movie.
- **Time dialogue.** In Audio Clip Settings, try Lip cues on with an
  unlocked animation folder. O and C suggest open and closed mouths
  from sound levels. Existing labels stay in place. Background sounds
  can trigger a cue. Undo before trying a different level.
- **Control movement.** Under Animation > Timeline, open Graph Editor
  to move a key or pull its handles. Try Animate Pins on an unlocked
  raster layer. Pin the part that should stay put, add a second pin,
  switch to Pose Pins and drag that pin at a later frame. Use Space
  to preview. OK applies the rig in one undo step.
- **Reuse motion.** Under Animation > Edit Track, choose Repeat Selection
  for a loop or Motion Presets to keep a move for another layer or camera.
  Use the timeline's sound option in Movie export for stereo audio.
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
  line and Dashed line run along it and turn with its curve. The
  **Hatching** group shades a comic page by hand: Cross hatching, Gauze
  and Rope hatching. **Nature** has Grass, Foliage, Vine, Clouds and Rain
  for backgrounds, and **Ribbon** a Braid for hair and a Zipper. Splatter
  throws ink. **Building** draws the street behind your figures: Brick
  wall, Cobbles, Roof tiles, Windows, Wooden fence, Chain-link fence,
  Railing, Power lines and Distant city. Draw from left to right, so the
  top is up; the brush size is the height of the wall or the fence.
  Strokes under each other make a higher wall, a larger roof or a house
  of several floors. Hold the pen still at the end for a straight line.
  Distant city sets other houses each time, with some windows lit; fill
  the ground below it with your color. **Texture** roughens a surface:
  Concrete and Rust turn by chance and can be painted over and over, Bark
  goes along a trunk or a branch, and Cloth lays a woven band. Tool
  Property sets how each shape turns, how far it scatters and how much
  its size and turn vary, for any brush with a shape. **Turn with pen
  tilt** turns each shape the way your pen leans, so a flat or chisel tip
  follows your hand as a real one would; with the pen upright, or a
  mouse, the shape turns along the line if that is on, and otherwise
  stays as set.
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
- **File > Import > 3D Data** accepts FBX 7.x models. A character with a
  skeleton, such as one from Maya, Blender or Mixamo, opens as a figure
  you can pose, and its blend shapes become sliders. It stands as it does
  in the file. Its motion is left out: open it with **Pose from Motion
  File**. Embed PNG or JPEG textures before export. Sue keeps the
  converted model inside your drawing.
- Hair, lashes and glass on a GLB, glTF, VRM or OBJ model are see-through
  where the model's materials say so. Their outlines and shadows follow
  the hair, not the cards it is painted on. While you drag, a half clear
  part shows either solid or not at all; let go for the finished look.
- **Pose library** in Tool Property or **Layer > 3D scene** shows the
  figure before you change it. Drag the preview to turn it. Try choosing
  **Upper body** on a seated figure or selecting one hand and opening
  the Hands collection. **Strength** mixes the gesture with your starting
  pose. **Mirror** copies or swaps arms, legs and hands independently.
  Left and right belong to the figure. **Apply pose** makes one change.
  Cancel leaves the figure as it was.
- **Pose** and **Camera** separate joint picks from camera drags. Select
  a wrist or ankle, then pin it to hold it in place. Use the red swivel
  handle or the five degree steps to turn the elbow or knee around the
  limb. When several parts overlap, use Next to reach the one behind.
  On a phone these actions have a row under the drawing.
- **File > Import > Pose from Motion File** opens a BVH or FBX motion,
  such as motion capture or a dance from Mixamo, on the selected body or
  compatible VRM avatar. Play it, pause or drag to the frame you want,
  then choose the part and strength. **Apply pose** takes that one pose.
  **Put on Timeline** keys the whole motion from the current frame on, so
  the figure moves behind your drawings. **Move along** lets it walk,
  jump and sink with the motion. The size of your character stays.
- **All Sides View** lets you examine a model from four directions. Click
  a pane or press `1` to `4`, drag to orbit, Shift-drag to pan and scroll
  or pinch to zoom. Press `F` to fit, `R` to reset. **Use as Camera**
  applies only the chosen view. The other views are for reference.
- **Move objects** in Tool Property lets you pick a visible model on
  the page and move it while the camera stays put. Use **Select 3D layers**
  or choose consecutive layers yourself. **Copy camera to selected** and
  **Copy lighting to selected** take settings from the active layer.
  **Render 3D snapshot** shows which surfaces are in front of the others.
  Each object keeps its own shadows. **Add snapshot** hides the editable
  sources and puts their picture above them. Undo shows them again.
- With a mapped imported model in a shaded view, select its **Material**
  and tick **Paint on model**. Pick your drawing color, brush size,
  hardness and opacity. Draw on a visible part of that material and lift
  to apply. Erasing reveals the original surface. Esc cancels the current
  stroke. If the model uses the same part of a texture twice, your paint
  appears in both places. The added paint travels with the model.
- Select an imported model, then choose **File > Special Export > Batch
  Export Textures**. Give the ZIP a new name. Each mapped material has a
  Color image and a transparent UV guide. Where you painted, place Paint
  over Base to work on the brush marks separately. An Original paint file
  preserves the original stroke pixels when the export size differs. The
  color map has the material tint without vertex colors or scene lights.
- On the separate drawing head, adjust gaze, eyelids and jaw, then turn
  the head to check the overlap of the lids and the shape of the mouth.
  The rounded upper arch is a guide to the teeth as a group.
- Choose **Match perspective ruler to 3D** in the Layer menu to draw in
  the same perspective as the selected object. The ruler captures that
  camera angle. Run the command again after changing the camera. For
  an inked result, preview **3D lines and tones** and adjust the edges
  before making the layers.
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
  knuckles, tendons, veins and nails, left or right. Sue has 21
  hand poses (a fist, pointing, a peace sign, thumbs up, holding, OK,
  pinch, claw and more) and 26 body poses. A hand pose dropped on
  one hand of a body sets that hand. Anywhere else on the body it sets
  the hand whose arm is picked, or both. The 12 head poses include a
  three-quarter turn and sideways glances.
  **Register pose as material** in Tool Property keeps any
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
  cone, plane, prism or pyramid on the canvas, and File, Import, 3D Data brings in OBJ,
  glTF, GLB and supported VRM models. With the Object tool (O), drag to turn the camera, Shift and drag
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
- **Cut a recording:** Click a sound's bar to choose it. Drag its left or
  right edge to trim it, and the handles at its top corners to fade it in
  or out. Split Clip in its menu cuts it at the playhead, and Delete takes
  the chosen piece away. Pieces may overlap: both play. Click again to
  reach the piece underneath. Audio Clip Settings has the volume and
  exact numbers.
- **Timeline:** Animation, Timeline, Change Frame Rate changes the frame
  rate and length without moving your keys; Export Animation, Animation Cels
  saves every cel as its own picture.
- **Line art from photos and scans:** Filter, Line Extraction turns a
  picture into clean black lines; Convert to Lines and Tones also makes its
  shading into screentone, each on a layer of its own.
- **PDF and EPUB:** File, Export as PDF or Export as EPUB makes a book of
  every page of your comic (manga read right to left), or of one picture.
  Words on text layers can be searched and copied in the PDF, and an e-book
  reader can read them aloud. Hand-drawn letters are only a picture. When
  a printer's profile is in use, the PDF is for a printer and has no such
  words.
- **More color palettes:** **Intermediate Color** blends four colors you set
  at its corners, and **Approximate Color** shows the shades near your
  color, as in Clip Studio Paint.
- **Shading Ramp** (Window, Shading Ramp opens it as a tab beside the
  other color palettes) gives you the colors to shade one color with.
  Shadows turn toward blue under warm light and toward red under cool
  light, as a painter mixes them. Click a swatch or a spot on the ball
  to draw with that color. Start from Skin, Hair, Cloth, Metal or
  Leaves, then change Light, Hue turn, Depth and Steps. The palette
  keeps its base color while you pick from it. The arrow button takes
  your drawing color as the new base. **Add to Color Set** keeps the
  colors. **Color Grays** colors a layer you painted in grays, or only
  the selected part of it. The layer itself stays gray, so you can go on
  painting in gray. Press the button again after a change to update the
  colors. On a phone it is under Color, Shades, Ramp.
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
  is kept in a file you can share. Drag the short line under the buttons
  to put the launcher where it is out of your way; double-click the line
  and it goes back under the selection.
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
  can keep them in a folder of your choice. Type tags under the list for
  the one you picked; with several picked, the field holds the tags they
  share and changes them on all. File, Import, **Pattern from Image**
  repeats a picture over the canvas on a layer whose size, angle and place
  change later in Layer Property.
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

The Material palette's menu has **Sorting**: Name, Date Added (the newest
first), Frequency (what you put on the canvas most often first) or Folder
Name, the order it starts with. Sue remembers your choice. The Recent
folder always shows the last one used first.

**Seeing your work as readers will.** Layer, Layer Settings, **Display
Palette Colors on Canvas** shows each layer's drawing in its palette color
(only on screen), and **in Parent Folder** shows a folder's colors on its
row. View, **Webtoon Display Settings** marks where each screen of a
phone, tablet or desktop ends down a webtoon, and View, **Fit Width**
fits the canvas's width to the window. Preferences' **Adjust density**
makes the interface color darker or lighter; text always stays readable.

**Checking an update.** Sue compares release and build dates where both
are available. When a date is missing, Sue also understands the
[version shown by installers](packaging/package-version.md). On a
previously installed version, a missing date can still hide an update.
Keep a copy of your projects before changing installations.

**Try an action before you commit.** Open Auto Action, select an action
and choose Preview and Edit Action. For supported filters, compare a
sample of the selected layer with the result. Change a setting or turn a
step off. Apply Once edits the full image in one undo step. Save a Copy
keeps a new action without changing the picture. The small preview can
differ in fine detail at full size. For a set you can edit in a text
editor, see [Paper Studies](docs/paint-action-scripts.md).

**Apply a look across a comic.** In Preview and Edit Action, select
**Story pages** to match the current layer's name across a book. Start
on a visible, unlocked raster layer with a unique name and no selection.
Review the list and turn off pages to leave untouched. Preview shows
that page's whole layer. Apply processes the checked pages together.
Undo restores the batch. Hidden, locked, ambiguous and absent matches
are skipped. For large layers, choose smaller groups of pages.

**Inspecting a filter.** Click a point on either preview to see a
full-resolution sample there. Click again for the whole layer. The
detail view is available without an active selection. Scaled previews
and filters near the edges of a crop are approximate.

**Windows browser drops.** Drag the picture onto a drawing for a
new layer. Drop on the tabs for a new drawing. If the browser sends a
link, check the host before choosing Download. Sue fetches a public
image without sending your browser login. A closed canvas cannot receive
a delayed download. If the site blocks access, copy the image and paste
it into Sue, or save it to disk first. Ordinary file drops from Explorer
still support several files at once.

**Setting up a small Studio screen.** In Command Bar Settings or
Quick Access Settings choose Buttons and select a row. Use the arrows
to move it. Open Add to insert a command, a group member or a divider.
Options has sharing, reset and the pointer drag preference. On a wide
screen all three columns remain available together.

**Pen and wash.** Correct velocity input follows sharp turns. Full
velocity sets the speed used for maximum response. Set the minimum
size, opacity and density independently when tapering. The line
preview follows a stabilized stroke until the last input arrives.
Choose Keep pressure on lift under Start/End to stop a final zero
pressure packet from leaving a small dot inside a broad wash. The
setting still respects changes in pressure while drawing.
Try Vivid in Watercolor Edge and change Vividness to adjust the rim.
These settings travel with Sue brush data. Another program may use
only its own supported settings from a brush file.

**Posing and materials.** Reach up with a wrist and watch the shoulder
follow. Drag the tip of a finger to curl it, or a joint to bend it.
Shift-drag twists. Ctrl-drag a limb to move the figure. On an imported
model, choose a material and adjust Metallic and Gloss. On a built-in
figure, select a wrist or finger and choose Focus hand. Use Restore
canvas view to go back. This only changes the drawing view in that tab. Check the
final render for fine texture details that the preview may simplify.

**Editing comic text.** Bold, italic and ink changes within the same
caption follow the words as you edit them. Font and size still use the
layer settings for drawing. Emoji use monochrome outlines. A replacement
mark means Sue could not draw a character. Compare fonts and line breaks
in the target application before replacing a master file.

**Long takes.** Use the in and out markers to review playback. Choose
File, Export Animation, Audio to save the sound mix. WAV and AIFF are
written in blocks. Use the jobs list to watch progress or cancel.
FLAC can use more memory. On a narrow Studio screen open the timeline
as a sheet when a dock row cannot fit. A pen identified by the device
takes priority over resting fingers.

**Pasting a picture from another desktop app.** Copy the image itself,
then use Edit, Paste in an open illustration. The full picture lands
on a new layer with placement controls. A selection copied in Sue keeps
its original position when the clipboard still matches.

**Auto Actions that remember your hands.** While an action records, a
layer you drag in the Layer palette and the strokes you draw are kept as
steps too, and a step keeps the settings its dialog had when you
recorded it. The second box of a step shows its dialog while the action
plays: the action waits for you to press OK, and Cancel stops it.

---

## Projects: one file for everything

Before a large change, open **Recovery Points** in the Sue menu. Give the
point a name and choose **Create Recovery Point**. It includes all pages of
the current project. Your open work, undo path, unsaved marks and Save
destination stay in place. The list keeps the latest ten points for each
project on this device. An untitled project has its own set until you give
the project a path.

To try an earlier version, select its point, choose **Save a Copy...** and
give it a new `.sue` name. Open the new file when you are ready. An existing
file is never replaced by this command. Points use local space. Keep an
independent backup of important work on another device.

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
- **Desktop docks on a phone.** Studio Mode can show the desktop docks
  on a phone. Compact keeps more space for drawing when the screen is narrow.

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

**Switching layouts.** Settings, Display and Performance, **Interface** chooses Automatic
(the device decides), Desktop, Tablet or Phone. Sue Paint's Window, Interface menu does the same, and on a phone the
row at the top of the menus does too. So a phone can use the full desktop
layout, and a computer can try the touch ones. On a computer, Phone also
gives Sue's window the shape of a phone's screen, 9 to 16 and nearly as tall
as your screen, so what you record there is an upright video as it is. You can
still resize it by hand. To go back from Simple Mode, tap **More**, then
**Back to This Device's Layout**; the window gets its old size back. With a mouse, the wheel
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
  from your computer onto the page. Drop a picture onto an open canvas
  to position it as a new layer. Press Enter to place it and Undo to
  remove it. You can also drag an image or a direct file link from a web
  page. Some sites block downloads from other pages. In that case use
  Copy image on the original page and paste in Sue, or save the file
  and use **Choose file**. Both reuse the spot where you dropped it.
  With a canvas open, you can drop an SVG line drawing, 3D model,
  APNG or AVI animation, sound file or Auto Action set. Sounds need
  a timeline. A standalone GLB is a good choice for a model with
  textures. If a model needs other files, use the desktop importer.
- **Saving** asks where to save in Chrome and Edge, and later saves go to that
  same file. Other browsers save a download each time.
- **Settings and unsaved work** stay in the browser, for this site only, until
  you clear its site data; Sue START offers to recover unsaved work after
  a reload. Files you opened are not kept, so open them again.
- **Typing** works from a keyboard. Input methods that compose text (such as
  for Japanese or Chinese) do not reach Sue yet.

What the browser version leaves out, because a web page cannot do it, or
because it runs as plain files with no server behind it:

- **Your installed fonts.** A page cannot see them. Text uses the fonts
  Sue carries and the ones you add in File > Manage Fonts.
- **A keyboard of its own.** On a phone or tablet the browser decides when
  its on-screen keyboard shows. A computer is surer for long texts.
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

### Closing work and timing drawings

When just one canvas is open, its name and the mark for unsaved edits
appear in the window title. Use File > Close or Ctrl+W to close it. Save
follows the same file and conversion choices as File > Save. If you cancel
a file picker, your drawing stays open. Don't Save closes the views of
that picture. Its contents remain in the current project.

Choose Animation in Sue START to open the animation settings. On a
drawing in the timeline, New Animation Cel advances past occupied frames.
On a hold it starts the new drawing where you clicked. If the tail is
full, extend the timeline or choose an earlier hold. Drag a drawing
directly to move it. Shift-drag to select a range. Delete Cel Assignment
removes one key so the previous drawing continues. Delete Frames still
lets you make a blank. Right-click a track heading for Thumbnail Size.

File > Export Animation > Export Animation Cels writes separate drawings,
including folders with several layers. Select the drawing area and a
format such as Targa. Choose Animation folder name + number for names
such as A-0001.tga.

Choose Check Surrounding Cels by Key Input to compare the drawings on
either side. Hold 2 for the previous drawing or 1 for the next. Let go to
return. Escape ends the check. Use Start opacity and Opacity step in
Onion Skin Settings to reduce the strength of the guides.

In Auto Action, press +, type a name and press Enter. Press Record when
you are ready. Run your commands, for example Smoothing, and press Stop.
Double-click the action to run the steps again.

### Drawing controls and workspace preferences

In Settings > Appearance, 100% now gives you the size previously
called 90%. All sizes use the same new base. Choose 110% to get close
to the previous default. Sue keeps a saved percentage when you upgrade.
If you used 90%, choose 100% to keep your previous size. Sue applies
the setting before showing START. On small screens you can scroll
inside the list of percentages. After a change the picker stays in
view so you can compare another size. A wide dialog can scroll sideways
on a small display. Its action buttons stay below the scroll area.

Ctrl+Alt+= and Ctrl+Alt+- step through these sizes. Canvas zoom stays
separate. In Shortcut Settings, search by command or key and open
a command to edit it. Resolve any conflicts, then choose Apply. Cancel
backs out of all pending changes on this page.

Click the swatch beside the layer blend mode to color a layer or folder.
Type an exact percentage for opacity. In narrow palettes use More for
commands that no longer fit. With Refer Other Layers, find Close gap and
Tolerance near the top. The four edge samples choose anti-aliasing.

Try the factory Pencil on a transparent canvas. The outline follows the
tip, and crossing strokes build up more gently. The factory G-pen stops
at the end of a short stroke. Saved brush choices still apply.

An ordinary image pasted beside an animation cel lands above the track.
A copied cel stays a cel. Paste inside a folder cel to add its contents.
If the selected pixels are clear, check the active layer before copying.

To bend a limb in Puppet Warp, pin the shoulder and elbow first. Add a
wrist pin and drag it. A single pin moves a connected part. Increase
expansion to join close strokes or set it to zero to preserve small gaps.

### Posing and camera controls

Choose Object on a 3D layer. Search 3D finds a control by name. Long
lists of face and body sliders show only the matching rows. Use a star
to keep a whole section in Favorites. Selecting a joint reveals the
pose section. Choose Camera for the camera settings. To change a closed
list with the wheel, give it focus or hold Ctrl (Command on Mac).

Drag a pose onto a compatible figure to see its new pose and the target
name first. Esc cancels. Drop on clear space or use Add Figure to create
another figure. Apply to selected works even when the selected figure
is behind another one. Shift and Alt choose these two actions during a
drag. A hand pose can go directly onto a body, or onto one of its hands.

Select a handle to see its angles. Hold Shift as you start a ring drag
for ten times finer movement. Reset joint leaves other joints alone.
The buttons above the figure open the pose library, mirror the pose,
reset it and put the figure on the ground.
Drag Orbit, Pan or Zoom directly, or focus a camera handle and use the
arrow keys. Home resets the view. Reset camera leaves the pose and
lighting intact. To hide the handles, clear Show camera toolbar on
canvas in Camera and Object. Use Undo to reverse a completed change.

For a pose registered from an imported skeleton, select the same rig
before dragging or pasting it. The pose file contains rotations. You
still need the original model. New poses check the joint names and
hierarchy. Older pose files can only check the number of joints.

### Moving a light across a held pose

Select the model with **Object** and open **Lighting**. In World Space,
select the model in the camera's layer list and open **Selected model
lighting**. Use a shaded style to see the light on the model.

1. Choose **Key Lighting** at the start of the shot. If timeline setup
   opens, finish setup and choose **Key Lighting** again.
2. Move the playhead and change the direction, elevation, intensity,
   ambient light, fog or fog height. Check the frame number above the
   sliders. Several changes on the same frame update one lighting key.
3. Go back to the first key. Choose **Smooth**, **Linear** or **Hold**
   for the transition to the next key. Open the graph editor to adjust
   individual curves.

Try moving the light over five frames of a 60 fps project with the actor
held at 12 fps. The actor stays still while the shading changes. Light
direction takes the shorter path around the dial. Add intermediate keys
for a longer turn. Follow Camera and the shadow switches apply throughout.

**Reset Lighting Here** places a key with the model's stored lighting.
**Remove Lighting Key** removes just the lighting and fog at the playhead.
Removing the last key returns the sliders to static editing. If your first
key is later than frame one, Sue also keeps the original lighting at the
start of the shot.

### Animating a 3D view

Start a timeline, select a 3D layer and use Add Keyframe to Layer for
the opening view. Go to a later frame and drag Orbit, Pan or Zoom.
Sue records the new camera there. Scrub between the keys. Use Switch
Keyframe Interpolation for the transition. Undo a camera drag to return
to the previous animation. Disable keyframes on the layer to work with
its static view again.

Keys record the viewing angles, pan, distance, field of view and manga
perspective. The same model, pose and lighting are shared across the
shot. A 2D Camera Folder can still reframe the picture after rendering.

In the Graph Editor, select the 3D layer and choose a camera channel
to edit its curve. Horizontal camera turns can continue past 180 degrees.
Reframing a held key keeps its hold. Sue Video also shows camera motion
when it uses a Paint picture as a clip.

### Image sequences, pencil texture and Curve

Choose File > Export Animation > Image Sequence. If the canvas has an
output frame, choose Entire canvas to keep artwork beyond that frame.
Leave Include visible Paper layer checked for the existing appearance.
Clear it for transparent backgrounds, then choose PNG. A painted white
layer still appears in the export. Enter 0 as the first number if the
receiving program expects filenames starting at zero.

With Figure > Curve, drag the two endpoints and move the pointer to set
the bend. By default the stroke runs through the point you click. With
Gentle bend on, a click 40 px from the middle of a straight line raises
the midpoint by 20 px. Save all settings as default keeps that choice.

Try Pencil on a transparent layer with 100% opacity. The center shows
more of the paper on both mouse and pen strokes. Existing custom tips
and pressure settings are preserved.

### Joint limits and short figures

Changing head count below six makes a wider stylized body. Use the arm
length controls to adjust reach separately. To test a pose drop on a
camera move, go to a panned key and hover the pose over the figure.
The outline should follow the visible body and the preview should
follow the same camera.

Turning a ring changes that joint without correcting other joints you
posed before enabling limits. A pinned chain can still move several
joints. Imported rigs use their own joint limit setting for numeric
turns and canvas gestures.

### World Space for painted scenes

Use Layer > New Layer > World Space. In Tool Property, Add 3D places a
solid. Add layer brings a visible unlocked raster or model into the
scene. New plane opens a drawing at the center of the world. Use your
ordinary paint tools. Scene guide shows where the other objects will
line up in the shot. Toggle it off to see the drawing alone. Neither
the guide nor the isolated drawing view appears in exports.

Choose Back to World Space to see the shot. Under World layers, pick
the drawing or object to move, rotate or resize. Depth Z moves it closer
to or farther from the home camera. Edit source returns to its original
layer. Detach keeps its contents in the picture.

Fixed shows the turns you set on each drawing. Face camera presents
all drawings flat to the lens without moving their centers. Nearby art
still passes the camera faster. Solids keep their volume in both modes.

Drag the camera toolbar to Orbit, Pan, Zoom, Look or Fly. Look turns
from the current eye position. Drag Fly upward to advance or downward
to back out. Home restores the view. With a timeline, use Key Camera
at the start, move the playhead, then drag the camera. If the first
click opens timeline setup, finish the setup and press Key Camera
again. Use the Graph Editor for transitions.

Use ordinary layers above the World Space layer for titles, masks
and color adjustments. Audio clips on the timeline can accompany the
shot in a movie. Save a .sue project to keep the editable scene. Choose
Merge Visible to New Layer to copy the frame at the playhead. Flatten
Image replaces the sources. Undo restores them. Detach a source before
merging just part of a scene.

PSD, PSB and CLIP have no such cameras. There, a layer called after the
World Space, with "(camera)" behind it, shows what the camera sees at
the playhead. Its drawings and models stay in the file beside it as
ordinary layers, hidden, and every other layer goes out as usual. Sue
tells you so before it writes. Your scene does not change. Save on a
picture that came from a `.clip` asks for a `.sue` file as soon as it
has a World Space, so the camera is not lost.

### Pencil grain and repeat strokes

Under Sketch, try Pencil at 3, 12 and 96 px. Undo a stroke and draw
it again to get a different grain pattern. Redo brings back the
original pattern. In Sub Tool Detail, open Texture. Use Scale with
brush size for finer texture on a small tip and coarser texture on a
large tip. Vary each stroke changes the deposit at each press. Turn
both off for fixed paper and set Scale ratio by hand. Saved presets
and imported brushes retain their own settings, so enable these
options there if you want the same behavior.

### Safer animation export and browser drawing

Use Export Animation and choose Image Sequence or Export Animation
Cels. On desktop, choose ZIP to keep the files together. The browser
and native mobile pickers deliver a single ZIP automatically. The
browser archive limit is 128 MiB. Break long shots into smaller frame
ranges if needed. Separate sequence files on desktop require unused
names. Change the prefix or choose another directory if a frame exists.

In the browser you can switch drawings while a drop loads. A completed
image goes to the original picture position. If its view was closed,
the image opens separately. Save a project copy before closing a tab.
A browser may close the page without showing a warning.

A new browser tab should take your first brush stroke immediately.
If an animation dialog flags a filename or another setting, it stays
open for correction. You can still cancel it.

### Pen handoff, portable model materials and touch camera controls

When painting on a 3D object on a phone or tablet, drag Orbit, Pan
or Zoom in the strip below the canvas. Release and paint again.
Reset returns to the original camera. Use More for other object actions.

A model added to Materials keeps its resolved companion files, so you
can move the original folder. Two different imports with the same name
get separate entries. If a referenced file is missing, open the model
as a layer or restore the file before adding it to Materials.

On Windows Ink and the web, a pen coming down while a finger is on
the canvas takes over the stroke. Lift the pen and start a fresh
gesture with two fingers to move the view.

### World Space from the camera and the timeline

Open World Space in Sue START for a 1280 × 720 camera, a drawing plane
and a four-second timeline at 24 fps. You can also drop a .sue project on Sue.

Select a drawing or model in the shot. Use Move, Depth, Turn or Scale and
drag it. A drag is one undo step. The camera controls still work above the
shot. On smaller screens look under More. In Tool Property choose Follow
camera to keep one drawing facing the lens, Original angle to restore its
authored orientation, or Match view once to set a new fixed angle.

Frame plane brings the whole sheet into view. Previous view returns to the
earlier camera and canvas zoom on the same frame. Draw here projects brush
marks onto the selected sheet in perspective. Flat view opens the original
drawing for other tools. Back to World Space returns to arranging the shot.

Key layer records the current placement. Advance the playhead and move
the member to add another key. Key Camera works independently. Framing
a plane while camera keys are on also records the shot at the playhead.
Use the timeline graph for individual channels and easing.

### Cel animation and image placement in World Space

Choose Draw here on a drawing, then Animate plane. The original drawing
stays on the first exposure. Choose New cel on the desired frame.
Previous cel and Next cel move between drawings. Use the layer keys for
the whole plane and camera keys for the shot. Turning the timeline off
shows the first exposure. Enable it again to return to the playhead.

On a trimmed plane, the first exposure begins where that drawing was
visible. Gaps stay blank in every timeline, including a planned drawing
that still has only a name. A shared plane keeps the timing of each take.
If Sue cannot reconcile the rows, check the timing or unlock the plane
in the other timeline first.

To move several drawings together, select them in the Layer palette
and drag into another animation folder. Their old exposures become
blanks in each take. The active destination gets consecutive keys
starting at the playhead. A lock on either folder, even in a different
take, can block the move. Undo once to restore their old positions and
timing.

Drop one picture into the canvas while its World Space camera is
selected to position a new drawing under the pointer. The original
image remains editable.

### Selecting a drawing in a crowded shot

With the World Space camera selected, use the numbered list to choose
a plane. Frame plane fits the whole drawing in view. Previous view
returns you to the shot. Follow camera keeps the drawing facing you.
Original angle brings back its saved turns. Match view once sets the
angle for this view and lets you orbit away.

On a phone, open More to choose another transform. The chosen tool
moves to the first position. Draw and Key are the short versions of
Draw here and Key layer. A highlighted Key indicates automatic keying.

### Camera keying and World Space playback

Choose Orbit, Pan, Zoom, Look or Fly, then Key Camera to record your
view at the playhead. Advance the timeline and drag to set another key.
Move returns to arranging planes. On narrow screens the short Key
button is for the plane only when you are arranging it.

### Drawing with a local agent

Give a trusted agent a folder containing copies of your art. With the
[local MCP](docs/local-mcp.md) it can start Sue privately, find commands,
use drawing tools and show progress as images. Ask for a new named
`.sue` checkpoint before ending the conversation. You can open the file
in Sue and edit the drawings and animation keys. Files you already had
stay in place. Your open Sue windows are separate from the session.

### World Space commands and small Navigators

In Layer > 3D Scene, the layers icon adds the selected layer to the
world and the cube returns to its camera. The strip shows Key layer
(auto) once placement animation is active. In a short Navigator the
preview keeps its share of the panel when the controls are side by side.

### Brush testing and dry materials

Open Sub Tool Detail with a brush selected and choose Test brush. Draw
with the active brush and colors, switch tools or settings, and compare
the marks on light or dark paper. Undo test stroke restores the previous
sheet, including after Clear. The sheet is temporary. It never becomes a
layer or an entry in the picture's history. Press Test brush again to
fold it away. Test marks use up to 128 px, without changing the brush.
The pad skips the document's masks, rulers, selections and transforms.

Choose Texture, select Grain, and turn on Vary each stroke to try another
Drawing material. The other texture controls still adjust the result.
Plain grain gives the older treatment. Turn variation off for fixed paper.
An imported picture texture keeps its own pattern. A brush with a larger
tip still has fine texture, and redoing a stroke restores the same mark.

### Duplicate a drawing and mark key poses

Select an animation track and use Animation > Duplicate Animation Cel.
On a hold, the new drawing starts at the selected frame. On an assignment,
Sue looks for the next free frame. Later assignments stay in place. Edit or
erase part of the copy, then step back to compare it with the original.
World Space also has Duplicate cel for animated planes.

Right-click a cel and choose Drawing role, or open the Label submenu in
Animation. A diamond marks a key drawing, a triangle marks a breakdown
and a circle marks an in-between. These marks travel with a drawing, even
when you expose it more than once. Copies start unmarked. Previous key
drawing and Next key drawing skip repeated exposures of the current key.
You can assign shortcuts to these commands in Shortcut Settings.

### Attach a prop to a figure

In World Space choose Add 3D, then Drawing figure. Add an object or
drawing, select it in World layers and choose Set parent. Select the
figure and a joint, for example Left hand. Keep position preserves the
prop's position, orientation and size. Snap to parent moves the prop's
origin to the joint. Edit parent > Clear parent leaves the prop at its
current world position. Undo reverses each of these operations.

Use Edit source on the figure to change a pose. Back to World Space
shows the attached artwork following that pose. Key the figure to move
everything, or key a child to animate its offset. This is a rigid link.
The pose itself is shared by all frames. Choose the parent before keying
the prop. To change parents later, first remove the prop's placement keys.
Disabling the keys leaves them stored. If a joint disappears, Clear parent
also repairs the link. Clear parent links before detaching a layer.

### Save a shot and cut between camera views

Select the World Space camera with the Object tool. Open Camera shots
and click Save view. Type a name first, or let Sue number the shot.
Pick a saved name to prepare an action. Use view recalls it on a still
picture. On an active timeline, Key shot places that view at the playhead.
Choose Smooth, Linear or Hold for new camera keys. Existing keys keep
their easing. Previous key and Next key skip unrelated layer changes.

Cut here keeps the preceding frames, switches instantly at the playhead
and holds each camera channel up to its next key. Sue may add a key just
before the cut to finish the incoming move. Manage can rename, replace
or delete a view without altering keys already on the timeline.

Under World layers, Find a layer searches both layer and parent names.
Combine words in either order. The filter narrows the results to drawing
planes, animations, figures, other models, children or layers with placement
keys. Select a match to edit it, or press Enter for a single result.

### Moving animation between applications

Open a Clip Studio animation as a document to see compatible cel timing.
Check the playback range and blank keys. When importing numbered images,
choose frames and enable Hold identical frames to share a drawing between
successive matching pictures. The frame rate applies to a new timeline.

For a still handoff, stop on the frame you want and export a PSD or PSB.
Sue hides other cels in the copy. The merged image shows this frame.
A Clip Studio export uses the frame for its cover. Changes to the animation
in that file are readable in Sue. Keep the original for Clip Studio.

For older pages imported into Sue, choose File > Recover imported lettering.
Check the list and restore the emphasis in one undoable edit. Layers where
the original lettering cannot be matched safely are left alone.

### Previewing layer modes and switching screens

Open the blend list in the Layer palette. Move over an item or use the
arrow keys to see the effect on the canvas. Choose one to apply it, or
press Escape to return to the original mode. This works on a folder too.

If the whole page was fitted to the canvas, it stays fitted when you
resize the workspace or turn the phone. A custom zoom, pan or rotation
stays yours. Use the shortcut button on a phone. In wider touch layouts
a finger can also reveal the edge bar. Pens can draw to the edge.
Switching to Simple releases any held shortcut keys.

### Light and color on separate layers

Open Edit > Shading Assist with a transparent drawing or an opaque photo
selected. Drag the light around the preview. The center raises the
light. Hold Shift to snap its direction. Choose Cel for stepped tones or
Photo for smooth shading. Adjust reach, strength, color and surface
detail. Show original compares the preview with the starting layer. Add
shadow layer puts a clipped shadow layer above the art. Under Shadow,
One color darkens everything with the same color. From each color gives
every flat color a shadow of its own, so skin, hair and cloth on one
layer each turn the way a painter would shade them. The effect also
respects a selection. Hide it, paint on it or undo to return to the
original. A single exposed drawing becomes a folder cel so the shadow
travels with it.

To color closed line art, put a few color marks on a separate layer.
Select the marks, open Edit > Colorize, choose the outlines as line art
and turn on Isolated transparent flats. The most opaque mark inside each
closed shape supplies its color and opacity. Unmarked shapes and regions
open to the canvas edge stay clear. The new paint goes under the ink.
The mark layer is hidden so you can bring it back for another pass.

For Close and fill, keep Apply to connected pixels only on to skip the
open spaces inside your loop. Turn it off to include them. Check the gap,
tolerance and edge settings if tiny enclosed details are missed.

### Brush sets and shared project saves

Choose a painting brush and open the Sub Tool menu. Export brush writes
a single preset. Export brush group writes the group in palette order.
Choose a fresh name ending in .suebrush and share that file with another
Sue user. The recipient can drop it on the studio or open Import sub tool.
The review shows names and tools before installing anything.

Sue skips identical rows, numbers colliding names and keeps each brush's
own tip order, texture and dual brush. A warning marks multi-layer erasers.
Select one yourself if you intend to use it. Save all settings as default
and Reset work on the imported brushes too. If the library cannot be
saved, pay attention to the message before closing the app. A browser
uses storage belonging to that site. Keep a copy of important brush sets.

For desktop Sue projects in a shared folder, Save checks the file you
opened. If another person or an editor changed, locked, moved or removed
the destination, use Save As to preserve both sets of work. Recovery
keeps the version you actually opened, even after an autosave. Earlier
recovery notes with no version ask for a destination. These checks do
not merge edits or cover file provider and browser downloads.

### Use a phone or a second window as a controller

Open a canvas and choose Window > Companion. The installed studio can
use a phone's browser on trusted private Wi-Fi. Choose the local address
for that network or This device only, then Start pairing. Scan the QR
code on the phone or enter the address and six digits. Check that both
screens show the same four digits before choosing Allow controller.
Connections to the installed app use plain HTTP. Keep the code private.
Use a different connection if you do not trust everyone on this network.

In web Sue, start pairing and choose Open controller. Put that window
beside the canvas or on a second display in the same browser. The canvas
must stay visible. This mode stays in the browser, so use an installed
studio to pair a separate phone.

Tap the tool, size, view, undo or playback controls. Drag on the color
wheel and tap Send color when ready. Recent colors last for this session.
The pad shows the last control it sent. If Sue is busy drawing, typing,
picking colors or showing a dialog, finish the edit and tap again. Locked
brushes keep their size. Use the link in the top bar or Window > Companion
to stop. A different canvas or leaving Paint also ends the connection.

### Oil and watercolor on paper

Choose Round watercolor brush, Flat watercolor brush, Oil paint or
Thick oil paint. Press twice over the same place on different layers.
Compare the color in the middle of the marks and their edges. Oil follows
the direction of your hand. Try a fine line and a wash the width of a
thumb, then compare them with Test brush in Sub Tool Detail.

In Texture, Vary each stroke gives every mark its own deposit. Vary pigment
only keeps the underlying Canvas or Cold press paper in place. Scale with
brush size adjusts the size of the pigment pattern. Paper grain controls
its strength. Older brushes retain their settings.

In Watercolor edge, Scale edge with tip gives narrow tips a finer rim.
Set Range and Blurring width for a round 60 px tip. The line below the
settings shows the adjusted range and blur for the current size and
thickness. Turn scaling off to keep a fixed width.

### Fast successive brush strokes

On a regular raster layer, keep drawing after lifting the pen. The next
stroke can start while the previous one settles. A wet brush picks up the
new paint once the earlier mark lands. Very large strokes may appear a
little behind the tip. Undo takes off the last completed stroke, including
a quick tap in a run of lines. Try a faint line followed by a heavy one.

Save and Undo can wait for pending work. Selections, mask painting, vector
layers and drawing through a World Space camera still finish edits in
order before the next stroke starts.

### Timing and exposure sheets

In Animation > Timeline > Exposure Sheet, tap a frame number to seek
or tap a cell to choose a drawing. A vertical line and name show a hold.
A diamond means key drawing, a triangle means breakdown and a dot means
in-between. Change the frame in the footer, tap Locate to find it, or use
Up, Down, Home and End. The row and column headers stay in view.

On the Timeline, lock a cel to keep editing it while checking another
frame. Unlock to follow the playhead. Use Animation > Edit Track > Copy
Frames, select another animation folder and use Paste as Copied Cels to
paint on an independent copy. Holds within the copy share its drawing.
Paste Frames keeps links to the originals.

Use File > Export Animation to save a timing sheet. To try another
timing pass, save a copy of the picture and use File > Import > Exposure
Sheet. Match existing folder and drawing names. Each imported column
replaces its timing in full. One Undo restores the previous timing.
Sue CSV starts at frame 1. Leave a cell empty to hold or type x to clear
it. Use 'x for a drawing named x. XDTS can also carry key and breakdown
marks and ticks for one cut. Export cel tracks alone. Camera and dialogue
instructions cannot be imported. Check the notice for skipped marks.
Keep the .sue project for the artwork and all of its drawing marks.

### Animating a drawing figure

Select a drawing figure with Operation and Object. Make a timeline, press
Key Figure, advance to another frame and pose the model. Drag a wrist,
turn a joint ring, or select a pose in the library. Sue records the change
on that frame. The first key keeps the pose visible before you start.
Without a key the figure has a single pose. Changing body proportions
affects the whole shot.

In World Space, choose a figure in World layers. Poses opens the library
in the shot. Key Figure records the skeleton and model transform. Key
layer places the actor in the scene. Key Camera frames the shot. A drawing
or model linked to a hand follows its changing pose. Edit source opens
the model for direct manipulation. The strip puts extra actions in More
when room runs out.

Use the two arrows in Tool Property to visit pose keys. At a key choose
Hold, Linear or Smooth for the motion that follows it. Remove Pose Key
keeps the camera and World placement. Removing the last pose restores the
model's original pose. The ordinary Add Keyframe records the full layer.

Open Graph Editor in the Timeline palette. Its first selector lists the
camera or layer, then the joints. A star marks a joint with motion. Pick
Bend, Twist or Swing and edit the angles in degrees. Fixed axes are read
only. A handle can curve the path beyond a joint's limits between keys.
The graph previews a drag locally and updates the drawing on release.

To edit several keys at once, hold Shift or Ctrl and drag a box around
them, or click them one by one. With a pen or finger turn on Select Keys
beside the channel list and do the same. Drag any chosen key to move
them all. Drag the left or right side of their frame to change their
timing, or the top or bottom to stretch their values. A drag stops at
the keys that stay. Interpolation and Delete act on every chosen key.

Change Frame Rate keeps motion keys on their frame numbers. Shortening
the timeline removes later animation keys. Undo restores those keys and
the old rate together.

### World Space model drops and 3D playback quality

Select the World Space camera layer in the Layers palette. Drop one
supported 3D model onto the canvas. Sue centers it under the pointer
at the drawing depth and selects Move. Adjust Scale to fit the scene.
The added object can have its own keys, parent and appearance.
Undo removes it and its track together. Select a regular layer before
dropping to make an independent 3D layer outside the scene.

Under Animation, open Playback Settings and choose 3D Playback Quality.
Adaptive adjusts detail as you play. Full Resolution shows finer edges,
Half Resolution reduces the work on each side and Draft aims for a
quick preview on a large canvas. Small canvases may look identical.
Stopping returns the camera to the full view. These choices last for
the session and leave exports and saved keys alone.

When the drawings are close together on a timeline, the names can use
two rows. Point at an exposure to see its full name.

### Exchanging animation timing and layered color

On an existing Clip Studio animation, drag the start of a cel without
crossing its neighbors, then export a copy. Reopen the copy and check
the timing. New .clip files keep a live timeline for Sue. For timelines
that cannot be represented in native tracks, keep a .sue master and
send a rendered sequence or an exposure sheet with the artwork. The
review distinguishes conflicting timing from a conversion that would
lose settings. A changed file on disk will block the original save.

A Photoshop file may keep a saved selection beside its colors. Sue
leaves that selection out of the displayed transparency. A supported
embedded RGB profile is converted to sRGB for the layers and preview.
An unreadable or unsupported profile gets a warning. The source profile
is not carried through the next export.

### Touch Studio and the playhead

Tap the frame readout to jump to a drawing. Type a frame number starting
at 1, or use the buttons at either end of the field for the first or last
frame. Enter accepts a valid number and Escape closes the dialog. Jumping
does not add a step to Undo.

In Studio on a phone, use Timeline in the bottom bar on an animation.
With Object and a figure selected, the side controls step between pose
keys. The middle button keys the pose. Tap the frame number above the
buttons when present to jump to a particular time. The World controls
offer separate actions for a figure pose, placement and camera. Look in
More when the whole row will not fit.

### Drawing with the phone timeline

In Studio on a phone, open an animation and tap Timeline to work on the
picture and its timing together. You can draw, undo and play with the
timeline open. Turn the phone sideways to move the timeline to the right.
The diagonal arrows give the tracks more room. Close that larger view to
return to the dock. Tap Timeline again to give the whole area to the canvas.

When the shot has little room, tap View or Camera to unfold the camera
controls. Drag a handle for a single move, or tap a mode and drag on the
canvas. Tap the mode again and choose Object to resume placing drawings
and models. More includes the commands that did not fit beside the layer
picker.

### Quiet confirmations

Save a file or register several images in the Material palette. The canvas stays clear. To see a popup after routine actions, open Settings (Ctrl+,), select Display and turn on Show routine notifications under Interface. Switch it off to clear those cards right away. Errors, recovery prompts, undo buttons and transfer controls remain available.

### Editable Shading Assist

Under Edit, open Shading Assist on one drawing, an isolated Normal folder or neighboring flat color layers. Aim the light on the preview. Applying to multiple layers puts their originals in a Normal folder. Open the same command on its shadow to adjust the light without adding another layer. Keep the previous shadow to save a variation. Sue protects hand-painted edits from replacement.

Save a .sue master. Sue can read its lighting settings back from a .clip file it wrote, while other editors can drop the extra data or render edges differently. Photoshop exports keep the result as painted layers and report the conversion.

### Material packs and controller feedback

In Window > Material, select the check mark to pick several materials.
Their thumbnails show a small check. A star marks a favorite. Choose
Export Selected Materials. To use the pack elsewhere, drag it into Sue
or choose Import Material Pack. Check the list and choose Add to Library.
Matching entries keep their local names. If an item matches an existing
material, opt in to combine its tags and favorite. You can cancel the
review without changing your library. Paste is a separate drawing edit.

Delete lists all selected files, even those hidden by a search. It also
removes their placement settings. Keep a pack if you need a backup.

Open Window > Companion to pair a controller. Compare the numbers and
approve on the drawing screen. The controller shows the active tool,
colors, size, zoom and animation position. After a tap it tells you if
Sue applied the change. On the web, use another window in the same
browser profile. Use the local network option only on a trusted network.

### Brush flow and pen direction

Select a drawing tool and open its detailed settings. Use the dynamics
button beside Flow, Brush density or Paper grain to choose pen pressure,
tilt or speed. Lower the minimum and vary your pressure as you draw. A
paper texture must be active to see grain. Zero removes the grain. With
the paper applied once per stroke, the strength can still vary from
one end to the other.

A pressure curve imported with a brush can be more complex than the
controls in this panel. Editing unrelated settings keeps that curve.
The local MCP guide has examples of tilting and rotating the pen with
a reproducible seed. These options do not change your saved brush.

### Drawing with a nib, paper or both

Try a tap and a slow turn with Pencil, Mechanical pencil, Charcoal and Crayon. Lower the texture strength to see the shape by itself. Use the fine lead for a clean eyelid or hatching. A broader pencil leaves longer broken flecks. The dry ink brush fans out into separate hairs. Sumi ink comes to a point.

For a built-in brush with a shaped tip, open Brush Tip in Advanced Tool Settings. Circle uses a plain tip, Nib restores the original contact, and Material lets you choose a different stamp. Picking a material replaces the built-in contact. Use Add to combine tips. A clean G-pen stays round.

### Drawing and checking artwork with a local agent

Use a separate workspace for each job. Start the console with
`sue-cli mcp --workspace <folder> --cpu` for drawing, layer management
and inspection. Omit `--cpu` for offscreen window capture. See
[Local Sue MCP](docs/local-mcp.md) for example requests and limits.

Try keeping ink, shadows, flat colors and highlights in separate layers.
Ask the agent to check the eye highlights before and after a color
change. For a transparent PNG, request `sue_preview` with the new file
name and `paper` set to false. Hide any painted background layers too.
A still can be saved directly without a timeline.

### Protecting drawings and checking imports

Use File > Import Report to review conversion issues. An information
button beside Float indicates unread items. Opening the report clears
the indicator. A brush warning stays available even before opening a
picture. Routine success notifications remain optional.

When a blank exposure selects the whole animation folder, step to the
drawing you want to work on before merging. Merge Selected Layers can
still turn one unlocked drawing folder into a single cel. The rest of
the drawings and their timing stay available. Undo restores the group.

### Reusing drawings and checking a camera move

Choose Animation > New Animation Layer > 2D Camera Folder. Give it a
name and the dimensions of the shot. Move your drawings inside.
Check the camera frame and switch between the guides and the rendered
view. Try changing the output size while keeping room around the shot.

For a repeated movement, Alt-drag a range of exposures. The copies
share the drawings. Change the ink on one and check the other. To
duplicate keys from several tracks, Shift-select individual diamonds
and Alt-drag them together. Pick the interpolation before placing a
new key. Undo returns the copied selection in one step.

Use Animation > Playback Settings > Render Before Starting Playback
when a shot stutters. You can stop during preparation. For delivery,
set a different frame rate in Image Sequence. A two-second shot drawn
at 12 fps exports as 60 images at 30 fps. It still lasts two seconds.

While Sue prepares the selected range, the timeline counts the frames.
Press Play again or Escape to cancel. Once it starts playing, pause
and press Play again without moving the playhead to reuse the preview.
Editing, scrubbing or switching tabs releases it. If the whole shot
doesn't fit, the remaining frames render as they play. Set the range
markers around a shorter passage to check it at speed.

In **Animation > Playback Settings**, use **Play in Real Time** to
keep the action with the soundtrack. If the computer falls behind,
Sue skips ahead. Switch to **Play Every Frame (Silent)** for a drawing
check. The preview slows down to show each frame. The tracks stay as
you set them, including in the exported movie.

On a phone, tap **Timeline** in Studio or **More > Timeline** in Simple
with an animation open. Tap the timeline's **More** button near Play
and choose **Playback Settings**.

Choose **Prepared Preview Size** to turn on preparation. Full keeps
the original detail. Half and Quarter average the image on each axis
so more frames fit in memory. Hover over the time readout to check
the prepared count and size. Stop to see and edit the original image.
Reduce the range if you still run out of prepared frames.

### Auto Paint Frames

Open **Animation > Auto Paint Frames** on an animation folder. Start
with ink on transparency. Choose a color and tap inside the first
closed shape. Try **Sweep** to give several areas the same color or
**Keep Clear** for a reflection. A Project Color keeps the generated
fill linked to its swatch.

Use **Next Issue** to find a lost or conflicting match. Select the
mark and use **Move Mark** to correct it on that drawing. A correction
on a later drawing can guide the intervening poses. **Backward** starts
from the far end. Check small shapes after a big turn or an occlusion.
A plausible match can still be wrong. A gap setting of one to three
pixels can bridge a small break without changing the ink.

**Save marks only** stores the instructions. **Paint Frames** adds
editable masked fills under the ink on the resolved drawings. A hold
or a reused drawing shares that paint wherever it appears. Undo once
to reverse the pass. Removing a mark keeps its paint. To remove the
paint, select a saved mark, use **Clear Fills...** and review the count
before confirming. Sue keeps the mark for the next pass.

For a turning head, put rear hair in the lowest animation folder.
Place the neck above it, then the face, then foreground locks. Draw the
neck behind the jaw and continue the eyes behind the bangs. This lets
you change one color without cutting holes in a different part.

### Checking an animated drawing in the full stack

Choose Animation > Auto Paint Frames. Add a mark to the ink drawing. Select All Layers to see the proposed color with the other artwork in place. For example, you can check the hair below a neck and the bangs above an eyelid. Use Previous, Next or the frame number for exact poses, including holds. Play loops the chosen range. Zoom to inspect an edge and drag to pan. Edit Marks returns to the drawing. Cancel leaves the paint and timing unchanged. The proof includes the paper and leaves the camera and onion skins off. Large previews are reduced. If the stack cannot be previewed, Sue says so.

Drag a folder near the top or bottom edge of another folder to place the whole stack in front or behind it. Use the middle of an ordinary folder to put something inside. Animation tracks stay separate when dragged across one another. On a phone, open Layers, then Actions to move the selected row. A folder moves with all of its contents. Move Up and Move Down can step ordinary layers through regular folder edges. Use a deliberate drag to move a drawing out of its animation track, since doing so blanks its old exposures.

If two parts move separately, check areas that pass behind other artwork. The tracker can follow nearby details, yet a large turn or a change in the line art can still need a correction. Review uncertain marks and play the shot through before applying.

### Make, time and check a shot

This first exercise uses a partner for every stroke. For a moving tuft or
a disappearing line, see **Lines that appear or disappear** below.

For a turn or a blink, start with an animation folder. Put one vector
drawing at each end of a hold. Keep the same number and kinds of strokes.
Select a frame before the second drawing and open **Animation > Generate
Inbetweens**. Scrub to the middle. Use **Match** to swap a pairing or
reverse a stroke. In **Bend**, move the handle to guide a point along an arc.
Choose **Twos** for a new drawing every two frames. A short final hold
is possible. **Generate** adds editable drawings in one undo step. A
painted key keeps its fills. Run **Auto Paint Frames** again to color
the new line art and review any overlap before applying.

To trace a neighboring cel by hand, use **Animation > Shift and Trace**.
Choose the previous or next cel and align its reference on the canvas.
The tool can be turned off to draw without losing the alignment.
Reset one reference or all of them to see their original positions.

Open **Animation > Timeline > Exposure Sheet**. Drag over cells or tap
**Extend** and then the opposite corner. **Fill Down** holds the top
drawing of each column. Copy and paste linked exposures to reuse a
drawing. Use **Timing** for ones, twos, threes and repeats. Small screens
put the commands in the three-dot menu. A pasted drawing still shares
edits with every other appearance of the same cel.

For dialogue, prepare separate mouth drawings. Open **Audio Clip Settings**
and choose their animation folder. Use loudness for broad opening and
closing or paste one frame and symbol per line. Frame 1 is the first
frame of the trimmed clip. Match each symbol to a cel. Check the ranges
and give permission to replace existing assignments only when intended.

For a scanned sequence, drop the pictures together and choose **Frames
of a new animation folder**. Turn on **Prepare scanned drawings**. Choose
the punched edge and any cleanup options. **Prepare and Review** shows
the alignment before import. Check failures before deciding to skip a
sheet. The original files stay untouched.

### Drawing at 12 fps in a 60 fps shot

Make a 60 fps timeline. Give each character its own animation folder.
Keep the train, camera, light effects and other continuous movement on
separate rows. Drag across frames 1 through 25 of a character's row and
choose Animation > Edit Track > Actor Timing. You can also open it from
the timeline's context menu.

- Choose 12 under Drawing grid. After a drawing, New Animation Cel moves
  to the next mark. The lower ticks fall on frames 1, 6, 11, 16 and 21.
  Existing cels stay in place. To put their starts on these marks, choose
  Respace existing drawings and review the proposed changes. Blanks and
  the first drawing after each blank stay put.
- Choose 12 under Movement to hold the character's position and pose for
  the same five frames. Use Full here for a smooth pan across held drawings.
  The upper marks show when movement changes. A canvas drag during a hold
  edits the pose you can see.
- Leave frames 26 through 45 at Full for the fast turn. Use 12 again on
  frames 46 through 60. To draw on every frame of a slow section instead,
  select it and choose Full for the lanes you want to change. Keep leaves
  a lane untouched. Undo restores the previous timing and any moved cels
  together.

The timeline and movie still run at 60 fps. Camera, fade, sound and effect
keys are independent of the movement marks. The graph keeps every original
key, including those between marks. Switch Movement to Full to see them
on their original frames. Increasing the rate does not create new drawings.

### Character animation and timed color

Draw each piece on its own layer. Put long hair behind the neck and collar. Keep the fringe above the face and leave overlap at elbows and wrists. Select the upper arm in the Layer palette, choose Animation > Animate Limbs and select the lower arm and hand from the same folder. Place the shoulder, elbow and wrist in Bind. In Pose drag the wrist to set a key, or tap the elbow to reverse the bend. Move a diamond on the strip to change the timing. Review the movement before applying. The hand or foot can follow the lower part and have a separate end angle. Apply saves the rig as one edit. Use the regular Undo for the rig, or the arrows in the editor to undo a trial pose.

Layer > Project Colors > Animate Project Colors lets you key a swatch on the current frame. Linear blends to the next key. Hold keeps a color until another key. Click a dot or drag the colored strip to scrub. Looks remembers a group of colors so you can key a whole lighting change. A key changes every linked fill at that elapsed time, including other pictures at different frame rates. Palette edits have separate undo and redo. If an edit is blocked, check all uses of that color for locked layers or timeline rows. Stills and frames before the first key keep the base color.

Select an image or folder on the timeline and open Animation > Timeline Effects. Add an effect, set a value and move to another frame. A value change keys that stage. Change the order to choose whether a highlight glows before or after a blur. Compare shows the layer with the stack bypassed. Switch a stage off to retain its keys. Remove deletes the stage. On narrow screens use Edit stack for order and Settings for values. The stack is shared by the layer's whole animation. A Through folder with active effects is composited together first.

To make a copy of the current composite, use Merge Visible to New Layer. Rasterizing one drawing samples its local colors and effects and replaces that drawing at every exposure. Work on a copy if you need a different version on a single frame. Never flatten the only copy of an animated project.

### Select overlapping artwork and protect exposed drawings

For a lock of hair crossing a collar, choose Operation > Select layer. Click normally to select the top painted layer. Change Click to Cycle below, then tap at the overlap to select the next layer underneath. After the back layer a tap starts again at the front. Choose All at point to select the whole stack under your tip. Exclude paper, draft, text or locked layers when needed. Dragging a box still finds the layers touching that area.

Choose Layer > Change Selected Layer > Reveal Active Layer to open the folders containing the active drawing. Collapse All Folders closes the list without hiding paint. A folded group can contain the active layer. On touch layouts open the layer list and use its Actions menu.

In Animation > Edit Track, Select Previous Assigned Drawing and Select Next Assigned Drawing move between exposures instead of visiting every frame in a hold. Check which drawings you want to edit before recording an Auto Action. An assignment, layer or track may be locked in a different timeline. Unlock the intended drawing before replacing it. To keep the original cels while making a snapshot, merge the visible result to a new layer.

### A 2D avatar for streaming

Start with File > New Avatar Drawing or import a layered picture. Place the back hair below the neck. Draw the eye whites, irises, lids, brows, mouth shapes and accessories on their own layers. Hide the closed lids, smiling mouth and talking mouth in the normal drawing.

Open Animation > 2D Avatar. Try a wink, then check the parts. Drag to turn the head. In Parts, tap the portrait again to reach a drawing behind the first one. Use Warp to bend a strand out of the way or center its rotation on a new pivot. Save expressions, check speech and choose Keep Rig. Save the picture as a Sue project to keep editing.

Export an Inochi puppet for Inochi Session or load the offline HTML as a local Browser Source. Press H in the player for controls. The microphone and VTube Studio link start off. Use the PSD option to make source artwork for rigging in Live2D Cubism Editor. The [avatar guide](docs/avatars.md) covers each player and PNGtuber setup.

For layered expressions, put the teeth, tongue and lip ink of the open
drawing in a folder called Mouth open. Use Mouth smile for the smiling
version. Hide those two folders in the still portrait. Sue makes the pieces
of each drawing speak together. The original mouth can stay visible.
Draft layers and artwork in a Sketch or Reference folder are skipped
when suggesting the rig.

In Motion, set keys for a turn or a change of expression. Press Space to check the loop. Try Performance in Inochi Session, K in the HTML player or Animated Mini in veadotube mini. For an existing Cubism rig, take the motion and expressions from the Cubism motions archive.

When exporting to Inochi Session, leave Include live expressions on. In Animations, choose a Live clip to smile or wink while you keep speaking and looking around. Use Shift + Stop to return to tracking immediately. Lower the texture size for a smaller puppet on a second computer.

Choose Illustrated VRM in Export for a character that VSeeFace or Warudo can drive. Give the artist credit. Aim the player's camera at the face and shoulders. This is a front-facing portrait, so keep head turns small. Check both eyelids and talk while smiling.

In Export, choose OBS and Streamlabs. Start a local source if your viewer needs a URL. Turn on Follow VMC motion first to follow VSeeFace or Warudo. Copy the address into your viewer and keep the editor open. To change the drawing in the source, stop it, start it again and copy the fresh address. Saving a plain HTML file works without a running copy of Sue.

### Bristles on a brush tip

For a dry accent on hair, choose Brush, India ink, Dry ink. In Sub Tool
Detail open Brush tip and adjust Bristle gaps. Higher values leave
more space between the hairs. Press lightly or lean the pen to leave more
paper on one side. Zero restores the regular imprint of the selected tip.
The tip itself can have gaps even with the control at zero. Keep a copy of
your brush when trying a new setting.

Oil paint, Thick oil paint and Gouache also respond to the pen with
different amounts of separation. This control works on material tips that
stamp the drawing color. Circular tips, ribbons, spray particles, erasers,
blenders and tips using their own colors keep their usual behavior.

When importing a Clip Studio brush, Sue looks for the original named
material before using a preview. Keep the source file if the import report
mentions a missing picture or a fallback.

### Lines that appear or disappear

To animate an eyelash that vanishes or a crease that appears, keep at
least one matched line between the keys. Open **Match**. Squares mark
strokes that belong to only one drawing. If the eyelash turns into the
crease, choose the eyelash and click **Unpair**. To join two unmatched
strokes, choose a square on each key. **Undo** restores the last match
and its bends. **Reset matches** returns to the automatic choices.

In **Preview**, set **Change at (%)** and scrub through the motion. At
0% the first generated drawing uses the new lines and stacking order.
At 100% they wait until the last key. The percentage follows the chosen
easing. Leave **Follow nearby ink** on for a tuft moving with the head.
Turn it off to keep the detail where you drew it. Check overlapping
lines before generating.

### Protecting reflections in Auto Paint Frames

Put a color mark inside the iris and a **Keep Clear** mark in the
reflection. Review the other drawings with **Next Issue**. If a break in
the reflection's outline lets ink color flow into it, Sue can hold back
that fill and keep painting unrelated areas. **Next Issue** centers a close-up on the
protected detail. The hollow circle leaves the gap visible. Choose **Fit**
to see the whole drawing again.

Try a small **Gap (px)** for a tiny break. For a larger opening, fix the
ink and review the drawing again. Check the next closed outline too,
especially when there are two similar highlights. Existing paint on an
unresolved drawing stays in place. You can clear a saved mark's generated
fills for a range before retrying it. Reused cels share the result.

### Choosing an exact frame rate

In the new animation or timeline settings, pick **23.976**, **29.97** or
**59.94 fps** for broadcast timing. Sue keeps the exact rate when you save
or rename the shot. Select **Whole fps** to type a rate such as 12 or 60.

For a different rate choose **Custom**, enter a fraction and choose
**Apply**. For example, 30000/1001 gives the broadcast rate. A project
that really needs the decimal number 29.97 uses 2997/100. These are
slightly different rates even when a short readout looks the same.

A timeline can hold up to 100,000 frames. The seconds and remaining
frames in a timecode use the nominal frame count. Check the displayed
elapsed duration before recording sound.

When exporting an image sequence or movie, use the
timeline rate to preserve each drawing and hold. Choose another rate
to sample the drawing visible at each output frame. Sue rounds the
duration to the nearest output frame. Choose **Match timeline** to
restore the original rate before export.

### A new canvas on a phone

In Studio, open **File > New**. On a narrow screen the project tabs wrap
into rows. Select **Animation** and scroll below the canvas settings
to find the timeline and the output frame. A preset can show a shorter
name here. Check the four blank space values for the margins. **OK**,
**Cancel** and **Register preset** stay in the footer.

When a frame rate preset has focus, use the arrow keys to step through
rates. Space or Alt+Down opens the list. Enter selects a row while
the list is open. With the list closed, Enter confirms the form.

### Fine detail, shadows and light in World Space

Set a drawing or model's blending mode in the Layer palette. Try
**Multiply** on a painted shadow or **Screen** on a light. As the camera
moves, each pass mixes with what is farther away at that pixel. A fold
or crossing can change which drawing is in front. Use the camera
layer's own opacity and mode for the completed shot.

Inspect the image while paused or export a full-size frame for sharp
outlines. Sue can use fewer samples while you move the camera or use
a reduced playback preview. A large frame can take longer at full
detail. You can move through a model and still see the parts of a
triangle in front of the camera's near clipping plane.

### Timing dialogue and camera directions

In **Animation > Timeline > Exposure Sheet**, open **Cues** to add a
dialogue or camera column. Tap the heading to rename it. Tap a cell
to enter a speaker and a line, or a direction and its camera settings.
Use **Continue previous cue** on the next frame to carry the line
forward. **Clear** removes the selected frame's cue. If the cue
continues past that frame, the next frame restarts the instruction.
Open a heading to move its column within the dialogue or camera group.
You can remove an empty column after clearing the cues inside it.
Sue protects columns with stored XDTS records or metadata.
These are notes for the team. They do not play audio or move the camera.

Choose one table when importing a book of XDTS sheets. Save a new XDTS
file for the active timeline and keep the original book for other cuts.
CSV carries drawing timing only. Sue asks before leaving out dialogue or
camera columns. Clear or move late cues before shortening the timeline.

### Place editable artwork in World Space

Select the World Space camera and choose **Add layer**. Choose a visible, unlocked vector layer, text layer or ordinary layer folder. A folder keeps its children, masks and effects together as a single plane. Keep the camera and other World Space members outside that folder. Use separate planes when artwork needs different depths.

Select the plane in the camera and choose **Edit source**. Text opens with the Text tool. For a folder, choose a child in the Layer palette to work on its original contents. **Back to World Space** returns to the camera with the plane selected. **Frame plane** shows that plane through the camera. **Previous view** restores the camera angle you used before framing.

Move, rotate, scale and key the plane as a whole. A live source keeps its native tools on the flat canvas. Use a raster drawing plane for **Draw here** or **Animate plane**.

To place an existing character in a shot, select the **animation folder**
in Layers, then choose **Add Selected Layer to World Space**. The camera follows the
assigned drawings, holds and gaps. Choose **Draw** to work on the
drawing at the playhead. Move the folder to position the whole actor.
Detach to return to the regular layer stack with all the timing intact.
Each timeline must have a matching row for the folder. Use direct
raster drawings with 8-bit color.

On a phone, attaching a layer or returning to it leaves the World
controls on screen. Choose **Edit source** and tap **Edit** for
lettering. Tap the words in the Text dialog, make the change and tap
**OK**. The color swatch and the two directions fit in a narrow dialog.
To find the camera, attachment and exposure sheet commands with a
keyboard, open command search with Ctrl+Enter.

Agents can create and revise native lettering with `sue_text`. Inspect
or preview the words and their bounds, then apply the revision to the
same layer. You can continue adjusting the lettering with the Text tool.

### Cutting pictures and sound in Storyboard

Select the incoming panel and open **Timing & sound**. On smaller
screens, use the arrows below the tabs and choose **Timing**. Choose **Cut**,
**Dissolve** or **Wipe**. Overlap counts toward both panels. Two
12-frame shots with a three-frame dissolve play for 21 frames. Leave
each panel at least one frame to itself.

Enter a negative **Sound start** to hear a voice before the new image.
A positive **Sound end** lets a sound continue under the next shot.
Use the source recording's available lead and tail. Concurrent sounds
mix together, so check the level of the overlap.

On a small screen, open **Export** first. **Export Animatic** makes a
small movie for review, up to 640 x 360. **Export Full-size Animatic**
uses the output frame or the whole canvas. Check the sound switch before
exporting. Both are MP4 files anyone can play. Choose AVI in the file
window for a program that wants it. In a browser, and where the system
has no MP4 encoder, the animatic is an AVI.

### Read and browse exposure sheet cues

Select a dialogue or camera cell. The arrows beside Frame move to the previous and next instruction in that column. They skip blank frames and continuations. On a held frame, Previous goes to the original instruction. The ends of the column stop navigation.

A held dialogue row shows the original frame, speaker and full wrapped text. To revise the line for the entire hold, use Previous to edit the original. To start a different line here, turn off Continue previous cue. A camera continuation shows its source instruction above the values stored on this particular frame. Camera values keep the strings you enter, including empty positions. Cues are sheet notes and do not play audio or move the camera.

Apply or cancel a draft before navigating, adding a column or changing the continuation. Clear removes the stored cue when no edits are pending. On compact screens, the plus beside Column adds a column.

On a tall phone, a flat preview above the footer shows the column, frame and part of a cue. D means dialogue and C means camera. When the current frame is blank, the preview offers an upcoming cue, or the last previous one if there are no more. Use its arrows to browse and tap the text to read the complete instruction. This leaves the drawing selection and any unfinished cel name intact. Cues in the footer opens the selected drawing frame in the remembered column. Short windows keep the preview space for the grid. Their editor has the same navigation arrows.

When an XDTS file contains several tables, the Import XDTS title shows their count. Choose one table by its number, name and duration. The other tables stay in the source file.

### Trace over a movie

Choose **File > Import > Movie** and pick an MP4 or MOV, or drop the file
on the canvas. It becomes one layer on the timeline, starting at the
frame shown, and shows the picture of the frame the playhead is on. Draw
on a layer or an animation folder above it. Lower the movie's opacity to
see your lines better.

- Drag its clip on the timeline to change when it starts. **Set as first
  displayed frame** and **Set as last displayed frame** cut its ends.
- The Object tool and Layer Property move, scale and turn it. Hiding,
  locking, masks, folders and export work as on any layer.
- You cannot draw on the movie itself. **Rasterize** turns the picture
  shown into a normal layer.
- It keeps its own speed when the timeline has another frame rate.
- Its sound comes along on an audio track of its own, up to ten minutes.
  For a longer movie go to its first frame and pick the same file in
  **File > Import > Audio**.

**File > Create New from Movie** makes an animation with the movie's
size, frame rate and length, the movie at the bottom and an empty cel
above it to draw on. On a phone it is on the New canvas page.

While you drag the playhead the last picture stays until the right one
is ready. An export always waits for the right one. The whole file is
kept in your project, up to 1 GB, so the project becomes that much
larger. Sue decodes these movies on Windows only for now: on other
systems the layer stays empty and Sue says so. GIF, APNG, WebP and
Motion JPEG AVI still come in as cels.

### Check a movie before saving it

Choose **File > Export Animation > Movie**. Check the source frames,
the number of output frames, the running time and the encoded width
and height. The two frame counts can differ when you change the
frame rate. An encoder that needs even dimensions can add one row
or column at the edge.

Sue checks the sound for the chosen range. If an MP4 encoder cannot
write AAC, use AVI to keep the recording. You can also clear the
sound option to make a silent MP4. The available formats depend on
the current device and browser.

On a phone, the World Space toolbar shows the frame and names the
track you will key. Check for **Key layer** or **Key Camera** before
tapping. The automatic label means that further moves will record keys.

You can read Japanese dialogue, shot titles and layer names in the
interface even when your browser or device has no Japanese fonts.

### Match two raster drawings

On the Timeline, select a raster drawing with a hold before the next
key. Choose **Generate Inbetweens**. Match the same landmark on both
drawings. One pair moves the artwork. Two can turn and scale it. Add a
third away from the first two to shorten a forearm in perspective.
Use **Bend** to arc the path of a fingertip or let a sleeve trail behind.

Select a pair and zoom in for a closer look at both keys. Drag empty
space to pan each drawing separately. A mouse can also pan with the
middle button. **Fit** restores the whole view. Opening **Preview**
after an edit shows the whole drawing first. If a bend fails, its
handles stay available on the first key so you can adjust it.

For rotation, match at least two landmarks. In **Bend**, choose the
wrist or another pivot. **Turn around pair** bends the other paths
to keep the reach at the midpoint. It keeps the pivot's own bend
and replaces the others. Undo restores their previous paths.

Use **Masks** to separate overlapping parts. Draw a simple outline
on each key and place the front part last. Choose when each part
starts using the second silhouette. Check both sides of that change
in Preview. Draw in any hidden details you want to reveal.

Check spacing and timing before generating. Sue inserts editable
drawings in one undo step and leaves both original keys in place.
Matching flat cel folders can have one changing raster and up to seven
unchanged layers, with identical static masks. Moved layers, linked
fills, nested folders, mixed layer types and effects can block this
operation. Save the new cels to keep them. The editor's point pairs
and masks are temporary.

### Pencil pressure and Wet wash

Use the factory Pencil to switch between fine construction lines
and broad side shading. The pencil still deposits a different pattern
on each stroke. Grain stays aligned with the paper as you switch sizes.
Turn down the paper texture to reduce the tooth.

Use Wet wash on a layer that already has color. Drag from the paint
into an empty area for a streak that picks up its color. Change the
paper strength and the watercolor edge separately. The edge becomes
wider with the brush. The pooling and pigment approximation are stroke
effects. The paint does not keep spreading after you lift your pen.

Saved brushes retain their own settings. Use the current factory
defaults to try both changes.

### Keep separate imported tips

You can import two brushes with the same display name. Sue stores their
tip images separately. Try both on a new layer, save the palette and
reopen it. If a SUT brush reports that an image could not be read, keep
a copy of the original download. A proprietary layer may have only a
thumbnail available for painting.

### Getting around on a phone or tablet

Home on Sue START lets you resume a canvas or begin with a preset.
Custom opens the full new canvas dialog. Use
Projects for your recent work, favorites, labels, search and list or
grid view. Draw resumes your canvas or starts a blank Illustration.
Open uses your file picker. At very large interface sizes, look in
More for Open and in the top bar for Home. More also includes recovery, the command palette, settings
and the startup preference.

In Simple Mode, use the bottom row to choose a tool, switch to the
eraser, adjust brush size, pick a color or open Layers. More includes
the full tool list, brush presets, image import and transform. You can
hide the sliders to free up space for your art. Drag a slider to adjust
the current value, tap the line to jump, or tap the number to type.
Sizes opens the preset diameters. The finger button says Draw or Pan
to show what one finger does. Studio Mode keeps the desktop toolset.

### Phone keyboard and Back

On a phone or tablet in a browser, tap an editable field to type. The
browser supplies the on-screen keyboard when available. Tap elsewhere
to leave the field. The desktop keyboard still works.

Android Back first dismisses a menu, panel, search or other open control.
From Projects or More it returns to Home. From the editor it returns to
Sue START and leaves the drawing open. From Home the usual quit checks
still ask about unsaved work.

### Finger drawing and Layers on phones and tablets

In Simple Mode, a finger drawing a line means a finger can draw on the
canvas. Tap it to see a hand for panning. A pen keeps drawing in both
modes. In Layers, tap the title or the arrow to make room for more rows.
Drag the top edge to resize the panel. Tap Find to narrow the list by
name and Done to return to all layers. The button with an X closes the
panel.

### Import a brush with an agent

On an open canvas, ask the local agent to drop a brush file. The result
includes how many brushes were installed and the name of the selected
brush. Check the preview or missing-material counts before painting.
Your brush list belongs to the current session. An import alone leaves
the project history unchanged.

### Undo a brush stroke before leaving

On a plain drawing, Undo can return you to a clean blank or a saved
canvas. Redo brings back the stroke and the warning about unsaved work.
The warning stays in place when Sue cannot confirm an exact return.

### Keep your brush when switching tools on mobile

Select a drawing brush, open All Tools and choose Eraser. Tap Eraser
on the drawing strip to return to the same brush. The size and opacity
controls in Studio respect locked presets. Unlock a preset in its tool
settings before changing it.

In Projects, type a name or label and press Enter. Sue uses the whole
search, including the characters committed by the keyboard as you
press Enter. If there are no matches, the search stays open.

### The touch launcher

The mark above Home, Projects or More shows which page is active.
Tap the round pen to draw. On taller screens, the preset names,
line icons and sizes have more room. Returning to a drawing works
the same way in either orientation. On desktop you can still drop a
file anywhere on Sue START or choose **Open file**.

### Cast shadows across a World Space scene

Select the World Space camera, open **World Lighting** in Tool Property
and choose **Shared**. Models now share direction, brightness and
ambient settings. Turn up camera follow to keep the same lit side
toward the lens. Use the shadow color, strength and softness to
match the painted background.

Models cast onto nearby models and drawings. To cast a painted
silhouette, select its plane and turn on casting in **Shared shadows**.
Choose whether that layer also receives shadows. The switches apply
to the whole member, including all cels of an animation folder.

Key lighting at the start and end of a move. Use the camera timeline
to adjust the timing. Return to **Local** to see each model's own
lighting without losing the shared setup or its keys.

### Color depth

A picture has 8 bits for each color, which is enough for most work.
Choose **16 bit** when a picture has long soft gradients (skies, skin,
light) and you plan to correct its tones strongly: 8 bits can show steps
there, 16 bits stay smooth.

- For a new picture: File, New, **Color depth**.
- For the picture you have: Edit, Canvas Properties, **Color depth**.
  Going to 16 bit changes no color. Going back to 8 bit rounds the
  colors. You can undo both.

All tools work the same. A 16-bit picture needs about twice the memory,
and big soft brushes take a little longer. Your screen still shows 8
bits, so you see the difference after a correction and in the files.

Save or export as PSD, PSB, PNG, TIFF, PPM or JPEG XL to keep the 16
bits. Other formats get the 8-bit look. A 16-bit file opens as a 16-bit
picture.

These still work in 8 bits, and what they change is exact 8-bit color:
text, dust removal, 3D layers and images made by the color match tools.
The Eyedropper picks an 8-bit color.

### Which movie format

- **MP4 (H.264)**: to send, post and watch. On Linux, macOS and FreeBSD
  install ffmpeg and it appears in the list.
- **MOV for editing (422 HQ)**: to go on in Premiere, Resolve, After
  Effects or Final Cut, which open it as Apple ProRes 422 HQ. Large files,
  hardly any loss, no transparency.
- **MOV for editing, transparent (4444)**: the same with a see-through
  background, as Apple ProRes 4444. The Paper is left out, so you can lay
  the animation over another picture.
- **AVI (Motion JPEG)**: for old programs.

### Render Queue

In an export dialog press **Add to Queue** instead of Export and pick the
file. The Render Queue window opens. Sue keeps the animation as it is
now, so you can draw on, even in the same picture.

- The exports are made one after another.
- **Stop** pauses, **Start** goes on. Closing Sue pauses too; the queue
  goes on the next time you open Sue.
- **Remove** takes an export out. **Retry** makes one again that failed.
- If somebody changed the file in the meantime, Sue leaves it alone and
  says so. Move or rename it and press Retry.
- Click a finished export to see its file.
- You find the window again at File > Export Animation > Render Queue.

The queue is there on Windows, macOS, Linux and FreeBSD.

### Cut List

**Animation, Cut List** shows an episode: each page of the story is a cut,
with a small picture, its number, name, length, stage, retake, artist and
how many review notes are still open. A length of `3+12` is three seconds
and twelve frames. The line above counts the cuts, those that are done, and
the whole length.

- **New Cut** puts a blank cut after the picked one, with the same size,
  paper, frame rate and length. In a picture that is in no story yet it
  begins one.
- Click a row to pick it, Shift or Ctrl for several. Stage, Retake and
  Artist then change all of them, as one undo step. On a touch screen, tap
  the number to pick one more.
- Double click a row to open its cut. Click its name once more to type over
  it. Drag a row to move the cut; on a touch screen, drag it by its number.
- **Show** lists only the retakes, one stage or one artist.
- **Add to Queue...** makes a movie, an image sequence or an animated
  picture of every cut in the list, or of the picked ones when there are
  several. You choose the settings and the folder once. The files have the
  names of the cuts. A cut without a timeline is left out.
- For a movie, **Files, One movie** puts all the cuts one after another into
  one file with the name of the story, each with its own sound. All of them
  play at the frame rate you choose. A cut of another shape keeps it, with
  black beside it.
- The button beside it copies the list as a table for a spreadsheet.

A copy of a page starts without a stage and without a retake, since nobody
has drawn on it yet. The artist stays.

In a shared folder every cut is a file of its own, and the list shows all of
them, with who has one open. Double click a row to open its file. You change
the stage, the artist and the retake of the cut you have open. What the
others change is in your list about a minute after they save. **New Cut**
puts a blank cut of the same size and length into a new file, named after the
last one. **Add to
Queue** exports the cuts of the open file. A file you put into the folder by
hand shows only its name until somebody saves it there.

### Audio Mixer

Open it with **Animation > Audio Mixer** or from an audio track's menu.

- Every audio track has a strip. Drag the fader for its level and the dial
  for left and right. Ctrl+click puts either back (on a tablet: press long,
  Reset to Default).
- **M** mutes, **S** plays only that strip. Muted always wins.
- **Effects** opens the effects of a strip. The button is lit while one is
  on. Drag a bar while the timeline plays and listen. A double click sets
  it back.
  - **Low Cut** takes away rumble, wind and hum below the voice. 80 Hz is
    right for most voices.
  - **Low**, **Mid** and **High** make the sound fuller or thinner, nearer
    or further away, brighter or duller.
  - **Compressor** brings quiet and loud words closer together. More is
    stronger.
  - **Reverb** puts the sound in a room. **Size** goes from a small room to
    a hall.

  For a voice, start with Low Cut at 80 Hz and the Compressor at 30 to
  40 %. For a whole scene in one room, put the Reverb on Dialogue and not
  on each voice.
- The choice on a strip says where the track goes: Dialogue,
  Music, Effects, or straight to Master. Moving the fader of Music turns all
  your music down at once.
- The meter runs while the timeline plays. A mark on Master ("Too loud") means the
  mix is too loud. Turn Master down and play again. Nothing crackles
  meanwhile: a limiter holds the peaks.
- To make a level change over time, go to a frame, press the key button on
  the strip, go to another frame and move the fader. The keys are on the
  timeline and in the Graph Editor like all others.

### The sound for a studio

**File > Export Animation > Audio** writes the whole mix as WAV. Tick
**Also write Dialogue, Music and Effects as files of their own** to get four
files that fit under each other in any program.

### To an editing program and back

1. Make a storyboard (Animation > Storyboard). Without one the timeline is
   sent as it is, a shot for each label.
2. **File > Export Animation > Export Edit List**. Take OpenTimelineIO for
   Resolve, Premiere and Hiero, EDL for Avid. Choose movies, PNG pictures, or
   only the list.
3. Open the list in the editing program. The shots and sounds are in the
   folder beside it. Keep the two together.
   A film at 12 or 8 fps arrives at 24 fps with its frames held, because
   editing programs have no 12 fps. It counts back when it returns.
4. When the cut changed, save it there as OpenTimelineIO or EDL again and
   choose **Import Edit List** in Sue. Sue shows what will change in your
   storyboard first. One Undo takes all of it back.

Sue takes over the order and the lengths of your shots, their fades and
names. New clips, effects and moved sounds stay in the editing program. Sue
lists them so you know.

### OpenEXR

OpenEXR (.exr) is the file of film and 3D programs. Colors in it are
light, not paint, so they can be brighter than white.

**Opening one.** Use File > Open, or drop the file on Sue. Each layer in
it becomes a layer with its name. The finished picture is at the bottom
and shows; the other layers are off. Depth, normals and ids become gray
layers, also off. When something in the file is brighter than white, Sue
asks for the **Exposure**: lower it until you like the picture. A
numbered run of files (name.0001.exr, name.0002.exr) comes in like any
image sequence: drop them all at once on the canvas, or choose them all in
File > Import > Image. There is one Exposure for all. A file you open as
a canvas of its own makes a picture of 16 bits.

Sue paints in the colors of a screen. What is brighter than white after
the Exposure becomes white.

**Writing one.** File > Export (Single Layer) > .exr (OpenEXR).

- **Layers**: every layer and folder by itself too, with its name, next to
  the finished picture. Correction layers change what is below them and
  have nothing to show alone, so they are only in the finished picture.
- **World passes**: when the picture has a World Space camera, what it
  sees taken apart. `color`, `light`, `shadow` and `ink` added together
  (Plus in Nuke, Add in After Effects) are the camera's layer. They can be
  below zero where they darken, so do not clamp them. `Z` is how far away
  things are. `CryptoObject` is for the Cryptomatte tool: click a layer to
  get a mask of it. `motion` is how many pixels each point moves to the
  next frame, right and up.

The file is linear with the usual sRGB colors (Rec. 709) and premultiplied
alpha. Read it as "linear" or "scene linear", not as "raw".

**A sequence.** File > Export Animation > Image Sequence with the format
OpenEXR has the same two choices, and so has the Render Queue. Every
frame has the same channels, also where a layer is empty.

### Export all pages of a story

Story, Page Management, Export All Pages (or File, Export Multiple Pages,
Batch Export). Choose the format, the pages, and the size. The line at the
bottom shows how the files will be called: they carry the number of the page
in the book, so exporting pages 5 to 8 again replaces just those files. Two
pages combined are one file (`Book-004-005.png`) or two. "Up to the trim
line" leaves the bleed away, for reading on a screen. If pages have layer
comps, you can export one of them, or every one into its own folder. A width
you type is the width of one page; two pages combined come out twice as wide.
PSD and PSB keep the layers and leave out page numbers.

### Change the canvas height

Edit, Change Canvas Height. Type the new height or drag the lower edge on the
canvas. The picture stays at the top. If something drawn lies below the new
edge, the dialog says how far down the drawing reaches. Undo brings it all
back in one step.

For more or less room between two panels, set **Change at** to **A line**. The
line starts in the middle of what you see; drag it to the place, then drag its
edge down for more room or up to take room out, or type both numbers. All that
lies below moves on every layer. Words and balloons on the line stay whole and
go up or down with their middle, a panel on it grows or shrinks, and rulers
and notes go along.

### Tones of the same settings

Select an area and choose Layer, New Layer, Tone. With "Add to the layer with
the same tone" on, the new tone joins a layer that already has the same
lines, density, shape and angle, so one layer holds all of it. Sue only does
this when the picture looks exactly the same; otherwise you get a new layer.
Merge Down on two layers of the same tone also keeps the tone editable.

### Print a fanzine

File, Export Multiple Pages, Fanzine Printing Data. Choose the finish size
your printer asks for (the size after cutting), the bleed (3 to 5 mm), the
resolution and the color, and on which side the book is bound. "One PDF" is
what most printers want; numbered PNG or TIFF files are there for the others.
Two pages combined are written as two single pages. The list below names what
a printer may send back: pages without enough bleed, another shape, a low
resolution, a number of pages that does not divide by 4, missing page
numbers, fonts and lettering near the cut. Pages that have the size and
resolution asked for already are written exactly as they are; others are
resized as a whole, and nothing inside the finish size is cut. CMYK is offered
for PDF and TIFF once a printer's profile is loaded: load
yours in View, Color Profile, Preview Settings.

### Files for a printer

Printers print with four inks: cyan, magenta, yellow and black (CMYK). You
draw in RGB as always, and Sue makes the inks when it writes the file.

1. Ask your printer for their color profile (an ICC file) and load it: View,
   Color Profile, Preview Settings, **Load CMYK profile...**
2. Turn on **Use CMYK for Print, PDF, TIFF and Photoshop files**. It applies
   to all documents until you close Sue. PNG, JPEG and every other format
   stay RGB.
3. Export as TIFF, PSD, PSB or PDF. The profile goes into the file. A 16-bit
   picture gives a 16-bit TIFF or PSD.

**Black and gray.** Pure black and gray lines and tones print with black ink
only, so thin lines stay sharp. Turn off **Print black and gray with black
ink only** for photos and paintings whose shadows should have all four inks.

**Exact inks.** With a profile loaded, the CMYK numbers in the Color Slider
palette and in Color Settings are the inks the color prints with. Set a
color there, draw with it, and it prints with exactly those numbers. Soft
edges between two such colors, or on white, mix the two inks. The picture
remembers these colors when you save, undo or merge layers. A filter or a
correction makes new colors, and those are split by the profile again.

**Look at the plates.** View, Color Profile, **Cyan Plate**, **Magenta
Plate**, **Yellow Plate** and **Black Plate** show one ink alone, as gray.
**Ink Over the Limit** marks in red where the four inks together are more
than the **Ink limit** in Preview Settings; ask your printer for the number.
Choose the same item again to see all inks.

**Opening CMYK files.** Sue turns a CMYK TIFF or Photoshop file into RGB
with the profile in it. Flat areas keep their inks, so they are written back
with the same numbers. Photos and soft edges go through the profile and can
change a little. Save never writes RGB over such a TIFF; use Save As or
Export.

### Review notes

Open **Window > Review**.

- **New Note** puts a note on the page or frame you see. Type what you mean.
  Click a note later to go to its page and frame.
- **Draw** lets you mark the canvas with your pen. Press **Done Drawing**
  when you are finished. The marks are not in your picture and in no export;
  they show only while their note is selected.
- Write in **Answer** to reply. The tick marks a note as done.
- **Send for Review** saves one small file: flat pictures without your
  layers, and the notes. Send it to a friend. They open it in Sue, add
  notes, save it and send it back. Open it while your project is open and
  their notes are in your list. Undo takes them out again.

Notes are kept in the Sue project. A `.clip` file does not have them, and no
exported picture or movie shows them. The file for review has 8 bits for
each color, also when your picture has 16. Your own picture keeps all of its
colors when the notes come back.

### Drawing with others in one folder

Others see your name. Set it in **Settings, General, Your name**; left empty
it is the name you signed in to the computer with.

1. Make a folder that everybody sees: a network drive, or a folder of
   Dropbox, Syncthing or something like it.
2. Choose **File > Shared Folder...**, then the folder, then **Share This
   Folder**. The others choose the same folder.
3. **Put This Project Here** makes a file for each page of your comic, so
   everybody can draw a page of their own at the same time. Your own project
   stays as it is.

The window shows every page, who has it open and who saved it last. Point at
a page to read on which computer and since when. Click a page to open it. If
somebody else has it open, Sue asks first.

When two people draw on one page anyway, nothing is lost. The first one who
saves keeps the page. The other one gets a copy beside it, such as "Page 003
(Ann)", and goes on in that. Sue says so.

Point at a page and click the clock: these are its **Earlier Versions**.
Click one to open it. The page changes only when you save.

Sue keeps the last four versions and one for each of seven days before that.
They are in the folder `.sue-shared`. Leave that folder there: it is what
makes the folder a shared one.

### Node Compositor

Open **Animation > Node Compositor**. It is for the last look of a cut or a
picture: glow only on the lights, fog that gets thicker far away, a color
change over everything. It works on what you drew and never changes your
layers.

You see boxes joined by lines. **Canvas** is your picture. **Output** is
what your exports show. The picture runs from left to right.

**Add Node** (or a right click on the empty ground) puts in a new box. A box
that changes the picture goes in front of the Output by itself, or after the
box you picked, or into the line you picked.

- **Layer or Folder**: one layer or folder by itself. It also works when its
  eye is off.
- **World Pass**: one part of a World Space camera: color, light, shadow,
  ink or depth.
- **Picture File**: a picture from your disk. The name in a Picture File
  node is a button: click it to choose another file. Its wires stay, and
  undo brings the first picture back.
- **Merge**: puts Top over Bottom with a blending mode. A picture joined to
  Mask says where.
- **Color**: the same corrections as in the Layer menu.
- **Blur**, **Glow**, **Transform**.
- **Mask**: makes a black and white mask from the depth of a World Pass
  (between Near and Far) or from what is see through.

Drag from the dot at the right of a box to the dot at the left of another to
join them. Pull a line off a dot and let go to take it away. Click a box or
a line and press Delete to remove it. Undo works for all of it.

The small picture shows the box you picked, or the Output when none is
picked. The wheel or two fingers make the boxes larger and smaller. Drag the
empty ground to move them all. The Fit button shows every box.

The eye in a box skips it: what goes into it comes out unchanged. Click it
again to have the box do its work.

**Add Node > Group** puts a frame around the box you picked. Type its name
and press Enter. Drag a corner of the frame around more boxes. Dragging its
title moves everything in it, its eye skips all of it, and Delete takes only
the frame away. Double-click the title for another name.

With a timeline, the small diamond in a box sets a key at the current frame.
After that, changing a value on another frame sets a key there.

**Use in exports** turns the whole thing on and off. While you draw, the
canvas always shows your plain layers. Exports show the Output. Playback
shows it when it is rendered first.

*Glow only on the lights:* put the lights on a layer of their own. Add Layer
or Folder and choose that layer, add Glow and join them. Add Merge, join the
picture to Bottom and the Glow to Top, and choose Screen.

*Fog in the distance:* paint a layer of fog and turn its eye off. Add it
with Layer or Folder. Add World Pass (Depth) and Mask and join them. Add
Merge: the picture to Bottom, the fog to Top, the Mask to Mask.

If you delete a layer that a box uses, the box says so and lets the rest
through. Choose another layer in it.

*The same look on the next cut:* right click the empty ground (hold a finger
on it on a tablet) and choose **Copy All Nodes**. Open the other canvas and
choose **Paste All Nodes** there. The boxes, their values and their keys take
the place of what was there. Layers are found by their names, so a layer
called Lights in one cut is Lights in the next. Changing one cut leaves the
other as it is.
