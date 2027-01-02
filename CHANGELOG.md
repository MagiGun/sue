# Changelog

What changed in each release of Sue, newest first. Each version's section
opens its release notes on GitHub, so write for the people who use Sue.

While you work, add your change under **Unreleased**, in one of these
groups: Added, Changed, Fixed, Removed. Making a release turns Unreleased
into the new version's section (see `CONTRIBUTING.md`). The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.0.92] - 2027-01-02

Comic pages: cut frames along any line, move their borders, and balloons
that keep their words. Fill reaches into corners, 3D models turn faster,
and dialogs open at their right size on Linux.

### Added

- **Fill into narrow corners.** With Close gap on, Fill narrow areas also
  fills the pointed corners between lines that lie close together.
- **Scaling mode** for Fill and Auto Select: Area scaling can keep round
  corners, or go up a soft line to its darkest pixel and stop there, so the
  color never shows on the other side of a thin line.
- The Selection Launcher can be dragged to where it is out of the way, by
  the short line under its buttons. A double-click puts it back.
- **Frames of any shape.** The Rectangle frame draws ellipses and polygons
  too, and can turn before it is fixed (Adjust angle after fixed). The
  Polyline frame can be smooth. Every frame stays editable with the Object
  tool.
- **Cut frames along a line.** Divide Frame Folder and Divide frame border
  cut a panel along a straight line, a polyline or a curve, and the canvas
  shows the cut first. Keep one folder, copy the layers inside or start with
  an empty folder. The gutters come from Settings (Layer/Frame) or are the
  tool's own.
- **Move borders with the Object tool.** Click a panel and drag one of its
  borders: the panels beside it follow and the gutters stay. Drag a corner,
  turn the panel, make it larger, or press a triangle to extend it to the
  next panel or the edge of the page. Each panel has its own line width,
  color and anti-aliasing.
- **Crop Marks/Inner Border Settings** in the View menu. The size and the
  offset of the inner border can also be set in New and Canvas Properties,
  and frames snap to it.
- **Balloons and their words belong together.** Words typed in a balloon
  move along with it and its tails, as one step to undo, and so do words
  that were there before the balloon. Drag a handle to resize a balloon,
  the tip of a tail, or only the words (hold Shift).
- While you type, buttons under the words keep them, drop them or open
  their settings.

### Changed

- **Paint unpainted area is a pen now.** Brush over the small gaps your
  flats left, and each spot the brush covers fills up to the lines round
  it, soft edges included. It used to need a loop drawn round them.
- Layer, New Layer, Frame Border Folder starts with one frame on the inner
  border, ready to be cut. The page layouts are in its Layout list.
- The selection goes along when you transform what is in it, and undo brings
  it back.

### Fixed

- On Linux under Wayland, New and the other dialogs that open as a window
  are no longer stretched until an edge of them is dragged.
- On Linux, windows of their own belong to Sue in the task bar, with its
  icon.
- Turning, moving and posing 3D models is quicker, most of all on laptops:
  a picture with a 3D layer now uses small built-in graphics cards too, and
  a detailed model is made ready once for a drag instead of for each frame.

## [0.0.91] - 2027-01-01

Raster layers on the Endless Canvas, deep zooms that stay quick, in the
browser too, and Sue in the shape of a phone for upright videos.

### Added

- **Record upright videos.** Sue Paint's Window menu has Interface, which
  shows the layout of a computer, a tablet or a phone. Phone also gives
  Sue's window the shape of a phone's screen (9 to 16), and Simple Mode's
  More menu leads back to the computer's own layout.
- **Raster layers on an Endless Canvas.** New Raster Layer there keeps
  what you draw as pixels, as fine as the zoom you draw it at, and
  Rasterize turns a vector layer into one.
- Vector layers have a mark on their picture in the Layer palette.

### Fixed

- Zooming far into an Endless Canvas keeps its speed. In the browser each
  step could stand still for seconds, and with few processor cores it took
  long until the lines were sharp.
- Zooming an Endless Canvas no longer shows tiles that come and go one by
  one: the picture gets sharp as a whole.

## [0.0.9] - 2027-01-01

Sue is one application now, for drawing, comics and animation, from the
first sketch to the file a studio or a printer asks for. The short
version:

- **Drawing.** Lines follow the pen without waiting, in wet paint too,
  and very large canvases no longer hold you up. An Endless Canvas you
  can zoom into without losing a line, where every brush draws and every
  line can be moved and corrected later, vector layers that are sharp at
  every zoom, new pencils, chalks, oils and watercolors, twenty four
  Decoration brushes with walls, fences and a skyline, shading ramps,
  dials for zoom and rotation, presets for profile pictures, banners and
  wallpapers, scanning on Windows, and a canvas composited on the
  graphics card.
- **Pixel art.** Pens, figures and fills of whole pixels, dithering,
  palettes a picture keeps to, and a view that repeats the picture for
  tiles. Aseprite files open and save with their layers, frames and
  tags, sprite sheets go out and come in, and GIFs keep exact colors.
- **Comics.** Text that fits its balloon, mixed styles in one text, a
  Story Editor, booklets, printing data for a fanzine, PDFs whose words
  can be searched, and `.clip` pages that keep more of their lettering.
- **Animation.** Inbetweens, Auto Paint Frames, limbs and lip sync,
  sound on the timeline, storyboards with transitions, a Cut List for an
  episode, and a World Space to place drawings and models in front of a
  moving camera. Characters and motions from Mixamo, Maya and Blender
  (FBX) can be posed and played there.
- **For a studio.** 16 bits a channel, OpenEXR with layers and passes,
  movies for editing programs, a Render Queue, an Audio Mixer with
  effects, edit lists to Premiere, Resolve and Avid and back, a Node
  Compositor, and files for a printer in CMYK.
- **Together.** Review notes you send as one small file, and a Shared
  Folder several people draw in.

**Known limits.** A long scribble with a wide brush that mixes colors, on
a canvas of 15,000 pixels a side, can still fall half a minute behind on a
computer with two cores. On an Endless Canvas, brushes that mix paint lay
their color without mixing it. It is new: tell us how it goes with your
pen and tablet.

**Before you update.** Projects of 0.0.83 open as they are. Animations
of 0.0.82 and older do not: open and save them in 0.0.83 first. Sue
Writer and Sue VE are gone. Sue is now free software under the AGPL.

### Added

- Endless Canvas (New, and one click on Sue START): a canvas without an
  edge that you can zoom into and out of for as long as you like. Draw a
  house, zoom into its window and draw a flower there, zoom into the
  flower and go on: every line stays sharp, whatever the depth, and is
  still there when you come back out. You can zoom while you draw: the
  pen stays as wide on the screen as it is, so one line can wind through
  any depth, in and out again, and is one step to undo. Places keeps a
  view under a name and takes you back to it, and Zoom Movie makes a
  movie of the flight from one place to another. Every brush draws there
  with its own tip, texture and scatter: pencils, chalks, watercolors and
  Decoration brushes stay as crisp when you zoom in as they were when you
  drew them. Erasers, figures, Lasso fill and the Eyedropper work there
  too, with layers and undo. The Object tool picks lines with a click or a loop around
  them, then moves, scales and turns them, and a copy can be pasted at
  any other depth. Picked lines take another color, brush size, opacity
  or brush from Tool Property, scale with or without their thickness, and
  flip. The Eraser set to Erase up to intersection takes a line away
  between the lines that cross it, so ends that stick out are gone in one
  drag. Correct Line works there too: make a line wider or thinner under
  the brush, pull it into shape, smooth it, join two lines, split one,
  draw a stretch of it again, and move, add or delete its control points.
  It saves as a Sue project, and Export View makes a PNG of what
  you see at 1, 2 or 4 times its size.
- Pixel art. A Pixel group in Pen, Eraser, Figure, Fill, Gradient and
  Auto Select draws in whole pixels, never half transparent: lines of one
  pixel without doubled corners, even steps with Shift, circles and
  curves that are right to the pixel. Dither pens, fills and gradients
  use patterns of 2, 4 and 8 pixels that always fit each other. Edit,
  Pixel Art reduces a picture to the open Color Set or to its best
  colors, makes a Color Set from a layer or the picture, replaces a color
  in every layer and cel at once, draws an outline of one pixel and
  enlarges by 2, 3 or 4. The Shade pen steps colors along the Color Set.
  View, Tiled repeats the picture around itself, and a stroke over one
  side comes in at the other. New has canvases from 16 x 16 to 320 x 180
  for it, and Move Layer goes by single pixels with the arrow keys.
- Aseprite files. Sue Paint opens `.aseprite` and `.ase` files with their
  layers, groups, blend modes, frames, tags and palette, and Save writes
  the file back. Files with a palette and gray files stay so while their
  colors allow it. What such a file cannot hold is named before it is
  saved.
- Sprite sheets. File, Export Animation, Sprite Sheet puts the drawings of
  a timeline into one picture: a row, a column, a grid or packed, with
  space between, clear edges trimmed, equal frames shared and up to 16
  times as large. A JSON file beside it tells a game where each frame is
  and how long it shows. File, Import, Sprite Sheet cuts a picture into
  the cels of a new animation.
- Tags on the timeline. Animation, Tag names a run of frames, with a color
  and a way to play, and an export can take the frames of one tag.
- Exact GIF and PNG for pixel art. A GIF frame of at most 256 colors keeps
  every one of them, without dithering, and a drawing that is held is one
  picture that shows longer. GIF, APNG, WebP and image sequences can be
  made 2 to 16 times as large with hard pixels. PNG files of at most 256
  colors are smaller.
- Palette files. Color Sets are read from `.gpl`, `.hex`, `.pal`, `.act`,
  `.ase` and `.aco` files, from Aseprite files and from PNG and GIF
  pictures with a palette, and exported as all six kinds.
- Four more canvas sizes in New and on Sue START: Profile Picture
  (1000 x 1000), Banner (1500 x 500), Wallpaper (3840 x 2160) and Phone
  Wallpaper (1440 x 3200).
- Shading ramps: from one color, the shadows and highlights a painter
  would mix for it. Shadows turn cool under warm light and warm under
  cool light, and get darker without going gray. The new Shading Ramp
  palette (Window, Shading Ramp) shows them on a lit ball and as
  swatches to draw with, puts them in your color set, and colors a layer
  painted in grays without changing it. Shading Assist can give every
  flat color its own shadow the same way (Shadow, From each color). From
  an idea by kurohe.
- About Sue lists the people who helped make it: who wrote code, and
  who reported problems and had ideas.
- Nine building brushes for the Decoration tool, in a group of their
  own: Brick wall, Cobbles, Roof tiles, Windows, Wooden fence,
  Chain-link fence, Railing, Power lines and Distant city. All in pen
  lines, in your drawing color.
- Four texture brushes beside them: Concrete, Rust, Bark and Cloth.
- Flip Horizontal and Flip Vertical of a brush tip have a fourth choice,
  Flip on reversed strokes: a tip whose pictures go back and forth shows
  its other side on the way back.

- Cut List (Animation, Cut List): every page of a story as a cut of an
  episode, with its length, stage, retake, artist and open notes. Change
  several at once, drag them into another order, and send them to the
  Render Queue together: a file for each cut, or the whole episode in
  one movie with its sound. In a shared folder it lists the cuts of
  every file, with who has one open, a double click opens it, and New
  Cut makes the next file.
- Export All Pages now asks: the format (also PSD and PSB), which pages,
  the size, up to the trim line or with the bleed, two pages combined as
  one file or two, and layer comps, each in a folder of its own.
- Change Canvas Height has its own small dialog. The picture stays at
  the top, the lower edge can be dragged on the canvas, and it says when
  drawing would be cut off. It can also put room in at a line, between
  two panels of a webtoon, or take it out: what lies below moves, and
  words, balloons and whole lines stay in one piece.
- A new tone can go into the layer that has the same tone already
  (Simple Tone Settings, with a selection). Merge Down keeps two layers
  of the same tone as one tone you can still change, when the picture
  looks the same.
- A storyboard's animatic is an MP4 with sound now, small for review or
  in full size. AVI is still there.
- A picture with a World Space goes out as PSD, PSB and `.clip` with its
  layers. One layer shows what the camera sees, its drawings are beside
  it, hidden, and titles, backgrounds and effects stay layers.
- The words of a comic can be searched, marked and copied in the PDF that
  Export as PDF writes, in reading order, and a page looks the same. In
  an EPUB they are read aloud. Files for a printer stay without them.
- File, Export Multiple Pages, Fanzine Printing Data: every page at one
  finish size with bleed, resolution and color, as one PDF or numbered
  PNG or TIFF files, with a list of what a printer may send back.

- The Material palette can be sorted: its menu has Sorting with Name,
  Date Added, Frequency (what you use most comes first) and Folder Name.
- Symbols of the Text tool opens All of This Font: every character the
  font has. Type a character or its code, like U+2764, to jump to it.
- Register Workspace has a tick to keep the order and groups of the
  tools and sub tools with the workspace.

- Audio Mixer: every strip has Effects. Low Cut takes the rumble away,
  the Equalizer turns lows, mids and highs up or down, the Compressor
  evens out loud and quiet words, and the Reverb puts the sound in a
  room. You hear them while you drag, and exports sound the same.

- File > Import > Scan brings in drawings from a scanner on Windows. Each
  page becomes a layer, or a canvas when none is open.
- File > Manage Fonts > Add Font keeps a TTF or OTF file in Sue, so
  comics can use their own fonts on a tablet and in the browser as well.
  A font file dropped on Sue is added the same way.
- Hair, lashes, lace and glass on an imported 3D model are see-through
  as their maker meant them, instead of solid cards: holes in a picture
  are holes, outlines and shadows follow them, and what is half clear
  shows what is behind it. Read from glTF, GLB, VRM and OBJ files.
- FBX characters with a skeleton open as figures you can pose, and
  their blend shapes are sliders. This is how Maya, Blender and Mixamo
  hand characters on.
- File > Import > Pose from Motion File reads FBX motions, such as
  Mixamo's, beside BVH ones, and Put on Timeline moves the figure with
  the whole motion, one key a frame, behind your drawings.

- Node Compositor (Animation > Node Compositor): join your layers with
  blur, glow, color, masks and World passes, and every export and movie
  shows the result. Your drawing stays as it is. Values can have keys,
  so a light can flicker. One switch turns it off. Copy All Nodes and
  Paste All Nodes give the next cut the same look. Add Node > Group puts
  a named box around nodes: drag its title to move all of them. The eye
  of a node or a group skips it, to see the picture without it.

- Review notes: Window > Review lists notes on pages and frames, with
  answers and Done. Draw marks the canvas with the normal pen, on a
  sheet that is never part of the picture or an export. A note stays
  with its drawing when frames are retimed.

- Send for Review writes one small file with flat pictures and the
  notes. The other person opens it in Sue, adds notes and sends it back;
  opening it brings the notes into your project.

- Shared Folder: several people draw one comic or film in a folder they
  all see (network drive, Dropbox, Syncthing). Sue says who has a page
  open and asks before two people open the same one. A save never goes
  over somebody else's newer page: both are kept, the second as a copy
  with the person's name. Earlier versions of every page, with pictures.

- Settings, General: Your Name, which notes and shared folders show.

- Files for a printer in CMYK. Load the printer's profile under View,
  Color Profile, Preview Settings and turn on Use CMYK for Print, PDF,
  TIFF and Photoshop files: TIFF, PSD and PSB, flat and layered, are
  then written in CMYK with the profile in them, in 8 or 16 bits like
  the picture. Opening a CMYK TIFF or Photoshop file uses its profile
  and keeps the inks of its flat colors.

- Black stays black. Pure black and gray print with black ink only, not
  with four inks on top of each other. A checkbox turns it off.

- Exact inks. While a printer profile is loaded, the C, M, Y and K
  sliders show the inks the color prints with, and a color set with them
  prints as exactly those numbers, for example 0 100 0 0.

- View, Color Profile shows the cyan, magenta, yellow or black plate
  alone, or marks in red where there is more ink than your printer takes
  (300 % unless you change it).

- Paint with 16 bits a channel. Pick 16 bit under Color depth in New, or
  in Canvas Properties for a picture you have. Soft shades then show no
  bands, even after strong corrections. Sue files, PSD, PSB, PNG, TIFF,
  PPM and JPEG XL keep all of it, and a 16-bit file opens as a 16-bit
  picture. Pictures have 8 bits unless you choose 16.

- OpenEXR, for work with Nuke, After Effects, Blender and Fusion. Open a
  file with all its layers, and write pictures and image sequences in
  linear light, with their layers if you like. A picture with a World
  Space camera can also give its color, light, shadow, ink, depth, object
  masks and motion.

- Movies for editing programs: Export Animation writes MOV for editing,
  with transparency if you like, on every system. Premiere, Resolve,
  After Effects and Final Cut open it as Apple ProRes 422 HQ or 4444.

- MP4 movies on Linux, macOS and FreeBSD through an installed ffmpeg, and
  in browsers that can make them.

- Render Queue: press Add to Queue in an export dialog and draw on. Sue
  makes one export after another and goes on after it was closed.
  Computers only.

- Audio Mixer: a fader, a pan dial, mute, solo and a meter for every
  audio track, for Dialogue, Music and Effects, and for Master. Level and
  pan can have keys. Audio export can also write Dialogue, Music and
  Effects as files of their own.

- Edit lists for Premiere, DaVinci Resolve, Avid and Hiero. Export Edit
  List writes the storyboard as OpenTimelineIO or EDL with a movie for
  each shot and the sounds. Import Edit List brings the revised cut back.

- Save your things before an update. Sue offers to copy your projects,
  unsaved work, brushes, materials, color sets, Auto Actions and
  workspaces into a folder in Documents, Downloads or wherever you choose.
  Projects are also saved as .clip files, which every version opens. Save
  My Things in Settings does the same at any time. Computers only.

- Import an MP4 or MOV as one movie layer on the timeline and trace over
  it. It starts at the frame shown, plays and scrubs along, and can be
  moved, faded, masked, hidden and exported like any layer. The movie is
  kept in the project. Its sound comes along on an audio track. Create
  New from Movie in the File menu makes an animation of the movie's size,
  frame rate and length. Windows only for now.

- Find every menu command by typing its name (Ctrl+Enter). Each result
  says which menu it is in, and one that cannot run right now is gray.

- Turn the pen over to erase with Wacom, Huion, XP-Pen and other tablets
  that use their maker's Windows driver.

- Search the font menu by name, with the fonts you picked last at the
  top.

- Give single words of a text layer their own font, size, color and
  style. Drag over them while typing, or click twice, then use Tool
  Property or Ctrl+B, Ctrl+I and Ctrl+U. Text of mixed sizes from a
  Clip Studio Paint file now looks right.

- With the Text tool, Tool Property shows the font, size and style of the
  text layer you pick, and changes them without typing into the words.

- Type hearts, stars, notes, arrows and Japanese marks from Symbols in
  the Text tool's Tool Property. Japanese words show in every font.

- Print a story as a booklet: two pages to a side, in the order that
  reads right once the sheets are folded.

- Batch Convert Pictures can run one of your Auto Actions on every
  picture on the way.

- Advanced Fill can stop at the middle of vector lines, and leave out
  draft, text, paper or locked layers.

- Shade and dress a page with eleven new brushes in the Decoration tool:
  Cross hatching, Gauze, Rope hatching, Grass, Foliage, Vine, Clouds,
  Rain, Splatter, Braid and Zipper.

- Tag several materials at once: pick them and type the tags they share.

- Pattern from Image makes a layer that stays a pattern. Change its size,
  angle and place at any time.

- Pick several pictures at once in Import, Image as Separate Layers.

- Keep the filled areas of an SVG drawing when importing it as vector
  lines. They go on a layer of their own under the lines.

- Fit Text to Balloon wraps, centers and sizes text for the balloon or the
  closed inked area it sits on.

- Choose several keys in the Graph Editor and move, retime, stretch,
  ease or delete them together.

- Cut a recording on its Timeline track: move, trim, split, fade and
  overlap its clips, and export exactly what you hear.

- Every line of a Clip Studio Paint text layer that holds several can be
  clicked and retyped, and `.clip` export joins them into that layer again.

- Share a World Space light across models, cast shadows onto drawings
  and key the light as the camera moves. Skip empty regions in large
  model exports.

- Enlarge canvas presets on tall phones and tablets and make Draw
  easier to distinguish from the current page. Keep the desktop
  empty state compact. Expose active controls to local agents.

- Keep Sue START focused on personal work and new canvas sizes. Remove
  the example artwork from Home on all layouts. Add two editable
  studies to the local MCP catalog.

- Support touch keyboard entry in the browser and route Android Back
  through the active field, menu, painting workspace or launch page.

- Match landmarks on two raster keys, bend the motion and separate
  overlapping parts. Preview before creating editable inbetweens.

- Use the previous 90% interface size at the new default of 100%.
  The other sizes adjust proportionally. Choose 110% for a layout
  close to the former default.

- See the exact frame range, retimed length and output dimensions
  before saving a movie. Check silent ranges and choose a format
  that can carry sound on the current device.
- See the frame and key target on narrow World Space toolbars. Read
  Japanese cues in the browser without installing a font.

- Set dissolves, wipes and separate sound cuts in Storyboard. Export a
  full-size AVI or keep the smaller review movie. Windows MP4 exports
  mark the soundtrack end at the submitted audio sample count.
- Step between dialogue and camera cues. Read the source line from a
  continuation without changing the timing of the drawings.

- Attach editable text, vector art, layered folders and existing
  raster animation folders to a World Space camera. Edit the source
  in place or use the local MCP to update native lettering.
- Find World Space and Exposure Sheet through command search. Phone
  controls stay visible when you return to a selected World Space
  layer. The Text dialog puts the custom color on its own row in
  narrow windows.

- Edit dialogue and camera notes alongside exposure timing. Choose a
  table from an XDTS book and check what a CSV copy will leave out.

- Keep full model detail in large World Space exports. Blend layers
  in depth order and keep visible parts of triangles when moving
  the camera through close geometry.

- New fits narrow Studio screens with wrapped project tabs, a wider
  preset picker and stacked animation and comic settings.

- Choose exact broadcast or custom frame rates for an animation and
  export at the shot's own rate or a different cadence. Movie exchange
  keeps fractional timing. Local agents can export a movie with sound.

- Generate Inbetweens accepts different stroke counts. Choose when lines
  appear, let them follow nearby ink and use Unpair to separate a false
  match without stretching one detail into another.

- Adjust Bristle gaps on material tips. Dry ink, Oil paint,
  Thick oil paint and Gouache vary their marks with each stroke.
- Use the requested brush image from a shared Clip Studio material and
  retain more original material data when exchanging brushes.

- Animate model lighting and fog at the project frame rate, including on held poses in World Space. Edit curves on the timeline or use `sue_light`.
- Play Every Frame (Silent) slows the preview to show every drawing. Half and quarter resolution previews fit longer shots in memory. Use `sue_playback` to inspect and change these settings locally.
- Choose Plume, Single Turn, Nocturne or Daybreak in Settings > Appearance > Icons. Small sizes use artwork drawn for the toolbar. Plume is the default. Icons and logos have no background and stay sharp on a dark or light taskbar.
- Set a drawing grid and movement rate for part of an actor's row. Use 12 fps holds and 60 fps action in one shot. Agents can preview timing and batch layer keys with `sue_timing` and `sue_motion`.
- Teeth, tongue and lip highlights can share one speech motion. Clip irises to eyes now looks at painted coverage, and avatar setup skips draft and reference groups.
- Animate a World Space plane without changing its timing in other takes. Move a group of drawings between animation folders in one undo step. Agents can now target the active canvas after panning, rotating or flipping the view.
- Use a saved smile or wink over live tracking in Inochi Session. Cap texture sizes for lighter puppets. A lost tracker now releases the last facial expression.
- Export a front-facing VRM portrait from 2D Avatar. Separate eye and mouth drawings can follow gaze, blink and speech in VRM 0.x players.
- Use VSeeFace or Warudo to drive a 2D avatar through an optional local VMC connection. Copy the player address to OBS or Warudo. Inochi loops now use a finer clock.
- Keep a keyed performance moving in veadotube mini while you talk. Link a four-frame VTube Studio item to the HTML player, or transfer motion and expressions to an existing Cubism rig.
- Key a performance in 2D Avatar > Motion and play it in Inochi Session or a browser source. Export a looping VTube Studio item as a folder of numbered transparent images. PNGTuber Plus exports include a centre handle for moving the whole character.
- Make a layered character in File > New Avatar Drawing or open a layered picture. Use Animation > 2D Avatar to assign parts, shape a turn, preview speech and save expressions.
- Export for Inochi Session, browser sources, veadotube mini, PNGTuber Plus and PNGTube Remix. Prepare a layered PSD for Cubism, four PNG states or a transparent still.
- Build, inspect and adjust avatar rigs through the local sue_avatar tool with optional image previews.

- In Operation > Select layer, choose Top layer, Cycle below or All at point. Use Reveal Active Layer to find a drawing in a folded folder, or Collapse All Folders to shorten the list.
- Step to assigned drawings and record those steps in an Auto Action. Check locks before assigning, deleting, dragging and importing drawings.
- Keep the timing of shared layers when wrapping, rasterizing and merging a drawing. Check inactive timelines before replacing a layer. Merge Visible protects layers outside their exposure.
- Inspect layers under a point and read selected pixels through local MCP. Both actions leave the current frame, selection and undo history in place.

- Pose an arm or leg made from separate drawings in Animation > Animate Limbs. Move the tip, adjust bend and hand angle, retime a pose and compare the animation without repainting the original layers.
- Animate Project Colors and save sets of colors as Looks. Linked Auto Paint Frames fills sample the color at the current time, even when two frames hold the same drawing. Rasterize and Merge use the selected time. Locked uses, incomplete keys and animation folders have new safeguards.
- Order and key Glow, Drop Shadow, Gaussian Blur and Hue and Saturation in Animation > Timeline Effects. The small-screen editors keep a preview beside or above the controls.
- Use sue_limb, sue_swatches and sue_timeline_effects to check and create the same edits through local MCP. PNG export now compresses stills and frame sequences without changing their pixels.

- Generate editable vector inbetweens on ones, twos or a custom interval. Pair strokes, adjust their direction and motion, and fill the new lines from saved Auto Paint Frames marks.
- Shift and Trace for neighboring drawings, block timing and linked Paste in the Exposure Sheet, mouth drawing assignments from loudness or pasted timing, and reviewed cleanup and registration of paper scans.
- Local MCP tools for drawing vector cels, planning and generating inbetweens and reviewing groups of imported pictures. Headless Shift and Ctrl actions and scrolled controls follow the on-screen input.

- Added All Layers playback to Auto Paint Frames. Check a fill through holds, blanks and reused drawings before painting. Improved tracking when one eye disappears or several groups move separately.
- Move an animation folder in one step using the Layer palette, ordering commands or phone buttons. The preview shows whether a drop goes above, inside or below a folder. Moving one animation track past another preserves their drawings and timing.
- Agents can check proposed paint by pixel or image, move complete animation folders into a 2D camera and work with the active dialog without selecting controls behind it.

