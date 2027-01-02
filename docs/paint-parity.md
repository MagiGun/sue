# Sue Paint parity with Clip Studio Paint EX

Everything Clip Studio Paint EX can do, and where Sue Paint stands on
each. The list comes from Clip Studio Paint EX Ver. 5: the menus of the
running app, read on 2026-10-30, the official user guide for Ver. 5.0
(help.clip-studio.com), the Ver. 5.0 and 5.1 release notes
(clipstudio.net/en/dl/release_note) and the EX function list
(clipstudio.net/en/functional_list). Where Clip Studio marks a command
EX only, the row says `EX`; Sue Paint aims for all of EX, and Sue's own
rows are at the end.

- **Sue**: `done`, `partial` (some of it works; the note says what is
  missing) or `missing`; `n/a` where Sue works in a way that has no use
  for it.
- The **Clip Studio** column says where the feature lives there: a menu
  path, a tool or a palette.
- Where a feature belongs to all of Sue (fonts, file dialogs, sharing),
  the note names the shared crate it lives in or should.
- Statuses were set on 2026-10-30 from Sue's code (`crates/sue-paint`,
  its menu table `menus.rs` and the handlers in `studio.rs`), from the
  guide in `HUMANS.md`, and from the commit history. They were checked
  against the code again the same day, after Advanced Fill, the tool
  palette and the filter set landed on `main`. Every menu command
  Sue shows has a handler, so `partial` usually means "the command runs,
  but nobody has checked it against Clip Studio yet"; such notes say
  **verify**. Check a row against the running apps before you build on
  it, and take the word verify out of the note when you have.

## Progress

| Area | done | partial | missing | percent |
| --- | --- | --- | --- | --- |
| File: new, open and save | 15 | 1 | 0 | 97 |
| File: export | 19 | 0 | 0 | 100 |
| File: import, batch and scanning | 15 | 0 | 1 | 94 |
| Edit: undo, clipboard and fills | 14 | 0 | 0 | 100 |
| Edit: transform and canvas size | 14 | 0 | 0 | 100 |
| Tonal correction and color | 12 | 0 | 0 | 100 |
| Filters | 20 | 0 | 0 | 100 |
| Layers | 27 | 0 | 0 | 100 |
| Selection | 11 | 0 | 0 | 100 |
| Rulers and symmetry | 8 | 0 | 0 | 100 |
| Comics: frames, balloons and webtoons | 22 | 0 | 0 | 100 |
| Story: multi-page works (EX) | 13 | 1 | 0 | 96 |
| Animation | 29 | 0 | 0 | 100 |
| Tools and drawing | 44 | 3 | 0 | 97 |
| Text | 10 | 0 | 0 | 100 |
| Vector | 13 | 0 | 0 | 100 |
| 3D | 21 | 7 | 1 | 84 |
| Colors | 10 | 0 | 0 | 100 |
| View and navigation | 14 | 0 | 0 | 100 |
| Window, palettes and workspaces | 30 | 0 | 0 | 100 |
| Materials and assets | 9 | 1 | 0 | 95 |
| Print | 8 | 0 | 0 | 100 |
| Preferences and settings | 7 | 0 | 0 | 100 |
| File formats | 9 | 5 | 0 | 82 |
| Sue's own, beyond Clip Studio | 11 | 0 | 0 | 100 |
| **All of Sue Paint** | 405 | 18 | 2 | 97 |

A row counts 1 as `done`, half as `partial` and 0 as `missing`:
percent = (done + partial / 2) / (done + partial + missing) x 100,
rounded to the nearest whole percent. Recount the sections with:

```bash
awk -F'|' '/^## / {if (name) print name ": " d " done, " p " partial, " m " missing";
  name = substr($0, 4); d = p = m = 0; next}
  /\| done \|/ {d++} /\| partial \|/ {p++} /\| missing \|/ {m++}
  END {print name ": " d " done, " p " partial, " m " missing"}' docs/paint-parity.md | tail -n +2
```

(the first line it prints is this Progress section; leave it out). When
you change a row, recount, and write the new numbers and percents here
and in the row's section if it carries one.

## How to check and update this list

Any agent can take a row. The steps:

1. Read the board first, per AGENTS.md Rule 9: read every claim and
   message in `$(git rev-parse --git-common-dir)/sue-agents/`, then
   write your own claim. `crates/sue-paint/` is often owned by another
   agent; the parity list itself (`docs/paint-parity.md`) and the shared
   files are additions only.
2. Work on a branch. Build and run Sue with `cargo run -p sue`, open
   **Sue Paint** from the Hub, and try the feature the way the row's
   note says. Compare against Clip Studio Paint EX if the human has it
   open; ask before driving that window yourself, and prefer the
   official guide at help.clip-studio.com instead of automating it.
3. Move the row: `done` when a Clip Studio user would use it and not
   look for the rest, `partial` when it exists but falls clearly short
   of Clip Studio's (say what is missing in the note), `missing` when
   there is nothing there. Take **verify** out of a note you checked.
4. Recount and update the Progress table (the command above).
5. Update `HUMANS.md` when the feature changed what people can do, and
   add a line for people who use Sue under Unreleased in
   `CHANGELOG.md`.
6. Follow Rule 8: commit only when the human has asked, on a branch,
   never force.

A row can also be wrong: Clip Studio moves features between versions
(Ver. 5.1 may call Sub Tool Tool Group and Tool Property Tool Settings,
while every tutorial Sue follows shows Sub Tool and Tool Property, the
names Sue uses; QUMARION support went away). When your copy differs
from this list, follow your copy, note the version, and fix the row.

The order of work is the plan at the end.