- Paint an animation across drawings. Mark closed areas, reserve
  highlights, sweep through shapes and correct a match on a later
  drawing. Undo a paint pass or clear one mark's generated fills.
- Build and reuse animation cels, check color matches and key a
  2D camera from Sue's local MCP tools.

- Set up a 2D camera with a named folder and an output frame. Check the
  guides and the result through the camera. Prepare frames before
  playback and choose an output frame rate for image sequences.
- Copy an animation cycle by dragging with Alt. Choose how new
  keyframes interpolate. Keep the displayed pose when creating the
  next 3D drawing.

- Review conversion warnings under File > Import Report. Keep brush,
  profile and placed layer details in reach without a stream of pop-ups.
  Prevent Merge Down and Merge Selected Layers from flattening an
  animation folder on a blank exposure.

- Draw curves and fills with pressure, organize editable layers and
  inspect artwork through the local MCP. Agents can read color samples,
  bounds, coverage and a text grid or request a preview. Export a
  transparent PNG directly from a still or animation frame.

- Gave drawing pencils, dry sticks, markers and paint brushes distinct tips. Brush Tip can restore the original nib after a material change. Graphite responds to the scale and direction of the worn lead. Flat pen strokes close small gaps at normal spacing.

- Adjust Flow, Brush density and Paper grain with pen input. Keep custom
  brush bindings when importing and editing sub tools. Paint ribbon
  brushes with wet color, jitter and pressure without gaps or double
  darkening. Send pen tilt, barrel rotation and speed through local MCP.

- Share selected images, brush tips, papers and built-in patterns as a
  `.suepack`. Check thumbnails and names before installing. Preserve
  scale, tiling, layer order, tags and favorites. Confirm removals and
  protect library changes made in another window.
- Read pen size, colors, zoom, frame and Undo state on an approved
  Companion controller. Each press shows its result on the controller.

- Apply one editable shadow to neighboring flat colors, adjust it in place and keep hand-painted versions as hidden layers. Sue can reopen those lighting controls from its own CLIP exports.
- Remove Dust and Fill Leftover Areas follow moved masks and partial selections. Shading and layer merges now respect the alpha of an isolated source.

- Routine popups for actions such as registering materials or saving a file now start off. Turn on Show routine notifications in Display settings to bring them back.

- Draw, step and play with the Studio timeline docked below the picture on a phone or beside it in landscape. Expand it to inspect more tracks.
- Keep the selected World layer and camera controls in reach on short screens. The compact camera menu supports both tapping a mode and dragging a handle.

- Go to Frame opens from the timeline readout, Move Frame menus and
  command search. On a phone, Studio keeps the timeline close while
  animating and offers previous and next pose keys beside the drawing.
  World camera and object controls leave room for the fitted picture.

- Retime existing .clip drawings in their original order. Sue checks
  the native cel links before writing and offers a separate copy if the
  editor cannot safely reproduce the timing. Keep scene and shot names,
  output bounds and timeline annotations with a project.
- Open supported RGB Photoshop profiles in sRGB. Handle transparency
  separately from saved selections in PSD and PSB previews. Detect a
  file changed by another artist during a save or replacement review.
- Inspect cel holds and adjust one exposure in a single undo step
  through the local MCP server.

- Drop a model into a selected World Space camera. The new model lands
  at the pointer with its colors, bones and timeline track. Undo the
  import in one step.
- Pick Adaptive, Full Resolution, Half Resolution or Draft for moving
  3D previews in Playback Settings. Paused artwork and exports keep
  their resolution. Dense cel runs show staggered names.
- Export a numbered PNG sequence from a local agent with
  `sue_file export_frames`. The ZIP can include paper or transparency.

- Animate a drawing figure and its attached artwork on the timeline. Edit
  the selected joint in degrees, switch between held and smooth poses and
  time the camera separately. Changing the frame rate now retimes layer,
  figure and camera curves along with cel exposures.

- Lock an animation cel while scrubbing and paste frames as independent
  drawings. Jump through long exposure sheets and exchange timing with
  Sue CSV and XDTS.

- Start another raster stroke while wet brushes finish earlier marks.
  Rapid pen contacts keep their pressure and can be undone one by one.

- Round and flat watercolor can scale their edge with the tip. The two oils and watercolors vary the pigment while the paper stays in place. Oil leaves fine streaks along the hand's path. The local ink tool returns a seed for repeating brushwork.

- Add Window > Companion for a paired shortcut pad. Choose tools and
  colors, change brush size, undo, adjust the view and control playback.
  Desktop and mobile size and opacity commands now respect brush locks.

- Share painting brushes and groups with their artwork in .suebrush files.
  Review imports, keep duplicates separate and protect desktop .sue saves
  against changes by another editor, including after recovery.

- Shading Assist previews a movable light and adds an editable shadow to
  drawings and animation cels. Edit > Colorize can isolate closed flats.
  Close and fill uses the chosen gap, reference, tolerance and edge settings.

- Try blend modes in the Layer palette without changing the project.
  Restore the fit of a page when changing screen layout. Improve tab
  placement and switching in docked and floating groups.

- Read verified native Clip Studio cel assignments and blank exposures.
  Choose frame rate and hold matching frames when importing pictures.
  Export the selected frame with layered Photoshop or Clip Studio copies.
  Restore missing emphasis on untouched lettering from earlier imports.

- Save camera views in World Space, recall a framing, key a camera move or cut to a new angle. Search world layers by their own or their parent's name. Canvas tiles can now copy fully covered rows directly from an opaque raster.

- Add a drawing figure directly to World Space and attach a prop, drawing or another figure to a layer or joint. Move the parent and key the prop's offset separately. Imported humanoid posing now recognizes straight limb chains with neutral helper bones.

- Duplicate an exposed drawing from Animation, the timeline, or World Space. Mark a drawing as a key, breakdown or in-between, and jump between key drawings on its track.

- Try brushes on temporary paper in Sub Tool Detail. Pencil, Mechanical
  pencil, Charcoal, Crayon, Pastel and Chalk have separate deposits, and
  changing paper density in a returned .sut keeps the same paper's Sue
  variation settings.

- Give Add Selected Layer to World Space and Back to World Space their
  menu icons, clarify automatic layer keys and keep the Navigator preview
  clear of the dials in short palettes.

- Let a local agent use Sue in a private headless session. Find tools and
  START templates, paint with pressure, animate drawings in World Space,
  preview frames and save editable copies. See [Local MCP](docs/local-mcp.md).

- Key Camera moves to the front when you choose a camera tool. This
  keeps shot animation separate from the selected plane on phones.
- World Space skips hidden paint behind opaque planes and spends less
  time filtering transparent and solid areas in drawings.

- Pick a plane by name on the canvas, even when it is out of view.
  Switch between Follow camera, Original angle and Match view once
  from the canvas controls. Small screens keep the current transform,
  drawing and key controls together when space permits.

- Convert a drawing plane into an animation folder and create and flip
  through native cels in the shot. Position and animate the whole stack
  independently. Drop one image onto the selected camera to place a
  new layer under the pointer. Reduce preview detail on slow playback.

- Start a World Space shot, select and place its drawings and models
  directly in the viewport, and animate them on layer tracks. Frame a
  plane and paint through the live camera or switch to flat editing.

- Phone and tablet camera controls for shapes and imported models
  keep the current paint tool. Interrupted drags restore the view.
- Models added to Materials retain resolved textures and mesh data.
  Missing files are identified before registering the material.
- Browser pens and Windows Ink can take over from a resting hand.
  An inverted pen can erase without leaving the next finger on Eraser.
- Separate frame exports avoid a second full copy on disks with
  hard links and retire temporary frames individually on other disks.

- Image Sequence and Export Animation Cels can save an archive.
  Mobile and web deliver one ZIP to the chosen destination. Separate
  sequences protect existing frames and validate filename prefixes.
- Browser drops remember the original drawing and position during a
  download. Pen input reads intermediate pressure and tilt samples.
  Sue accepts the first stroke when the browser focused the canvas
  during startup and requests a warning before leaving unsaved work.
  Invalid animation settings keep the form open for corrections.

- Pencil, Mechanical pencil, Charcoal, Crayon, Pastel and Chalk
  adapt their grain to the selected diameter. A fresh stroke varies
  the deposit. Sub Tool Detail offers separate controls for both
  behaviors. Tool Property previews reflect broad grain even when
  the sample tip reaches the height of its row.

- Arrange painted planes, 3D figures, imported models, buildings and
  shapes behind one camera. See the scene as a faint guide while drawing.
  Orbit, look, fly and key the camera, then composite the result in Paint.

- Short figure shapes keep the chosen arm lengths when widened. Deep
  wrist bends have a rounder outer edge. Turning a single joint no longer
  clamps unrelated angles. Pose targets follow the animated camera.

- Image Sequence can include overflow or crop to the output frame.
  The Paper option leaves a visible paper layer out of transparent PNGs.
  Each frame of a hold gets its own file without recomputing identical
  images. Curve has a Gentle bend setting. The Pencil shows more paper
  through the center of broad strokes.

- Animate a 3D layer's own camera from its layer track. Record orbit,
  pan, distance and lens changes, then scrub or export the movement.

- Search the 3D Tool Property sections and star the ones you use.
  Preview pose drops before applying them, turn a joint in tenths of a
  degree, or drag labeled camera controls directly on the canvas.
  Large-head figures, bent arms, wrists and hand shapes have new contour
  adjustments.

- Pencil has a textured tip and matching outline. Puppet Warp follows
  the shape of selected ink with a triangle mesh.
- Edit shortcuts by command or key, apply them together and reset one
  binding at a time. Use fixed interface percentages starting at 75%.
- Change layer color and enter opacity in the palette. Pick anti-aliasing
  from edge samples. Paste additional bitmap formats on Windows.

- A changed canvas asks before closing. A single view leaves more room
  for drawing. Start an animation directly from Sue START.
- New Animation Cel advances past assigned drawings. Delete an assignment
  to extend the previous drawing. Change thumbnail size from a track header.
- Hold a number key to check surrounding cels. Name a new Auto Action
  and press Record to begin capturing steps.
- Export transparent folder cels with numbered names and an output or
  overflow frame. Movie export reuses identical held frames.

- Reorder bar buttons on a small Studio screen with the arrows. Use
  Focus hand on built-in figures and restore the previous drawing view.
  Keep pressure on lift can smooth the end of a watercolor stroke.
- Change pen speed response, set independent taper limits and add
  Vivid watercolor edges. Preview stabilized ink up to the pen.
- Curl a finger by dragging its tip. Reach with the shoulder, adjust
  metal and gloss per material and keep more joint weights on import.
- Open mixed bold, italic and colored lettering in a comic. Retyping
  keeps text styles at word boundaries and moves the caret with the ink.
- Drop images from Windows browsers into a drawing. Sue asks before
  it fetches an image from a link.
- Play long timelines in smaller audio blocks. Export animation and
  sound in the background and cancel an export before it finishes.
- Keep Undo and Redo accessible in narrow Studio layouts and recover
  the dock layout when a touch gesture gets interrupted.
- Preview filters on matching layers across story pages and undo the
  entire batch together.
- Paste a copied desktop image as a new layer with placement controls.
- Drag a linked picture onto the web canvas as a new layer. Direct file
  links use the usual importer. When a site blocks the download, paste
  a copied image or choose a saved file at the same spot.
- Drop an SVG drawing, 3D model, APNG, AVI or Auto Action set into
  an open Paint project to use its matching importer.
- Preview supported Auto Action filters, adjust their settings, apply
  them in one undo step or save a separate action. Create sets offline
  with the [Paper Studies guide](docs/paint-action-scripts.md).
- Preview mouth timing from audio levels and add open and closed
  guides on an animation folder without altering cels.
- Shape animation curves, repeat a selection, share motion presets and
  animate pins on a raster layer.
- Build a storyboard from drawings or labels, preview the animatic
  with sound and export stereo audio with Motion JPEG AVI.

- Keep supported Photoshop masks, locks and print resolution, inspect
  conversion warnings and review replacements before exporting a copy.
- Adjust Pigment pooling under Watercolor edge and switch pages with
  one click in the docked Page Manager.

- Open linked Clip Studio comic pages together, check their order in
  Page Manager and copy a per-page import report.
- Reuse lettering styles, preview a Webtoon on different screens and
  check pages for print problems before exporting.
- Review audio waveforms and adjust fades on the animation timeline.

- Star projects in Sue START, give them local labels and filter by label
  or favorite. Show more projects without opening a different window.
- Load a wet brush with both drawing colors, set the angle and softness
  of their boundary, or try Pigment mixing for an artist's color wheel.
- Build a repeating Pattern layer with one of five editable motifs. Use
  a selection to mask the pattern and keep adjusting the tile.
- View history splits and recent branch previews. Check the renderer,
  canvas update time, tile cache and pixel memory under Information.
- Import FBX 7.x models with diffuse colors and embedded pictures.

- Pose a drawing figure with direct wrist and ankle grips, elbow and
  knee swivel, joint pins and a separate camera mode. The Pose library
  previews full and partial gestures, mirror options and strength. Step
  through a BVH motion clip to take a pose. Import supported VRM avatars.
- Examine models in All Sides View, move objects on the canvas, share
  camera and lighting across layers, render a snapshot with depth, match
  the perspective ruler and preview 3D lines and tones. Paint and erase
  on mapped materials while keeping the original texture. Export the
  unlit colors, brushwork and UV guides together as a ZIP.
- Standalone drawing heads have eyelids that follow the gaze and a
  shaded mouth with an upper dental arch and a tongue.
- Sue START opens on the first run. Choose Draw to enter Sue Paint or
  return to your canvas. Try a layered painting, start with a preset,
  find recent work by filename or folder, or browse Recovery Points.
  Settings can still take you straight to the workspace.

- Studio on a tablet shares the desktop menus, docks and workspaces.
  Find any palette on a phone, expand it or move it to a dock.
- On touch screens, tap a labeled button below the picture for selection,
  placement and transform actions. Use the keyboard bar for modifiers.
  Interrupted gestures restore unfinished edits.
- Transform editable vector strokes and copies. Choose whether line
  widths scale with the strokes.
- Drop a picture where it belongs or choose File > Place Image. Use
  Transform, Fit, Mesh or Pins right on the new layer. A compact settings
  bar keeps the controls in reach on a small canvas.
- Photo import reads orientation, print resolution and supported RGB
  profiles. Save warns before flattening a masked layer or replacing
  a JPEG. A mesh or pin can carry pixels past the original layer edges.

- Window offers Undo Palette Layout and Redo Palette Layout for moves,
  resizes and visibility changes, independent of drawing history.
- In Brush Tip, control thickness by tilt, pressure or stroke speed.
  Keep tip colors paints with the picture's colors on a stamp or ribbon.
- Enter RGB or hex in the color picker. A click on the wheel's chip
  opens Color Settings, including on a short palette.

- Reuse a raster layer across canvases with Linked Artwork. Change
  several fills at once with Project Colors.
- Find layers, canvases, local materials, color swatches and stamp brushes
  with Ctrl+F. Import and export palette layouts with a preview.

- Story Editor shows the page, the selected text's position, matching
  phrases and lettering warnings. Exchange language drafts in CSV or TSV.
- Preview a printer's CMYK profile, and choose whether to use it for
  Print and Export PDF. Print Settings shows paper placement, resolution
  and clipping. PDF and EPUB exports can run while you paint.

- Drag one palette onto a floating palette to share a window. Shift-drag
  moves a whole group, including tabs that are temporarily hidden.
  Collapsed palettes can live on either edge of the workspace.
- Press Ctrl+F in Paint to find sub tools and their settings. Search for
  pressure to jump directly to the controls that use it.
- Use Window, Workspace to switch between Illustration, Comics, Animation,
  Lettering and Concept Art. Back to Previous Workspace returns to the
  layout you left, including any custom arrangement.
- Lock palette dragging from a palette menu. Crowded groups have a list
  of tabs, and folded strips have arrows for palettes beyond their edges.
- On vector lines with recorded input, the Object tool can adjust
  stabilization, speed response, pen pressure curves and Flick. Dragging
  a slider makes one change in History.
- Recovery Points in the Sue menu saves a named copy of the whole project
  without changing Save or undo. Sue keeps the newest ten per project.
  Save a Copy writes a separate project under a new name.

- Drag a palette to preview its final position and size. Hold Ctrl to float
  it or press Esc to cancel a move or resize.
- In History, choose **View branches** to see the paths made by undoing and
  taking a different step, and return to any of their endpoints.
- Pen Pressure Settings shows the input source, raw and adjusted pressure,
  tilt, rotation and recent sample rate while you draw on the test pad.
- Review parts of a .clip export that may change in Clip Studio Paint.
  Write a separate copy, continue with the export, or cancel.

- Quick Access at the pointer: hold `Q` over the canvas and the first
  eight buttons of the Quick Access set showing open in a ring around
  the pointer; flick toward one and let go to run it, let go in the
  middle or press Esc to close, `1` to `8` pick by number.
- Palettes with nothing for the tool give their room away: Brush Size
  with the Operation tool (or any tool without a brush size) keeps only
  its header and Tool Property above it takes the height until a pen
  comes back.
- Value bars: every slider with its number is one bar with the number
  inside. Drag it sideways from where it is (it never jumps to the
  press), Shift for fine steps, Ctrl to snap to round values; a short
  click types. Number fields take small sums (`1920/2`, `*2`, `+10`).
  Ctrl+click or the right-click menu resets a value that has a default,
  Ctrl and the wheel step the value under the pointer, and numbers drop
  their decimals or unit instead of being cut off.
- Values go back where an artist wants them: Tool Property and Sub
  Tool Detail rows to the sub tool's initial settings (the ones Reset
  to Initial Settings brings), a layer's opacity to 100 %, a filter's
  or correction's sliders to what its dialog opened with, the
  rotation dial to 0 degrees and the zoom knob to 100 % (Ctrl+click,
  a double click on the dial's ring, or Reset to Default in the
  right-click menu).

- Sue Paint shows a value where you change it: Ctrl, Alt and drag keeps
  the brush outline and its size where the drag began (Shift sizes
  finer); `[`, `]` and the wheel show the size at the pointer for a
  moment; Reduce Opacity and Increase Opacity (command palette, no key
  yet) step the opacity by 5 percent and show it the same way. Picking
  a color shows a ring with the new color above the old one, and Esc
  keeps the old one. Handles light up under the pointer, set a cursor
  that says what a drag does, and are easier to reach with a finger.

- Zoom and rotation are dials: in the Navigator, a zoom knob (drag up
  or right; click its middle to fit, or to see 100%) and a rotation
  dial (drag around it; click its middle to stand the canvas upright),
  with zoom out and in, the turns and the flips around them; in the
  strip under the canvas, small ones beside the numbers. Shift drags
  finely, Ctrl snaps, the wheel steps. Whole-turn angles in Tool
  Property (Scale/Rotate's angle too), the Sub View, Motion Blur and
  the animation camera get a small angle dial beside their number, and
  the Rotate tool shows a compass with the angle while it turns the
  canvas, settling on upright when near it.
- The Navigator's dials grow with a wide palette, the transform bar's
  angle has a dial too, and turning the canvas by a key or a button
  shows the compass for a moment.
- The canvas is composited on the graphics card where a short
  measurement at start finds it clearly faster, laptops' integrated
  ones included (Settings, Display, Graphics card says which and why):
  strokes, layer changes and big pictures with many layers stay
  smooth, with tones, gradients, borders, materials and every
  correction layer. When the graphics driver resets, Sue draws again
  on its own.
- While a drawing figure, a model or the 3D camera is dragged on a
  canvas the graphics card shows, the 3D layer is drawn there at full
  size and with the fine drawing's shading, so it keeps up with the pen
  on big pictures and letting go hardly changes it.
- Dragging a filter's slider shows the preview as it moves: Gaussian
  Blur, Smooth, Sharpen, Unsharp Mask and the tonal corrections are
  drawn on the graphics card when it shows the canvas, and every
  filter is otherwise made beside the interface, the visible part
  first, so the interface no longer waits for it. OK keeps exactly
  what it kept before.
- Motion, Radial and Zoom Blur, Lens Blur, Mosaic, Add Noise and the
  distortions (Wave, Ripple, Twirl, Zigzag, Pinch, Fisheye, Polar
  Coordinates, Curved Surface) preview on the graphics card too, and
  so does every filter it draws while something is selected, the
  tonal corrections included.
- Long Motion and Radial Blurs on large pictures preview on the
  graphics card too, drawn a little at a time so the screen keeps
  moving: Motion Blur 200 on a 4000 x 3000 picture in about 3.5 s on
  an integrated graphics card instead of 8 to 14 s, and in a tenth of a
  second on a fast one.
- Filter previews on the graphics card take far less of its memory: a
  blur on a 4000 x 3000 picture at most about 230 MB instead of more
  than 500 MB, and much less when zoomed in, where only the part on
  screen is drawn, so it shows sooner too.
- About Sue, in the Sue menu, in Help and in the command palette, shows
  Sue's version, copyright, license and source, and the full license
  text offline.
- Work Sue kept that was never saved can be thrown away from Sue START:
  its card has an x and a Discard in its right-click menu, and the
  notice that says so offers Undo.
- A posable human body model by kurohe, `human.glb` (CC0), ships with
  Sue's sources; File, Import, 3D Data brings it in as a drawing
  figure.
- Previous Tool and Next Tool (Alt+, and Alt+.) step through the Tool
  palette, and so does the mouse wheel over it.
- The Tool palette can be a tab beside Sub Tool or stacked with it, and
  sits in the top row beside the command bar; its buttons reflow to any
  shape. A command bar too long for its row keeps the rest behind a
  "more" button.
- Sue START has a side bar of buttons on its left: New and Open at the
  top, Command Palette, Settings and About Sue at the bottom, each with
  its keys beside it. In a narrow window or on a phone it shows only
  their icons. The line of keys under the cards is gone.

### Changed

- Sue starts a fifth of a second sooner. It used to draw the picture of
  every Decoration brush first; now each is drawn when you first use it.
- Drawing no longer waits on very large canvases, such as a double page
  at 600 dpi or 15,000 by 16,500 pixels, on weak computers too. Sue used
  to work on the whole picture for each move of the pen and to send it
  whole to the graphics card. Now it works on what your screen shows, and
  only on what the pen touched. A canvas that large takes about half the
  memory it did. That goes for lines inside a selection, on a mask, with
  transparent pixels locked and with symmetry as well.
- Selecting, transforming, filling, clearing, merging, masks, filters,
  turning and flipping the canvas, Convert Layer, Lines and Tones, Remove
  Dust, 3D layers and exports to PSD and .clip no longer stop Sue on a
  very large canvas. They look only at the part they need, on every core of your
  computer, and what still takes a while is worked out beside the
  canvas: you can look round and zoom meanwhile, the pointer shows that
  something is under way, and Esc gives it up. Go on before it is done
  and a small window says what Sue is working on, with Cancel, so
  nothing gets out of order and Sue never stands still. An Auto Action
  goes on by itself the same way, step after step, until Esc.
- Convert Layer from raster to vector takes seconds on a large painted
  layer, where it could take most of an hour, and Motion, Radial and
  Zoom Blur are about three times as fast.
  A layer full of tiny dots, such as noise or a dither pattern, is left
  as it is with a message, where it used to take gigabytes of memory.
- Undo no longer fills the memory of your computer. On a huge canvas
  every filter or fill keeps the layer as it was; once all steps
  together take a third of the memory, Sue lets go of the oldest ones.
  The last two always stay.
- Wide brushes are quicker, above all watercolor, oil paint, gouache,
  pencils and everything with paper grain, and lifting a stroke of
  thousands of pixels is no longer felt. Brushes that mix colors need
  about half the memory while you paint. What they paint is the same.
  On a computer with two cores they work with both, so soft and rough
  brushes stay about twice as close to the pen.
- Vector layers no longer slow down as they fill up. Drawing, the
  vector eraser, Object, Correct line and Vector magnet work on the
  lines near the pen only, so a layer can hold tens of thousands of
  them, and an undo step keeps only the lines it changed.
- Zoomed in, the lines of vector layers show as sharp as the screen
  instead of as blocks of pixels, a moment after the view rests. View,
  Sharp Vector Lines turns it off. The picture and its exports are the
  same as before.
- Ribbon brushes (Rope, Braid, Vine, Film strip and the like) follow the
  pen without falling behind, also when they are wide. They are drawn
  many times faster than before, and what they paint is the same.

- Node Compositor: a click on the file name in a Picture File node
  exchanges the picture. On a phone or tablet a graph opens whole when
  it can be read that way.
- Fonts made of symbols only, such as Wingdings, show their characters
  instead of boxes.

- The buttons above a 3D figure also open the pose library, mirror the
  pose, reset it and put the figure on the ground.
- Batch Convert Pictures plays any Auto Action that changes a picture on
  every file, also one that turns the canvas, fills, selects or makes and
  merges layers. Before, only actions made of filters were offered.
- A hand pose dropped on one hand of a drawing figure poses that hand
  only. Dropped elsewhere on the body it still poses both.

- The Timeline palette opens by itself when you make an animation, a
  timeline or an animation folder, or import a movie.

- Distinguish finger drawing and panning, clarify the selected START
  page and give Simple Mode on touch screens larger layer controls and a
  heading you can tap to expand.

- Give phones and tablets a bottom bar on Sue START, with larger canvas
  presets and separate Projects and More pages. Enlarge Simple Mode's
  painting controls and keep them out of the artwork.

- Keep Pencil grain aligned as the tip changes size. Wet wash picks
  up pigment, follows the paper and leaves a soft pooled edge. Local
  agents can adjust these settings for individual strokes.
- Keep image tips from identically named imports separate. Preserve
  unreadable material references during SUT setting edits.

- Prepared animation previews share held drawings and compress changing frames. Pause and resume an unchanged shot without waiting for it to render again.
- Sue checks for a changed palette layout before formatting it for saving.

- The layer toolbar groups controls under New, Lock and Mask. A menu keeps
  all controls reachable on narrow palettes. The eye buttons are larger.
- Pen processing reuses space between packets and drains long tapers
  without moving the remaining samples on every step.

- Paper breaks through the rim of new Textured pen strokes. Existing saved
  strokes keep the paper settings recorded with them.
- Standard brush settings and the four built-in papers are shared between
  strokes. The first use prepares each paper. Later strokes reuse it.

- Stock palettes fit a smaller screen while keeping your manual sizing.
  The color wheel uses the available height. Brush sizes can scroll.
- Imported .sut brushes can use embedded PNG tips, multiple tips, a second
  tip, texture and dynamics. Sue flags missing images and preview fallbacks.

- Deleting layer folders no longer asks first: Undo brings the folders
  back with every layer in them.
- A layer has one opacity control, a value bar to drag or type into,
  in the Layer palette and for the light table in the Cels palette.
- Units stand after the number in the bar, not in the name: Radial
  Blur's Center X and Y, Tone's Density and Dot Spacing, the lines'
  Width, Mouse wheel step. Angles and hues show the degree sign in
  every bar (Radial Blur's Angle had no unit).
- A value bar's filled part stands clearly apart from the empty part in
  Dark Gray and Gray, its number readable on both, and its edge shows at
  0 too.
- Sue START's Remove from the List says which file went, with Undo,
  which puts it back where it stood.
- New's Resolution is one field with a list of the common resolutions,
  instead of a field and a second list beside it.
- Color Settings and the other color set dialogs have OK and Cancel in
  the same order as every other dialog, and a close button.
- A label cut short for want of room (a button, a checkbox, a strip
  of choices) shows in full in its tooltip, and a checkbox's label
  wraps onto a second line where its row can grow.
- The keyboard focus ring is twice as thick, 2 points, so it is easy
  to see on every control.
- Under Direct3D 12 the canvas's graphics card program is ready in
  under a second instead of about three: what few pictures use
  (cameras, corrections that mix channels, gradient layers, layer
  effects) is in a second program, made beside the interface.
- A picture may keep far more on the graphics card before Sue folds
  its lowest layers on the processor: the room is sized from the
  card's own memory (half of it, up to 6 GiB) or, on a laptop's
  integrated GPU, from the memory it shares (a quarter, up to 4 GiB).
- A graphics card that was busy when Sue started (a game, a render) is
  measured again with longer and longer waits, up to six times, so it
  still gets the canvas when the load lasts some minutes.

- Motion, Radial and Zoom Blur, Lens Blur, the distortions, the blurs,
  Crystallize and the other filters that work pixel by pixel use every
  core: Motion Blur over a 4000 by 3000 layer takes about 2 seconds
  instead of 15, Lens Blur well under a second instead of 9. What they
  give is exactly the same.
- Smart Smoothing is about four times as fast, and Gaussian Blur,
  Sharpen and Unsharp Mask a third faster. What they give is exactly
  the same.
- A filter's dialog shows its preview from the start while the
  graphics card gets ready to draw it, instead of nothing for up to
  two seconds.
- Pictures with layers seen through an animation camera stay on the
  graphics card while the camera moves, at a few milliseconds a frame
  instead of more than a second.
- Big pictures open on the graphics card up to 2.5 times as fast,
  and on Direct3D 12 the seconds its shader compiler takes are spent
  while Sue starts.
- **License:** Sue is now under the GNU Affero General Public License,
  version 3 or later (`LICENSE`), in place of the Sayn License. One
  additional term (`NOTICE`) keeps the attribution "Sayn was here" in
  the legal notices every version shows on screen. Releases up to 0.0.83
  stay under the Sayn License.
- Sue START is rebuilt: a centered column with the wordmark and the
  count of projects, then whole cards in a grid that fills it. Each card
  shows its picture, its name and, under it, the picture's size and when
  it was last opened. The x shows while the pointer is on a card. A line
  at the bottom names the keys for New, Open and the command palette.
  The arrow keys move through the grid, Delete removes a card and the
  Menu key or Shift+F10 opens its menu.
- The menu bar, the command palette and Settings follow the new look:
  flat menu titles, a palette that shows each command's group and key,
  and a Settings window of 880 by 620 with the reset of a page at its
  top right; Reset All Settings is on the Advanced page now. Lines under
  a setting that only said its name again are gone.
- Ctrl+Alt+0 no longer sets the interface scale back to Auto, so it stays
  Sue Paint's 100 percent view; choose Auto in Settings.
- Sue Paint's palettes line their settings up on one grid: labels in
  one column, controls and values in the next, nothing clipped.
- Canvas tabs and the view bar under the canvas are 28 points high.

- Sue Paint's New dialog: the kinds of work are named tabs, the fields
  run File name, Preset, Width, Height, Resolution, Basic expression
  color, Paper color, and an animated illustration, the template and
  Record timelapse fold under More.
- Sue Paint's dialogs line their labels up in one column, drop the
  colons after them and are back to their former widths.
- Layer palette rows are 40 high with a square thumbnail, the name over
  "100 % Normal"; a paper layer says "Paper" once.
- The Timeline, History, Auto Action, Animation Cels and Material
  palettes use the compact rows; the Timeline's names are in the body
  size and its scroll bars are square.
- With no canvas open, the canvas area says the keys: "Ctrl+N new,
  Ctrl+O open, or drop a picture here".
- The New dialog opens with the last canvas you made (its kind, size,
  resolution and the rest), so `Ctrl+N` then `Enter` makes it again.
- Every button that runs a command shows its key in its tip: the
  Timeline's, the Sub Tool palette's, the Light Table's and New and Open
  on the empty canvas now too, as Shortcut Settings has them.
- When something goes wrong, the notice says what happened and what to
  do in plain words: no permission, a full or read-only disk, a file
  another program has open, a file that is gone or damaged. A save that
  failed says your canvas is unchanged and still open, and has a
  **Save As...** button.
- Undo and Redo say what they take back: the Edit menu and the buttons'
  tips read "Undo G-pen" or "Redo Fill", and plain Undo, grayed, when
  there is nothing to undo.
- Quitting with several pictures not saved asks once, listing them, with
  Save All, Do Not Save and Cancel, instead of once per picture.
- Notices no longer fold: the newest three show (one on a phone), and a
  newer one sends the oldest away. The "2 more" and "Show fewer" buttons
  are gone.
- Settings' **Open At Launch** is a choice between Sue START and the
  workspace (`launchpad.open_at_launch`) instead of a studio's id.
- Sue START has one name everywhere: the Sue menu, File, the command
  palette and the touch menu all say **Sue START** (no more "Back to",
  "Go to" or "Return to Home").
- `Ctrl+Enter` opens the command palette everywhere, also in the
  workspace, where Tab hides the palettes and `/` is the Zoom tool.
- A new look: the interface is set in Inter with real weights, on one
  type scale and spacing grid, with small radii and no pills, crisp
  one-pixel lines at every scale, and stronger contrast in Gray and
  Dark Gray. Checkboxes replace switches, tabs are flat and notices
  appear at the bottom right. The interface scale is Auto by default,
  following the monitor; Ctrl+Alt+= and Ctrl+Alt+- change it and
  Ctrl+Alt+0 returns to Auto. The font and text size settings are gone.
- Sue is one application now, with different layouts to come, instead of
  separate studios. The Hub is gone: Sue opens on **Sue START** ("START"
  in silver), which shows your recent projects and nothing else, newest
  first, as cards with their pictures. A project whose file is gone stays
  greyed and cannot be opened. Removing one from the list happens at once,
  with no "really remove?" question, and never touches the file. Work Sue
  kept that was never saved shows there too, to bring it back.
- With nothing recent, Sue opens straight into the workspace, whose empty
  page offers New and Open. On Sue START, `Ctrl+N` and `Ctrl+O` still make
  and open files.
- On Sue START the Sue menu holds only Command Palette, Check for Updates,
  Settings and Quit Sue. In the workspace it starts with Sue START;
  Studios, Tools, New and the Interface submenu are gone from it (the
  interface is chosen in Settings, Display).
- The window's title ends in "Sue" instead of "Sue Paint". Menus, Settings
  and the guides say Sue START where they said the Hub.
- Sue ships two themes, **Gray** (the default, also for Sue's own colors)
  and **Dark Gray** (the old Graphite). Void and Paper are gone; a setting
  that named them falls back to Sue's theme.
- In Settings, the line that tells what a setting does runs under its
  name and its control across the whole row, so it wraps less.

### Fixed

- A wide pen with a symmetry ruler of several lines could stop Sue for
  good, on a computer with four cores already with four mirrored lines.
  The lines now all get done, whatever the computer.
- Whatever you do while a transform box or a Puppet Warp is open, the
  drawing stays whole. Undo takes back the transform and nothing else.
  Any command that changes the picture (Cut, Fill, Delete Layer, a
  filter), saving, or showing another canvas keeps the transform first,
  as Enter does. Before, Undo could leave pixels behind.
- The pictures in the Material palette show what they are: frame
  templates looked like noise and 3D backgrounds were black. Poses,
  balloons and objects fill their picture, all of them are sharp on a
  dense screen, and the palette opens at once while they are drawn.
- Every dialog has a close button, is as wide as what stands in it, and
  has OK before Cancel. The Help menu names each page once. The mesh of
  Puppet Warp has no spikes.
- The notice after opening a file over unsaved work says where that work
  is now: on Sue START, among the recent projects.
- `Esc` answers a question such as "Do you want to save it?" while the
  Render Queue is open. It used to close the Render Queue behind it.
- Names fit where they are shown. The groups of a tool (Decoration has
  six) go on in a second row instead of shrinking to one letter, brush
  samples make room for long names, and setting names are written a
  little smaller before they are cut.
- New stays where it is when you pick another kind of project. It
  jumped to the top of the window.
- Long dialogs such as Gradient Map take the room there is, in the
  browser, on tablets and inside Sue's window. They were cut off after
  400 points and had to be scrolled. Manage Fonts lost the empty strip
  under its buttons.
- The Cut List goes by the arrow keys once you clicked a cut: up, down,
  `Home` and `End`, with `Shift` for several, and `Enter` opens the cut.
- Undo and Redo run through Add Page and New Cut. Undone, the page you
  came from is on the canvas again, and Redo works. Before, there was no
  canvas left and nothing to redo.
- A correction layer clipped to the layer below changes only that layer.
  It used to change everything under it.
- Brushes from Clip Studio Paint (.sut) keep the flip they have. Sue
  turned every flip into a random one, and wrote them all as the same
  one.

- Two pages combined now count as two pages everywhere: page numbers,
  the Page Manager, Print, Preflight and the names of exported files.
  Separate Pages puts the halves in the right order in books bound on
  the right.
- Changing the canvas size keeps vector lines, words and effect lines in
  place when they are edited again after the layer was moved.
- Rulers and guides go with the picture when the canvas is cut, widened,
  turned, flipped or scaled. They stayed where they were.
- Change Image Resolution scales what a layer is drawn from: vector
  lines, words, frame borders, effect lines and border effects. Editing
  them afterwards drew them at their old size. Vector lines also keep
  their brush's angle and their symmetry when the canvas is turned or
  flipped, and frame borders, balloons and effect lines their shapes.

- Undo in a new or opened canvas stops where it started. One step too
  many used to close it.

- 3D models no longer show single light pixels where two of their faces
  meet.

- Revert works on a picture that was opened beside another canvas.

- Large bold text has clean corners. Sue's own font uses its real
  heavier letters.

- Black lines stay visible under Show Tone Area.

- Lettering from a `.clip` keeps its bold, italic, underline, strike,
  font, size and color for each word, and its alignment, on opening and
  on export.

- Turned and slanted lettering from a `.clip` looks as it did there, and
  fonts are found by the names Clip Studio Paint gives them.

- Border effects are as wide as in Clip Studio Paint. They were a pixel
  too thin.

- Words of a text layer that was moved show where they are while you type
  in them.

- Back to canvas on Sue START names the saved file, as Projects does,
  with the canvas beside it when its name differs.

- Respect locked brush settings in touch Studio, return from Eraser
  to the selected preset and apply the final keystroke to Projects
  search before opening a match.

- Avoid an extra save warning after undoing ordinary brush strokes
  back to a clean drawing. Redo protects the restored stroke.

- Report successful brush installations to local agents even when the
  open picture stays unchanged. Include the selected brush and the
  numbers of installed, skipped and temporary brushes.

- Keep the weight of quick, firm pen strokes when the browser sends
  the first few pressure readings together. Existing recordings keep
  their original response.
- Give canvas preset names room to fit on a narrow Start screen.

- Open Sue at the chosen scale on the first frame. Keep detached
  dialogs in reach when the display size or interface scale changes.
  Keep the scale picker in view and give each brush size the same
  tap area at fractional scales.

- Keep both layer move buttons in view when opening Actions on a
  phone held sideways.

- Auto Paint Frames could paint through a broken reflection when a nearby
  highlight took over its Keep Clear mark. Sue now checks the surrounding
  ink, flags a likely opening and holds back the affected fill.

- Move thin strokes by dragging their middle in Scale/Rotate. A manually
  positioned pivot stays draggable. Scrolling Tool Property over a closed
  dropdown now leaves its value alone unless you focus it or hold Ctrl.
  Loaded oil brushes carry color picked up at the start of a stroke.

- Default to OpenGL on 32-bit Windows to avoid graphics startup crashes.

- Keep Sue START near the top of File on smaller screens and include
  Find in Sue Paint in the shipped shortcut settings.
- Use installer order when update dates are missing. Correct Windows
  packaging in a separate build folder and keep Android test signing
  isolated from the distribution key.
- Open native projects from Paint, remember the saved canvas and avoid
  an empty starter tab when reopening older picture projects.
- Keep supported Clip Studio emphasis on editable type. Layer Property
  identifies text. Placing a layered image adds one composite layer.

- Sub Tool and Tool Property show color stamps in their own colors and
  refresh when you replace a tip or change thickness. Layer Property
  identifies vector layers. Dropping a tab into a floating group respects
  its position in the header.

- The main and sub colors each remember their hue through black. On a
  color tip, empty margins no longer tint the edges. A stored vector
  stroke keeps its original colors after the tip in the library changes.

- Fast sweeps over layer eyes include rows crossed between input reports
  and on release. Stray pen coordinates and extreme timestamps no longer
  spoil an otherwise valid stroke.

- Lifting a pen after a deliberate stop ends the line without an extra
  flick. Quick releases keep the moving tip.
- A failed book export reports the problem page and keeps the previous
  file. Concurrent saves use independent temporary files.

- Saving a project tracks the state of each canvas when the save began.
  Later edits remain unsaved, even on other tabs. Failed and canceled
  saves leave the previous destination and Revert in place.
- Sue ignores duplicate palette placements and unusable window sizes
  when reading hand-edited workspace files.

- Cutting a vector line with Flick leaves a clean gap and keeps the
  original pressure and timing even where the line crosses itself.
- Long tapered strokes count the paint waiting for the pen to lift when
  deciding whether to finish in the background.

- Wet paint now shows on contact and follows the end of the stroke. Long
  diagonal marks prepare only the tiles near the brush.
- A pen that reports pressure after touching down keeps its pressure
  response for the rest of the stroke.

- A value bar's edge line no longer runs through its number ("150|.0
  px" in the Airbrush), and a number typed into a bar no longer covers
  its unit.
- Sue runs in the browser again: it stopped at once with "Sue cannot
  go on here" (time not implemented), and opening a filter's dialog
  stopped it too. Settings, Display now says why the canvas is
  composited on the processor there.
- Sharpen and Unsharp Mask previews drawn on the graphics card no
  longer show stray pixels beside clear parts of the layer.
- A graphics card busy when Sue started (a game, a render) no longer
  leaves the canvas on the processor for the whole session: Sue
  measures it again a few times and moves pictures over once it is
  free.
- Phones, tablets and the browser draw again by themselves when the
  graphics driver resets, as computers do.
- Posing a drawing figure or turning its camera on a big picture keeps
  up with the pen: while it is dragged the 3D layer is drawn smaller and
  brought up smoothly (at 4000 by 3000 about four times faster), and
  drawn finely, exactly as before, when it is let go. Esc takes such a
  drag back, and a drag ended any other way (a key, quitting) is kept
  drawn finely, never as its quick preview.
- The Object tool's Select layer works like a selection tool: Shift adds
  the layers hit to those picked and Alt takes them away, and it no
  longer picks a layer that does not show there (in a hidden folder, at
  no opacity, hidden by its mask, or clipped to nothing).
- Transforming a selection or a layer (Scale/Rotate, Free Transform,
  Mesh Transformation, the Move tool) no longer lags on big pictures:
  while a handle is dragged the piece is drawn straight through the box,
  and it is laid into the layer once when the handle is let go. On a
  4000 by 3000 picture a drag frame went from about 390 ms to about
  3 ms. Reported by kurohe in #13.
- A transform whose corner is dragged past another (Free Transform,
  Distort, Ctrl on a corner) no longer draws a mirrored copy of the
  piece beside it, and a transformed piece's edge fades over a pixel
  instead of being cut off.
- In Sue Paint `Ctrl+C`, `Ctrl+X` and `Ctrl+V` work from the keyboard
  again on the desktop (they reached only text fields), and what Copy
  and Cut take also goes on the system clipboard as a picture, to paste
  in other programs.

### Removed

- The wedge slider (the Layer palette's opacity is a value bar now)
  and the old files browser page nothing showed any more.
- The setting Ask before deleting layer folders, with its question.
- The Alt, Space and Ctrl+Shift click settings of Sue Paint: Modifier
  Key Settings (and its file) is the one place those keys are set.
- Gradient layers no longer write the start and end colors and the
  round switch that only an older Sue read, and gradient maps and Level
  Correction always write their full text.
- Sue Paint's Width, Height and Resolution settings for new canvases:
  the New dialog remembers the last canvas instead.
- Settings that tuned what Sue now decides itself: Confirm on exit (Sue
  asks only about unsaved work), Recent Files on Sue START (it lists 12),
  Phone Shaped, Performance Preference and the frame-rate limit (Sue
  picks for your machine), the five text sizes (Interface scale stays),
  the byte map width, the largest file to open (512 MiB), JPEG XL effort
  and bit-exact JPEG recompression (the export dialog still has effort),
  the sound sample rate, buffer size and real-time priority (48 kHz, 512
  frames, real time), and the settle, caret blink and notice times.
- The thin status bar along the bottom of the window (with its entity
  count, undo depth and frame rate) and its setting: every message is a
  notice.
- The command palette's Pin, Unpin and Open (a studio) entries, and the
  `launchpad.pinned` setting: Settings' Open At Launch is the one place
  that says where Sue opens.
- The Hub's Home, Files and Materials pages, its studio cards and pins,
  Start Something New, Your Work, Good to Know, and its search, Transfers
  and Settings buttons. Materials stay in the workspace's Material
  palette.
- Sue Writer and Sue VE are no longer studios: their interfaces, menus,
  keys, settings, self-checks and snapshot scenes are gone. Their engines
  stay as crates with no interface (`sue-writer`: templates, manuscripts,
  compiling to publishing formats; `sue-ve`: timeline, playback, audio,
  effects, export) for Sue to use later.
- Reading files of older Sue versions. Settings of an older format are set
  aside and the defaults used; older color sets, Auto Actions, command
  bars, workspaces in other languages, layer comps and timelines are not
  read; a `.clip` always opens from its layers. The settings migrations,
  the copy for older Sue and the golden test files of 0.0.75 are gone.
- Interface animation: pages, windows, menus, dialogs, sheets, notices,
  tabs, the command palette, hovers and switches no longer slide, fade or
  spring; they appear at once. The text caret jumps instead of gliding.
  Progress bars and spinners still move.
- Settings that only changed looks: Instant transitions, Animation speed,
  Springiness, Bounce, Smooth Caret, Caret Glide Time, and the sizes of
  padding, borders, corners, buttons, the top bar, the status bar, the
  Settings list and shadows. The Status bar switch stays.
- Sue Paint's own Theme setting and its Custom Colors: there are two
  themes, Gray and Dark Gray, for all of Sue, and Sue Paint wears the
  one Sue wears.

## [0.0.83] - 2026-11-18

### Added

- Sue Paint, 3D drawing figures: **Anatomical detail** in Body shape by
  part. It is off unless you tick it, for new figures and for figures
  in files from before: the male and female bodies are then smooth
  mannequins, the nipples smoothed into the chest and a neutral, rounded
  form between the legs, in every pose and from every side. Ticked, the
  body is as before. It is one step to undo, kept in the file and in
  body shape materials.
- **Sue VE**, a new studio for editing video. On a computer it looks like
  DaVinci Resolve's Edit page with Premiere Pro's tools: a media pool
  (thumbnails or a list), source and program monitors side by side, a
  timeline of video and audio tracks with thumbnails and waveforms, an
  inspector and audio meters, and the pages Media, Edit, Effects, Color,
  Audio and Deliver along the bottom. Start one from the Hub's New (HD,
  4K, vertical or square video).
- Sue VE imports MP4 and MOV movies (H.264, and HEVC where Windows has
  it), WAV, FLAC, MP3, AAC and Ogg sound, still pictures and numbered
  runs of pictures, and plays Sue Paint pictures and animations sent to
  it from the Sue menu's Send To. Movies decode through Windows' own
  decoders, exact to the frame when paused and fast while scrubbing.
  Projects link to the files, or keep them inside (Settings).
- Sue VE's editing: insert and overwrite from the source monitor, the
  selection, ripple, roll, slip, slide and razor tools, lift and extract,
  ripple delete, snapping, linked picture and sound, track targeting,
  locking, hiding, muting, solo and sync lock, clip speed and reverse,
  frame holds, J and L cuts, dissolves, dips to black and white and
  sound crossfades, volume and fades, titles, color solids and
  adjustment clips, markers and in and out marks. Scale, position,
  rotation, opacity and volume take keyframes at the playhead. Every
  edit undoes.
- Sue VE plays with the sound as the clock (Space, and J, K and L to
  shuttle at up to 8 times), loops the in to out range, and previews
  cuts, opacity, transforms and dissolves in real time on the graphics
  card. Proxies (half size copies) are made in the background on request.
- Sue VE exports MP4 (H.264 and AAC) at any size and frame rate, by
  quality or at a chosen bit rate, a WAV of the sound, one frame as PNG
  or JPEG, or every frame as numbered PNG files, in the background with
  progress and Cancel.
- Thirteen new icons for video editing, for icon packs too.
- Sue VE's **effects**, as Premiere Pro's Effect Controls and After
  Effects have them: a stack of effects on each clip (Gaussian and
  directional blur, sharpen, brightness and contrast, hue and
  saturation, levels, curves, color balance, glow, drop shadow, stroke,
  vignette, film grain, mosaic, chroma key with spill suppression, luma
  key, track matte, crop, mirror), turned on and off, reordered, and
  every number keyframable. Adjustment clips apply their effects to
  what is under them. Search them in the effects browser and drag one
  onto a clip, or double click it. Save a clip's effects as a preset,
  and share it as a `.sveffect` file.
- Sue VE's **Effects page**: the browser, the program monitor with the
  clip's masks to drag, Effect Controls, the timeline and the **graph
  editor** with value and speed graphs. F9 eases keys (Easy Ease), with
  Ease In, Ease Out, Linear and Hold.
- Masks on clips: ellipses, rectangles and Bezier paths, with feather,
  expansion, opacity, add, subtract and intersect, and inversion.
- Clips get an **anchor point**, **motion blur** (a shutter angle), a
  **blend mode** (multiply, screen, overlay and the rest Sue Paint has),
  and **time remapping** with speed ramps.
- New transitions: wipe, slide, push, cross zoom and blur dissolve.
- Text animators (typewriter, letters dropping, spinning or growing in)
  and **shapes** (rectangles, ellipses, stars, polygons, filled and
  outlined).
- Sue VE's **Color page**, as DaVinci Resolve's: correctors one after
  another, each with lift, gamma, gain and offset wheels, contrast,
  pivot, saturation, temperature and tint, curves, hue against hue,
  saturation and luminance, a qualifier that limits it to a color
  range, and a LUT imported from a `.cube` file; a before and after
  split; copy and paste a grade; and the waveform, RGB parade,
  vectorscope and histogram, worked out off the interface's thread.
- Sue VE's **Audio page**: a mixer with a fader, pan, mute, solo and a
  meter with loudness (LUFS) on every audio track, a five band
  equalizer, a noise gate and a compressor per track, the master's
  momentary, short term and integrated loudness, **Normalize Loudness**
  for sound clips, and **Record Voice Over** from the microphone. Sound
  clips show their volume line on the timeline: drag it, or Ctrl and
  click to add a key.
- Sue VE on **phones and tablets** looks like CapCut: the preview large,
  the timeline under it scrolled with a finger under a playhead that
  stays in the middle (pinch to zoom, press and hold a clip to move it),
  and a bar of tools (Edit, Audio, Text, Effects, Filters, Overlay,
  Aspect, Canvas, Speed, Split, Delete), each opening a sheet. Aspect
  makes the video 9:16, 16:9, 1:1 or 4:5; Export picks the size and
  frame rate. Auto captions and templates say they come later.
- Sue VE's timeline: a render bar on the ruler (red until a stretch with
  effects is rendered, green after; Enter renders in to out, and paused
  playback renders the next seconds by itself), the **rate stretch**
  tool (`R`), clip markers (`Shift+M`), nested sequences (Clip, Nest),
  zoom that glides, and filled waveforms.
- Sue VE's media pool gets **New Bin** and **Relink Media**, which finds
  the other missing files in the folder you point at.
- Sue VE's Edit page: workspaces (Editing, Effects, Color, Audio) and
  four more palettes: Effect Controls, the graph editor, the scopes and
  the mixer.
- Seven new icons (speed, mixer, microphone, graph, scope, aspect,
  captions).

### Changed

- Sue Paint opens in its own Gray colors again, as Clip Studio Paint
  does. Its Theme setting (Sue Paint's Preferences, and Sue Paint's page
  in Settings) offers **Follow Sue's theme** to wear Sue's colors (Dark
  unless you change them). If you never changed Sue Paint's theme you
  get Gray; a theme you chose stays.
- Every dialog opens where you last left it, at the size you made it,
  or else centered on the window that opened it. The places are kept
  between runs (Settings, Display and Performance, Dialog Places; empty
  it to center every dialog again).
- Docked palettes in a crowded column share its height more fairly: the
  Layer palette keeps room for its tools and a few layers, and Sub Tool
  for a few sub tools, taken from the palettes with room to spare.
- Phones and tablets no longer show Quit Sue in the menus or the command
  palette: leave Sue as any other app. Computers keep it.
- Sue Paint, 3D layers draw several times faster: the figure is drawn in
  bands on every core, each pixel shaded once, only the part of the
  canvas the model is on is worked, and while you pose or turn a figure
  only the part of the picture that changed is shown again. A body on a
  1600 x 1200 canvas takes 16 ms at rest instead of 103 ms and 8 ms
  while dragged instead of 35 ms; a hand on an A4 canvas at 300 dpi
  takes 0.12 s instead of 1.5 s. A posing frame, from the pointer's move
  to the picture shown, went from 59 ms to 20 ms. Pictures at rest look
  the same as before.

### Fixed

- Sue VE: a palette dragged off the Edit page's dock floats in a window
  of its own instead of snapping back; frames of image sequences and of
  Sue Paint animations are drawn in the background, so they no longer
  stutter playback; and the decoder reads a picture only inside the
  buffer Windows hands it.
- Dialogs and floating palettes in windows of their own (Sue Paint's
  New, Export, Canvas Properties, Timelapse and the others) could not be
  moved by their title bar or resized by their edges, and a floating
  palette grew taller every frame. They now move, resize, and stay
  where they are put. Dialogs drawn inside Sue's window (Export,
  Settings, Sue Writer's, the release notes, every question) move by
  their header too, and the larger ones resize from their corner.
- Interface scale in Settings did nothing until Sue was restarted. It
  now applies as soon as you let go of the slider, to every window,
  dialog and palette, with text and icons drawn sharp at the new size.
  Ctrl+Minus and Ctrl+0 no longer change the interface scale behind
  Settings' back.
- Springiness and Bounce in Settings, at the ends of their sliders, made
  the interface bounce on and on, flicker and never stop drawing, or
  crawl. Every value now gives an animation that overshoots by less than
  5 percent and comes to rest within about a second and a half, and the
  page coming over the Hub no longer flickers on its way in.
- Sue VE: pressing Space on the timeline played a few frames and then
  stood still until you pressed Space again, and the program monitor
  stayed black after a clip was dropped and the playhead moved, until
  the mouse moved. Playback now runs at real time with sound from the
  first press, and a monitor shows its picture as soon as it is
  decoded. A sound device that stops taking sound no longer holds the
  playhead: playing goes on by the clock, without sound, and a new
  device takes the sound over where the playhead is.

## [0.0.82] - 2026-11-17

### Added

- Sue Paint, 3D drawing figures: drag a figure's hips and the whole
  body moves. Pinned hands and feet stay where they are and their arms
  and legs bend to reach; a figure that keeps to the ground comes down
  on bent knees instead of sinking through the floor. With the hips
  picked, three arrows beside the rotation rings move the body along
  one axis each. Drag the spine or the chest to lean the trunk. Ctrl
  and drag still bends and swings the hips.
- Sue Paint, **Face** in Tool Property: sliders for the head, the face
  (forehead, temples, cheeks, cheekbones, jaw, chin), the eyes (size,
  spacing, height, slant, eyebrows), the nose, the mouth and the ears,
  **Age** for the whole body, **Face age**, and **Drawn style**, which
  takes the head toward a drawn one (larger eyes, a small nose and
  mouth, a pointed chin). **Expression** wears Neutral, Smile, Angry,
  Surprised or Sad, and their own sliders, with Eyes closed and Mouth
  open, mix them. The head figure has all of it. Body shape materials
  keep the face with the rest.
- Sue Paint, 3D drawing figures: eyes have an iris and a pupil, and
  **Gaze across** and **Gaze up** turn both together.
- Sue Paint, hands: **Vein pattern** gives a hand other veins.
- Sue Paint, imported 3D models: a glTF or GLB model shows its own
  colors and pictures (base color, the picture laid over it, colors at
  its points), and an OBJ file takes the colors and pictures of the
  material file beside it. **Show its colors and pictures** turns them
  off for plain gray. A model's morph targets are sliders. **Joint
  angle limits** is a setting of each imported model, off until you
  turn it on.

### Changed

- Sue Paint: the tabs a palette shows on a phone or a tablet, and in the
  command bar's popover, draw the same icons as the Window menu and the
  dock, so an icon pack replaces them too.
- Sue Paint: working with layers on a big picture is much faster.
  Reordering layers, hiding or showing a layer or a folder, changing
  opacity or blending mode, clipping, deleting and undo now redraw only
  the parts of the canvas that really look different, instead of a
  large rectangle or the whole picture. On a 3000 x 4000 picture of 60
  layers in folders, a reorder went from about 230 ms to about 10 ms,
  hiding a folder from about 250 ms to about 30 ms, and a change to a
  layer painted edge to edge from about 330 ms to about 70 ms. Showing
  again what was just hidden, undo and redo are close to instant. The
  picture itself is unchanged, pixel for pixel.
- Sue Paint: while you drag a slider (a layer's opacity, say) on a huge
  picture, the canvas keeps up with the pointer: the part you see is
  drawn first, a zoomed out picture is shown at screen detail at once,
  and the rest follows in the next moments. When you let go the canvas
  is exact.
- Sue Paint, animation: playback redraws only where a frame differs
  from the one before, and a frame shown before comes back at once, so
  the second round of a loop plays without compositing.
- Sue Paint, Layer palette: drag a layer onto the upper half of a row
  to put it above that layer, onto the lower half to put it below, and
  onto a folder to put it inside. The line shows exactly where it will
  land. Before, a layer could only be dropped above a row, so the
  bottom of a folder could not be reached.
- Sue Paint, Layer palette: press an eye and drag over the eyes of
  other layers to show or hide them all in one move; one Undo takes the
  whole move back.
- Sue Paint, Layer palette: a layer dragged to the top or bottom edge
  of the list scrolls the list, so it can reach a row that was out of
  sight.
- Sue Paint, 3D drawing figures: joints keep their volume. Elbows and
  knees no longer pinch when they fold right up, a twisted forearm,
  upper arm, thigh or shin turns along its whole length instead of
  wringing at the joint, and the hip keeps its shape as the leg lifts.
  A fist wraps its thumb over its fingers, which draw together as they
  close. The poses Arms up, Arms crossed, Hands on hips, Wave and Jump
  are redone; hands that rest on the body reach it on every body shape.
- Sue Paint, hands: more veins show as **Veins** rises, instead of the
  same veins standing ever higher; they taper and swell along their
  way. Tendons and knuckles at their strongest are a lean hand's, and
  a body's hands show their veins as clearly as the hand figure does.
- Sue Paint, imported 3D models: models with more than 255 bones are
  posed by their bones too (up to 65535; more is refused with the
  reason).

### Fixed

- Sue Paint, Layer palette: a long list of layers no longer slows the
  interface; rows that are scrolled out of sight cost nothing.
- Sue Paint, Layer palette: a layer let go outside the list no longer
  moves onto a row hidden under the palette's buttons.
- Sue Paint, Layer palette: dropping a layer where it already is no
  longer adds an empty step to Undo.
- Sue Paint, Layer palette: pressing an eye and letting go a little
  beside it no longer drags the layer to another place in the list.
- Sue Paint, Layer palette: the line that marks a drop above the first
  row in sight is no longer cut off, and a pointer between two rows
  still marks a place.

## [0.0.81] - 2026-11-17

### Added

- Sue Paint, 3D drawing figures: the figures are new. A male and a
  female body, a left and a right hand and a head are real, smooth
  models with the thin guide lines of an artist's mannequin (the middle
  line, rings at the joints), drawn with soft light, soft edges and, if
  you like, a shadow on the floor and a light you can raise or lower.
  The hand has knuckles, tendons, veins and nails; **Veins** and
  **Tendon and knuckle prominence** are sliders. Poses and pictures
  from before open as they were.
- Sue Paint, Tool Property: **Model** picks which model a figure is,
  and **Import 3D file** brings in a glTF, GLB or OBJ model (drop the
  file on the canvas for the same). The file is kept inside your
  picture and among the 3D object materials. A glTF model with a
  skeleton is posed by its own bones.
- Sue Paint, **Body shape by part**: beside height, head to body ratio
  and the body shape chart, sliders for the head, neck, shoulders,
  chest and bust, waist, hips, arms, hands and fingers, legs and feet.
  Body shape materials keep them.
- Sue Paint, posing: drag a hand or a foot and its arm or leg follows;
  drag any other part and it follows the pointer. The picked joint
  shows three rings that turn it about one axis. **Joint angle limits**
  keeps every joint within what a body can do, **Pin joint** holds a
  hand or foot in place while you pose the rest, **Reset part** puts a
  part back, and a figure keeps to the ground when it sits or crouches.
- Sue Paint, **Hand setup**: a pad that opens the hand, makes a fist or
  folds the fingers flat, a spread slider and a lock for each finger,
  for a hand figure and for either hand of a body.
- Sue Paint, Material palette: twenty body poses and sixteen hand poses
  of Sue's own. A hand pose dropped on a body closes its hands; a body
  pose goes onto any model whose joints have the same names.
- Sue Paint, **Hand scanner (camera)**: hold a hand up to your camera
  and the 3D hand on the canvas takes its pose, live. Pick a 3D hand's
  layer (or a drawing figure's, to pose one of its hands) and choose
  Hand scanner (camera) in Tool Property. The dialog shows the camera's
  picture with your hand boxed, the posed hand beside it, a camera
  chooser and Pause Capture; hold your palm toward the camera. OK keeps
  the pose as one step you can undo, Cancel puts the hand back. The
  camera is on only while the dialog is open, and its pictures stay in
  the computer's memory: they are never saved and never sent anywhere.
  Windows only for now; on other systems the dialog says that cameras
  are not available there yet.
- **Settings, Packages**: optional downloads. Files Sue can use but does
  not ship are packages you install and uninstall yourself, each shown
  with what it is for, its size, its licence and where it comes from.
  A download shows its progress and speed and can be cancelled at any
  moment, leaving nothing half installed; after a lost connection, Try
  Again carries on from where it stopped. Every file is checked against
  its SHA-256 before it is used. The first package is Hand tracking
  (7.6 MiB, MediaPipe Hands by Google, Apache-2.0), which the Hand
  Scanner asks for the first time you open it. Install from a File adds
  a package someone shared (`docs/packages.md` describes the file).
- An update of Sue that is downloading can be cancelled (Cancel
  Download in the update window).

### Changed

- Settings: the page Extensions is now called Packages and starts with
  the optional downloads.
- Sue Paint, Pose scanner and Hand scanner (image to pose): a model
  download that is cancelled or fails leaves no folder behind.

- Sue Paint: several pictures come in at once. File, Import, Image lets
  you choose several files, and several dropped on the canvas together
  count the same: a dialog asks whether they become separate layers,
  the frames of a new animation folder or separate canvases. They come
  in by name the way people count (img2 before img10), as one step to
  undo. Suggested by @mahesh-labs (#12).
- Sue Paint, Timeline: a layer that comes to be in an animation folder
  (imported or dragged there) shows on the timeline at
  once, from the frame shown. A layer you already have goes on a frame
  by dragging it from the Layer palette onto that frame, or with Place
  Layer Here in the frame's right click list. Suggested by @mahesh-labs
  (#12).
- Sue Paint: with several layers picked, the Move Layer tool moves them
  all on the canvas, each keeping its place beside the others, and
  Duplicate Layer copies them all, each as one step to undo. Suggested
  by @mahesh-labs (#12).
- Sue Paint, Smart Shape: a slip of the hand is read past, so a line
  with a spike is still the line and an arc with a bite out of it still
  the arc, on the circle that fits it best. Settings has Hold to create
  figures and Length of long-press (0.1 to 5 seconds). From @propaneko's
  pull request (#11).
- Sue looks for a newer release every time it starts (it was once a
  day), so a start without network is not the last try for a day.
- Fewer notices: Sue no longer says what you just did and can see
  (a file opened, a document made or imported in Sue Writer, the
  language or interface changed, a preset or sub tool kept), and Sue
  Paint no longer tells you at the first stroke that your pen's
  pressure works. Errors, finished exports and the like still show.

### Fixed

- Updates: Sue 0.0.75 said it was up to date while 0.0.8 was out,
  because 0.0.8 counts as lower than 0.0.75 when version numbers are
  compared part by part. Sue now offers the latest release whenever it
  was published after your copy was built, whatever its number.
- Updates: the release notes no longer say "What is new" twice, and a
  check or download that fails says what failed.
- The color wheel: a press on the square's corner or just past the
  triangle's tip no longer turns the hue, and picking inside the shape
  never drifts the hue by a fraction of a degree. From @propaneko's
  pull request (#10).
- Sue Paint, brushes: a long stroke of a heavy brush (a big textured
  brush, oil paint, gouache or pastel that mix, a dual brush, Blur,
  Finger tip, Wet bleed, a watercolor edge) no longer lags behind the
  pen for minutes or freezes Sue when you lift. Mixing brushes paint
  about ten times as fast, and a stroke that is long or wide finishes
  in the background while you go on: it lands a moment later, the
  pointer shows a quiet busy mark meanwhile, and it is one undo step as
  before. What is painted is the same, pixel for pixel.
- Sue Paint: a new comic no longer closes Sue. Every blank page took
  all of its memory at once (835 MB for the eight pages New starts
  with at 600 dpi, more than a computer has for a few hundred pages).
  Blank pages and blank layers now cost no memory until you draw on
  them, and a canvas too large for the computer says so.
- Sue Paint: the Layer palette keeps up. Renaming, locking, folding,
  hiding, dragging and the opacity slider redraw only the part of the
  canvas the layer covers (a name or a lock redraws nothing), where
  each used to redraw the whole picture: on 60 layers at 3000 by 4000
  an opacity drag went from 400 ms a step to 27.
- Sue Paint: the Round and Flat watercolor brushes show a stroke in
  the Sub Tool palette, not a comb of bars.
- Sue Paint: New shows everything it holds. A dialog in its own
  window grows to what it holds (it stayed three rows tall and
  scrolled the rest), a comic's settings stand beside its canvas, and
  a dialog too tall for the window shows a scrollbar and fades where
  it is cut.
- Dialogs in their own window no longer make the canvas load again on
  every frame while they are open.

## [0.0.8] - 2026-11-17

### Added

- Sue Paint, Sub Tool Detail and Tool Property: the brush settings of
  a working artist. Ink has the brush's own blending mode (Behind
  too), and a mixing brush its amount of paint, density of paint,
  color stretch and blur intensity. Brush Shape applies a ready-made
  tip or registers your own. Brush Tip is round or made of several
  pictures picked from the brush tips (found by name or by tag), with
  thickness and its direction, horizontal and vertical flips (on, off
  or random), brush density apart from opacity, and density adjusted
  by the gap. Spraying Effect gives the Spray its particle size (linked
  to the brush or in pixels), density, deviation and direction back.
  Stroke has the gap presets (fixed, narrow, normal, wide), continuous
  spraying and the repeat method. Erase has Erase all layers;
  Correction has Sharp angles, post correction by speed, by scale and
  as Bezier curves, and Enable snapping for each sub tool;
  Anti-overflow keeps the paint inside the reference layer's lines.
  Rows sit in categories with their sliders and number fields lined up.
- Sue Paint: Save all settings as default keeps a sub tool as it is in
  a brush file you can share; it starts that way and Reset brings it
  back. Brush shapes you register go in the same file.
- Sue Paint, Selection pen: hardness, brush density and stabilization.
- Sue Paint, Layer Property: Ellipse, Heart and Flower tone dots, and
  Noise with its size and factor.
- Sue Paint, Register Material: where to keep the picture, search tags,
  use as a brush tip shape and as a paper texture, and how it pastes
  (scaling ratio, tiling, its layer at the top or above the current).

- Sue Paint, Blend tool: Blend, Painterly blender, Wet bleed blender,
  Textured blender and Soothing watercolor beside Blur, Finger Tip and
  Copy stamp, each working the paint under it its own way (smoothing,
  dragging in marks that stay, bleeding thinly, broken up by the paper,
  a gentle wash). On a layer mask they soften it as Blur does. Liquify
  has a Hardness (50 % to begin with).
- Sue Paint: Airbrush, Tone scraping takes a screen tone away in dots.
  Eraser, Multiple layers erases every shown, unlocked layer at once in
  one undo step; Snap eraser takes a vector line away up to where it
  crosses another.
- Sue Paint, Sub Tool Detail: a brush's Texture can be chosen (none,
  grain, canvas, cold press, rough) with its scale ratio, rotation
  angle, brightness, contrast, invert, emphasize density, texture mode
  and apply by each plot; Watercolor edge (range, opacity, darkness,
  blurring width, process after brush stroke) and Dual brush (mode,
  size or linked to the main size, spacing, scatter, hardness) are new
  categories. Tool Property shows these rows once their eye is opened.
- Sue Paint: a .clip exported from Sue now holds fill layers, linear
  gradients, text, vector lines, palette colors and the layer color's
  second color the way Clip Studio Paint itself stores them, so they
  can stay editable there instead of arriving as flat pixels. A .clip
  saved by Clip Studio opens in Sue with those layers live too: the
  words of a text layer, the lines of a vector layer, the color of a
  fill and the stops of a gradient, and gray layers as their grays.

- Sue Paint, Figure: rectangles, ellipses and polygons have Line/Fill
  (line, fill, or both in one step), Roundness of corner and Aspect in
  Tool Property; the saturated and speed line groups hold seven more
  sub tools (scattered, dense, dark, burst, rain) whose count, length,
  curve, grouping and spread are settings, kept with the lines.
- Sue Paint, Frame Border: each frame drawn lands in a frame folder of
  its own, masked to the panel, with a paper background, a layer to
  draw on and its border; a Frame pen draws one round freehand; Tool
  Property has How to add, Draw border and the division's gutters.
- Sue Paint, Balloon: Line color and Fill color (the drawing color,
  the other one or one of the sub tool's own), Edge line off for a
  balloon with no edge, and How to add.
- Sue Paint, Text: a Style row with bold, italic, underline and strike
  through.
- Sue Paint, Ruler: a Guide sub tool, Create at editing layer, Step of
  angle, scale marks on the linear ruler and Bezier curve rulers; Link
  Ruler to Layer and Link Guide to Ruler in the ruler drop-down and in
  Layer, Ruler/Frame. Set Showing Area of Ruler now decides where the
  rulers show and guide strokes.
- Sue Paint, Correct Line: Pinch vector line can hold the far end, add
  a control point and connect lines; Redraw vector line can leave its
  end free, connect lines and simplify; Fill leftover and Select
  garbage join Remove dust.
- Sue Paint, Material palette: a library of Sue Paint's own making, many
  times larger: screentones (dots from 5% to 70%, fine and coarse, line
  and noise tones, dot and line gradations), patterns (crosshatch,
  waves, scales, herringbone, wood grain, tiles, basket weave and more),
  effect lines (focus, speed, falling speed, flash, gloom), balloons
  (round, thought, shout, whisper, wavy, caption box) with white inside,
  frame templates, every preset pose, and 3D backgrounds (room, street,
  corridor, stairs, rooftop) and objects (chair, desk, table, bed,
  bookshelf, door, street lamp, crate) that land as 3D layers; a
  background lands seen from inside, at eye height in one point
  perspective, ready to draw over. A row of
  buttons opens the palette at each folder, and Window, Material Folders
  lists them too.
- Sue Paint: templates. Edit, Register Material, Template keeps a
  canvas's layers as a template (a `.clip` file you can share), and
  File, New has a Template row that starts the new canvas with one.
- Sue Paint: New Layer, File Object shows a picture file on a layer of
  its own; Update File Object shows the file as it is now, and Rasterize
  makes it a layer to draw on.
- Sue Paint, Layer Settings: Display Palette Colors in Parent Folder (a
  folder's row shows the palette colors of what it holds) and Display
  Palette Colors on Canvas (each layer's drawing shows in its palette
  color; the picture itself is unchanged).
- Sue Paint, View: Webtoon Display Settings shows where each screen of a
  phone, tablet or desktop ends down a webtoon, and Fit Width fits the
  canvas's width to the window.
- Sue Paint, Auto Action: each step has a second box that shows its
  dialog while the action plays (the action waits for OK; Cancel stops
  it), a step keeps the settings its dialog had when it was recorded (a
  blur recorded at 12 pixels plays at 12 pixels), and recording keeps
  layers dragged in the Layer palette and the strokes you draw on the
  canvas. A dialog cancelled while recording leaves no step behind.
- Sue Paint, Preferences: Adjust density makes the interface color
  darker or lighter; text always stays readable.
- Sue Paint: a pose dragged from the Material palette onto a drawing
  figure poses that figure, whichever layer is current; let go where no
  figure is, it makes one in that pose.

- Sue Paint, the 2D camera's Tool Property: Center of Rotation X and Y
  and Layer Opacity join Position, Scale and Rotation, and every value
  has a key button beside it that keys that value alone at the frame
  shown (solid while it is keyed there; a second press takes the key
  away). A value typed or dragged is keyed when you let go, as one undo
  step.
- Sue Paint, Animation, Edit Track: Assign Multiple Cels... shows a run
  of cels from a frame (names, or 1-6 for six cels), each for as many
  frames as you say, as many times over; a name with no cel yet shows
  its name grayed on the timeline, and Create All Supported Cels makes
  those cels in the folder. Edit Layers with Active Keyframes lets you
  draw on a layer whose keyframes are on, and the stroke lands where the
  layer shows.
- Sue Paint, Timeline: the ruler goes on left of frame 1 (0, -1 and on,
  shaded), so the view can show the very start with room to spare.
- Sue Paint, Animation, Show Animation Cels: Show Edited Cel Only (the
  cel locked as the one you draw shows in its folder in place of the
  frame's), Check Cel Motion by Key Input (the frames from two cels back
  play up to the one you are on, as flipping paper does) and Check
  Surrounding Cels by Key Input (each press shows the cel before, then
  the cel after, then yours again). The playhead stays where it is.
- Sue Paint: a .clip exported from Sue opens in Sue again with
  everything live: fill, gradient and correction layers, text, vector
  lines, layer effects, palette colors, rulers, layer comps and the
  timeline with its animation folders, cels, keyframes, 2D camera and
  sound. Clip Studio shows those layers as their pixels and the layer
  color effect as its own; the status bar says what Clip Studio does
  not read yet. Layers brought from a .clip into an open picture say
  that the file's timeline, comps and rulers stayed behind.
- Sue Paint, Animation: Delete Keyframe from Layer (Edit Track and the
  timeline's right click, an animation folder's row too once its
  keyframes are on); Copy and Paste Frames carry a layer's or folder's
  keyframes with the frames; Playback Settings, Render 2D Camera; the
  Animated GIF export's Dithering; the light table's color in the
  Animation Cels palette. A keyframe's mark on the Timeline drags along
  its track to another frame (a layer's, a folder's or the 2D camera's),
  one undo step.

- Sue Paint, New: points (pt) are a unit beside px, cm, mm and in.
- Sue Paint: tones take a Star dot shape, in Layer Property, Simple
  Tone Settings (Layer, New Layer, Tone) and wherever the dot shape is
  picked.
- Sue Paint, Timeline: named track labels. Label, Track Label... puts a
  name (and, with Range, a span of frames) on the picked track at the
  frame shown; No Track Label takes it away. Animation and the Timeline
  palette's menu now list Cut, Copy, Paste and Delete Frames under Edit
  Track, both in-between marks under Label, and the Animation menu has
  Label and Audio under New Animation Layer. Named labels sit in a thin
  strip of their own over the cels, and the label dialogs take the name
  as they open, Enter for OK.
- Sue Paint, Gradient tool: twelve sub tools, among them Ellipse, Soft
  Glow, Repeating Bands, Dusk, Sea, Forest, Spectrum and Contour line
  fill (click an area and the gradient runs from its outline inward).
  Tool Property has a bar of stops you edit by clicking and dragging,
  a row that takes a gradient from a gradient set or keeps yours in My
  Gradients (the same set files as Gradient Map), Linear, Circle or
  Ellipse, the edge process (Do not repeat, Repeat, Reverse, Do not
  draw), Step of angle (Shift keeps 45 degrees), Where to create,
  opacity and blending mode.
- Sue Paint: a gradient can be made as a gradient layer that stays
  editable. With the Gradient tool on it, drag to lay its line again or
  drag one of its ends; Tool Property (Gradient or Object tool) changes
  its stops, shape and edge, each change one undo step. Layer, New
  Layer, Gradient makes such a layer.
- Sue Paint, Close and fill: Target color fills only what the editing
  layer has in that color, so painted areas can be filled again.
- Sue Paint, Fill and Auto Select: Refer multiple's Exclude row is five
  toggles; the fifth leaves out the editing layer itself.
- Sue Paint, Selection area: Tool Property shows Aspect (Free, Square,
  a ratio), Anti-aliasing and Adjust angle after fixed: after the drag
  the rectangle or ellipse turns with the pointer until you click.
- Sue Paint: the Animation Cels palette lists the cel you draw and each
  layer on its light table as a row with its own eye, opacity (with the
  number) and colors, so one reference can be fainter or keep its own
  colors. Drag a layer from the Layer palette onto the palette to trace
  from it. Window, Animation Cels docks the palette beside the Layer
  palette, both in sight.
- Sue Paint: the Timeline palette's menu has Clip Studio Paint's whole
  list and order, in submenus, with Go to Previous and Next Timeline and
  Audio Scrubbing (stepping or dragging through the frames plays each
  frame's sound).
- Sue Paint: on the timeline, a folder holding animation folders is a
  row of its own with them indented under it and a fold arrow; a folder
  with keyframes shows its keys in a band over its cels, and each key
  names its frame and easing on hover. Click a frame and the arrow keys,
  Home and End move through the frames, with the focus ring on the
  frame shown.
- Sue Paint: Insert Frame shows the result on the timeline while you
  set it (Preview on the timeline), and buttons that do not fit a narrow
  Timeline bar are all under More, Specify Cels included.
- Sue Paint: movie, image sequence, animated GIF, PNG and WebP, cels and
  timelapse exports run in the background. The window keeps drawing and
  you can keep painting; a notice shows how far the export is, with a
  Cancel button that leaves no file behind, and when it is done offers
  Show in Folder. The export is of the picture as it was when it began.
- Sue Paint: Export Timelapse plays a preview of the video before you
  choose a file, takes an aspect ratio (the canvas's, 16:9, 9:16, 1:1,
  4:5 or 4:3, the drawing fitted on white) and writes MP4 where Windows
  has an encoder.
- Quitting Sue while an export still runs asks first: Keep Exporting, or
  Stop and Quit, which writes nothing of it.
- Sue Paint: drag the Fill tool across a picture to fill every area the
  drag crosses that is like the one it started in, as one undo step; the
  lines it crosses on the way stay as they are.
- Sue Paint: Shrink selection, the Selection area tool's seventh sub
  tool: draw round a drawing and the selection shrinks to the drawing,
  with the holes it closes in. Its path shows while you draw it.
- Sue Paint: rectangle and ellipse selections keep the sub tool's
  Aspect while you drag, and selection shapes soften their edge by its
  Anti-aliasing.
- Sue Paint, Figure tool: Continuous Curve, Bezier Curve and Polygon in
  Direct draw. Curve now works as in Clip Studio Paint: drag from start
  to end, let go, move the pointer to bend the line, click to set it
  (the old click-by-click curve is Continuous Curve). Bezier Curve: a
  click lays a point, a drag pulls out its handles; click the first
  point to close, double-click the last to end. Shift keeps straight
  lines to every 45 degrees and rectangles, ellipses and polygons
  square or round. With the rulers shown, a straight line follows the
  ruler it starts on and a rectangle, ellipse or polygon lies in the
  perspective ruler's plane. A figure on a vector layer stays a vector
  line. Saturated and speed lines land on a layer named after their
  sub tool.
- Sue Paint, File, Modifier Key Settings is rebuilt: for every tool
  (General) or one tool, say what each key held on the canvas does
  (the tool's own use, change tool temporarily to any tool or sub tool,
  change brush size), what the mouse wheel does with each key (zoom,
  rotate, scroll, brush size) and what the right and middle buttons do.
  Ctrl alone can now be set (to rotate the view, say). Changed rows are
  kept in a file you can share (docs/paint-modifier-keys.md).
- Sue Paint: Ctrl held borrows the Object tool, which moves a raster
  layer and picks vector lines; Alt picks a color with Fill and
  Gradient too; Ctrl and Alt size the Blend tool's brush.
- Sue Paint: hold a tool's key (E for the Eraser) to use that tool only
  while the key is down; let go and the tool before is back.
- Sue Paint: the Rotate tool snaps to 45 degrees with Shift, or to its
  Snap angle; the Zoom tool zooms as you drag across the canvas.
- Sue Paint: Move layer moves only what is selected when there is a
  selection, and every layer of a folder when a folder is current.
- Sue Paint: the Operation tool's Select layer picks every layer painted
  in a box you drag out, and the Operation tool has Light table and Edit
  timeline sub tools (a click steps a frame, a drag scrubs the frames).
- Sue Paint: the Eyedropper's Obtain layer color on an empty spot picks
  the transparent color.
- Sue Paint: the Selection launcher has Clip Studio Paint's buttons in
  its order (with Cut and Paste, Copy and Paste and New Tone, also new in
  the Edit menu) and ends with Selection Launcher Settings: add any menu
  command by searching for it, move buttons, take them off, add
  separators or restore the default. The set is kept in a file you can
  share (`docs/paint-launcher-format.md`). Every launcher button shows its
  name and key in its tooltip and is grayed while it cannot run.
- Sue Paint: transforms have their settings on the bar over the canvas:
  the mode (Scale/Rotate, Scale, Rotate, Free Transform, Skew, Distort,
  Perspective), the center of rotation (any corner, edge, the middle, or
  dragged anywhere), Keep aspect ratio, Keep original image, and the
  scale, angle and position as numbers. Ctrl on a corner distorts it in
  any mode. Mesh Transformation takes the number of points across and
  down. A folder, or several layers picked together, transform as one,
  in one undo step.
- Sue Paint: Puppet warp bends each separate part of a drawing by its own
  pins. Shift and click picks several pins to move together, the ring
  round picked pins turns them and the part under them, Delete takes the
  picked ones away. Its bar has Keep original image, Show mesh, Click to
  add pins, Pick several pins, Correct pin rotation, Expansion and the
  interpolation.
- Sue Paint: the 2D camera's frame has handles on its corners and edges
  and a turning handle on a stalk; Alt zooms about the middle, Shift keeps
  a move to one axis and turns in steps of 15 degrees. Its name sits under
  its corner, guides run to the canvas corners, and its path through its
  keyframes and the frames at the keys before and after show faintly.
- Sue Paint: the Light table tool shows a box round the light table's
  drawing with handles to scale it, a stalk to turn it, and a launcher to
  flip it, put it back or put the tool away.
- Sue Paint: the Light table tool turns around a centre of rotation you
  can move: Alt and drag puts it anywhere, and a turn keeps it in place.
- Sue Paint: Cut and Paste and Copy and Paste leave what you copied before
  on the clipboard. Selection Launcher Settings lists the selection
  commands first, under "On the launcher" and "More commands".
- Sue Paint: the path of the lasso and of the polyline is now
  drawn in two tones, so it reads on white paper and on dark drawing.
- Sue Paint: drag a canvas tab down out of the tab strip (or use Window,
  Canvas, Canvas in Its Own Window, the tab's right-click menu or the
  button at the end of the status strip) to open that canvas in a window
  of its own, which you can move to another screen. A click in it makes
  it the canvas you work on; closing it puts the canvas back in the tabs.
  Tabs can also be dragged along the strip to change their order.
- Sue Paint: a picture file dropped on the canvas becomes a new layer of
  that canvas; dropped on the tab strip it opens as a canvas of its own.

- Sue Paint, vector layers: with the Object tool, draw a loop round
  lines to pick several (Shift adds), then drag the box round them by
  its eight handles to stretch them (Mode: Scale, Shift keeps the
  corner in proportion) or bend them corner by corner (Mode: Free
  transform), with Adjust line thickness when scaling. Tool Property
  recolors the picked lines from the color wheel or a typed hex code,
  and changes their brush size and brush shape; each change is one
  undo step.
- Sue Paint, vector layers: the Figure tool's straight lines,
  rectangles, ellipses, polylines and curves become vector lines drawn
  with the sub tool's brush. Vector magnet (pen, pencil, brush and
  Figure tools) joins the ends of a line you draw to the ends of lines
  near it. A line's open end dragged with Correct Line onto its other
  end closes the shape.
- Sue Paint: the Vector eraser erases on every picked vector layer at
  once when several are picked, and Fill has Fill up to vector path,
  which fills in under vector lines to their middle so no gap shows.
- Sue Paint: Layer, Update Lines to New Brush Engine moves a vector
  layer's lines to the new brush engine in one undoable step. Lines
  with a flick or post correction stay as they are, since the new
  engine cannot draw those yet, and the notice says how many.
- Sue Paint: the Page Manager is part of the canvas area, no longer a
  dialog over the page. It shows the story's spreads, read from the
  bound side, or its pages in webtoon columns; double-click a page to
  open it and the pages stay in a column beside it. Drag a page to move
  it, and right-click one for the Page Manager's menu: open, step, add,
  duplicate, delete, combine, split, settings, Page Reordering, View,
  Webtoon Reading Direction, Batch Process, Edit Text and 3D Preview for
  Binding.
- Sue Paint: 3D Preview for Binding (Page Manager, or File, Export
  Multiple Pages) shows the story as a bound book with the bleed cut
  off; zoom, and turn the pages with the arrows.
- Sue Paint: Layer, Ruler/Frame, Divide Frame Border Equally and Combine
  Frames work on the panels the Object tool picks (Shift picks more). A
  Rectangle frame drawn on a story's page snaps to its default border.
- Sue Paint: balloons are lined in the color you draw with and filled
  with the other color, and a balloon layer keeps the colors it was
  made with.
- Sue Paint's Auto Actions come in sets you can share: pick a set at
  the top of the Auto Action palette, turn each action and each of its
  steps on or off with its box, unfold an action to see its steps, and
  import or export a set as a `.sueactions` file. Nine actions of Sue
  Paint's own come ready, Record turns into Stop while it records,
  commands are recorded wherever you run them (menus, keys, the command
  bar and palette buttons), and each action can be given a key in
  Keyboard Shortcuts.
- Sue Paint's Item Bank keeps pictures as well as sub tools: keep the
  current layer or add a picture, then drag it onto the canvas or
  double-click it.
- The Material palette has a folder tree (a folder picker when the
  palette is narrow), a search over names and tags,
  tags you type, small or large thumbnails or a list, favorites, several
  materials picked at once, and materials dragged onto the canvas.
- Sub View can flip its picture, and its menu turns on Switch to
  Eyedropper Automatically, Show Command Bar and Show Rotate and Flip.
- The Information palette shows the memory the picture's pixels take and
  the length of a drag on the canvas, in pixels, millimeters,
  centimeters or inches, as its menu chooses.

- Sue Paint's command bar holds more than menu commands: tools, sub
  tools, drawing colors, palettes that pop up under their button, Auto
  Actions, lines between groups, and groups of buttons with a list. Right-click
  a button for Icon Settings, Delete, Add Drawing Color, Insert Drawing
  Color into Group, Add Separator, Change Order (Drag or Ctrl + Drag) and
  Command Bar Settings; drag a button to move it. Command Bar Settings is
  new: categories, a search, the bar's buttons as a list to move, group,
  give icons or delete, Restore Default Layout, and Export and Import of
  the bar as a file to share. The timelapse button is on the bar.
- Quick Access (Window, Quick Access, or its icon in the strip): sets of
  buttons with their names, Set 1 as Clip Studio Paint ships it, with New
  Set, Delete Set and Quick Access Settings, the same right-click menu
  and drags as the command bar, and buttons dragged between the two.
  Workspaces keep Quick Access with the command bar; a set taller than
  the palette scrolls.
- Sue Paint: every sub tool can be given a key of its own in Settings,
  Keyboard Shortcuts, Sub Tools; the key picks the sub tool and its tool.
- Sue Paint: a Sub Tool Detail palette (Tool Property's wrench, Window)
  shows every setting of the picked sub tool by category, with a sample
  stroke, a help box, and an eye on each setting that says whether Tool
  Property shows it.
- Sue Paint: Tool Property has a lock that keeps a sub tool's settings
  from changing, a reset button, and Show Categories in its menu.
- Sue Paint: the Tool palette's menu has Tool Settings, Delete Tool, Add
  Tool from Default, Reset Tool Palette, Import and Export Tool Layout and
  Show Color Icon. Drag a tool to reorder the palette; drag a sub tool
  onto it to make a tool of its own, or onto a tool to move it there.
- Sue Paint: the Sub Tool palette has delete, duplicate and reset
  buttons under its list, an Add Sub Tool row at its end, a right-click
  menu (rename, new group, make into a tool, Sub Tool Detail), and named
  dialogs for Duplicate Sub Tool and New Sub Tool Group. Sub tools are
  dragged to reorder them or onto a group's tab.
- Sue Paint: Fill and Auto Select show Apply to connected pixels only,
  and Refer multiple can leave out draft, text, paper and locked layers.
- Sue Paint, Layer palette: every button is a command of the Layer menu
  with its name and key in the tooltip, and a grayed one says why it
  cannot run now. A box in each row picks layers to act on together
  (Ctrl+click and Shift+click pick too), and lock, show, hide, delete and
  palette color then take every picked layer. Change Palette Color tints
  rows; a draft layer has a dashed bar; locked layers show a lock at the
  row's end and layers with a border, tone or layer color show its badge.
  The ruler button sets where rulers show. Search Layer finds layers by
  name and kind, and Split Layer List shows the list in two panes. Drag
  a layer onto New Raster Layer to copy it or onto New Layer Folder to put
  it in a new folder; Ctrl+click a thumbnail to select what it holds; the
  link between a layer and its mask can be undone; an animation folder's
  row names the cel it shows, and a click on a cel moves the playhead
  there. A right click on a layer opens a short list of its own.
- Sue Paint, Layer Property: Anti-aliasing on border effect, the tone's
  density source, posterization, dot shape, Reflect layer opacity and dot
  position, a sub color for the layer color, and for Monochrome the
  choice of black, white or both, with Apply Expression Color of Preview.
- Sue Paint: New Layer, Tone opens Simple Tone Settings (frequency with
  Clip Studio Paint's presets, density, dot shape, angle) and makes a
  layer of tone in the selection.
- Sue Paint's timeline can be edited as Clip Studio Paint's: pick cels
  with a click, a drag or Shift and a click, drag them to move them,
  cut, copy, paste and delete frames, split and merge clips, set the
  playback range by dragging its ends, add timeline and track labels,
  and key a layer's position with Smooth, Linear or Hold. New Timeline
  and Change Settings open their dialog, a canvas can hold several
  timelines, and Insert Frame asks how many frames and where.
- Sue Paint: File, Export Animation, Movie makes an MP4 (H.264 with the
  timeline's sound) through Windows' own encoder, with size, frame rate
  and quality; where Windows has no encoder it makes an AVI and says
  what brings MP4. Image sequences, animated GIF, PNG and WebP and the
  cels ask for their settings first (file names, size, loop count,
  frames), and the cels of two animation folders go in a folder each.
- Sue Paint: Audio Clip Settings on a sound of the timeline (volume,
  cuts and fades, one step that undoes).
- Sue Paint: stopping Record Timelapse asks whether to keep what was
  recorded or delete it.
- Sue Paint: on the timeline, drag a picked cel's first frame to make
  the cel before it hold longer or shorter; a double click on a frame
  shows there the layer picked before. A movie exported at another
  frame rate than the timeline's keeps its length and its sound in
  step. Onion Skin Settings no longer hides its OK button.

- Sue Paint, New: each kind of work has its own settings. An animation
  has five presets with blank space (1920 x 1080 at 192 dpi gives a
  2304 x 1296 canvas), its output frame with a preview, title-safe area,
  overflow frame, timeline name, scene, shot, division line and the
  playback time in frames or in seconds and frames. A comic has its
  bleed and border, monochrome with black and white inks and a default
  tone frequency, and Show all comic settings shows its story
  information. Create animated illustration gives a picture a timeline.
  A registered preset brings all of it back.
- Sue Paint, Convert to Lines and Tones asks first: line and tone
  settings over a live preview of the result.
- Sue Paint, View, Grid Settings: the grid's gap, divisions and origin,
  saved with the picture; Snap to Grid follows its finest lines.
- Sue Paint, Convert Layer has an expression color, a blending mode and
  Keep original layer; Create Perspective Ruler can make a new layer to
  draw along it on (on at first); Expand Selected Area can keep square corners;
  Text takes the main, the sub or its own color.
- Sue Paint on a touch screen: Draw with Fingers (on the top bar in
  Simple Mode, the command bar in Studio Mode and the More sheet) makes a
  finger only move the view while the pen draws. Studio Mode's edge key
  bar swipes in from either edge, see-through at first and pinned beside
  the canvas on a second swipe, and its command bar records a timelapse.
  Settings, Sue Paint, Phones and Tablets sets what the two-finger swipe,
  pinch and rotation do.
- Sue Paint, File: every flat picture export (Export (Single Layer) and
  Save Duplicate) shows the export settings first: format, output size,
  resampling, color or grays, background, quality and effort. The next
  export starts where the last one left them.
- Sue Paint, File, Save Duplicate and Export (Single Layer) also write
  GIF, QOI, ICO and PPM, and Save As offers Photoshop Big Document and Photoshop Document with their
  layers.
- Sue Paint, File, Batch Convert Pictures: turn a folder of pictures into
  another type in the background, with a status per file, an output
  folder, a name pattern, and turn, mirror, brightness, contrast and
  saturation for every picture.
- Sue Paint, File, Export Animation, Audio writes the timeline's sound as
  WAV, FLAC or AIFF, with bits, sample rate, channels and normalizing.
- Sue Paint, File, Show in Folder shows the canvas's file in Explorer.
- Sue Paint, 3D: Tool Property for a 3D layer is laid out in sections
  (3D object, Camera, Light source, Outline, Body shape, Pose). Drag
  buttons move, turn and slide the object along the ground and turn,
  move and zoom the camera; set the object's angle, position and scale
  with presets, Put on the ground and resets; turn on Manga
  Perspective. Drawing figures gain male and female body types, a body
  shape chart (thin to fat, less to more muscle) for the whole body and
  each part, a head to body ratio that can follow the height,
  Initialize, and Register body shape as material. Each drag is one
  undo step.
- The Hub's Home on a first run: Start Something New offers each
  studio's kinds of work, one click from a new file, and Good to Know
  shows the command search with its key, opening files by dropping
  them, and Settings, so the page no longer has a blank lower half.
- Notices stay few: three at most (one on a phone, above the tab bar),
  with older ones folded behind them under a "2 more" button that
  unfolds them. They never cover a dialog: they wait under it with
  their time stopped, and the Hub leaves room to scroll past them.
- Sue Writer's binder: press F2 to rename the chosen item (the whole
  name is chosen, so typing replaces it) and Delete to move it to the
  Trash; the right-click menu shows each command's key. Items left out
  of the export say so on their row, and a row's tooltip shows its
  synopsis.
- Sue Writer's corkboard, outliner and inspector: Enter opens the card
  or row that has the keyboard; an empty folder says what to do and
  offers New Document; the synopsis and notes fields grow as you write.
- Sue Writer's binder: the up and down arrows walk its rows and show
  each one, and F2 renames a document also after a click has put you
  in its text. The inspector names its Label and Status lists and shows
  the label's color.
- Settings, Appearance, Icons: choose an icon pack, see every icon it
  draws on a sheet, install one from a folder or a .zip, remove one,
  replace single icons with your own SVG files, and export Sue's own
  icons as a template to start a pack from. Changes show at once, and the
  chosen pack is back when Sue starts.
- Settings, Keyboard Shortcuts lists every command of Sue Paint and Sue
  Writer grouped as their menus are, plus Sue Paint's tools, and any of
  them can get a key, not only those that ship with one. Search finds a
  command by its name or its key. A key that two commands hold is marked
  on both rows, with a button to take it from the other one.
- Sue Paint: Layout Styles. Window, Layout Style (and Settings) chooses
  which design Sue Paint's workspace follows. "Clip Studio", the default,
  lays the palettes out as Clip Studio Paint does: Sub Tool, Tool
  Property and Brush Size as three palettes over the six color palettes,
  the Timeline folded under the canvas, Material in the strip. "Sue
  Paint" is listed for later. Each style keeps its own layout and
  workspaces.
- Sue Paint: each palette's menu, at the top left of its header and on
  floating palettes too, holds the palette's own commands and ends with
  Hide (name) Palette. Floating palettes roll up on a double-click; strip
  icons can open their palettes as tabs or as pop-ups; the row under the
  canvas folds into icons or closes with its arrows.
- Sue Paint: workspaces keep the command bar's buttons too; Window,
  Workspace checks the one in use, offers Reload, and ships the
  Illustration and Animation workspaces. The layout and workspace files
  are described for people who share them
  (`docs/paint-workspace-files.md`).

- Sue Paint: every tool that shares its letter with others (Pen and
  Pencil on P, Brush, Airbrush and Decoration on B, Fill and Gradient on
  G, Figure, Frame Border and Ruler on U, Text and Balloon on T) has a
  command of its own, such as Pencil Tool, that the command palette
  finds and Settings can give a key of its own.
- Sue Paint: Manage Fonts shows Sue's font list, the one every font menu
  of Sue offers, with a search, each family drawn in its own font, and its
  faces and a sample line; Pose Scanner (Scan Pose from Image) runs from
  the command palette and makes a 3D drawing figure first when none is
  picked. Both join the File menu with the menu work of this release.
- Sue Paint: Edit, Copy Vectors as SVG puts the lines of the vector
  layer (only the ones the Operation tool picked, when it picked some) on
  the clipboard as SVG code, for any program that draws vectors.
- Sue Paint: Ctrl+B (Switch Using Layer Color) shows the current
  layer in its layer color (blue unless Layer Property says otherwise) and
  back in its own colors on the next press, for tinting a sketch.
- Sue Paint: Select, Selection from Layer, Select Overlapping Area keeps
  only the part of the selection where the current layer has something
  drawn.
- Sue Paint's Select menu has Select Overlapping Vectors and Select
  Vectors Within Area: on a vector layer they pick the lines the selected
  area touches, or holds whole, for the Object tool, which then moves or
  deletes them.
- Sue Paint's View menu has Safety Margin (a line inside a page's trim
  that the art you must keep stays within), Show Vector Paths (the paths
  of vector lines on the selected layers or on every vector layer, with
  their end points or every control point), Show Playback FPS (the frame
  rate the canvas really shows while the timeline plays) and, under
  Snap, Toggle Special Ruler Snapping (Ctrl+4: the picture's special,
  perspective and symmetrical rulers stop snapping, as one step undo
  takes back).
- Sue Paint: Webtoon Reading Direction, Right to Left or Left to Right,
  from the command palette (a key can be given in Settings). The choice
  is saved with the comic and undoes like any change; until it is made
  it follows the binding. The Page Manager lays a webtoon's columns out
  by it once its webtoon view arrives.
- Sue Paint can draw with its new brush engine: write
  `brush_engine = "new"` under `[sue_paint]` in your settings file and
  the Pen and Pencil sub tools with a round tip draw through it. The
  stroke is laid on its own threads while the pen moves, shown as it
  grows, ends as thin as the pen ended it, and goes into the layer as
  one undo step; every packet of the pen keeps its own pressure. Until
  the rest of the tools move over, strokes it cannot draw yet (with a
  selection, on a locked, masked or vector layer, along rulers, with
  Shift) use the brush engine as before, and it draws no paper grain.
- Sue Paint has the Glow Dodge and Add (Glow) blend modes: soft paint
  in them glows brighter than in Color Dodge and Add, as a rim light
  wants. The blend mode list follows Clip Studio Paint's order, and
  Luminosity reads Brightness.
- Sue Paint's Liquify has seven modes: Push, Expand, Pinch, Twirl
  clockwise and counterclockwise, Push left and Push right, picked from
  a Mode list in Tool Property.
- Auto Select has a third sub tool, Refer Reference Layers.
- Sue Writer opens CSV and TSV files: each becomes a document holding
  the table, after one question, whether the first row is a heading row.
  Table, Convert, Table from File puts such a table at the caret, and
  Export Table As writes the table the caret is in as CSV or TSV. Cells
  keep their text as the file wrote it (007 stays 007).
- Sue Writer's Export dialog tidies plain text: line endings (LF or CRLF,
  the system's by default), spaces at line ends dropped, and tabs as a
  number of spaces. Markdown takes the line endings only, since two
  spaces end a line there and tabs carry its lists.
- Sue Writer's menus follow the skeleton every studio shares: File has
  Open, Save, Save As (Ctrl+Shift+S), Settings and Quit Sue; Edit has
  Cut, Copy, Paste and Select All; Help has Check for Updates and About
  Sue Writer.
- `SUE_HOME`: set it to a folder and Sue keeps its settings, data and
  caches there instead of the system's usual places, for a portable copy
  or a test run that leaves your own settings alone.
- `sue --snapshot <dir>` takes `--scale <n>` (pixels per point, as on a
  display set to 150 % or 200 %), `--preset <id>` (a theme preset) and
  `--profile <dir>`, and `sue --snapshot-compare <before> <after>` counts,
  scene by scene, the pixels that differ between two snapshot folders, so a
  change to how Sue looks can be checked against the scenes it was meant to
  touch.
- `sue --gallery` opens Sue with a Gallery under Tools in the Hub: every
  color, size, radius, shadow and control of Sue's design system on one
  page, live, in the theme you use and in each density, for whoever
  styles or reviews Sue's interface. A plain run does not list it.
- Sue Paint saves pictures as ICO (Windows icons, at most 256 by 256
  pixels) and PPM too: both are in the "save as type" list of every
  picture export. A PPM holds no transparency, so the picture is laid
  over white, as for a JPEG.
- `sue-cli clip dump <file>` prints what a Clip Studio file holds (its
  chunks, what each stored bitmap is made of, and every table with its
  `CREATE` text, row count and rows), and `sue-cli clip diff <before>
  <after>` prints what differs between two such files. For people
  working on the converter; neither changes a file.
- Every Sue Paint command can be given a key, not only the ones that
  come with one: each filter, layer, selection, view, window and
  animation command, and the light table and cel commands of their
  palettes. A key for one without a default goes in Settings, Keymaps,
  Sue Paint, as the command's name and its key
  (`sue_paint_keys.custom`, for example `layer.merge_visible=Ctrl+M`).
  Keyboard Shortcuts (Help) lists every command that has a key, in the
  order of the menus.
- Every Sue Writer command can be given a key, not only the ones that
  come with one: each paragraph style, each export format, line spacing,
  the table edits, the review and project commands. Keyboard Shortcuts
  (Help) lists them all, and a key for one without a default goes in
  Settings, Keymaps, Sue Writer (`sue_writer_keys.custom`).
- The Sue menu and the menus along the top answer the keyboard: Up and
  Down walk the items, Home and End jump to the first and the last,
  Right and Left open and leave a nested menu (on the menu bar they go
  to the menu beside), Enter or Space runs the item, Escape closes, and
  typing the start of an item's name goes to it. A menu taller than the
  window scrolls (with the wheel, by resting the pointer on the arrow at
  its end, or by itself to follow the keys) instead of being cut off.
- Every color wheel can show a triangle instead of the square: the
  small button at the wheel's bottom right switches between a square of
  saturation and value (HSV) and a triangle between the hue, white and
  black (HLS), and the numbers under the wheel follow it.
- Sue Paint: Edit, Tonal Correction, Grayscale turns the current layer,
  and every other layer picked with it, into grays of the same
  brightness in one step, transparency kept; with a selection only the
  selected area.
- Sue Paint's command palette offers the help pages on the web that the
  start page's Help button linked to: Basic Tips, Using Sue Paint
  (Online), Frequently Asked Questions, Contact, and Feedback and
  Requests. Each opens in your browser, and each can be given a key in
  Settings.
- Sue Paint renames an animation folder's cels 1, 2, 3 in the order
  the timeline shows them (Rename in Timeline Order) or in the order of
  the layers (Rename in Layer Order), as one undo step; both are in the
  command palette until the Animation menu lists them.
- Sue Paint: a layer folder inside an animation folder is a cel of its
  own (a folder cel) and shows and hides as a whole on the timeline,
  onion skin included. A new cel made after a folder cel copies its
  folders and layers, empty, and a cel made between two others is named
  after the one before it (1a, 1b) and sits right above it.
- Sue Paint opens Photoshop documents with 16 bits a channel (rounded
  to 8 bits) and documents whose channels are zip compressed; before,
  both were refused.
- Sue Paint: Color Settings opens on a double click of the main or sub
  color or of a swatch (and from the command palette): a wheel, the new
  color beside the current one, the hex code, and HSV, RGB, CMYK and Lab
  numbers. The main and sub color circles under the Color Wheel and in
  the tool strip open it too. The Color Slider palette switches between
  HSV, RGB and CMYK, and each slider's track shows the colors it gives.
- Sue Paint's color sets: a new set asks for its name and starts as
  empty cells to fill; colors take names (Change Color Name); deleting a
  color leaves its cell empty; Edit Color Sets renames, duplicates,
  deletes and reorders sets (drag a set by its grip, or Alt and Up or
  Down) and adds back any of Sue's standard sets. Clip Studio Paint
  color sets (`.cls`) import, and an exported GIMP palette keeps names
  and empty cells, so a shared set arrives as it was arranged. Deleting
  a set that holds colors asks first.
- Sue Paint: Edit, Pick Screen Color and Hide Windows and Pick Screen
  Color (Windows). The next click anywhere on any screen, also outside
  Sue, takes the color there as the drawing color; a label by the
  pointer shows it as R, G and B, and a right click or Esc cancels. The
  second one hides Sue's windows while it waits.
- Sue Paint: Edit, Colorize. Paint a stroke of each color on a layer and
  Colorize fills the areas the line art closes from them, on a new layer
  under the line art, here on your computer.
- Sue Paint: Gradient Map has stops: as many as 16, each with its place,
  color (its own, or the main or sub color), opacity, and a mixing rate
  curve; click the bar to add one and drag it to move it. Gradients come
  in sets you can add to, duplicate and delete from, kept as files you
  can share (docs/gradient-sets.md).
- Sue Paint: Level Correction works on RGB, or on red, green or blue
  alone, as a filter and as a correction layer.
- Sue Paint: Filter, Distort, Curved Surface and Filter, Effect, Artistic
  (lines and flat colors with Clip Studio Paint's nine settings).
- Sue Paint: Radial Blur and Zoom Blur turn round a center you put with a
  click on a small picture of the layer; Perlin Noise has Scale,
  Amplitude, Attenuation, Repetition and Offset X and Y; Smart Smoothing
  has Weak, Medium and Strong and Remove Noise.
- Sue Paint, File, New, Animation: the overflow frame takes an Offset X
  and an Offset Y, moving the output frame from its reference point.
- Sue Paint: an animation's output frame is drawn on the canvas, named
  under its lower left corner, with its title-safe area when that is on.
- Sue Paint, Timeline palette menu: Show Palette Color, Show Palette
  Color on Clips. On (as it starts), each track's clips carry its
  layer's palette color: a band along a layer's clip, the line under an
  animation folder's cels.
- Sue Paint, Timeline: a right click on the frames offers Thumbnail
  Size, as Clip Studio Paint's does.
- Sue Paint, Tool Property: the Zoom tool sets what a click does and
  what a drag does (zoom as it goes, zoom to the area dragged out, or
  nothing). Object sets what a press on a layer's clear part does (move
  the layer, pick the layer painted there, nothing) and which things it
  picks. Select layer has an Exclude row (draft, text, paper and locked
  layers). Light table sets its drag (move or turn) and its click
  (nothing, or put the layers back); Edit timeline its click (next or
  previous frame) and its drag (step through the frames, or nothing).
- Sue Paint, Move layer: it can move the current layer's tone dots
  (its paint stays) or the grid, and with "Move layers in the selection"
  every layer painted inside the selection moves whole. Each move is one
  undo step.
- Sue Paint, Eyedropper: Obtain Display Color has an Exclude row, so a
  draft or a locked layer over the colors can be looked past; Obtain
  Layer Color shows Refer multiple with its layers and Exclude row.
- Sue Paint, Lasso fill: a Blending mode row; the fill mixes with the
  paint under it as it says.
- Sue Paint, transforms: Tool Property shows the transform while it is
  open (Reset, the flips, Cancel and OK, the mode, the centre of
  rotation, Keep original image, the scale across and down and the angle
  as numbers, the position) and an Interpolation choice: hard edges,
  smooth, or sharp and smooth (bicubic).
- Sue Paint, Change Canvas Size: the new canvas shows on the canvas
  while the dialog is open, with a handle at each corner and side; drag
  them to set the size, or inside the box to place the picture in it.
- Sue Paint: tools, sub tools and colors drag straight onto the Command
  Bar or Quick Access, from the Tool palette, the Sub Tool palette, a
  color set and Color History; each becomes a button that picks it.

### Changed

- Sue Paint, Timeline: in-between marks sit in the label strip at the
  top of the track, with the track labels, not under the cels; with
  Range off, a track label's frame count stays in the dialog, grayed.
- Sue Paint: a stroke on a cel in an animation folder whose keyframes
  move it, or in a 2D camera folder the canvas is shown through, lands
  where the cel shows at that frame, and shows there as you draw.
- Sue Paint: every built-in brush was tuned to paint the way its name
  promises. Pencils, crayons, pastels and chalk catch the paper's grain
  (crayon and chalk skip its valleys even when pressed hard); the
  watercolor brushes are transparent with their paint pooled in a darker
  edge; gouache covers as fully as you press and mixes with what is
  under it; oil paint drags the color it picks up; the brush pen tapers
  to a clean point at both ends, with a mouse too; the flat marker and
  calligraphy pen have flat tips; markers lay even, slightly see-through
  ink; the spray lays a puff of fine drops, even with a tap; pointillism
  lays small dots over a band. A brush you changed keeps its paper and
  how it mixes when you change its size.
- Sue Paint, Animation: Edit Timeline is called Change Frame Rate, as in
  Clip Studio Paint; Create Folder and Insert Layer on a cel makes the
  folder the cel, named after it, so a color layer beside the lines shows
  and hides with them; Add Keyframe with the 2D camera picked keys the
  camera.

- Sue Paint wears the theme you pick in Settings, Appearance, as the Hub
  and Sue Writer do: in Paper its menus, command bar, palettes, Tool
  Property, dialogs, canvas surround, timeline and status are light, in
  Void and Graphite dark. It used to keep its own Gray in every theme.
  Gray is still there for Sue Paint alone (Settings, Sue Paint, Theme).
  The opacity and blend line of a chosen layer row, the size under the
  chosen Brush Size and the key of the chosen sub tool are easier to
  read, and in light themes a list that runs on fades out cleanly instead of
  showing a gray line along its edge.
- Sue Paint: every brush now paints with the new brush engine: the
  airbrushes, the watercolor and oil brushes that mix with the picture,
  the textured pencils, the sprays and every Decoration brush, not only
  the pens. What you see while drawing is what stays, symmetry's copies,
  the selection and locked transparent pixels included, and Undo takes a
  stroke back exactly. The figure tools and the focus and speed lines
  paint with it too.
- Sue Paint: a new line on a vector layer is kept as a line of the brush
  engine, so it paints again to the very pixels it was drawn with when
  the layer is redrawn.
- Sue Paint: ribbon brushes (Film strip, Rope, Checkered band, Stitched
  ribbon, Lace ribbon) bend one band along the whole stroke again.
- Sue Paint: Flick into a point carries a quick stroke on along the way
  the line was going and narrows it smoothly to a point, for a pen and a
  mouse alike; a straight line or a line along a ruler does not flick.
- Sue Paint: post correction smooths a shaky line more at its higher
  levels, and still keeps its corners and its ends where they were.
- Sue Paint: a pen's tilt turns and mirrors with the view.
- Sue Paint: the sample strokes in the Sub Tool palette and under Tool
  Property are painted by the brush engine with each sub tool's whole
  brush, so a spray, a Decoration brush or a textured pencil shows there
  as it paints on the canvas.
- Sue Paint paints with its new brush engine. Every brush whose tip is
  round (the pens, the pencils, the hard eraser and more) draws through
  it, on a layer, on a layer's mask, inside a selection, with Lock
  Transparent Pixels, with the symmetrical ruler, along rulers and the
  grid, as Shift's straight line, with flicks, post correction and Smart
  Shape. A stroke ends as thin as the pen ended it, never with a blob,
  and what shows while drawing is what stays. The `brush_engine` setting
  is gone. Brushes that dab (build-up, mixing, picture tips) and the
  lines of vector layers still draw as before.
- Layer masks hold gray pixels now: a new mask is gray, and a mask made
  by an older Sue turns gray when its picture opens, showing the same and
  leaving the picture unchanged (nothing to undo, nothing to save).
- The Blend tool works on a layer's mask while Edit Mask is on, so a
  mask's edge can be softened with Blur.

- Sue Paint: in an animation, Fill, Close and fill, Auto Select and
  Shrink selection look only at the cels of the frame shown, and a
  folder set as the reference layer (an animation folder, say) is what
  they refer to as the reference.
- Sue Paint: while a layer's mask is edited, Fill, Close and fill,
  lasso fill, Gradient and Edit, Fill write to the mask: any color shows
  the layer, the transparent color hides it.
- Sue Paint: Fill, Gradient and Edit, Fill with the transparent color
  clear what they cover instead of painting the drawing color.
- Sue Paint: Window, Canvas, New Window adds the second view as a tab and
  leaves the canvases tabbed or tiled as they were, as Clip Studio Paint
  does; it no longer tiles them. The canvas tabs, the status strip and
  the scroll bars use Sue's own tabs, fields and buttons, with tooltips
  that name each button and its keys; a scroll bar also moves with the
  arrow keys once it has the keyboard. A picture open in two tabs no
  longer shows its second tab as changed.
- Sue Paint's dialogs are as tall as what they hold, on the shared
  controls with focus rings and tooltips.
- Sue Paint: a floating palette has a slim header in place of a window
  title bar: its name and menu, and buttons to roll it up to the
  header, dock it again and hide it. Dragging the header moves it, and
  over the dock docks it. Tabs can be dragged along a header to reorder
  them, and the palette menus, palette tabs and the buttons that hide or
  fold a side use Sue's shared menus, icons and focus rings.

- Sue Paint, Edit, Change Image Resolution resamples with the same
  bicubic resampler as every export, so a picture made larger keeps
  crisper edges and one made smaller stays clean at its transparent edges.
- Sue Writer's toolbar, status bar and find bar use Sue's own icons
  and controls: Bold, Italic, Underline, the alignments, the lists and
  the indents are icon buttons that light up while they are on, the
  paragraph style and the size are dropdowns, the font box opens a
  search over your fonts, each shown in its own face, and Highlight
  opens a small list of colors. The text color is a letter A over a
  bar of the color, and opens a color wheel. Every button names itself
  and its keys in its tooltip, keys you change in Settings included,
  and Tab reaches each one with a focus ring; the find bar's boxes name
  themselves too. After a font or a size is picked, the keys go back to
  the text. The edges of the binder and the inspector can be moved
  with the arrow keys too, and a double click puts them back.
  Composition mode writes on your theme's page.
- Sue Writer's binder, outliner, corkboard, inspector and comments are
  drawn with Sue's shared controls and icons, so they follow the theme
  (the corkboard's cards were paper colored in every theme) and an icon
  pack changes their icons too. Every button names its key in its
  tooltip, and the keyboard shows where it is.
- Sue Writer's dialogs (New Project, Export, Project Settings, Link,
  footnotes and endnotes, Insert Table, Header and Footer, Table of
  Contents, comments, Writing Statistics, Keyboard Shortcuts, About)
  are drawn like every dialog of Sue: the buttons always stand in the
  same order with the one that accepts first, Enter accepts, Escape
  cancels, and every field, list and check box is Sue's own, with a
  focus ring when it is reached with Tab. Project Settings sorts its
  rows under Page, Fonts and Targets, and picks the orientation from a
  pair of segments.
- Sue Writer's start page shows the presets for long work (Novel,
  Screenplay and the others) as pages like the templates, in place of
  a list folded into a button; every page names itself and says what
  it is for when the pointer rests on it, and can be reached with Tab
  and opened with Enter.
- Sue Writer on a phone or a tablet: the buttons of the top bar draw
  Sue's icons, so an icon pack changes them too, and pressing and
  holding one shows its name and its keys.
- The rich text editor (Sue Writer and every studio that writes) marks
  its pages in the theme's colors: the selection and its handles, the
  wave under a misspelled word, tracked insertions and deletions, the
  words a comment or a note is on, and the shadow under a page. Each is
  made to read on the paper shown, light or dark. In Sue's monochrome
  themes a tracked insertion is underlined in the text color and a
  deletion struck through in the softer one. The spelling menu is Sue's
  own menu, and the Cut, Copy, Paste and Select All bar over a finger's
  selection has touch-sized buttons whose tips name their keys.
- Settings is regrouped: General (with updates), Language, Appearance,
  Display and Performance, Sound, Files, a page for each studio, Keyboard
  Shortcuts, Extensions and Advanced. Rows most people never need wait
  under closed titles, Sue Paint's custom colors show only while its theme
  is Custom, and settings say what they do in plain words ("Performance",
  "Button and field corners", "Largest file to open") instead of the
  settings file's names. The MCP page that only said "not yet available"
  is gone.
- Sue Paint's File, Preferences opens Settings on the Sue Paint page
  instead of a copy of Clip Studio Paint's dialog with 125 options that did
  nothing. Typing a Clip Studio option's name in the Settings filter finds
  Sue's setting. Studio Mode's keys T1 to T7 are picked from a list of
  commands instead of typed as command names.
- Sue Paint's menus follow Clip Studio Paint's order and read in Title
  Case. File puts the exports before Import, then the settings, Manage
  Fonts and Pen Pressure Settings; Import has Pose Scanner. Animation
  starts with New Animation Layer, lists Play/Stop and each frame move
  once, and Edit Track has Rename in Timeline Order, Rename in Layer
  Order and Select Previous and Next Cel. Window names each palette as
  the palette's own title does (Sub Tool, Tool Property, Layer Property,
  Auto Action, Information), in groups, and Window, Canvas lists the
  open canvases with a check on the current one. Help adds the online
  guide, Tips, the FAQ, Contact and Feedback. Layer Settings has Switch
  Using Layer Color, Story the Webtoon Reading Direction, and View's
  first submenu is Rotate/Flip.
- Sue Paint: Edit, Paste to Shown Position answers to Ctrl+Shift+V, as
  in Clip Studio Paint (it had no key).
- The Hub is a workspace of places: a rail (a tab bar on a phone) with
  Home and Files. Home has New and Open, a rounded card per studio with a
  round pin, Jump Back In with pictures of your newest work, and Your
  Work buttons (Recent, Projects, Unsaved Work, Favorites, Folder) that
  open Files already sorted. Files shows every studio's work as cards with
  Recover and Discard on kept work, and its menu rebuilds thumbnails and
  forgets files that are gone. Over the Hub the top bar has a search
  field for commands and buttons for Transfers and Settings; the arrow
  keys walk the Hub.
- Sue Paint opens on its canvas. With no canvas open it keeps its menus
  and palettes and shows New and Open where the canvas goes; on a phone
  or tablet New opens the New canvas page. Its materials are the Hub's
  **Materials** place, whose menu finds them again, draws their pictures
  again and shows or moves their folder. File, Back to the Hub (and the
  back arrow on a phone) goes to the Hub, where your work is in Files.
  The Help menu now also links to the basic tips, this guide online,
  frequently asked questions, contact and feedback.
- The start pages draw Sue's icons and have rounded corners.
- The Sue menu's Layout is now called **Interface**. Inside a studio the
  Sue menu leaves out File and Project (the studio's own File menu opens
  and saves), and Language and "Open ... at Launch" left it for Settings.
  Command Palette shows its key in the key column, and no key where the
  studio you are in keeps it.
- What Sue tells you (a file saved, something that failed) shows as
  notices that stack at the bottom of the page, with a button that closes
  each; a saved file's has **Show in Folder**.
- The question about unsaved work when quitting, and Settings on a
  computer or a tablet, use Sue's own dialog: the same title, close
  button, buttons, `Enter` and `Escape` as every other dialog.
- Sue Paint saves a picture in a Sue project (`.sue`) by default;
  Clip Studio Paint's `.clip` is opened and exported. A canvas opened
  from a `.clip` asks on its first Save whether to export back to that
  file or keep working in a Sue project beside it, and File, Export Back
  to the Same .clip writes it there in one step. A canvas opened from a
  PNG, JPEG or other picture saves back in its format, and asks first
  when its layers would be merged. The window title names the file Save
  writes. A `.clip` opens with masks, paper, gray layers, folder blend
  modes and pixels off the canvas kept, and a layer you did not change
  goes back into the file exactly as it was, with everything Sue does
  not show yet; the status bar says what did not convert exactly.
- In Sue Paint a new layer made (or pasted) with a folder picked goes in
  that folder, on top of what it holds, and one made with a layer in a
  folder picked stays in that folder; Duplicate Layer on a folder copies
  everything in it (an animation folder with its track), and a copied
  layer keeps a copy of its mask.
- Merge Down and Merge Selected Layers bake masks and layer effects into
  the merged pixels, and a folder picked among the layers merges with
  all it holds.
- Liquify is a tool of its own with one sub tool, after Blend; J picks
  Blend, and J again Liquify. The Fill tool's sub tools follow Clip
  Studio Paint Ver. 4's order, with Lasso fill among them instead of
  under Figure.
- Sue Paint's sub tools come in Clip Studio Paint Ver. 4's groups and
  order: the Pen tool's pens before its markers, the Brush tool's
  watercolor, thick paint and India ink brushes, the Sketch tool's
  pencils before its pastels.
- Two built-in pens have names of Sue's own: Real G-Pen is now Grainy
  G-pen and Milli pen is now Fineliner.
- Sue Writer's Compile is called Export (File, Export...), and "Include
  in Compile" reads "Include in Export". Project Settings moved to the
  Project menu, and Save as Template and the templates folder to File,
  Templates.
- A Sue project (`.sue`) with pictures is far smaller and the same on
  disk however it is saved: pixels are stored as 256 pixel tiles, an
  empty or single color tile costs a byte, a tile found twice (a duplicated
  layer, a held animation cel) is stored once, and the rest is
  compressed without loss. An empty A4 layer at 350 dpi took 47 MB and
  now takes a few bytes. Sue 0.0.75 and older cannot open such a file
  and say that it was saved by a newer Sue; projects without pictures
  are written as before.
- A picture you open with Open File (`Ctrl+O`), drop on the window or
  hand to Sue from the system now opens in Sue Paint as a new canvas,
  not in the Image Viewer. That includes GIF, TGA, QOI, ICO and the
  PPM family (PGM, PBM, PNM, PAM), which Sue Paint did not open before.
  Opening changes nothing in the file, and a canvas you have not
  touched is not asked about when you quit.
- A brush file (`.sut`, `.abr`, `.gbr`, `.gih`) dropped on Sue becomes
  sub tools in Sue Paint, and a sound file dropped while a canvas is in
  front goes on its timeline.
- Sue Paint's 3D controls (camera, light, shadow, shapes and body
  shape) are translated into German, French, Spanish, Italian,
  Brazilian Portuguese, Japanese, Simplified Chinese and Arabic.
- A pen on a tablet whose driver has Windows Ink turned off (WinTab):
  every point of a stroke now takes the pressure the pen had at that
  point. All the points drawn within one frame used to share the frame's
  last pressure, which stepped a line's width on fast strokes. The pen's
  tilt reaches Sue Paint's tilt settings on this route as well.
- For contributors: the tests that drive real frames through Sue moved
  out of `bins/sue/src/runtime.rs` into `bins/sue/src/runtime/tests/`,
  one file for each area, with shared helpers that find what to click
  by where it was drawn.
- Your settings file moves to format 7 the first time this version
  starts (the old one is kept as `default.suerice.v6.bak`). Everything
  you changed in Settings stays as you set it.
- A rounder, easier to read look: buttons and fields have corners of 6
  (they had 4) and windows and menus of 14 (they had 12), secondary text
  is lighter in Void, Graphite and Gray and darker in Paper so it still
  reads on a row under the pointer, and hairlines in Void and Graphite
  are a gray of their own instead of the hover color. A button or field
  that holds keyboard focus shows it with a thicker outline. Two new
  settings, Card radius (Layout) and Title size (Typography), join the
  ones you can tune. A radius or color you set yourself stays as it is.
- Duplicating a layer or a page no longer copies its pixels: the copy
  and the original share them until one of the two is painted on, so
  duplicating is instant and costs no memory, however large the picture.
- Sue Paint's entries in the command palette show the key each one
  has, Keyboard Shortcuts too, and New is named as in the File menu
  ("Sue Paint: New...").
- Window title bars, the color wheel's popup, the command palette and
  the font list follow the theme's spacing, corners and type sizes. The
  title bar's buttons light up smoothly under the pointer and tell a
  screen reader their names.
- Sue Paint: New Camera Folder makes an empty camera folder beside the
  picked layer, so a cel you are drawing stays in its animation folder,
  and a new animation folder is named "Folder 1", "Folder 2" and so on,
  as in Clip Studio Paint.
- Saving a project no longer stops your work: it runs in the background
  with its progress in Data Transfers, and writes only the parts of the
  picture that changed since the last save. Every saved project carries
  a small preview, which the Hub's cards show without opening the file.
- Unsaved work is kept the same way: after the first time, Sue adds only
  what changed to a journal beside the kept copy, so keeping it after a
  stroke takes a moment instead of writing the whole picture again. A
  crash in the middle loses at most the last change kept.
- Sue Paint: every filter dialog uses Sue's own sliders, switches and
  buttons, each with a focus ring and a tooltip, and is as tall as its
  settings. Filter, Blur, Smooth is called Smoothing, as in Clip Studio
  Paint, and Mesh Transformation names its step so in History.

- Settings and the update window are drawn with Sue's own controls:
  switches, dropdowns, sliders beside a field that types the number,
  search, key chips and buttons that all show where the keyboard is and
  name themselves (and their keys) when the pointer rests on them. On a
  phone or a tablet everything is finger sized, and a slider that has
  little room beside its name goes under it. Release Notes open in Sue's
  dialog and close with Escape.
- Settings, Appearance, Icons shows each icon set as a card with its
  own icons as a preview; choose one with a click or the arrow keys.
- Sue Paint, Fill tool: Refer Other Layers starts with draft layers left
  out, as Clip Studio Paint's does, so color lines on a draft layer stop
  no fill.
- Sue Paint, Merge Selected Layers: with one layer picked inside a
  folder cel, the whole cel is merged into one layer, so an auto action
  that merges a cel and steps to the next works on every cel.
- Sue Paint's default layout: the Sub Tool palette lists five sub tools
  on a 900 point high window and six on a 1080 one (it showed three),
  each on one line with its sample stroke and its name; the Color Wheel
  fills its palette with the main and sub color at its lower left and
  the drawing color's red, green and blue in a column at its right.
- Sue Paint: the Layer palette spreads its buttons evenly over their
  lines; Layer Property says No canvas in its middle when none is open.
- Paper: every piece of text draws at its full weight, so secondary
  text (a layer's 100 % Normal, captions, a field's unit) reads clearly.
- Notices take no clicks from what lies under them, only on their own
  buttons, and fade while a stroke or a drag passes over them; in Sue
  Paint they always stand in the canvas's view, never over a docked
  Timeline or a palette, even when the view is small or no canvas is
  open.
- Settings: an empty folder or device setting says in its field what
  empty means (Sue Paint's own folder, next to the source file).

### Fixed

- Sue Paint: oil paint and every mixing brush really mix. White oil
  dragged out of black lays a gray, carries the black on past the edge
  and lightens as it goes, as a loaded brush does; black over gray stays
  dark where pressed and mixes where light.
- Sue Paint: a mouse or a fast pen that reports places far apart draws
  smooth arcs through them, not straight pieces with a corner at each.
- Sue Paint: fast pen strokes end in a clean taper, never cut off, hooked
  back or wider than the line (a flick and the ending taper thin the
  line once, to one point; a short ending is made long enough to come
  to a point).
- Sue Paint: the canvas paper and the other papers read as natural grain
  at 100 % and 200 %, never as a grid of dots (oil and thick paint
  showed one).
- Sue Paint: the Timeline opens under the canvas 250 points tall, so
  its frames are no longer a thin strip, and keeps the height you drag
  it to; a layout kept with the old height takes the new one.
- Sue Paint: an export's progress notice sits on the canvas, never on
  the Timeline's frames or another palette under the canvas.
- Sue Paint: the Sub Tool palette shows whole rows (no row cut in half)
  and opens a little taller.
- Sue Paint: the Brush Size palette shows whole rows of sizes, never a
  row of dots cut through at its bottom.
- Sue Paint, Export Timelapse: Fit to specified length makes a video of
  that length however few strokes were recorded (three strokes fitted
  to 30 seconds made a 4 second video); its last second shows the
  finished picture.
- Sue Paint: the mask of a gradient, fill or tone layer can be painted
  while Edit Mask is on: pens, the eraser, Fill, Blend and the Gradient
  tool work on it as on a raster layer's mask.
- Sue Paint: the pen's twist (its turn about its own axis) turns and
  mirrors with a turned or flipped view, as its tilt already did.
- Sue Paint: a .clip with folders, animation folders or a camera folder
  saved by Sue opens in Clip Studio Paint again (it closed Clip Studio),
  and the paper shows its color there instead of a clear canvas.
- Sue Paint: Export as .psd keeps fill, gradient and image material
  layers, drawn as they look; they used to be left out.
- Sue Paint, pens with Anti-aliasing None: the thin end of a tapered
  line is solid pixels too, not a few lighter ones.
- Sue Paint, Animation: a camera, or a layer or folder with keyframes on,
  stays picked from frame to frame, so the Object tool keys it on each
  (before, going to another frame picked the cel shown); the playback
  range's markers on the Timeline's ruler can be dragged again (the ruler
  took the pointer from them).
- Sue Paint, Layer palette: a drag on a layer's opacity slider is one
  undo step, not two.

- Sue Paint: a new correction layer and the setting its dialog gave
  it are one undo step; one Ctrl+Z takes the new layer away instead of
  leaving it with its first setting.
- Sue Paint, New: a registered canvas preset keeps the paper color and
  Record timelapse too.
- Sue Paint: a layer folder's mask takes the pen, the eraser, Fill
  and the Blend tool while it is edited, as a raster layer's mask does
  (strokes used to be refused with "pick a layer in it to draw on").
- Sue Paint, Layer palette: a double click on a layer's name selects
  the whole name for typing over, and Enter, Tab or a click elsewhere
  keeps the new name (the field used to hold the keys for good, so the
  name never changed). Renaming an Auto Action ends the same way.
- Sue Paint, Rotate: Tool Property shows the Snap angle check box and
  its step, so the view can turn in steps without holding Shift (the
  setting was kept but had no row).
- Sue Paint: a new layer mask is what the tools draw on next, as in
  Clip Studio Paint, so painting with transparent hides at once instead
  of erasing the layer's own pixels.
- Sue Paint, Timeline: drawing on a frame that shows a folder cel goes on
  a layer of that folder; Create Folder and Insert Layer on a cel makes
  the folder the cel (its name and frames); Zoom In no longer zooms out
  a timeline that fits its frames; with a 2D camera folder picked, moving
  the playhead keeps the camera picked; a track with keyframes on reads
  "Name : Transform".
- Sue Paint: a fast mouse stroke no longer ends in a small kink at its
  tip, and a flick no longer bends off the way the stroke was going.
- Sue Paint: masks of older files become gray masks as the file opens,
  once, instead of being looked at every frame; the picture stays as
  unchanged as it was saved.
- Sue Paint: Edit, Delete while a layer's mask is edited hides on the
  mask and leaves the layer's pixels as they were.
- A dialog keeps its place while what it holds grows or shrinks: a
  row added to a list no longer moves the buttons under the pointer.
  Dialogs that drew their own OK and Cancel (Gradient Map, Color
  Settings, Colorize) are as tall as what they hold again, and Edit
  Color Sets no longer covers the window.
- Fills, gradients and Edit, Fill reach a layer mask while it is
  edited.
- On a phone, Sue Writer's find bar shows Replace beside the field.
- A layer with keyframes on no longer takes brush or Blend strokes it
  would lose: Sue Paint says why and paints nothing.
- Exporting a PSD reads a layer mask wherever it sits, also a gray one.

- Sue Paint: Auto Select with a selection already there is no longer
  cut down to that selection.
- Sue Paint, Ruler tool: with Shift held, the line shown while dragging
  a ruler now keeps to 45 degrees, as the ruler it lays does.
- Sue Paint's Navigator frames the part of the picture the canvas shows
  in the theme's own colors, and its buttons run the View commands, so
  they say their keys and follow keys you change.

- Sue Paint: a brush file let go on Sue Paint now lands at the end of
  the sub tool group shown, and is picked, instead of the tool's last
  group.
- Sue Paint: a layer folder with no blending mode set shows Through, as
  it draws, and its blend list offers Through; Layer Comps no longer turn
  such folders to Normal when shown again (comps kept by older Sue are
  read the same way).
- Sue Paint: Merge with Layer Below, Merge Selected Layers, Rasterize and
  Create Layer Mask work with a folder current instead of doing nothing,
  and Merge Selected Layers keeps a layer clipped to a layer that was not
  merged clipped to it.
- Sue Paint: deleting picked layer folders asks first, with "Do not show
  again".
- Sue Paint: picked layers drag together in the Layer palette, and
  Create Folder and Insert Layer puts every picked layer into one folder.
  The Layer palette has a Switch Using Layer Color button, and the marks
  of a row (lock, draft, effects, keyframes, layer colors) say what they
  are when the pointer rests on them. Layer, Layer Property brings the
  Layer Property palette forward.
- Sue Paint, Layer palette: a search that finds no layer says so; a
  right click on one of several picked layers keeps them all picked for
  its list; rows and mask thumbnails show a focus ring under Tab.
- Sue Paint: each palette shows its name once, on its tab in the
  palette's header, instead of a tab and a second title under it. In a
  narrow column the tabs no longer cut their names in the middle ("Color
  Wh"): when the names do not all fit, tabs show their icons and name
  themselves on hover, with the key that shows the palette.

- Sue Writer: in a new comment, a footnote or an endnote, Tab now
  leaves the text for the dialog's buttons (the comment field took the
  keys back at once). In Project Settings, the heading font's search
  keeps what you type (it emptied itself), and both font boxes look and
  work like Sue's other boxes; Escape closes their list first.
- Sue Writer: Undo after Insert Table takes the whole table away at
  once (it took three steps, and the first left the table behind).
- With line spacing above single, the highlight on words a comment or
  a note is on reached far below them, toward the next line. It now
  sits on the letters.
- Inserting a table, a table of contents or a picture into rich text,
  and Text to Table, is one step to undo. Undo used to take the table's
  place in the text away first and leave an empty table behind for a
  second undo.
- A settings file from before 0.0.8 that wore the Graphite, Paper or
  Gray theme kept that theme's old, harder to read secondary text after
  the update. It now takes the theme as it ships; colors you picked
  yourself stay. Sue Paint's Custom colors also start from today's Gray,
  with its readable secondary text.
- Recording a shortcut in Settings over Sue Paint no longer also runs the
  key in Sue Paint (recording R picked the Rotate tool).
- Sue Paint: every palette is a palette of its own. The Window menu
  opens Tool Property, Brush Size and each color palette as itself, no
  palette shows in two places, and picking a sub tool no longer switches
  the Sub Tool palette to Tool Property.
- Sue Paint: closing a palette hides it for good, also the X of a
  floating palette (which docked it again) and the palettes of the strip
  (which only folded back); Hide All Palettes hides every palette and
  shows them back exactly as they were, reading Show All Palettes
  meanwhile.
- Sue Paint: in a language other than English, the palette layout,
  workspaces and the menu bar's state are restored again, and the
  command bar keeps every button added (two or more ran into one line).
  Files written that way are read once and kept in English.

- Sue Paint's History names steps as the menus do: New Animation Folder
  and Convert to Drawing Color, and a duplicated layer or page is called
  "<name> Copy" with a capital, as in Clip Studio Paint. The help on the
  color palettes says that X switches between the main and sub color.
- Sue Paint's keys match its menus and Clip Studio Paint: Shift+Delete
  deletes outside the selection (it used to fill, while the menu showed
  it on Delete Outside Selection), Ctrl+Shift+Alt+K opens Shortcut
  Settings and Ctrl+Shift+Alt+Y Modifier Key Settings; the read-only key
  list keeps F1 and Alt+I.
- Sue Paint's History names the steps of Edit, Rotate/Flip Canvas as the
  menu does: Flip Horizontal, Flip Vertical and Rotate 180 Degrees, where
  it used to say "Flip Canvas" for both flips and "Rotate Canvas".
- Sue Paint: Flip Pose, Reset Pose, the preset poses and the Pose and
  Hand Scanners, given a key or run by an Auto Action, are off where there
  is no 3D drawing figure (or hand) to pose, instead of only saying so,
  and a pose number the figure does not have no longer resets its pose.
- In Sue Paint, X switches between the main and the sub color, as in
  Clip Studio Paint: the other color becomes the one you draw with and
  both keep their values. It used to swap the two colors. The arrow
  button beside the colors still swaps them.
- Sue Paint's Drawing Color to Transparent and Radial gradients start
  at the color you draw with. They always used the main color, even
  while the sub color was picked.
- The second line of a file's card no longer runs under its heart and
  details button.
- A Windows Ink pen whose packets reached Sue several at a time (while
  a frame was drawn) gave them all the newest packet's pressure and the
  same time; each now keeps its own, for the strokes of the new brush
  engine.
- Change Canvas Size, Crop and Change Image Resolution in Sue Paint left
  layer masks at their old size and place.
- A tone effect in Sue Paint drew a faint dot in every white cell, and
  dark grays never reached solid black.
- Sue Paint's Fill Area scaling spreads as many pixels under the lines
  as it says; without Close gap it reached one pixel further.
- Choosing which layers Fill and Auto Select refer to no longer turns
  Close and fill or Paint unpainted area into a plain fill.
- Add from downloads takes a Clip Studio Paint sub tool without a picture
  tip (a round pen, an airbrush) instead of saying the file has no brush,
  and each sub tool of a `.sut` gets only the tips its own settings name,
  not every tip in the file.
- Instant transitions and Animation speed (Settings, Motion) now reach
  the switches in Settings and on the start pages and everything else
  the interface toolkit animates by itself: they used to keep their own
  fixed time whatever the settings said.
- Sue Paint's pen strokes no longer end in a blob wider than the line
  with tablets whose pressure comes from the driver (Windows Ink turned
  off, X11, a browser): the stroke's last points keep the pressure the
  pen had as it lifted instead of taking full pressure, and letting go
  no longer paints one more point. A big brush lifted with a hook no
  longer leaves a scrap of the hook behind.
- Clicking a palette icon in the strips beside Sue Paint's canvas works
  again. The handle for dragging an icon out of the strip lay on top of
  the icon and swallowed the click, so a collapsed palette could not be
  opened that way.
- The color wheel in Sue Paint looks clean at any size. egui does not
  antialias meshes, so the hue ring now fades out over its inner and outer
  edges, and the saturation and value square gets a mesh as fine as the
  wheel is large. Before, the ring was jagged and the square showed a grid.
- Pictures shown smaller than their real size stay smooth. Sue Paint's
  canvas reads the picture's texture through its mip levels, so each screen
  pixel shows the average of the picture pixels under it, not one sample.
  Thin lines used to look broken and uneven in weight, and crossings filled
  in. Zoomed-in pixels look as before: the nearest filter still
  draws them.
- Smart Shape figures can be reshaped before the pen comes up. Once a
  stroke has turned into a clean line or shape, keep dragging and it moves
  along, as in Clip Studio Paint: a line stretches and swings from its start
  and a closed shape rotates and scales about its middle. Lifting keeps the
  result, and undo still takes it back in one step.
- Undo, Redo, Open, Save and Quit show in a studio's menus the keys they
  really have: change one in Settings (Keymaps) and the menu follows, as
  it already did for the studio's own commands.
- Sue Paint's Edit menu no longer shows Shift+Del beside Delete Outside
  Selection: that key fills. The item shows the key you give it in
  Settings.
- Swap Main and Sub Color, Drawing or Transparent Color, Smaller Brush
  and Bigger Brush do their work when Auto Actions or Studio Mode's keys
  run them, as their keys always did.
- Sue Writer's entries in the command palette name the studio once
  ("Sue Writer: New Project..."), not twice.
- Ctrl+F12 inserts a table in Sue Writer, as its Table menu always said.
- The response curve graph (pen pressure and the like) moves the point
  you pressed on even when the hand moves quickly, instead of adding a
  second point beside it.
- The opacity bar's handle shows on light themes too.
- Sue Paint's Help, Sue Paint Guide and Help, Check for Updates open
  before a canvas is, instead of staying grayed.
- Undoing Assign Animation Cel, Add Keyframe or Delete Keyframe in Sue
  Paint names the step after the menu item, in your language, instead
  of "Specify Cel" or "Delete Key".
- Reverse Layers Vertically on Sue Paint's light table turns the
  table's layers round; it used to leave them as they were.
- Sue Paint's Story menu grays out what cannot work on the page shown:
  First and Previous Page on the first page, Next and Last Page on the
  last, Delete Page on a story's only page, Combine Pages on a page that
  faces none, Split Pages on a page that is no spread, and Change Page
  Settings and Export All Pages on a picture that is no story. Before,
  they looked ready and did nothing or only said why.
- Add Page, Insert Page and Duplicate Page on a picture that is no story
  yet are one undo step: one Ctrl+Z leaves the picture as it was,
  instead of a story of one page.
- Sue Paint: Edit, Rotate/Flip Canvas, Flip Horizontal, Flip Vertical
  and Rotate 180 Degrees turn layer masks and vector lines with the
  picture; before, a mask stayed where it was and no longer covered its
  layer.
- Sue Paint: OK and Cancel no longer fall off the bottom of the Drop
  Shadow, Focus Lines and Speed Lines dialogs.

- An icon pack that leaves out the optional filled twins (of star,
  heart, eye and lock) no longer reads "4 things could not be read".
  Its card says plainly that Sue's own twins show for the on state;
  only files that really could not be read are counted, and listed on
  a click. Remove on a pack's card asks again if anything else was
  pressed after the first click.
- A setting whose value is no longer one of its choices (a sound
  device that was unplugged) still opens its list in Settings, so
  another can be picked.
- Sue Paint's Quick Access, popped out of the palette strip, is as tall
  as its set when the window has the room, so Set 1's last button
  (Quick Access Settings) is no longer hidden below its edge; in a
  shorter window the set scrolls and its scroll bar stays in sight.
- Sue Paint's Sub Tool list scrolls to the sub tool chosen (by a key, a
  command or another tool), and its scroll bar shows when the list
  holds more than fits.
- The path of a selection being drawn (Lasso, Lasso fill, Shrink
  selection and polyline selections) is a dark line on a light rim, so
  it reads on white paper, black ink and every color between, whatever
  the theme.
- Sue Paint, workspaces: Register Workspace keeps the keyboard
  shortcuts and the unit of lengths too, and says what it keeps; picking
  the workspace again sets them back. Its name field takes the keys at
  once, and Enter registers.
- Sue Paint: a double click on a floating palette's title rolls it up
  and down; a narrow floating palette (the tools, Tool Sliders) keeps
  its close button inside its window, and a floating tool palette has a
  header of its own, so its buttons no longer cover the first tools.
- Sue Paint: folded icons keep the groups of their tabs, with a line
  between one group and the next, and every icon opens its palette
  when both sides are folded.
- Sue Paint, Command Bar and Quick Access: a button let go over the
  middle of another goes into that button's group.
- Sue Paint, Information palette: Show Canvas Information in its menu,
  so the palette can be emptied.
- Sue Paint: a new animation lists every layer on the timeline, the
  paper too, so it can be locked or hidden there; a layer made or
  dragged out of an animation folder later gets its track at once, in
  the same undo step.
- Sue Paint: a cel put in a folder of its own (Create Folder and Insert
  Layer, or dragged onto New Layer Folder) stays the cel: the folder
  takes its name and its frames on the timeline.
- Sue Paint: Merge Selected Layers on a folder cel keeps it the cel on
  the timeline, on the frames it showed.
- Sue Paint, Timeline: the playback range's start and end handles on the
  ruler can be dragged again (a press there moved the playhead), and a
  drag of one is a single undo step, however many frames it passes.
- Sue Paint's sample picture fills its circles with flat color inside
  the ink, with no pale halo around them; the Sub Tool palette's sample
  strokes are sharp at 2.0 scale.

### Removed

- Sue Paint's own start page (Draw, Projects, Manage Materials, Data
  Transfers, Help and Settings, and its phone and tablet tabs), and File,
  Start Page. Everything on it lives on: your work in the Hub's Files,
  the materials in its Materials place, Transfers in the Hub's top bar,
  Help in Sue Paint's Help menu, and its settings in Settings, Sue Paint.
- **Browse Assets** is gone from Sue Paint's start page, on computers,
  phones and tablets, with everything that read another company's
  material site. Sue Paint no longer goes online for materials at all,
  and the pages and pictures it had kept from that site are deleted from
  Sue's cache the next time Sue Paint starts.
- The **Downloads** button at the top of Sue Paint's tool palette, which
  only opened Browse Assets. The tools move up by one place.
- Downloading from a link in **Data Transfers**. Brushes and pictures
  that are already on your device still come in as before: **Add from
  downloads** in the Tool Group palette and `+` in Manage Materials.
- A page of Sue Paint's Preferences for a hand controller that Sue
  never worked with; its one setting did nothing.
- A damaged `.clip` whose sizes are too large to add up is refused with a
  plain message instead of being read from the wrong place.
- A `.sue` file that a later version of Sue saved opens even when a layer
  holds pixels in a format this version does not know: that layer is not
  drawn, the rest is, and saving the file again keeps the layer and
  everything else the later version wrote that this one cannot read.
- The **Image Viewer** and the **Converter**, with their boxes on the
  Hub, the Sue menu's Tools and their pages in Settings. A picture opens
  in Sue Paint as a canvas, where turning, flipping, cropping, resizing,
  color adjustments and saving as any picture type already are, and the
  Sue menu's Send To puts it into Sue Writer. Converting many pictures at
  once, export settings and audio export move into Sue Paint, and tables
  and text tidying into Sue Writer. Gone for good: the Converter's own
  Markdown to HTML (Sue Writer reads Markdown and makes web pages itself),
  JSON tables and JSON re-indenting, turning one sound file into another,
  tidying source code files, Base64, hex dumps, byte map pictures, plain
  copies, sound speed and reverse, Add from the Project, the Image
  Viewer's info row and its shortcuts, and stepping through a project's
  pictures with the arrow keys.

## [0.0.75] - 2026-11-09

### Added

- Sue Paint's palettes can be arranged your way, as in Clip Studio
  Paint: drag one by its title bar, tab or icon to dock it at the left,
  the right or under the canvas, stack it as a tab with another palette
  (and drag tabs to reorder them), give it a column of its own, fold it
  into the strip or float it. Sue Paint opens with the palettes where you
  left them. (#3)
- **More ways to arrange Sue Paint's palettes**, as in Clip Studio
  Paint: dock a palette at the top beside the command bar, give it a new
  column on the left or right, pop it out into a window of its own, or
  tear a tab (Color Slider, Tool Settings, History and the others) off
  into a palette of its own. The command bar and the tool palette move
  like the other palettes, and widening the tool palette's column lays
  its tools out in several columns. Window, Workspace has **Use Current
  Workspace as Default**, and **Reset to Default** goes back to it.
  Ideas and code from mahesh-labs' fork. (#3)
- **Timeline navigation** in Sue Paint, as in Clip Studio Paint: over
  the Timeline's frames the mouse wheel zooms around the pointer, Shift
  and the wheel pan sideways, Alt and the wheel scroll the tracks, and
  Space and a drag (or the middle button) pan; scrollbars run along the
  Timeline's bottom and right edges. The eye beside an animation folder
  shows and hides it, in step with the Layer palette. From mahesh-labs'
  fork.
- **Tilt** in brush dynamics: beside pen pressure and speed, how far the
  pen leans can change a brush's size and opacity, with a minimum and a
  curve, as in Clip Studio Paint. A mouse counts as an upright pen.
- **The pen's eraser end** picks the Eraser, and turning the pen back
  picks the tool you were using, between strokes (under Linux, where the
  tablet reports it).
- **Turn with pen tilt** for brushes with a shape: each shape turns the
  way the pen leans, so a flat or chisel tip follows your hand, as Clip
  Studio Paint's direction of the pen does. Vector lines keep it. (#2)

### Fixed

- Sue Paint's **animation folders** are folders in the Layer palette
  again, as in Clip Studio Paint: every animation cel sits inside its
  folder, indented, and folds away with it. New Animation Cel adds the
  cel to the folder you picked, dragging a layer onto the folder makes it
  a cel, and animations from earlier versions get their folders when
  they open (#1).
- **Pen tablets on Linux** (XP-Pen, Huion, Wacom and others): under
  Wayland compositors such as niri the pen did nothing in Sue. Sue now
  reads the pen through Wayland's own tablet protocol, so it moves and
  draws with its pressure, tilt and eraser end, and on X11 it reads them
  too. Where a Wayland compositor has no tablet protocol and a pen tablet
  is connected, Sue opens through XWayland instead. Set
  `SUE_DISPLAY_SERVER=wayland` or `x11` to choose yourself. Under
  Wayland the pen shows the same cursor as the mouse.
- **Pen tablets under Wayland** answer at once: a pen that only hovers
  or draws no longer waits for the mouse or keyboard to wake Sue, every
  point of a stroke has the pressure the pen had there rather than the
  last one of its frame, and reading the tablet can no longer stall
  beside the graphics driver. Under X11 a pen's tilt reads in degrees as
  under Wayland, so tilt settings feel the same on both. Found and tested
  on a Huion Kamvas 22 Plus under KDE Plasma 6 by mahesh-labs. (#2)
- A palette dragged with a pen (or a finger) now lands where the pen
  lifts; before, the drop was lost and the palette stayed where it was.
  (#3)

Thanks to mahesh-labs for their fork and to Zush for the Wayland pen
work and testing in #4.

## [0.0.74] - 2026-11-02

### Added

- **Pose scanner** and **Hand scanner**: pick a 3D drawing figure or a
  3D hand, choose a photo in Tool Settings, and it takes the pose of the
  person or hand in it. The models (MoveNet and MediaPipe, both openly
  licensed) download once and then run offline on your computer.
- **Ruby** (furigana) for text: select words while typing and set their
  reading in Tool Settings; it sits over them, or beside them in
  vertical text.
- The Figure tool's **Polyline** and **Curve**, and the Fill tool's
  **Paint unpainted area**, as in Clip Studio Paint.
- **Browse Assets** on phones and tablets, with Data Transfers as its own
  tab beside it.

### Fixed

- The Linux packages (AppImage, .deb, .rpm and tarball) carry Sue's
  AppStream description, so software centers and AppImage tools show it.

## [0.0.73] - 2026-11-01

### Added

- New Clip Studio Paint sub tools: **Close and fill** (Fill: draw round
  some lines and every area they close off fills), **Lasso fill**
  (Figure: fills whatever you draw round) and **Copy stamp** (Blend: Alt
  and click where to copy from, then paint).
- The Download button at the top of the tool bar opens Browse Assets
  instead of doing nothing.

## [0.0.72] - 2026-11-01

### Added

- Sue Paint downloads by itself: paste a link to a brush file, a PNG or a
  zip of them in Data Transfers (or on a material's page in Browse
  Assets) and it downloads as a transfer you can watch and cancel. Its
  brushes join the current tool and its pictures the materials, without
  a browser or Clip Studio. **Open on CLIP STUDIO ASSETS** still opens
  the site, only when you press it.
- Layer Property has the Watercolor edge (edge width and darkness) and
  Extract line (edge threshold and line width) effects, as Clip Studio
  Paint's. Like the other effects they never change the drawing.
- Everything in the Animation Cels palette works: a general light table
  shown on every cel, Select and register file, the Light table tool
  (drag to move a traced layer, Shift to turn it), Reset position of
  layers on light table and the opacity of either light table.
- Register preset and Delete preset in File > New keep your own canvas
  sizes for next time.

### Changed

- A layer button that cannot be used right now says why when you hover
  it: Enable Mask and Apply Mask to Layer need a layer mask, Merge with
  Layer Below needs a raster layer below.

### Fixed

- Lifting the pen after a long stroke no longer stalls: only the
  tapered ends are drawn again, so the finish takes a few milliseconds
  however long the stroke is (74 ms before on a long stroke).

## [0.0.71] - 2026-11-01

### Fixed

- The Decoration tool draws: in 0.0.7 a stroke with it only said
  "Decoration arrives in a later Sue Paint". B now cycles to it too,
  after the Brush and Airbrush, as in Clip Studio Paint.
- A new test runs every Sue Paint menu command and draws with every tool,
  so a tool or command that is not wired up cannot ship again.

## [0.0.7] - 2026-11-01

### Added

- Sue Paint's Balloon tool has Clip Studio Paint's balloons: rounded
  rectangle, cloud (thought) and flash (shout) balloons, the Balloon pen
  for a balloon in any outline, and the thought balloon tail's bubbles.
  The Text tool centers words in any of them.
- Curve and polyline balloons and the Polyline frame, clicked out corner
  by corner as in Clip Studio Paint, and the Object tool drags a panel's
  corners or the whole panel.
- Sue Paint's Figure tool draws Saturated Lines around the clear middle
  you drag, and Speed Lines along the way you drag, each on an effect line
  layer that stays editable: the Object tool moves their ends, and Tool
  Property changes how many lines, their width, their scatter and color.
- Folios: Story, Change Story Information numbers the pages, at their
  outer corners or centered, on the canvas and in every export, and the
  first page can start alone or facing page 2 (also in the Page Manager).
- File, Import, Batch import brings every picture in a folder in, one a
  page, in name order.
- The Text tool's Text on Curve: draw a curve, then type along it.
- The Text tool sets letter spacing, line spacing and justification.
- Layer, New Layer, 3D Hand and 3D Head, posed like the drawing figure
  by dragging their joints or from their presets, as in Clip Studio Paint
  5.0 and 5.1.
- Register pose as material keeps any pose of a figure, hand or head in
  the Material palette's Poses, to use again.
- 3D layers can carry their light with the camera and have fog rising
  from the foot, as in Clip Studio Paint 5.0 and 5.1.
- Animation, Timeline, Exposure Sheet: the timing as a table to read and
  change, saved and read back as CSV (File, Export Animation and File,
  Import).
- File, Export Animation, Animated WebP.
- File, Export Animation, Animated sticker (APNG).
- Smart Shape, as in Clip Studio Paint 5.0: hold the pen still at the end
  of a stroke and it becomes a clean line, arc, ellipse or polygon.
- Add from downloads in Sue Paint's Tool Group brings in brushes you
  downloaded: Clip Studio Paint sub tools (.sut), Photoshop brushes
  (.abr), GIMP brushes (.gbr, .gih) and pictures. Their size, opacity,
  spacing, spray, ribbon and turn come along, colored tips keep their
  colors, and tips of several pictures take them in turn.
- Ribbon decorations: Rope, Rickrack, Film strip, Checkered band,
  Stitched ribbon and Lace ribbon bend along the whole stroke, and any
  brush with a shape can be laid as a ribbon.
- Sue Paint's Decoration tool, as in Clip Studio Paint: Stars, Hearts,
  Sparkles, Snow, Flowers and Bubbles scatter about the stroke; Leaves,
  Chain, Lace, Stitches, Dotted line and Dashed line run along it and
  turn with it. Any brush with a shape gets Turn along the line, Angle,
  Scatter, Size jitter and Turn jitter in Tool Settings.
- Filter, Effect has Glow, Inflate and Drop Shadow, as in Clip Studio
  Paint 5.1.
- Tonal corrections change every picked layer at once, as in Clip Studio
  Paint 5.0, and Layer, Change Selected Layer has Select All Layers and
  Deselect Layers.
- Layer comps, as in Clip Studio Paint EX: named versions of which
  layers show, how strongly and how they blend, shown again in one step
  and exported each as its own picture.
- File, Special Export, Export vectors saves vector layers as SVG.
- The Object tool's Tool Property says what it does on each kind of
  layer instead of that it arrives later.
- Release Notes in the update window opens the whole of what is new,
  inside Sue, on phones and computers.
- On Windows and Linux, Sue draws its own window frame, as Clip Studio
  Paint does: a dark title bar with the title in the middle and minimize,
  maximize and close at the right, on the main window and on every dialog
  and floating palette. Drag it to move the window, double-click it to
  maximize, and drag any edge to resize.
- Sue Paint's window title says what is open, as Clip Studio Paint's
  does: `Illustration* (1600 x 1200px 72dpi 42.4%) - Sue Paint`, with a
  `*` while it has changes not saved and the print profile while View,
  Color Profile, Preview is on.

### Changed

- Sue Paint's Text tool types right on the canvas, as Clip Studio Paint
  does: click, type, Enter for a new line, Esc to keep the words. A click
  on the words puts the caret there, and Tool Property sets the font, size,
  direction and centering, also for the words being typed. Letters that are
  shortcuts no longer switch tools while you type.
- Sue Paint's pens, pencils, brushes, airbrushes and erasers start as
  Clip Studio Paint's do: the same sizes, opacity, hardness, density,
  anti-aliasing, color mixing and stabilization, and its Starting and
  ending by speed, so a quick line tapers and a slow one keeps its size
  from the first point. The Brush tool has Clip Studio's brushes (Round
  and Flat watercolor brush, Gouache, Oil paint, Thick oil paint, Wet
  wash, Brush pen, Dry ink, Watery ink, Pointillism), the Airbrush its
  Spray and Droplet, and the Eraser its Kneaded eraser.
- Quitting asks about each picture with changes not saved, as Clip
  Studio Paint does: "Illustration has been changed. Do you want to save
  it?" with Save, Do Not Save and Cancel. "Quit Sue?" is no longer asked
  unless you turn it on (Settings, Confirm on exit).
- Under Sue Paint's color wheel the main and sub colors are the same
  overlapping circles as in the tool strip, with the transparent pill.
- On phones the Hub lists studios and tools as rows across the screen,
  easy to reach with a thumb, and menus have taller rows without keyboard
  shortcuts.
- On phones the update window is a sheet across the bottom of the screen.
- Sue Paint's side palettes fold and close as in Clip Studio Paint, on
  both sides: the single arrow at the top folds the side's palette columns
  into icons (the tools stay) and opens them again, and the double arrow
  closes the whole side to a thin bar whose arrows bring it back. Both
  are kept with the workspace.
- Sue Paint's color wheel is Sue's own, the one every color control
  shares, and its transparent color is a rounded checkered pill as in
  Clip Studio Paint. Clear looks the same checkerboard everywhere.
- Sue Paint's Tool Sliders look like Clip Studio Paint's: the size and
  opacity in round badges, the size slider lit from the bottom up to its
  knob, and the opacity slider solid black at the top fading to clear.

### Fixed

- Pictures in Sue Paint show in their own colors instead of too dark and
  too contrasty.
- WebP, GIF, BMP, TIFF and ICO pictures open, in Sue Paint and from
  anywhere in Sue, instead of showing their raw bytes.
- Moving a layer with the Move tool redraws it where it goes, leaving no
  copies behind.
- A layer scaled or moved past the canvas edge with Scale/Rotate keeps the
  part outside, so moving it back shows the whole picture.
- Pinch vector line bends a line drawn quickly, whose points lie far
  apart, instead of leaving it as it was.
- A dot no longer appears at the start or end of pen strokes: a pen
  bouncing on the tablet as it lands or lifts touched it for a few
  thousandths of a second, which Sue Paint took for a tap. A real tap
  still leaves its dot.
- Sue on Android can check for updates and download them: it could not
  reach the internet at all. The update installs from inside Sue, asking
  once to be allowed to install apps, and says plainly when it could not.
- Android updates install over the version you have instead of failing
  with "conflicting package": every release is now signed with the same
  key. Versions up to 0.0.6 were signed differently, so going from one of
  them takes uninstalling Sue once.
- The small launcher buttons in Sue Paint (under a selection, a
  transform, text and a layer's drawing) work: a click on one used to
  start a new selection or stroke under it and close the launcher.

## [0.0.6] - 2026-10-30

### Added

- 3D layers in Sue Paint take Clip Studio Paint's camera presets (Front,
  Back, Left, Right, Top, Bottom), the light's intensity, ambient light
  and cast shadows, a line color and opacity, and two more shapes, prism
  and pyramid. Drawing figures take a body shape: Height and Head to body
  ratio, from a child or chibi to a tall adult.
- Layer, Convert to Vector Lines and Tones: a 3D layer (a shape, a model
  or a posed drawing figure) becomes its tone and a vector layer of
  editable strokes along its outline and folds.
- 3D drawing figures in Sue Paint (Layer, New Layer, 3D Drawing Figure),
  as in Clip Studio Paint: a body of seventeen joints to pose by dragging
  a body part with the Object tool (Shift twists it), or by its Bend,
  Twist and Swing in Tool Settings, with pose presets (Stand, T-pose,
  Walk, Run, Sit, Arms up, Think), Flip pose and Reset pose. Figures draw
  shaded, as line art or both, and Convert to Lines and Tones turns them
  into line art and tone to draw over.
- Translations into French, German, Spanish, Japanese, Arabic, Italian,
  Brazilian Portuguese and Simplified Chinese, covering Sue Paint and
  Settings with Clip Studio Paint's own words for its menus and tools,
  each waiting for a native speaker's review. Pick one in Settings,
  Language.
- `docs/paint-parity.md`: every Clip Studio Paint feature with where Sue
  Paint stands on it, for people and agents choosing what to build next.

### Changed

- Sue Paint's tool palette is Clip Studio Paint's: Downloads, Pen,
  Sketch, Brush, Eraser, Airbrush, Decoration, Blend, Liquify, Selection
  area, Auto select, Fill, Gradient, Operation, Figure, Text, Comic, Ruler,
  Correct line, Move and Eyedropper, then the main and sub colors as
  circles with their swap and the transparent color. The Pen tool has
  Clip Studio's eleven pens (G-pen to Flat marker) and Sketch its six
  (Pencil, Mechanical pencil, Charcoal, Crayon, Pastel, Chalk).
- The Tool Group palette (once Sub Tool) shows each brush's own stroke and
  has Add from downloads.
- A tap with a pen leaves a dot as large as the brush, and pens no longer
  start thin with a mouse.
- `cargo run` builds the interface, the project reader and the format
  codecs optimized, so a debug build no longer stalls on clicks and
  projects.
- Edit, Advanced Fill, as in Clip Studio Paint: fill the selection (or
  the canvas) with the main, sub, transparent or a chosen color at an
  opacity and blending mode, only where the target color is (all,
  transparent, black, white and transparent, or what they surround), in
  closed areas with gaps closed, grown or shrunk under the lines, looking
  at the current layer or every shown one. Its settings are kept.
- Edit, Smart Smoothing, as in Clip Studio Paint: jagged, stair-stepped
  line art becomes smooth, with lines kept as thick and as dark, previewed
  on the canvas as you set its strength.
- Filter, Quick Filters and Quick Effects, as in Clip Studio Paint: a
  gallery of one-click looks, each shown on your own layer, with a
  strength. Quick Filters recolor (Vivid, Soft, Warm, Cool, Sepia,
  Monochrome, Vintage, Fade, High contrast, Night); Quick Effects restyle
  (Glow, Halftone, Outline, Pencil, Pixel art, Film grain, Vignette,
  Poster, Watercolor, Emboss). Apply to all works on a merged copy of
  everything shown, taken away again on Cancel.
- Sue Paint has Clip Studio Paint's launchers, each with its switch in
  the View menu: the Transform launcher under a transform's box (reset,
  flip, turn a quarter, cancel, OK), the Text launcher under a text
  layer's words (edit, smaller, larger, vertical, centered) and the Object
  launcher under the layer's drawing with the Operation tool (scale and
  rotate, flip, layer properties, delete).
- More of Sue Paint's menus follow Clip Studio Paint: File, Create New
  from Clipboard makes a canvas the size of what you copied with it
  pasted in; Edit, Change canvas height; Convert to lines and tones in
  the Layer menu; View in Clip Studio's order with Selection Border,
  Selection Launcher and a Snap submenu; Window, Brush Size; and Clip
  Studio's names for Add Page (Advanced), Page Reordering, Split Pages,
  Change project settings, Edit track, Correction, Layer Properties and
  Auto Action.
- Sue Paint's menus use Clip Studio Paint's names (Delete, Delete Outside
  Selection, Select All, Save as, Tool Group, Tool Settings, Tool Sliders,
  Information) and gain Edit, Align/Distribute (line the layer's drawing
  up with the canvas's edges or middle), View, Scroll Bar, and New Raster
  Layer at the top of the Layer menu. Each palette column has Clip
  Studio's bar with arrows that fold it into the strip.
- Sue Paint opens with Clip Studio Paint's layout: a strip of folded
  palettes at the far right (Material, Layer Property, Animation Cels,
  History, Sub View, Auto Actions, Item Bank and Info, each a palette of
  its own), the Tool Sliders column with brush size and opacity side by
  side, a two-row Navigator with a red view frame, scrollbars on the
  canvas, the zoom and turn wedges under it, and red, green and blue
  values under the color wheel. New filters: Lens Blur and Remove JPEG
  Noise.
- On a computer, Sue Paint's dialogs and floating palettes are windows of
  their own: move them anywhere, outside Sue's window or onto another
  screen, and resize them. Closing a floating palette's window docks it
  again.
- Sue Paint's Timeline looks and works like Clip Studio Paint's: tall
  tracks with the picture each folder shows, every key's cel as a picture,
  alternating second bands, a red current frame, zoom buttons and the
  frame counter. The New dialog is laid out as Clip Studio's, with OK and
  Cancel beside the Project row, and has all six projects: Illustration,
  Webtoon, Comic, Printing of fanzine, Show all comic settings and
  Animation.
- Sue Paint's Navigator, Animation Cels and Layer Property look and work
  like Clip Studio Paint's: wedge sliders for zoom, rotation and opacity,
  the light table's buttons (reverse its layers, Color mode, lock the cel
  being drawn, previous and next cel, deregister), and the layer effects
  as a row of buttons. New filters: Twirl, ZigZag and Crystallize.
- Sue Paint's palettes look and work like Clip Studio Paint's: tabs show
  an icon and their name, the Sub Tool list shows each brush's own
  stroke, the tool palette has a Brush Size grid of sizes, History lists
  every step to go back or forward to with a click, and the layer
  buttons are Clip Studio's (with Transfer To Lower Layer).
- Icons in Sue Paint are bigger and two-toned.
- Each document keeps its own undo history, as in Clip Studio Paint:
  undo in one Sue Paint canvas (or one story's pages) takes back only its
  own steps, every studio and tool keeps a history per file, and Sue's own
  changes (Settings, the Hub's pin, the language) have theirs. Edit, Clear
  work history, History in Sue Paint forgets the canvas's steps.
- Sue Paint's menus have more of Clip Studio Paint's items: more formats
  under Save Duplicate and Export, Special Export, Outline Selection,
  Scale, Rotate and Skew, Ungroup Layer Folder, Delete empty or hidden
  layers, Hide all visible draft layers, Change Layer Name, Transfer To
  Lower Layer, Merge visible layers in place (Ctrl+Shift+E), view
  rotations of 90, 180 and 270 degrees, Reset Display, Paper, and Move
  frame.
- Sue Paint's start page has **Browse Assets**: CLIP STUDIO ASSETS'
  top materials laid out as Clip Studio's start page does, See more for a
  whole ranking, and each material's own page. What it read is kept, so
  it shows the last copy without a connection.
- File, Preferences in Sue Paint opens its own Preferences, page by page
  as in Clip Studio Paint, instead of Sue's Settings. Options Sue Paint
  does not do yet are shown greyed out.

### Fixed

- Sue Paint's stabilization never lets the line fall far behind the pen,
  however fast you draw, and when you lift the pen the line finishes along
  the way your pen went instead of jumping there in a straight line.
- Sue Paint's brushes keep up better with lower opacity and hardness and
  with color mixing and paper grain, which made big brushes several times
  slower, most of all in the browser. Strokes look exactly as before.

## [0.0.5] - 2026-10-29

### Added

- Sue Writer starts like Word: a blank document and templates shown as
  pictures of their first page (letter, cover letter, resume, report,
  essay, newsletter, memo, meeting notes). Novels, short stories,
  screenplays, non-fiction and poetry are in a Presets list beside them.
- Your own templates: File, Save as Template keeps the open document as
  one, and Word, LibreOffice and Sue Writer templates in the templates
  folder (File, Templates Folder) are offered for new documents.
- Sue Writer opens PDF files (their text, paragraphs and headings) and
  Word and LibreOffice templates (`.dotx`, `.ott`).
- Pages on their side: Sue Writer's Project Settings, Orientation.
- Selecting text with a finger in Sue Writer works as on phones: two
  handles to drag, and a bar with Cut, Copy, Paste and Select All. On
  Android, Copy and Paste use the system clipboard, so text moves to and
  from other apps.
- More of Sue Writer on phones and tablets: the formatting row slides
  sideways to more tools (strikethrough, Clear, Link, Picture, Table,
  Footnote, Comment, Page Break), and the top bar holds Page View,
  Picture, Comments, Save as PDF and, on tablets, Find and Table.
- Sue keeps itself up to date. When it starts it looks for a newer
  release, at most once a day, and a small window in the corner shows
  what is new; **Check for Updates** is in the Sue menu and in Settings,
  and **Check automatically** in Settings turns the daily look off.
  Updating follows how you installed Sue: on Windows it downloads the new
  setup program and restarts into it, macOS opens the new disk image, an
  AppImage replaces itself, Android hands the new APK to its installer,
  and Linux packages are downloaded with the command that installs them.
  Downloads run in the background and are checked against the release's
  checksums.
- Settings can go back to how Sue comes: a Reset beside any changed
  setting, Reset This Page, and Reset All Settings.
- The Image Viewer has Undo and Redo buttons.

### Changed

- In the browser, a phone with Request Desktop Site turned on gets the
  desktop layout. Tablets keep the tablet layout.
- The status bar along the bottom is off at first; Settings turns it on.
  Its messages show as a small notice at the bottom meanwhile.
- The Hub's pin is a real pushpin, and pointing at it lights up the pin,
  not its whole box.
- Slider handles are thin rectangles, a little shorter than the circles
  they were: `---[]---`.
- Huge brushes and erasers in Sue Paint keep up: painting with a 2000
  pixel brush on a large picture with many layers takes about a
  millisecond a frame, where it used to take a quarter of a second, in
  the browser too. Zoomed out, the canvas first shows a big stroke at the
  detail the screen can show and fills in the rest a moment later.

### Fixed

- Sue Writer on a phone shows the whole page across the screen, upright
  or turned, instead of a strip of text; tablets fit the whole page too.
- Dragging a finger on Sue Writer's page scrolls it, exactly as far as
  the finger moves, instead of selecting text; pinching zooms. Tap to
  place the caret, double tap for a word, and press and hold to select.
- The on-screen keyboard no longer closes and reopens when you tap the
  text or the toolbar in Sue Writer.
- The paragraph style box on a phone's toolbar holds its name and arrow
  again (some boxes near the shape of a slider handle were drawn too
  narrow).
- Clip Studio Paint files (`.clip`) open in Sue Paint with their layers
  however you open them: the Sue menu's Open File, the start page's
  Open, dropping one on the window, or the Hub. On phones and tablets
  the browser's file picker no longer greys them out.
- Nothing paints or reacts under an open menu, popup, dialog or sheet,
  most of all on phones and tablets, where taps went through Sue Paint's
  sheets to the canvas.
- Pinching to zoom in Sue Paint no longer undoes your work or closes the
  picture: the touch the pinch began with is taken back, nothing else.
- Pen strokes on phones and tablets no longer end in a big blob: the
  stroke's last point keeps the pen's last pressure.
- Pen pressure works with drawing tablets whose driver has Windows Ink
  turned off (WinTab, common with Huion and XP-Pen), and with pens in the
  browser version. Sue Paint starts with a slightly soft pressure curve,
  says where to fit it to your hand the first time it sees your pen, and
  the start page's Settings has Pen Pressure.
- Sue Paint no longer crashes on a short stroke with post correction
  ("min > max", seen in the browser).

## [0.0.4] - 2026-10-29

### Added

- Sue Paint opens and saves Clip Studio Paint `.clip` files. Save keeps a
  picture as a `.clip` that Clip Studio Paint opens with its layers,
  folders, blend modes, opacity and clipping, and that Sue opens again
  with everything. Settings can make Save write a Sue project instead.
- Settings fits every screen: full screen on a phone, with the categories
  as a list that opens one page at a time and controls big enough for a
  thumb; a large sheet with the categories at the side on a tablet, upright
  or on its side; and a window that never spills out of a small one on a
  computer.
- The Sue menu's **Layout** switches all of Sue, on a computer or in the
  browser, to the Tablet or Phone layout (the same buttons, bars and sheets
  as on a tablet or phone) and back, at once. **Phone Shaped** keeps the
  phone layout to a phone-wide column. Mouse and keyboard keep working,
  and Sue remembers your choice.
- Sue Paint opens on a start page on the desktop: **Draw** opens your last
  picture or project (or a new canvas), **Projects** shows your pictures
  and Sue Paint projects with thumbnails, sorted into Favorite, Work and
  labels of your own, and **Manage Materials** browses tones, patterns,
  pictures and brush tips. Data Transfers lists what Sue opened, saved and
  copied; Help and Settings sit beside it. Everything stays on your
  device. File, Start Page brings it back.
- Sue Paint's start page on phones and tablets: big buttons to create a
  file, start from a picture or open a file, your projects, and a round
  Draw button in a bar along the bottom. The New canvas page offers
  templates for illustrations, webtoons, comics and animations, and
  Continue drawing. Canvases can now be up to 20000 pixels a side.
- Simple Mode for Sue Paint on phones and tablets: just the canvas, brush
  size and opacity sliders, and a bar to swap brush and eraser, pick pens
  and brushes, the color and the layers; "..." holds the rest.
- Studio Mode for Sue Paint on phones and tablets: a tool column with size
  and opacity sliders, a row of palettes, a command bar, fullscreen, a
  slide-out bar of modifier keys (Esc, Ctrl, Shift, Alt, Space and seven
  keys of your own) and a Menu with every menu. It replaces the earlier
  phone and tablet layouts.
- Try Sue in your browser at https://magigun.github.io/sue/try/, with
  nothing to install: the Hub, Sue Paint, Sue Writer and the tools, opening
  files from your computer (or dropped on the page), saving them as
  downloads, and settings and unsaved work kept in the browser.
- Footnotes in Sue Writer's PDFs print at the foot of their page, and
  endnotes (Insert, Endnote) gather at the end; Word and OpenDocument keep
  both.
- `Shift+Enter` in Sue Writer starts a new line inside a paragraph.
- Sue Writer opens OpenDocument (`.odt`) files from LibreOffice, with their
  styles, lists, links, footnotes, tables and table of contents.
- All Capitals, Grow Font and Shrink Font in Sue Writer's Format, Text,
  and Insert, Formatting Mark for non-breaking spaces and hyphens.
- Word files opened in Sue Writer bring their tables as tables.
- Spelling as you type in Sue Writer: misspelled words are underlined;
  right-click for suggestions, Ignore All or Add to Dictionary, and `F7`
  goes to the next one. English ships with Sue.
- Track changes in Sue Writer (Review, Track Changes): typed text is
  underlined, deleted text struck through, until each change is accepted
  or rejected. Word files keep the changes with their authors.
- Sue speaks your language. It starts in your system's language when Sue
  has it; the Sue menu's Language changes it for every studio and tool at
  once, and Settings, Language lets any studio or tool keep a language of
  its own. Spanish and Japanese ship as drafts waiting for a native
  speaker's review; anything not yet translated shows in English.
- Comments in Sue Writer (Review, New Comment, `Ctrl+Alt+C`): shown beside
  the text with their replies, to reply to, resolve or delete. They go into
  Word and OpenDocument files as comments.
- A table of contents in Sue Writer (Insert, Table of Contents): the
  headings with their pages, kept up as you write; click an entry to go
  there. It prints in PDFs and goes into Word, OpenDocument, web pages,
  e-books, RTF, Markdown and plain text.
- Find and Replace in Sue Writer takes regular expressions, and the
  replacement can put back what a group caught (`$1`).
- Change Case in Sue Writer (Format, Text): Sentence case, lowercase,
  UPPERCASE, Capitalize Every Word and tOGGLE cASE.
- Headers and footers in Sue Writer (Insert, Header and Footer): left,
  middle and right parts with the page number, page count, title, author
  and date, and a different first page. They print in PDFs and go into
  Word, OpenDocument and RTF as live page numbers.
- Tables in Sue Writer: Table, Insert Table (`Ctrl+F12`), then type in the
  cells; `Tab` moves on and adds a row at the end. Insert and delete rows
  and columns, a heading row that repeats on every page, and text to table
  and back. Tables print in PDFs and go into Word, OpenDocument, EPUB, web
  pages, RTF, Markdown and plain text.
- The Hub is Sue's home page: a box for every studio (Sue Paint, Sue
  Writer) and every tool (the Image Viewer, the Converter). The pin at a
  box's bottom right makes Sue open straight into it; one pin at a time,
  and Settings, General, Startup shows it too.
- The Sue menu, under the Sue button at the window's top left: the Hub,
  every studio and tool, New, Open File, projects, Send To, the pin, the
  command palette and Settings.
- Opening and saving work on phones and tablets again, through the
  system's own picker: Android's Files picker (Google Drive too) and the
  Files browser on iPhone and iPad. On Android, saving a file you opened
  writes back to the original, and a folder you choose is read and
  written (the Converter's Add a Folder and its output folder).
- The Hub lists your work under its boxes: **Recent** files and projects,
  **Saved Projects**, and **Unsaved Work**. Click one to open it in its
  studio. The Sue menu's File, Open Recent shows the same recent files.
- Sue keeps work you have not saved by itself (a minute after a change, and
  when you quit), so nothing is lost to a crash or a quick Quit. The Hub's
  Unsaved Work brings it back (Recover) or throws it away (Discard, which
  asks once more). Opening another project keeps the unsaved work it
  replaces there too. Settings, General sets how often, or turns it off.
- Typing in Sue Writer feels smooth: the caret glides to its new place
  instead of jumping, as you type, delete, move with the keys or click, and
  as lines and pages wrap. It blinks only while it rests. Settings, Display
  & Graphics, Motion has Smooth Caret to turn it off and Caret Glide Time
  for its speed.

### Changed

- Font menus in Sue Writer and Sue Paint show each font's name in that
  font, so you can see what you pick.
- The two fonts Sue carries go by their real names, Ubuntu Light and
  Hack, instead of "Sue Sans" and "Sue Mono". Documents that use the
  old names open as before.
- Sue Paint's File, Open Recent now shows the pictures from Sue's one list
  of recent files, the same one the Hub shows.
- Sue Writer on a phone: the text flows to the screen's width at a size you
  can read, the formatting is a row of big buttons right above the keyboard,
  and the line you are writing stays in sight when the keyboard comes up.
  Tapping a formatting button keeps the keyboard up.
- Sue Writer has fewer options in the way: one short toolbar (what Word and
  LibreOffice Writer keep at hand), the Format menu grouped as LibreOffice
  groups it, Draft and Page beside the zoom, and the inspector hidden until
  View, Inspector. Tablets get larger toolbar buttons.
- The Sue button sits once, in the window's top left corner, and the
  open studio's or tool's menus follow it.
- The Image Viewer and the Converter are tools with pages of their own,
  like the studios, each with its own menus.
- Every file Sue asks for goes through your system's own Open, Save and
  folder windows.
- Opening a text, Markdown or HTML file brings it into Sue Writer; a
  picture opens in the Image Viewer.
- Your settings file moves to format 5 (the old one is kept as
  `default.suerice.v4.bak`); a studio you chose to start in stays pinned.

### Removed

- The infinite canvas and everything on it (cards, the selection and top
  pills, the right-click marking menu, the timeline).
- The side panels: the File Manager, Notes, the Player, the Inspector and
  History. Projects saved with the canvas still open, and keep its layout
  in the file untouched.

### Fixed

- Sue Writer no longer crashes on a page narrower than about 543 points,
  such as a phone's.
- Studios and tools wear their own colors again: with a light Sue theme
  (Paper), Sue Paint in Gray showed white fields and buttons with dark text
  on its gray panels.
- On iPhone and iPad the on-screen keyboard no longer covers the bottom of
  Sue: Sue fits itself above the keyboard, as on Android, so the line you
  are writing in Sue Writer stays in sight.
- On Android, a file you chose in the system's picker is named as you know
  it, such as "Picture.png in Download", in the status bar, the Image
  Viewer, the Converter and the Hub, instead of a path inside Sue's
  cache. There the Image Viewer and the Converter no longer offer to
  show files in Explorer, which a phone does not have.
- On Android, the Converter no longer loses what it makes from a file you
  picked on its own: "Next to each file" asks which folder the results go
  to first, and the status bar names them there, such as "Picture.jxl in
  Download". On iPhone and iPad it asks too.

## [0.0.3] - 2026-10-29

### Added

- A setup program for Windows (`-setup.exe`) that carries Sue's icon,
  shows the license and installs Sue. The `.msi` stays for managed PCs.
- Install with [Scoop](https://scoop.sh), which skips Windows' download
  warning: `scoop install
  https://github.com/MagiGun/sue/releases/latest/download/sue.json`, then
  `scoop update sue` for new versions.
- Releases can be sent to winget (`winget install MagiGun.Sue`) as soon as
  the repository holds a token for it.
- Windows builds sign every program and installer when a code signing
  certificate is set up.
- RISC-V Linux packages (`.deb`, `.rpm`, tarball).
- An Android launcher icon that fits any launcher's shape, and a themed
  icon on Android 13 and newer.

### Changed

- On Windows, Sue's window appears once its first frame is drawn, instead
  of empty.
- The installers show Sue's icon on their pages.
- Linux desktops match Sue's window to its icon: the packages, the
  AppImage, the Flatpak and the window all use the id
  `io.github.MagiGun.Sue`.
- Release notes start with how to install Sue on each system.

### Fixed

- The Windows taskbar showed a blank or generic icon instead of Sue's.
- The Start menu shortcut from the `.msi` had no icon.
- The installer's license page broke the text at every line.
- The RISC-V build, which could not install its libraries.

## [0.0.2] - 2026-10-29

### Added

- A package for every system, each named after the release's version:
  - Windows: an `.msi` installer and a portable zip, for x64, x86 and ARM.
  - macOS: a universal `.dmg`, and the command line tool zipped.
  - Linux: AppImage (with `.zsync` for updaters), Flatpak, `.deb`, `.rpm`,
    an Arch package and a tarball, for Intel and ARM.
  - FreeBSD, Android (one APK for phones and tablets) and iPhone and iPad
    (to sign with your own Apple account).
- `sue-cli.exe` on Windows, the same program for use in a terminal.

### Changed

- On Windows, `Sue.exe` opens without a console window.
- Sue reports the release's version.
- The README links the website and the Discord.

## [0.0.1] - 2026-10-29

The first release.

### Added

- **Sue Paint**, a painting, comics and animation studio laid out the way
  Clip Studio Paint users expect: a smooth, pressure sensitive brush
  engine; layers, folders, masks, correction layers and layer effects;
  vector layers, rulers and perspective; selections; text and balloons;
  manga frames, tones and effect lines; pages and stories; animation
  timelines with onion skin, audio, camera work and movie export; 3D
  layers; filters and adjustments; and Clip Studio Paint's menus,
  palettes and shortcuts.
- **Sue Writer**, a writing studio that publishes to PDF, Word, EPUB and
  more.
- The canvas, the Hub, the File Manager, the Converter, a music player and
  notes, with themes in gray tones.
- Layouts for computers, tablets and phones, with touch gestures and a
  switch between them.
- `.sue` projects: every studio works on the same project, and every
  change can be undone.
- Opens PNG, JPEG, JPEG XL, Photoshop and many more formats.
- Packages for Windows, macOS, Linux, Android and iOS, under the Sayn
  License.

[Unreleased]: https://github.com/MagiGun/sue/compare/v0.0.92...HEAD
[0.0.92]: https://github.com/MagiGun/sue/compare/v0.0.91...v0.0.92
[0.0.91]: https://github.com/MagiGun/sue/compare/v0.0.9...v0.0.91
[0.0.9]: https://github.com/MagiGun/sue/compare/v0.0.83...v0.0.9
[0.0.83]: https://github.com/MagiGun/sue/compare/v0.0.82...v0.0.83
[0.0.82]: https://github.com/MagiGun/sue/compare/v0.0.81...v0.0.82
[0.0.81]: https://github.com/MagiGun/sue/compare/v0.0.8...v0.0.81
[0.0.8]: https://github.com/MagiGun/sue/compare/v0.0.75...v0.0.8
[0.0.75]: https://github.com/MagiGun/sue/compare/v0.0.74...v0.0.75
[0.0.74]: https://github.com/MagiGun/sue/compare/v0.0.73...v0.0.74
[0.0.73]: https://github.com/MagiGun/sue/compare/v0.0.72...v0.0.73
[0.0.72]: https://github.com/MagiGun/sue/compare/v0.0.71...v0.0.72
[0.0.71]: https://github.com/MagiGun/sue/compare/v0.0.7...v0.0.71
[0.0.7]: https://github.com/MagiGun/sue/compare/v0.0.6...v0.0.7
[0.0.6]: https://github.com/MagiGun/sue/compare/v0.0.5...v0.0.6
[0.0.5]: https://github.com/MagiGun/sue/compare/v0.0.4...v0.0.5
[0.0.4]: https://github.com/MagiGun/sue/compare/v0.0.3...v0.0.4
[0.0.3]: https://github.com/MagiGun/sue/compare/v0.0.2...v0.0.3
[0.0.2]: https://github.com/MagiGun/sue/compare/v0.0.1...v0.0.2
[0.0.1]: https://github.com/MagiGun/sue/releases/tag/v0.0.1