## File: new, open and save

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| New canvas with its six projects (Illustration, Webtoon, Comic, Fanzine, Full comic, Animation) | File > New | done | New is laid out as Clip Studio's, each project at its usual size |
| Register and Delete canvas presets | File > New | done | Kept with your other Sue Paint settings |
| Create New from Clipboard | File > Create New from Clipboard | done | A new canvas from the picture on the clipboard |
| Create new from movie | File > Create new from movie | done | An animation of the movie's size, rate and length, the movie at the bottom and an empty cel above it. MP4 and MOV on Windows; GIF, APNG, WebP and Motion JPEG AVI everywhere, as cels |
| Open pictures and projects | File > Open | done | Sue projects, PNG, JPEG, JPEG XL, WebP, TIFF, BMP, GIF, Targa, QOI, ICO, the PPM family, Photoshop files and .clip (see the rows below for those two), through the system's own dialog (`FilePick`) |
| Open .clip files | File > Open | partial | Layers, folders with their own blend mode and clipping, masks as masks, paper as paper, gray layers, pixels off the canvas, draft and reference come in, and the layer color effect. A .clip Sue wrote opens live: fill, gradient and correction layers, text, vector lines, effects, palette colors, rulers, layer comps and the timeline (animation folders and cels, keyframes, the 2D camera, sound). From a file Clip Studio saved, fill layers, linear gradients, text (its words, font, size, color, underline, strike and place, each text of a layer that holds several, with the look the file has of it until it is edited) and vector lines (points, width, taper and color) open live from Clip Studio's own storage, Sue drawing the text and lines Clip Studio stores no pixels for; border effects are as wide as there; gray layers come in as their grays. Correction layers and circle or ellipse gradients still arrive empty, with their Clip Studio data kept for the way back. A notice says per layer what was not exact |
| Recent files, Clear Recent Files | File > Recent | done | |
| Close | File > Close | done | |
| Save | File > Save | done | Writes the Sue project. A canvas opened from a flat picture saves back in its format, and asks first when layers would be merged, as Clip Studio does; one opened from a .clip asks once whether to export back to it or keep a Sue project beside it. The title names the file Save writes |
| Save as | File > Save as | done | A Sue project, a .clip, every flat picture type, then Photoshop Big Document and Photoshop Document with their layers, last as Clip Studio lists them |
| Save Duplicate: BMP, JPEG, PNG, TIFF, Targa, WebP, PSB, PSD | File > Save Duplicate | done | JPEG XL, GIF, QOI, ICO and PPM too; a flat picture goes through the export settings first |
| Show in folder | none (Sue's own) | done | File > Show in Folder shows the file the canvas was opened from or last written to; grayed while it has none |
| Revert | File > Revert | done | Reloads the last saved file, and says so when nothing was saved yet |
| Manage fonts | File > Manage fonts | done | File > Manage Fonts lists the fonts every font menu of Sue offers (`sue_wm::fonts`), with a search, each family's faces and a sample line. Add Font keeps a TTF or OTF file in Sue, also on a tablet and in the browser; Remove takes it out |
| Connect to smartphone | File > Connect to smartphone | done | Window > Companion pairs a phone on the same network by a code; the phone runs the tools, undo, brush size and colors |
| Quit | File > Quit | done | Back to the Hub first |

## File: export

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Export single layer: BMP, JPEG, PNG, TIFF, Targa, WebP, PSB, PSD | File > Export (Single Layer) | done | JPEG XL, GIF, QOI, ICO, PPM and OpenEXR too; 16 bits a channel where the format has them; a flat picture goes through the export settings first |
| Export settings before a flat export | the export settings dialog | done | Format, output size in six ways, resampling, color or grays, background, JPEG quality, JPEG XL effort; the next export starts from the last one's settings |
| Export animation: audio | File > Export animation | done | The timeline's sound mixed, as WAV, FLAC or AIFF with bits, sample rate, channels and normalizing; grayed without sound |
| Export animation: image sequence | File > Export animation > Image sequence | done | OpenEXR too, with layers and World Space passes |
| Export animation: Animated GIF | File > Export animation > Animated GIf | done | Its settings first: size, loop count, frames |
| Export animation: movie | File > Export animation > Movie | done | MP4 (H.264 and AAC) through Windows' own encoder, an installed ffmpeg on other computers, or the browser's; ProRes 422 HQ, and 4444 with transparency, everywhere; Motion JPEG AVI where there is no MP4; the timeline's sound, size, frame rate, quality, 2D camera, frames. Add to Queue makes exports one after another while you draw, which Clip Studio Paint does not have |
| Export animation: Animated sticker (APNG) | File > Export animation | done | Loops forever; other viewers show the first frame |
| Export animation: Animated WebP | File > Export animation | done | Lossless frames, looping |
| Export animation: Exposure sheet | File > Export animation | done | As CSV: frames down, folders across |
| Export animation cels | File > Export animation > Export animation cels | done | Every cel as its own picture, a folder for each animation folder |
| Export multiple pages: PDF (EX) | File > Export multiple pages > .pdf | done | A book of every page, manga read right to left |
| Export multiple pages: EPUB (EX) | File > Export multiple pages > Export EPUB data | done | |
| Batch export of pages (EX) | File > Export multiple pages > Batch export | done | Story > Page Management > Export All Pages: format (every picture format Sue writes, PSD, PSB), pages, size, trim line or bleed, combined pages as one file or two, layer comps |
| Export fanzine printing data (EX) | File > Export multiple pages | done | Fanzine Printing Data: finish size, bleed, resolution, color and binding side, as one PDF or numbered PNG or TIFF files, with a list of what a printer may send back; no 3D preview and no list of printers |
| Export webtoon | File > Special Export > Export webtoon | done | Numbered pictures at the height and width you choose |
| Export vectors | File > Special Export | done | Visible vector layers as SVG, each line an outline as wide as drawn |
| Export layer comp (EX) | File > Special Export | done | Layer, Layer Comps keeps named sets of visibility, opacity and blend; each exports as its own picture |
| Record timelapse | File > Timelapse > Record timelapse | done | A picture of the canvas after every change |
| Export timelapse (video or GIF) | File > Timelapse > Export timelapse | done | MP4, AVI or GIF, fitted to a length you choose (the video lasts that length, however few frames); Clip Studio's presets run to 300 seconds. Aspect ratio, a preview that plays, and progress with Cancel while it runs in the background (CTV-7) |

## File: import, batch and scanning

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Import image | File > Import > Image | done | |
| Import image as separate layers | File > Import | done | Any number of pictures picked together, a layer each in the order of their names; a .psd or .clip with its layers |
| Pattern from Image | File > Import > Pattern from Image | done | A layer that repeats the picture over the canvas from its corner; its size, angle and place change later in Layer Property |
| Import vector | File > Import > Vector | done | SVG: strokes as vector lines, fills on a layer under them with their holes; text, gradients and clips are left out |
| Import audio | File > Import > Audio | done | A sound on the timeline from the frame you are on |
| Import movie | File > Import > Movie | done | MP4 and MOV as one movie layer on the timeline (Windows only for now); animated GIF, APNG, animated WebP and Motion JPEG AVI as an animation folder with a cel for each frame |
| Import 3D data (glTF, GLB, OBJ) | File > Import > 3D Data, or drop the file on the canvas | done | The file is kept inside the picture and among the 3D object materials; a skinned glTF is posed by its bones |
| FBX import (5.1) | File > Import | done | FBX 7.x meshes with embedded pictures, rigs with their skins, and blend shapes; a rigged character opens as a figure to pose. Its motion opens with Pose from Motion File |
| 3D pose from Posemaniacs | File > Import > 3D pose | missing | |
| Pose Scanner (image to pose) | File > Import > Pose Scanner | done | Tool Property of a 3D drawing figure; MoveNet finds the body, limbs toward the camera guessed from how short they look |
| Create file object | Layer > New Layer > File Object | done | A layer shows a picture file kept outside the canvas (its pixels kept too); Update File Object reads the file again; Rasterize makes it a layer to draw on. Pictures only: a `.clip` as a file object is not built |
| Batch import (EX) | File > Import > Batch import | done | Every picture in a folder, by name, one a page |
| Scan, Continuous Scan, Select Scan Device | File > Import > Scan | done | Windows's own scan dialog (`sue_platform::scan`) chooses the scanner, its settings and one page or the whole feeder; each page is a layer, or a canvas when none is open. Windows only |
| Exposure sheet import | File > Import > Exposure sheet | done | CSV, cels found by layer name |
| Batch process (EX) | File > Batch process | done | Batch Convert Pictures changes the format, size and quality of many files at once, turns, mirrors and adjusts them, and plays an Auto Action on each, on a canvas of its own beside the open ones. Not offered: actions with recorded strokes, the clipboard, the timeline or other files, and steps set to ask |
| Batch convert pictures | none (Sue's own) | done | File > Batch Convert Pictures: picture files to another type in the background, next to each file or into one folder, with a name pattern, and turn, mirror, brightness, contrast and saturation for every picture |

## Edit: undo, clipboard and fills

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Undo, Redo | Edit | done | A history per document; exact inverse deltas, never a snapshot |
| Cut, Copy, Paste | Edit | done | |
| Copy vectors as SVG | Edit > Copy vectors as SVG | done | The vector layer's lines, or those the Operation tool picked, as SVG code on the clipboard |
| Paste to shown position | Edit > Paste to shown position | done | |
| Delete | Edit | done | While a mask is edited it hides on the mask and leaves the layer as it is |
| Delete Outside Selection | Edit | done | Shift+Delete |
| Fill with the main color | Edit > Fill | done | Alt+Delete |
| Advanced Fill dialog (EX) | Edit > Fill (Advanced) | done | With Exclude and Fill up to vector path, while it refers to every layer |
| Smart Smoothing (5.0) | Edit > Smart Smoothing | done | Smooths jagged lines, keeps their thickness and darkness |
| Convert to Drawing Color | Edit > Convert to drawing color | done | Every color of the layer becomes the drawing color, transparency kept |
| Outline Selection | Edit > Outline Selection | done | Asks for the width; draws in the drawing color |
| Convert Brightness to Opacity | Edit > Convert brightness to opacity | done | Dark stays, light turns clear |
| Clear Work History | Edit > Clear Work History | done | Undo and History start empty |
| Register Material: Image and Brush Tip | Edit > Register Material | done | |

## Edit: transform and canvas size

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Scale/Rotate | Edit > Transform | done | Drag the box, or type the size and angle in Tool Property or the bar; Interpolation (hard edges, smooth or bicubic) in Tool Property |
| Scale alone, Rotate alone | Edit > Transform | done | Modes of the transform bar; the rotation centre moves anywhere |
| Free Transform | Edit > Transform | done | Each corner on its own |
| Distort, Skew | Edit > Transform | done | Modes of the transform bar; Ctrl on a corner distorts in any mode |
| Perspective | Edit > Transform | done | A corner and the one across its edge move apart |
| Mesh Transformation | Edit > Transform | done | A lattice of 2 to 33 points each way, every point dragged |
| Puppet Warp | Edit > Transform | done | Pins that pick together (Shift), turn (their ring) and bend each part alone; its Tool Property on the bar |
| Flip Horizontal, Flip Vertical, Rotate 180 (the layer) | Edit > Transform | done | |
| Change Image Resolution | Edit > Change Image Resolution | done | Bicubic, through the resampler every export uses |
| Change Canvas Size | Edit > Change Canvas Size | done | Around a reference point, or by the handles of its box on the canvas |
| Change Canvas Height (webtoons) | Edit > Change Canvas Height | done | A dialog of its own that extends and cuts at the bottom, or at a line in the picture, by number or by dragging on the canvas |
| Crop | Edit > Crop | done | To the selection |
| Canvas Properties | Edit > Canvas Properties | done | Name, resolution and paper with its color |
| Align/Distribute a layer's drawing | Edit > Align/Distribute | done | To the canvas edges and middle |

## Tonal correction and color

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Brightness/Contrast | Edit > Tonal Correction | done | |
| Level Correction | Edit > Tonal Correction | done | |
| Tone Curve | Edit > Tonal Correction | done | Points dragged, live preview |
| Hue/Saturation/Luminosity | Edit > Tonal Correction | done | |
| Color Balance | Edit > Tonal Correction | done | |
| Reverse Gradient | Edit > Tonal Correction | done | |
| Posterization | Edit > Tonal Correction | done | |
| Binarization | Edit > Tonal Correction | done | |
| Gradient Map | Edit > Tonal Correction | done | |
| Correction layers for all of the above | Layer > New Correction Layer | done | Hide or fade one to weaken it; double-click to change it |
| Tonal correction across several layers at once (5.0) | Edit > Tonal Correction | done | Every layer picked with the current one, one undo step; Layer, Select All Layers |
| Color profile preview | View > Color Profile | done | Coated, uncoated, newsprint and gray paper, or a CMYK profile from a file |

## Filters

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Quick Filters | Filter > Quick Filters | done | Vivid, Sepia, Night and the rest, previewed on a small copy |
| Quick Effects | Filter > Quick Effects | done | Glow, Halftone, Pixel art and the rest; apply to all works on a merged layer |
| Blur, Blur (Strong) | Filter > Blur | done | |
| Gaussian Blur | Filter > Blur | done | |
| Motion, Radial, Zoom and Lens blur | Filter > Blur | done | Angle, distance and amount, each with its dialog |
| Smooth | Filter > Blur | done | A light smoothing, as Clip Studio's |
| Remove Dust | Filter > Correction | done | Clears the specks on a raster layer |
| Remove JPEG Noise, Line Width | Filter > Correction | done | |
| Distort: Wave, Pinch, Polar Coordinates, Ripple, Fisheye, Twirl, Zigzag | Filter > Distort | done | Each with its own settings |
| Mosaic, Crystallize | Filter > Effect | done | |
| Add Noise | Filter > Effect | done | |
| Line Extraction | Filter > Effect > Line extraction | done | A picture into clean black lines |
| Chromatic Aberration | Filter > Effect | done | |
| Retro | Filter > Effect | done | |
| Glow, Inflate, Drop shadow (5.1) | Filter > Effect | done | Each with a live preview and its own settings |
| Focus Lines, Speed Lines | Filter > Render | done | |
| Screentone | Filter > Render > Screentone | done | |
| Perlin Noise, Clouds | Filter > Render | done | |
| Sharpen, Sharpen (Strong), Unsharp Mask | Filter > Sharpen | done | |
| Convert to Lines and Tones (EX) | Filter, and Layer | done | Line art and tone on layers of their own, from a picture or a 3D render; a dialog with line and tone settings and a live preview |

## Layers

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| New Raster Layer | Layer > New Layer | done | |
| New Vector, Text, Balloon, Tone layers | Layer > New Layer | done | |
| New Gradient, Fill and Paper layers | Layer > New Layer | done | A gradient layer stays live: the Gradient tool lays its line again or drags an end, Tool Property (Gradient or Object tool) edits its stops, shape and edge; a fill layer and the paper change color with a double click |
| New 3D Layer | Layer > New Layer | done | Cube, sphere, cylinder, cone, plane |
| New Frame Border Folder (EX) | Layer > New Layer | done | |
| New Correction Layer | Layer > New Correction Layer | done | |
| New Layer Folder, Create folder and insert layer | Layer | done | Ctrl+G |
| Ungroup Layer Folder | Layer | done | |
| Duplicate Layer, Delete Layer | Layer | done | |
| Delete Layers: Empty, Hidden | Layer > Delete Layers | done | A layer with ink stays |
| Hide All Visible Draft Layers | Layer | done | |
| Layer Mask: from selection, outside selection, apply, delete, enable, edit | Layer > Layer Mask | done | Paint the mask with pen and eraser |
| Ruler/Frame: delete, show, perspective, symmetrical | Layer > Ruler/Frame | done | |
| Concentric Circle Ruler | Layer > Ruler/Frame | done | Layer > Ruler/Frame lays one in the middle; its middle then drags with the Special Ruler tool |
| Layer Settings: show, rename, clip to layer below, reference, draft, lock, lock transparent pixels | Layer > Layer Settings | done | |
| Layer Property: border effect, tone, layer color, expression color | Layer > Layer Property | done | The drawing itself never changes, so effects come off again. Ctrl+B (Switch using layer color) turns the layer color on and off |
| Change Selected Layer, Layer Order | Layer | done | |
| Transfer to Lower Layer | Layer | done | |
| Merge with Layer Below, Merge Selected, Merge Visible, Merge Visible to New, Flatten | Layer | done | |
| Rasterize | Layer > Rasterize | done | |
| Convert Layer (kind, expression color) | Layer > Convert Layer | done | Name, raster or vector, expression color, blending mode, Keep original layer |
| Blend modes and opacity | Layer palette | done | Clip Studio's 28 in its order, Glow Dodge and Add (Glow) included, Brightness as it names it; a folder composites by its own mode or Through (the default), and the palette offers a folder Through first. The wheel over the list steps the mode, shown at once |
| Picking several layers, palette colors, row marks | Layer palette | done | A box in each row (the pen on the edited layer), Ctrl+click and Shift+click; lock, show, delete and palette color take every picked layer; locks, draft bars and effect badges in the rows |
| Search Layer, Split Layer List | Window > Search Layer; Layer palette | done | In the Layer palette itself (its search button) with Clip Studio's filter list, not a palette of its own |
| Right-click menu of a layer | Layer palette | done | Its own short list, in Clip Studio's order |
| Layer Property: anti-aliased border, tone options, monochrome inks | Layer Property | done | Density source, posterization, dot shape, Reflect layer opacity, dot position; black and white for Monochrome; Apply Expression Color of Preview |
| Simple tone settings | Layer > New Layer > Tone | done | Frequency with presets, density, dot shape, angle, and the noise size and factor; a new tone can join the layer with the same tone, and Merge Down keeps two of the same as one |

## Selection

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Select All, Deselect, Reselect, Invert Selected Area | Select | done | |
| Expand, Shrink Selected Area | Select | done | Expansion type: round or square corners |
| Blur Border (feather) | Select > Blur border | done | |
| Select Color Gamut | Select > Select color gamut | done | |
| Selection from Layer: create, add, remove, select overlapping area | Select > Selection from Layer | done | |
| Convert to Selection Layer, and back | Select | done | |
| Quick Mask | Select > Quick Mask | done | Paint the selection in red, then turn it back |
| Select Overlapping Vectors, Select Vectors Within Area | Select | done | Pick the lines of a vector layer for the Object tool |
| Selection Launcher bar | View > Selection Launcher | done | Clip Studio's buttons and order; Selection Launcher Settings adds any menu command; its grip moves it, a double-click puts it back |
| Select the layer under the pointer | Canvas | done | Ctrl+Shift+click; only paint that shows counts (hidden folders, opacity, masks, clipping) |
| Select layer sub tool: click or box, Shift adds, Alt takes away | Object tool | done | Shift and Alt keeps only the picked layers hit; its Exclude row leaves kinds of layers out |

## Rulers and symmetry

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Linear Ruler | Ruler tool | done | Lines starting near it run along it |
| Curve, Figure and Ruler Pen rulers | Ruler tool | done | On a curve you click out, a shape you drag, a line you draw |
| Special Rulers: parallel, focus, radial | Ruler tool | done | Lines parallel, toward a middle, or round it |
| Perspective Ruler, 1, 2 and 3 points | Ruler tool, Layer > Ruler/Frame | done | Or from two edges of the drawing that meet in the distance |
| Symmetrical Ruler | Ruler tool, Layer > Ruler/Frame | done | Mirrors, or turns about its middle as many times as you set |
| Concentric Circle Ruler | Ruler tool, Layer > Ruler/Frame | done | Layer > Ruler/Frame lays one in the middle; its middle then drags with the Special Ruler tool |
| Rulers saved with the picture | File | done | |
| Snap to Ruler, Special Ruler and Grid | View > Snap | done | |

## Comics: frames, balloons and webtoons

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Frame Border Folder with gutters (EX) | Layer > New Layer > Frame Border | done | What you draw under it shows only inside the panels |
| Frame Border tool: draw and divide panels | Tool | done | Drag a line across a panel to divide it |
| Balloon tool | Tool | done | Balloons and their tails as one outlined shape |
| Balloon sub tool set (rounded, ellipse, curve, tails) | Tool | done | Ellipse, rounded rectangle, cloud, flash, curve, polyline, Balloon pen, tail and thought balloon tail |
| Polyline frame | Frame Border tool | done | Click the corners; Enter or the first corner again closes it |
| Edit panels with the Object tool | Object tool | done | Drag a corner, or a panel to move it |
| Frames as ellipse or polygon, turned before they are fixed | Frame Border tool | done | Figure, Number of sides and Adjust angle after fixed in Tool Property; Polyline frame can be smooth |
| Divide frames along a polyline or a curve | Frame Border tool | done | Divide Frame Folder and Divide frame border, with the cut shown on the canvas first |
| Dividing method and gutters from Preferences | Frame Border tool | done | One folder, a copy of the inside layers or an empty folder |
| Move a border with its neighbors, extend, turn and resize panels | Object tool | done | Keep gutters aligned: none, all, or horizontal and adjacent |
| Line width, color and anti-aliasing per panel | Object tool | done | Also for panels that share one folder |
| Crop Marks/Inner Border Settings | View | done | Bleed, and size and offset of the inner border; also in New and Canvas Properties |
| Balloon, words and tails move together | Object tool | done | Shift moves the words alone; a handle resizes, a tip moves one tail |
| Saturated line and Speed line tools | Figure tool | done | Each on an effect line layer that stays editable: the Object tool moves its ends, Tool Property sets lines, width, scatter and color |
| Tone layers and the Layer Property tone | Layer > New Layer > Tone | done | Halftone dots at the frequency and angle you choose |
| Webtoon canvas and Export Webtoon | File > New, Special Export | done | |
| Manga binding on the right or left | File > New > Comic | done | |
| Facing pages in the Page Manager | Page Manager | done | |
| Divide Frame Border Equally | Layer > Ruler/Frame | done | On the panel the Object tool picked: panels across and down, the gutters between |
| Combine Frames | Layer > Ruler/Frame | done | The panels picked (Shift adds) become one |
| Frames snap to the default border | Frame Border tool | done | A Rectangle frame's corners snap onto a story page's default border |
| Balloon line and fill color, no edge | Balloon tool | done | Line color and Fill color from the drawing color, the other color or one of their own; Edge line off draws none |

## Story: multi-page works (EX)

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Page Manager | Story > Page Manager | done | A view of the canvas area: spreads read from the bound side, or webtoon columns; double-click opens a page and docks the pages beside it; drag a page to move it; the right-click menu in Clip Studio's order |
| Add, Insert (advanced), Duplicate and Delete pages | Story | done | |
| First, Previous, Next and Last page | Story | done | |
| Page Reordering | Story > Page Reordering | done | Opens the Page Manager, where pages are dragged into order |
| Combine and Split Pages | Story | done | Two facing pages make a spread and come apart again; gray while the page faces none |
| Change Project Settings, Page Settings, Story Information | Story | done | Change Story Information holds the settings of the whole work, Change Page Settings those of one page |
| Story Editor (text of the whole work) | Story > Story Editor | done | Every text of every page as a list, edited and replaced there; says so when no page has text |
| Batch Import Text | Story > Batch import text | done | A blank line starts a new text layer, a line of dashes the next page; a stamp of the drawing color, placed down the page |
| Open, Duplicate, Export Page, Export All Pages | Story > Page Management | done | |
| Change binding point and start page | Page Manager | done | The first page alone or facing page 2, also in Change Story Information |
| Folio and page numbers | Change Story Information | done | Size, outer corner or center, from the first page number; on the canvas and in every export |
| 3D Preview for Binding (EX) | Page Manager, File > Export Multiple Pages | done | The book a spread at a time, bleed cut off; zoom and turn the pages |
| Webtoon reading direction | Page Manager, Story | done | Right to left or left to right; the Page Manager stands the pages in columns |
| Sort page file names | Page Manager | n/a | Pages are not files: they live in the one project file in their order |
| Group work and Teamwork (EX) | Story, Page Manager | partial | File, Shared Folder: a file for each page in a folder all see, who has it open, both versions kept, earlier versions with pictures. The Cut List shows all files of the folder with their stage and artist. No account and no server. The pages are not one story in the Page Manager |

## Animation

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| New Timeline, Enable Timeline | Animation > Timeline | done | |
| Change Frame Rate: frame rate and length | Animation > Timeline > Change Frame Rate | done | Without moving your keys |
| Animation Folder | Animation > New Animation Layer | done | A layer folder holding its cels; drag layers in and out |
| Camera Folder with keyframes | Animation > New Animation Layer > Camera Folder | done | Position, scale and rotation over the timeline; it glides between keys |
| New Animation Cel, Assign Animation Cel | Animation | done | |
| Add and Delete Keyframe, Insert and Delete Frame | Animation > Edit Track | done | |
| Onion Skin and its settings | Animation > Show Animation Cels | done | Before in blue, after in green; how many, their colors, how faint |
| Show edited cel only, Check cel motion by key input, Check surrounding cels by key input | Animation > Show Animation Cels | done | The locked cel shows in place of the frame's; the frames from two cels back play into the current one; each press shows the cel before, the cel after, then the current one. The playhead stays (ABV-9) |
| Light Table and Register Selected Layer | Animation > Light Table | done | Trace from other layers |
| Animation Cels palette's light table: general light table, register file, Light table tool, reset position, opacity | Animation Cels palette | done | Moving a traced layer never moves the layer itself |
| Play, Stop, Loop, Move Frame | Animation > Playback | done | |
| Timeline palette as Clip Studio's | Palette | done | Cels as pictures in six sizes or none, every other second lighter, the current frame a bar with its number, the ruler's seconds and division lines, a track for every layer in the Layer palette's order |
| Timeline navigation: the wheel zooms around the pointer, Shift and the wheel pan, Alt and the wheel scroll the tracks, Space or the middle button and a drag pan, scrollbars | Timeline palette | done | The eye beside each animation folder shows and hides the same folder as the Layer palette's |
| Animation Cels palette | Palette | done | The cel being drawn, then one row per traced layer with its eye, opacity and colors; drag a layer from the Layer palette to register it |
| Sound on the timeline | Animation, File > Import > Audio | done | Plays along, drag to move, right-click to mute or delete |
| Exposure sheet (EX) | Animation | done | Animation > Timeline > Exposure Sheet: cels, blanks and holds, set by clicking |
| Camera track depth (easing curves between keys) | Timeline palette | done | A key holds, goes straight or eases; the Graph Editor shapes the curve between keys and moves several at once |
| New Timeline and Change Settings dialogs, several timelines | Animation > Timeline | done | Name, frame rate, playback time and range, scene, shot, division line; a picker left of the ruler |
| Editing the timeline: pick, drag, move, Cut, Copy, Paste, Delete | Timeline palette | done | A click picks a cel, a drag picks a box, Shift and a click a run; a drag moves what is picked; Paste lands at the frame shown |
| Clips: Split, Merge, first and last displayed frame | Timeline palette right click | done | |
| Playback range, timeline labels, track labels | Timeline palette | done | Drag the range's ends on the ruler |
| Layer keyframes from the timeline: Smooth, Linear, Hold | Timeline palette | done | The three marks read apart without color |
| Insert Frame dialog, Audio Clip Settings | Animation > Edit Track, Timeline palette | done | Number of frames, Selected layers only, Split clip, Preview; a sound's volume, cuts and fades |
| Timeline palette menu | Timeline palette | done | Clip Studio's list and order in submenus; Show split view, Graph Editor, Manage timeline, Show 2D camera frames, Show camera path, Show all field guides and Thumbnail display settings are left out |
| Audio scrubbing | Animation > Playback Settings | done | Each frame reached by hand plays its own sound |
| Render 2D Camera | Animation > Playback Settings | done | Off, the canvas shows the whole picture with the cameras' frames over it |
| Delete Keyframe from Layer; keyframes cut, copied and pasted with their frames | Animation > Edit Track, Timeline palette right click | done | A camera's keys too; Add Keyframe with the camera picked keys the camera; a key's mark drags along its track |
| Animated GIF export: Dithering | File > Export Animation > Animated GIF | done | Error diffusion over a fixed 252 color palette |
| Folder rows on the timeline | Timeline palette | done | A folder holding animation folders is a parent row with a fold arrow; a folder's keys show in a band over its cels |

## Tools and drawing

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Pen tools with sub tools | Tools | done | Clip Studio's eleven pens, G-pen to Flat marker |
| Sketch tools: Pencil, Mechanical pencil, Charcoal, Crayon, Pastel, Chalk | Tool > Sketch | done | Clip Studio's six sketch tools |
| Brush tools with color mixing | Tools | done | Gouache, oil paint, pastel and the wet wash pick up and drag the color underneath, covering as fully as the pen presses; the watercolor brushes pool at their edge instead |
| Airbrush | Tools | done | A soft sub tool |
| Decoration tool | Tool | done | Forty two sub tools on Sue's brush, drawn by Sue: scattered shapes (stars, hearts, sparkles, bubbles, ink splatter), shapes along the line (chain, lace, stitches, dotted and dashed lines), hatching (cross hatching, gauze, rope hatching), nature (grass, foliage, leaves, vine, flowers, clouds, rain, snow), buildings (brick wall, cobbles, roof tiles, windows, wooden fence, chain-link fence, railing, power lines, distant city), textures (concrete, rust, bark, cloth) and ribbons bent along the stroke (rope, braid, zipper, rickrack, film strip, checkered band, stitched ribbon, lace ribbon). Tool Property has Lay as a ribbon, Turn along the line, Angle, Scatter, Size jitter and Turn jitter. Downloaded decorations come in with Add from downloads |
| Tool palette in Clip Studio Paint 4's order, with the main and sub colors and the transparent color beneath | Tool palette | done | Move holds hand, zoom and move layer; Comic holds frame border and balloon |
| Eraser with Vector modes | Tool | done | Only where it touches, up to where lines cross, or whole lines |
| Blend: Blur, Finger Tip, Liquify | Tool | done | Liquify has its own slot in Clip Studio's order; it pushes, swells, pinches and twirls |
| Copy stamp | Blend tool | done | Alt and click sets the source; the first stroke fixes the distance, later strokes keep it |
| Close and fill | Fill tool | done | Every area the lines inside the lasso close off fills, a pixel under the lines; Target color fills only what the editing layer has in that color, the other layers' lines closing the areas |
| Paint unpainted area | Fill tool | done | A pen with a brush size: the clear spots it covers whole fill up to the ink round them and behind its soft edges, never over paint; with Apply to connected pixels only off, the open gaps under it too |
| Ruby (furigana) | Text tool, Tool Property | done | Over the words, or to their right in vertical text; kept on its words as they change |
| Lasso fill | Figure tool | done | |
| Fill bucket: Close gap, Area scaling | Tool | done | Paint stays inside lines with small breaks, no white edge. A drag fills every area it crosses that is like the one it started in, as one step; in an animation it sees only the frame shown; on a mask being edited it shows or hides the layer |
| Fill narrow areas; Scaling mode (Rectangle, Round, To darkest pixel) | Fill and Auto Select, Tool Property | done | Narrow areas show with Close gap, the mode with Area scaling. To darkest pixel never covers a thin line: on the line's own layer the color goes behind it |
| Auto Select (magic wand) | Tool | done | Looks at reference layers only when set; Refer multiple with all, selected, folder or reference layers, and an Exclude row of five (draft, text, editing, paper, locked) |
| Shrink selection | Selection area tool | done | The seventh sub tool: a lasso whose selection shrinks to the drawing inside it, keeping the holes it closes in |
| Selection area: Aspect, Anti-aliasing, Adjust angle after fixed | Tool Property | done | Free, Square or a ratio of its own; after the drag the rectangle or ellipse turns with the pointer until a click (Enter keeps it straight, Esc drops it) |
| Gradient tool | Tool | done | Twelve sub tools of Sue's own, Contour line fill among them; an editable bar of stops, gradients from set files and kept in My Gradients; Linear, Circle, Ellipse; Do not repeat, Repeat, Reverse, Do not draw; Step of angle, Where to create (a live gradient layer), opacity and blending mode |
| Figure tool (rectangle, ellipse, polygon, polyline) | Tool | done | Straight line, rectangle, ellipse, filled shapes, polygon (corners and roundness of corner), Polyline and Continuous Curve (a click at each corner; a double-click ends it, the first corner closes it), Curve (drag the ends, move to bend, click), Bezier Curve (click or drag out handles). Shift: 45 degrees, square, circle. Follows the rulers and the perspective ruler's plane; on a vector layer a vector line. Line or fill as one setting is not yet (filled shapes are sub tools of their own) |
| Smart Shape (5.0) | Drawing with any tool | done | Hold the pen still: a line, arc, ellipse, circle or polygon; on or off per sub tool |
| Text tool | Tool | done | |
| Ruler tools | Tool | done | |
| Frame Border tool | Tool | done | |
| Balloon tool | Tool | done | |
| Eyedropper, and Move with hand, zoom and move layer | Tools | done | Click again to step through Move's tools |
| Object tool (Operation) | Tool | done | Vector lines, 3D layers and camera folders in one tool |
| Correct Line and Control Point tools | Tool | done | Reshape, pinch, smooth, join, thicken, redraw, give pen pressure |
| Sub tool library breadth | Tools | done | Clip Studio's eleven pens and six sketch tools are there, and hatching, plants, weather, buildings and textures in the Decoration tool |
| Sub Tool palette: each brush's own stroke preview, Add from downloads and the Downloads folder | Sub Tool palette | done | Add from downloads imports Clip Studio sub tools (.sut), Photoshop (.abr), GIMP (.gbr, .gih) and pictures as sub tools, their tips kept in the materials location; tried on real downloaded files |
| A tap with the pen leaves a dot the size of the brush | Drawing | done | Pens no longer start thin with a mouse either |
| Tool Property: size, opacity, hardness, smoothing, pressure | Palette | done | Changes stick to the sub tool |
| Dynamics by pen pressure, speed and chance, along curves | Tool Property | done | Each with a minimum you choose |
| Tilt dynamics: the pen's lean changes size and opacity | Tool Property | partial | On beside pressure and speed, with a minimum and a curve; a pen without tilt (and a mouse) counts as upright, at the minimum. Tilt arrives from Windows Ink, WinTab drivers, Linux, Android and the browser. Not tried on a real tablet yet |
| Starting and Ending: pixels, share of the line, fade | Tool Property | done | Thin the line, fade it, or both, longer when you draw fast |
| Color jitter, per dab or per stroke | Tool Property | done | |
| Stabilizer with Adjust by speed | Tool Property | done | The line never falls far behind, and finishes along the pen's way |
| Correction, Taper and the trailing flick | Tool Property | done | Corners stay sharp, ends thin to a point |
| Brush Size: Specify by size on screen, At least 1 pixel | Tool Sliders | done | |
| Create Brush Tip from Image | Edit > Create Brush Tip from Image | done | The layer or the selection becomes a brush in the sub tools at once, without a dialog; its settings are in Sub Tool Detail |
| Brush tip settings: spray, ribbon, direction from line | Advanced Tool Settings | done | Spraying effect, Lay as a ribbon and Turn along the line in Advanced Tool Settings |
| Watercolor edge, with the 5.1 Vivid style | Tool Property, Layer Property | done | Layer Property: width, darkness, and Vivid with its vividness |
| Extract line effect | Layer Property | done | Edge threshold and line width; the drawing never changes |
| Double-sided brush tips | Advanced Tool Settings | done | Clip Studio's manual has no setting of this name. The one that gives a tip two sides is Flip on reversed strokes, beside the tip's flips; .sut files bring it |
| Pen Pressure Settings | File > Pen Pressure Settings | done | Draw to fit your hand, Stronger and Lighter |
| Windows Ink and WinTab tablets | Peripherals | done | Huion, XP-Pen and Wacom work either way |
| Linux pen tablets: Wayland (tablet-v2) and X11 (XInput2) | Peripherals | partial | Position, pressure, tilt, barrel buttons and the eraser end; XWayland when a compositor has no tablet protocol. Verify on niri, KDE, GNOME and X11 |
| Eraser end of the pen picks the Eraser | Peripherals | partial | Turning the pen back picks the tool before; between strokes only, and a tool picked by hand stays. Windows Ink, WinTab drivers, Linux, Android and the browser report it. Not tried on a real tablet yet |

### Brush parity by hand (P5-3)

Checked on 2026-11-16 against Clip Studio Paint EX 5.0.4 on Windows,
with the mouse at 100%: a slow stroke (three moves about a second
apart, resting before the lift, so the lift is while still), a fast
drag (a lift while moving) and a tap. Clip Studio's sub tools there
carry their owner's own sizes and settings, which were not changed,
so Sue's side was painted by its engine with the same input at the
width Clip Studio's stroke measured. Pen pressure (light, heavy) and
a flick cannot be made with a mouse and were not compared. The side
by side sheets and width profiles are kept outside the repository.
These rows are notes, not counted in the Progress table.

| Sub tool | Clip Studio, mouse | Sue, mouse | Ends |
| --- | --- | --- | --- |
| G-pen | even width, round ends, a tap is a dot the brush's size | the same widths (36 against 36), round ends, the same dot | never bigger than the body in either |
| Mapping pen | thin, even, blunt ends; the tap was hidden under the cursor in the capture | thin, even, but both ends taper to points | Sue's ends are smaller than the body; Clip Studio's tap not compared |
| Turnip pen | thin, even | the same | same |
| Textured pen | grainy, even, with ragged edges; a tap is a dot about two thirds of the line | even, the grain only a mottle inside the line, its edges smooth (open: Sue's grain does not reach the edge as Clip Studio's does); a tap is a dot the brush's size (Sue's own rule that a tap is never smaller than the line) | never bigger than the body |
| Calligraphy | a flat tip at a slant: ends cut on the slant, a tap a slanted sliver | the same tip, ends and sliver; the ends a little rounder | the slant makes the end columns wider, not the tip |
| Felt pen | light, thin, even | the same | same |
| Brush pen | its tip is a slanted flat oval: blunt slanted ends, no taper with a mouse, a tap a small pale blob | tapers to points at both ends with a mouse (on purpose: the brush pen promises a pointed line with any device); a tap is a full dot | Sue's ends are smaller than the body |
| Every sub tool, a slow mouse stroke with points far apart | a smooth arc that does not quite pass through the points (the owner's sub tools there have stabilization 6) | straight legs between the points, with a turn at each one | open: the check's mouse moved once a second, which no real mouse does. Sue's resampler lays its records straight between the device's samples and the stabilizer only rounds the corners within its window, so the legs stay straight. With a real mouse the turns show only on a very fast curve: an S curve drawn in 0.15 s at 60 samples a second (about 40 pixels apart) shows them, the same curve at 125 samples a second does not (engine renders). Laying the records on a curve through the samples instead would change the engine hash, so it is left for the owner to decide |

Not compared here: the Real G-pen (its owner's size there is far
larger than the canvas row), Rough pen, Milli pen (Sue's Fineliner),
Dot pen, Flat marker, the sketch tools, the watercolor, thick paint
and ink brushes other than the brush pen, the airbrushes, erasers and
decorations. Light and heavy pressure and a flick need a tablet.

## Text

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Click and type on the canvas | Text tool | done | |
| Any installed font | Text tool | done | From `sue_wm::fonts` |
| Vertical text | Text tool | done | In columns |
| Edit the words again | Text tool | done | Click the words |
| Words sit in a balloon's middle | Text tool | done | Click inside the balloon |
| Mixed fonts and sizes in one text layer | Text tool | done | Letters picked by dragging, two clicks or the keys take a font, size, color and style of their own |
| Letter spacing, line spacing, justification | Text tool | done | Tool Property, also for words being typed; kept on the text layer |
| Font list with previews and recent fonts | Tool Property | done | Each name in its own font, a search, and the last five picked first |
| Text along a curve or inside a shape | Text tool | done | Text on Curve; Fit Text to Balloon wraps words to a balloon or any closed outline |
| Character palette (special glyphs) | Palette | done | Symbols in the Text tool's Tool Property types hearts, stars, notes, brackets, arrows and the like at the caret, and All of This Font lists every character of the font, found by its code or by typing it. Characters a font lacks come from the bundled Japanese face or the system's |

## Vector

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Vector layers | Layer > New Layer > Vector Layer | done | Lines kept as lines; zoomed in, they show as sharp as the screen (View > Sharp Vector Lines) |
| Vector eraser: touch, up to a crossing, whole lines | Tool | done | Cleaning up crossing lines is one tap |
| Object tool: select, move and delete lines | Tool | done | Shift picks more |
| Control Point: add, delete, corner, widen, fade, split | Tool | done | |
| Pinch, Smooth, Join, Redraw and give pen pressure | Tool | done | |
| Thicken or thin lines | Tool | done | |
| Simplify lines | Tool | done | Simplify vector line in the Correct Line tools |
| Batch edit lines by width or pressure | Tool | done | Lines picked with the Object tool take a new size together; Adjust line width and Redraw vector line width change those under the brush |
| Object tool: loop pick, box with eight handles, Scale and Free transform | Tool | done | Adjust line thickness when scaling; Shift keeps a corner in proportion |
| Recolor, resize and reshape picked lines | Object tool, Tool Property | done | Color wheel or a typed hex code; brush size; a sub tool's brush shape |
| Figures on vector layers, Vector magnet | Figure, pen, pencil, brush | done | Lines, rectangles, ellipses, polylines and curves become vector lines with the sub tool's brush; Vector magnet joins drawn ends to nearby ends |
| Vector eraser on several layers | Tool | done | Every picked vector layer at once, one undo step |
| Fill up to vector path | Fill tool | done | Fills in under vector lines to their middle |

## 3D

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| 3D layers with primitives | Layer > New Layer > 3D Layer | done | Cube, sphere, cylinder, cone, plane |
| OBJ import | File > Import > 3D Data | done | With the diffuse colors and pictures of the material file beside it |
| Camera: drag to turn, Shift to move, Ctrl to come nearer | Object tool | done | |
| Light and shading settings | Tool Property | done | Shaded, line art or both |
| Convert 3D to Lines and Tones (EX) | Layer > Convert to Lines and Tones | done | Clean line art and tone to draw over |
| Drawing figures with poses and pose materials | Materials, 3D | done | Smooth male and female bodies with guide lines (meshes from MakeHuman's CC0 assets); twenty body poses and sixteen hand poses of Sue's own; any pose kept as a pose material and used again, a hand pose on a body's hands, a pose on any model with the same joint names |
| Posing by dragging: limbs follow the hand or foot, rotation manipulator, joint angle limits, fixed joints | Object tool | done | Two bone inverse kinematics for arms and legs, three rings on the picked joint, limits on by default, pinned hands and feet, Reset part. Dragging the hips moves the whole body with pinned hands and feet staying put (a grounded figure bends its knees), three arrows at the hips move it along one axis, the spine and chest lean the trunk. Weaker than Clip Studio: no drag of the whole body by an arbitrary part, shoulders do not rise by themselves with a raised arm |
| Hand setup (open, close and spread the fingers, a lock per finger) | Tool Property | done | A triangle pad (open, fist, flat fold), spread, five locks; for a hand figure and either hand of a body |
| Body shape by part (sub tool detail palette) | Tool Property | partial | Sliders for head, neck, shoulders, chest and bust, torso, waist, hips, arms, hands and fingers, legs and feet, and the face, in Tool Property rather than a palette of its own (the 3D rows are not sorted into Sub Tool Detail's categories yet) |
| 3D head models (5.1) | 3D | done | A realistic head (neck, skull, jaw and eyes pose) with seven presets; Face shapes the head, face, eyes, nose, mouth and ears, with Age, Face age and a Drawn style toward an anime head; five expressions and their mixes; eyes with irises and a gaze control. Sue's Drawn style is a mix of realistic targets, not a separately modeled anime head as Clip Studio's |
| Joints that keep their volume | 3D | partial | Dual quaternion skinning, twist spread along the limbs, a helper at the hip and the point of a folded elbow or knee pushed out. Weaker than Clip Studio: no sculpted corrective shapes, so a shoulder raised right up and a deeply folded hip are plainer than a modeled one |
| Imported models: materials, textures, morph targets | File > Import > 3D Data | partial | glTF base color factor, picture and point colors, OBJ diffuse color and picture, shown shaded with a tick for plain gray; morph targets as sliders; joint angle limits per model, off by default; up to 65535 bones; metal, roughness and occlusion maps; see-through materials (cut out and half clear) for hair, lashes and glass. No normal or emissive maps |
| FBX import | File > Import > 3D Data | done | `sue-picture`'s own `model3d/fbx` reader: FBX 7.x meshes with embedded pictures, rigs with their skins, and blend shapes; a rigged character opens as a figure to pose. Its motion opens with Pose from Motion File |
| 3D hand models and Hand Scanner posing (5.0) | 3D, Materials | done | A detailed hand of sixteen joints, left or right, with knuckles, tendons, veins and nails (Veins, Vein pattern and Tendon and knuckle prominence sliders), sixteen poses, and the Hand Scanner |
| Hand Scanner from the live camera (5.0) | 3D | partial | Hand scanner (camera) in Tool Property: the camera's picture with the hand boxed, a camera chooser, Pause Capture, OK and Cancel; the hand follows live, also one hand of a drawing figure; Windows only so far; its models are the optional package Hand tracking |
| Painting directly on 3D (5.0, 5.1) | 3D | done | Brush strokes on the canvas go into the texture of an imported model, across its seams, with one undo step a stroke |
| VRM import and photorealistic rendering | File > Import | partial | VRM 0 and 1 characters open and pose; no photorealistic rendering |
| Height-based fog, Follow camera light (5.0, 5.1) | 3D settings | done | In the 3D layer's Tool Property |
| Object position, angle and scale with resets, preset angles, Put on the ground | Object tool, Tool Property | done | Kept on the model; buttons in Tool Property move, turn and slide the object along the ground while dragged |
| Camera buttons: turn, move, zoom | Above the model | done | A strip above the model with Orbit, Pan, Zoom, Reset and the camera menu, and drag buttons in Tool Property (arrow keys too) |
| Manga Perspective | Tool Property | done | On and off with a strength; the middle keeps its size |
| Body types, body shape chart per body part, head to body ratio following the height | Tool Property, Body shape | done | Male and female; thin to fat and less to more muscle for the full body, head, upper body, arms and legs |
| Register body shape as material, Initialize | Tool Property | done | Body shape materials (`.body`, docs/body-shape-files.md) beside pose materials |
| Object list of several objects on one 3D layer | Tool Property | partial | A World Space puts several figures, models and drawings under one camera and lists them in its palette, each with its own place; a plain 3D layer has one object |
| Display settings for editing | Tool Property | missing | Clip Studio's draw quality while a 3D object is edited; Sue Paint draws the model at full quality on every frame of a drag, so there is nothing to lower yet |
| Hand pose on the figure itself, poses dragged onto the model, the 3D object launcher | 3D | done | A pose dragged from the Material palette poses the figure of its kind under the pointer, whichever layer is current, and makes a new figure where none is; a hand pose dropped on one hand of a body figure poses that hand, elsewhere on the body both. The strip above a figure mirrors the pose, lets it go, puts the figure on the ground, pins a joint and opens the pose library |
| Characters with physics, 3D backgrounds, motion materials | Materials | partial | 3D backgrounds (room, street, corridor, stairs, rooftop) and small 3D objects of Sue Paint's own, each a 3D layer; characters with physics and motion materials are downloaded materials in Clip Studio Paint and are left out (risk R6: Sue's own materials only) |
| Batch texture export (EX) | File > Export | done | File, Special Export, Batch Export Textures writes every texture of the picked model |
| FBX import (5.1) | File > Import | done | FBX 7.x meshes with embedded pictures, rigs with their skins, and blend shapes; a rigged character opens as a figure to pose. Its motion opens with Pose from Motion File |

## Colors

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Color Wheel | Palette | done | |
| Color Slider | Palette | done | |
| Color Sets: Default, Grays, Skin Tones, Pastels, your own | Palette | done | Named sets and colors, empty cells, rename, reorder, Add Standard Set; import a GIMP palette, a Clip Studio Paint `.cls` or a list of color codes, export a GIMP palette (`docs/paint-color-sets.md`) |
| Color History | Palette | done | |
| Intermediate Color | Palette | done | Four colors at its corners |
| Approximate Color | Palette | done | The shades near your color |
| Main and sub color, transparent color, swap | Palette, keys | done | X switches between the main and the sub color, the arrow button swaps them, C takes the transparent color |
| Pick from the picture (Alt, right click) | Canvas | done | |
| Sub View reference pictures pick colors | Sub View palette | done | |
| Lab color space (5.1) | Color Slider | done | L, a and b in Color Slider |

## View and navigation

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Zoom: in, out, 100%, 200%, Fit to Screen, Print Size | View | done | |
| Reset Display, Fit to Navigator | View | done | |
| Rotate and flip the view | View > Rotate/Flip | done | Tilting never changes the picture |
| Scroll bars, with zoom and turn controls | View > Scroll Bar | done | |
| Ruler bar and grid, Pixel Grid | View | done | |
| Grid Settings (gap, divisions, origin) | View > Grid Settings | done | Saved with the picture; Snap to Grid follows the finest lines |
| Crop marks, inner border and bleed | View | done | On a page with print settings, each with its own switch |
| Show Tone Area, Paper, Page Image | View | done | Tone layers tinted blue, the paper on or off, the page image alone |
| Selection, Transform, Text and Object launchers | View | done | Small bars of buttons under what you work on |
| Color profile preview | View > Color Profile | done | Coated, uncoated, newsprint and gray paper, or a CMYK profile from a file |
| Safety Margin, Show Vector Paths, Show Playback FPS, Toggle Special Ruler Snapping | View | done | The margin runs 5 mm inside a page's trim; the rate is what the canvas really shows; the snapping switch is kept with the picture and undoes |
| Tabs show a dot when a picture changed | Canvas tabs | done | |
| Next and previous canvas | Window > Canvas | done | Ctrl+Tab |
| Touch: two fingers move, zoom and turn; two-finger tap undoes | Gestures | done | A pinch never paints and never undoes |

## Window, palettes and workspaces

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Clip Studio's default frame | Workspace | done | The "Clip Studio" layout style: Sub Tool, Tool Property and Brush Size stacked over the six color palettes at the left, Navigator, Layer Property and Layer at the right, the Timeline folded under the canvas, Material in the strip |
| Layout styles | (Sue's own) | done | Window, Layout Style and Settings; "Clip Studio" is built, "Sue Paint" is listed grayed out for later; each style keeps its own layout and workspaces |
| Palette docking, floating windows, folding into the strip | Palette menus | done | The menu also docks at the top or bottom and in a new column on either side; floats sit over the canvas |
| Pop Out into Separate Window | Palette menus | done | A window of its own that goes anywhere, outside Sue's window too |
| Dock at the top, beside the command bar | Palettes | done | Drop a palette on the canvas's top edge, or the menu's Dock at the Top |
| Every palette a palette of its own | Palettes | done | Each opens as itself from the Window menu, none shows in two places, a tab drags off its group; closing one (its menu, or a floating palette's X) hides it for good until the Window menu shows it again |
| Palette menu at the top left with the palette's commands and Hide X Palette | Palette menus | done | Layer and Timeline have their commands; the other palettes' commands come with their own work |
| Roll a floating palette up by a double-click | Palettes | done | |
| Display palette as tab or as pop-up (strip icons) | Palettes | done | Right-click an icon of the strip |
| Command Bar and Tool palette move and resize like any palette | Palettes | done | The tool palette grows more columns as its column widens and lies on its side in a row |
| Drag a palette by its title bar, tab or icon to dock it left, right or under the canvas, beside another or in a column of its own, or to float or fold it | Palettes | done | The shared dock in `sue-wm` (`sue_wm::dock`) lights up where it will go |
| Palette groups: palettes stacked as tabs, reordered by dragging a tab | Palettes | done | Drop a palette onto another's middle or onto a tab |
| The palette layout kept between runs | Workspace | done | `layout.txt` in Sue Paint's data folder, never in a document; Settings, Remember the palette layout |
| Drag column widths and palette heights | Dock | done | Also the widths in the row under the canvas and its height; narrow windows fold the widest palettes by themselves |
| Use Current Workspace as Default, Reset to Default | Window > Workspace | done | Reset goes back to the workspace you chose as the default, and again to Sue Paint's own |
| Register and Manage Workspaces | Window > Workspace | done | Register, switch, rename and delete; layouts saved before tabs still open; the one in use is checked, Reload puts it back; Illustration and Animation ship with Sue |
| What a workspace keeps | Register Workspace | done | Palettes, the menu bar, the Command Bar and Quick Access, the keyboard shortcuts and the unit of lengths, as the dialog says, and with a tick the order and groups of the tools and sub tools |
| Hide All Palettes, Hide Menu Bar | Window | done | Tab and Shift+Tab; Hide All hides every palette but the command bar and shows them back as they were, reading Show All Palettes meanwhile |
| Command Bar | Window > Command Bar | done | |
| Palettes: Tool, Sub Tool, Tool Property, Brush Size, Tool Sliders | Window | done | The names the tutorials show; the Window menu reads each palette's own title, in Clip Studio's order and groups, and Tool Sliders is Sue's own |
| Palettes: Color Wheel, Color Slider, Color Set, Color History, Intermediate Color, Approximate Color | Window | done | Sue adds Shading Ramp |
| Palettes: Navigator, Sub View, Layer, Layer Property, History | Window | done | |
| Palettes: Timeline, Animation Cels, Material | Window | done | |
| Auto Action palette (recorded sequences) | Window > Auto Action Palette | done | Records and plays menu commands, layers dragged in the Layer palette and strokes drawn on the canvas; each step has its on box and a box that shows its dialog while playing (the action waits for it), and keeps the settings its dialog had when it was recorded |
| Item Bank palette | Window > Item Bank | done | Keeps sub tools to add again |
| Information palette | Window > Information | done | The canvas, the memory its pixels take, the pointer's place and color, a drag's length, in the unit chosen; its menu shows or hides each, so it can be emptied into a spacer |
| Cascade, Tile, New Window | Window > Canvas | done | New Window adds a tab and leaves tiling alone; a canvas can also go into a window of its own (tear its tab off, or Canvas in Its Own Window), on any screen |
| Interface: Automatic, Desktop, Tablet, Phone | Window > Interface | done | In Settings, Display, so Window has one layout menu, Layout Style; the command palette finds the choices too |
| Companion Mode | Window | done | Window > Companion |
| Dialogs as movable, resizable windows | Dialogs | done | Their own windows, outside Sue's too |

## Materials and assets

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Material palette with tones and patterns | Palette | done | |
| Own pictures and brush tips as materials | Palette | done | |
| Favorite and Recently used | Palette | done | |
| Labels for materials | Palette | done | Tags on each material, searched with the names |
| Double-click to put on a canvas | Palette | done | Tones and patterns in your drawing color |
| Register Material: Image and Brush Tip | Edit > Register Material | done | |
| Materials kept in a folder of your choice | Settings | done | |
| Recently used folder and frequency sorting (5.0) | Palette | done | Recently used is a folder of its own, the last one first; the palette menu's Sorting has Name, Date Added, Frequency and Folder Name (without a choice of the direction) |
| User tags and batch tag management (5.1) | Palette | done | Type tags for one picked material, or for several at once the tags they share; the search finds them |
| Pose, 3D and texture material kinds | Palette | partial | Poses (every preset among them), 3D backgrounds and small 3D objects of Sue Paint's own, effect lines, balloons and templates; downloaded 3D characters and textures are not built (material downloads are left out on purpose) |

## Print

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Print | File > Print | done | The same dialog as Print Settings, with the sheet previewed and a check before printing; Sue writes a PDF and opens it in the viewer to print |
| Print Settings | File > Print Settings | done | Paper, orientation, size, margin, a picture of the sheet, and a check before printing |
| Print multiple pages (EX) | File > Print Settings | done | Print all pages, with each sheet previewed, or as a booklet: two pages to a side in folding order, for books read either way |
| PDF with embedded ICC profiles and CMYK (5.0, EX) | File > Export multiple pages > .pdf | done | Pages convert to CMYK with the printer's own ICC profile, which the PDF carries. Black alone and exact inks as in TIFF |
| CMYK TIFF and Photoshop files | File > Export, Save Duplicate | done | TIFF, PSD and PSB, flat and layered, with the printer's profile in them, 8 bit, or 16 bit when the picture is |
| Black ink alone for black and gray | (Sue adds it) | done | On unless turned off in View > Color Profile > Preview Settings |
| Exact inks | (Sue adds it) | done | A color set with the C, M, Y and K sliders prints as those numbers |
| Ink plates and ink limit | (Sue adds it) | done | View > Color Profile: one plate alone, or marks over the limit |

## Preferences and settings

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Preferences dialog | File > Preferences | done | Opens Settings on the Sue Paint page, in named groups; only options that work are shown, and Clip Studio's option names find them in the filter |
| Shortcut Settings | File > Shortcut Settings | done | Settings, Keyboard Shortcuts: grouped by menu and Tools, any command can get a key, a key held twice is marked on both rows with an offer to take it from the other; the menus show what you chose |
| Modifier Key Settings | File > Modifier Key Settings | done | General or per tool rows for keys on the canvas, the wheel, right and middle click; a file people share (docs/paint-modifier-keys.md); no touch rows |
| Command Bar Settings | File > Command Bar Settings | done | Every menu command, tool and option to add; groups, separators, icons, order, and layouts as files |
| Pen Pressure Settings | File > Pen Pressure Settings | done | |
| Privacy Settings | File > Privacy Settings | n/a | Sue collects and reports nothing, so there is nothing to set; the guide says when it uses the internet |
| Shortcut list | Help, F1 | done | Alt+I lists them all as set |
| Interface strings in many languages | (Clip Studio ships localized) | done | `sue-lang`, English first |

## File formats

| Feature | Clip Studio | Sue | Notes |
| --- | --- | --- | --- |
| Sue project (.sue) | (Sue's own) | done | |
| Clip Studio (.clip) export | File > Export Back to the Same .clip, Save Duplicate | partial | Layers, folders with blend mode and clipping, masks, paper, draft and reference marks, the layer color effect; a layer not changed in Sue goes back exactly as it was read. Fill layers, linear gradients, text, vector lines, palette colors and the layer color's sub color are written in Clip Studio's own storage, so Clip Studio can open them live (written from a survey of files Clip Studio made; opening these exports in Clip Studio is still to be checked). Circle and ellipse gradients and other effects reach Clip Studio as their pixels, correction layers as empty layers, and new rulers, comps and new animation tracks stay in Sue's extension tables. For existing native cel timing see the row below. Earlier 5.0.4 checks of layers, folders and paper are recorded in `docs/clip-sue-tables.md` |
| Clip Studio (.clip) open | File > Open | partial | See File: open, for what arrives and what does not |
| Cel timing in existing .clip files | Timeline, Export Back to the Same .clip | partial | Read supported native cel assignments, playback range, scene and shot names, output frame and onion skin settings. Move the starts of the same drawings in order. Check native frame arrays after writing, and require a separate copy for unsupported timing changes. New tracks and extra timing annotations use Sue tables. Playback of these edits in Clip Studio Paint still needs verification |
| Photoshop (PSD, PSB) save | File > Save Duplicate | partial | Layered RGB8 and RGB16, masks, groups, DPI and the current frame as the merged preview. In CMYK when a printer's profile is loaded and in use. Other cels remain hidden. Check conversion warnings for effects, objects and text |
| Photoshop open | File > Open | partial | RGB8 and RGB16 to RGBA8, layered groups, masks, opacity and supported blends. Convert supported embedded RGB profiles to sRGB. Distinguish merged transparency from a saved selection. CMYK goes through the file's profile and keeps the inks of flat colors. Lab, editable layer styles and original color profile round trips remain gaps |
| BMP, JPEG, PNG, TIFF, Targa, WebP | Save, Export | done | |
| JPEG XL | (Sue adds it) | done | Sue's default for its own image caches |
| QOI, GIF (flat) | Save, Export | done | |
| PDF, EPUB (EX) | Export multiple pages | done | |
| Animated GIF, MP4 | Export animation | done | |
| APNG, Animated WebP | Export animation | done | |
| OBJ (3D import) | File > Import > 3D Data | done | |
| FBX (5.1) | File > Import | done | FBX 7.x meshes with embedded pictures, rigs with their skins, and blend shapes; a rigged character opens as a figure to pose. Its motion opens with Pose from Motion File |

## Sue's own, beyond Clip Studio

| Feature | Sue | Notes |
| --- | --- | --- |
| Projects with labels, search and favorites | done | In the Hub's Files, for every studio's work; Sue Paint has no start page of its own since 0.0.8 |
| Materials as a place of the Hub | done | Phones and tablets have it in the Hub's tab bar; with no canvas Sue Paint shows its workspace with New and Open |
| Simple Mode for phones and tablets | done | Studio Mode for the desktop layout |
| Studio Mode and touch layouts, modifier keys on a slide-out | done | |
| One project holds Paint with every studio | done | Entities by EntityId in the `.sue` file |
| Send To between studios | done | Work moves by EntityId, never by exporting and importing |
| Command button (the palette of commands) | done | On the command bar, and `Ctrl+Enter`, since Tab belongs to the palettes |
| Review notes with drawings on pages and frames, sent as one small file | done | Window, Review |
| Shading ramps | done | Window, Shading Ramp: the shadows and highlights of one color, their hues turned the way a painter turns them. Swatches and a lit ball to draw from, Color Grays as a clipped gradient map, and Shading Assist with a shadow for each color |
| Endless Canvas | done | File > New, Endless, or its card on Sue START: lines on a plane without an edge or a deepest zoom, each kept at the zoom it was drawn at, or raster layers whose pixels are as fine as the zoom they were drawn at, and Rasterize from one to the other. Every brush with its tip, texture and scatter, erasers, figures, Lasso fill, Eyedropper, layers, undo, the Object tool (lines picked with a click or a loop, moved, scaled with or without their thickness, turned, flipped, deleted, copied to any depth, with other colors, sizes, opacities and brushes), Erase up to intersection, Correct Line (control points, pinch, simplify, connect, line width, redraw, redraw width), Places (views kept under a name), Zoom Movie from one place to another and Export View as PNG. Not there: mixing paint, filters, selections, and Remove dust, Fill leftover and Select garbage, which are for pixels |
| Pixel art | done | The Pixel groups in Pen, Eraser, Figure, Fill, Gradient and Auto Select lay whole pixels; dithering with patterns; Edit > Pixel Art: Reduce Colors, Replace Main Color with Sub Color Everywhere, Color Set from Layer and from Picture, Outline, Enlarge 2x, 3x, 4x; the Shade pen; View > Tiled; Pixel Art sizes in New. Aseprite files opened and saved; Animation > Tag; sprite sheets exported with JSON and imported; GIF and PNG with the exact colors, enlarged with hard pixels; palette files of six kinds |
| Node Compositor | done | Animation > Node Compositor: Layer or Folder, World Pass, Picture File, Merge, Color, Blur, Glow, Transform and Mask nodes up to one Output, in float, with keys on the timeline. Every export and the render queue show the Output, the canvas always the layers; one switch turns it off. The whole graph can be copied to another canvas, where it finds the layers by name. Named groups move their nodes together, and the eye of a node or a group skips it |

## Not built on purpose

These are left out for good, so they have no row above and nobody
should build them from this list:

- Browsing or downloading from Clip Studio's online material store, in
  any form: no page of it inside Sue, no button that opens it, no reader
  of its site. Sue 0.0.8 removed Browse Assets and the Download button
  of the tool palette for this reason.
- Downloading a brush or a picture from a link. Brushes and pictures
  that are already on the device are imported instead (Sub Tool
  palette, the Hub's Materials place).
$1- Five entries Clip Studio shows in its menus that no tutorial Sue
  follows uses: the three Toei exposure sheet entries of the Timeline
  menu, File, Export animation, OpenToonz Scene File, and Edit, Shading
  Assist. Sue's own exposure sheet (CSV in and out) is in the rows
  above.
- The desktop layout on a phone, for now: a phone gets Simple Mode and
  Studio Mode, whose palettes are sheets. The layout with docked
  palettes needs more room than a phone has; it comes back to this list
  when the phone app is looked at again.

## Illustration tools update

The earlier exclusion of Shading Assist is out of date. Edit > Shading
Assist now estimates light from one raster and adds an editable shadow.
Its first version uses a movable directional light, cel bands or smooth
tones, a shadow color or each flat color's own shadows, and selection
coverage. Colorize can put closed color areas on a separate transparent
layer. The controls and results differ from Clip Studio. Multi-layer
analysis and separate lights are still work to do.

## Companion and brush library update

The original Connect to smartphone and Companion Mode entries are
now partial. In the installed app, Window > Companion pairs a phone
browser on trusted private Wi-Fi. In web Sue, use a second window in
the same browser. Tools, color, size, view, history and timeline
controls are available. The controller does not mirror the canvas or
manage files. The shortcut layout is fixed.

Sub Tool can import and export a .suebrush file with one preset or a
group and its tip and texture data. Save checks the open desktop Sue
project for competing changes. Sharing these files does not provide
live collaboration or a cloud account.

## The plan

Work goes by how much people miss each feature, and by what unblocks
the rest:

1. Clip file fidelity: correction, gradient and fill layers, and true
   vector lines, when a .clip opens. The shared picture models in
   `sue-model` carry them.
2. The Story menu's depth: Story Editor, Batch Import Text, Combine and
   Split Pages, project and page settings. Multi-page is what EX sells.
3. Export: Batch process and fanzine printing data.
4. Filters: every one is built; check each dialog against Clip Studio's
   as you go.
5. 3D: drawing figures with poses, painting directly on 3D, heads and
   hands, then the rest of the 3D rows.
6. Materials: user tags, pose and 3D materials.
7. Text depth: mixed fonts and sizes in one layer, spacing and
   justification.
8. The verify rows: every row whose note says verify, checked against
   the running app and settled.
9. Print: the print dialog and settings, then multiple pages and CMYK
   PDF.

Then the rest, row by row.
