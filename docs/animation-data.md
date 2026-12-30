# Animation data in a picture

This page describes how Sue Paint keeps an animation inside a picture, so
that a person or another program can read and write it. Everything here
is ordinary `.sue` data: properties, relations and the shared models of
`sue-model` (`Sequence`, `Animation`). Nothing needs a new chunk, and a
Sue that does not know a key keeps it as it is (Rule 3).

The code is `crates/sue-picture/src/anim.rs` with its parts in
`crates/sue-picture/src/anim/` and the camera in
`crates/sue-picture/src/camera.rs`.

## The timeline

A picture with a timeline carries a `Sequence` extension. Its rate is the
frame rate; each track has a kind (a string) and properties.

| Track kind | What it stands for | Track property |
| --- | --- | --- |
| `sue.paint.cels` | an animation folder; each clip is a key that shows one cel from its frame until the next key | `anim.folder`: the folder entity |
| `sue.paint.layer` | a layer or folder; it shows only inside its clips | `anim.layer`: the layer entity |
| `sue.paint.camera` | a 2D camera folder; its keys are on the folder (below) | `anim.folder`: the camera folder |
| `sue.paint.audio` | a sound with a source range on each clip | `mix.group`: `dialogue`, `music` or `effects`, or none for straight to Master; `mix.solo` |

A key that shows nothing is a clip with the property `anim.blank` set to
true. An audio clip may carry `audio.volume` (0 to 2, 1 when missing).
Its `source_in` and `duration` select the part of the original audio to
play. The clip properties `audio.fade_in` and `audio.fade_out` give the
durations of linear fades in seconds. Each defaults to zero. Where fades
overlap their gains multiply. Trims and fades keep the source samples.

A track of an animation folder may carry `anim.track.labels`: its track
labels as `frame:kind` pairs joined by `;`, the kinds being `inbetween`,
`inbetween-done` and `reverse-sheet`. A kind Sue does not know is kept.

A layer with no `sue.paint.layer` track shows on every frame, so a
timeline made by an older Sue plays as it did.

## Properties of the picture

| Key | Value | Meaning |
| --- | --- | --- |
| `anim.length` | Int | the timeline's length in frames |
| `anim.timeline.name` | Text | the timeline's name |
| `anim.timeline.order` | Int | its place in the timeline picker |
| `anim.scene`, `anim.shot` | Int | scene and shot numbers |
| `anim.division` | Int | a division line every so many frames |
| `anim.play.start`, `anim.play.end` | Int | the first and last frame played (from 0) |
| `anim.labels` | Text | timeline labels, one `frame:name` line each |
| `anim.playback` | Text | playback settings, `name=0` or `name=1` pairs joined by `,`: `real_time`, `render_first`, `quality`, `camera` (Render 2D camera) |
| `anim.output` | Text | the output frame (below) |
| `anim.onion` | Text | onion skin settings, as Sue 0.0.75 wrote them |

The output frame reads `width,height;top,bottom,left,right;safe` with an
optional `;width,height,anchor,x,y` for the overflow frame. `safe` is 1
when the title-safe area shows. The anchor is one of nine points, 0 at
the top left, row by row to 8 at the bottom right; `x` and `y` move the
output frame from there.

### Several timelines

The timeline shown is the picture's own. Each other timeline is an entity
of class `sue.paint.timeline`, tied to the picture by the relation
`sue.paint.timeline`, holding its own `Sequence` and the keys that travel
with a timeline (`anim.length`, `anim.timeline.name`, `anim.scene`,
`anim.shot`, `anim.division`, `anim.play.start`, `anim.play.end`,
`anim.labels`, `anim.timeline.order`). Switching swaps the two.

## Animation folders and cels

An animation folder is a layer folder (`sue.folder`) with `folder.animation`
set to true. Its cels are the layers right in it by the relation
`sue.paint.member`, layer folders included: a folder cel shows and hides
as a whole.

## Layer keyframes

Any layer or folder may carry an `Animation` extension whose curves are
keyed by these names. They count while the layer's `anim.keyframes` is
true.

| Curve | Meaning |
| --- | --- |
| `layer.position.x`, `layer.position.y` | moved, in picture pixels |
| `layer.scale` | scaled, 1 as it is |
| `layer.rotation` | turned, in degrees clockwise |
| `layer.center.x`, `layer.center.y` | the centre it turns and scales about |
| `layer.opacity` | its opacity, 0 to 1, in place of its own |

Each key holds how it moves on to the next one. Hold keeps its value,
Linear joins the keys by a straight line and Smooth uses a cubic Bezier.

### Graph Editor

Open **Animation > Timeline > Graph Editor** or press the graph button on
the Timeline. Pick a layer or a camera and choose the value to edit.
Double-click a blank area to add a key. Drag the ruler to scrub. Drag a
diamond to change a key's frame or value. Choose Smooth to show the round
handles and drag either one to shape the movement. The Key, In and Out
picker and the two numeric fields also reach points that overlap.

Scroll to zoom around the pointer. Scroll over either axis to zoom just
that axis. Drag with the middle button to pan. With the graph focused,
press F to fit, Page Up or Page Down to step between keys, the arrow keys
to nudge a point, Shift to make smaller changes, or Escape to cancel a
drag. The timeline counts frames from 1 on screen. Angles read in degrees,
opacity and scale in percent and positions in picture pixels.

The actual handles live in each curve's existing Bezier interpolation.
Both belong to the segment's left key. The outgoing handle is relative to
that key and the incoming handle is relative to the right key. Both use
seconds and the channel's native units. The layer or camera property
`anim.manual_handles` is an optional map from channel name to a sorted
list of `Time` values identifying the left keys of hand-shaped segments.
Playback and export sample the curve directly. During editing Sue derives
unmarked handles from neighbouring keys. Explicitly choosing Smooth, Hold
or Linear clears the corresponding marker.

Moving or pasting a key replaces a key at the destination, including its
marker. A shorter interval limits the reach of the two handles so their
times stay ordered. A key without a following segment loses its marker.
Undo restores both the original curve and its markers.

### Animate Pins

Select an unlocked raster and open **Animation > Timeline > Animate
Pins**. In **Place Pins**, put an anchor where the drawing should stay
still and another at the point to move. In **Pose Pins**, move to a
later frame and drag the second pin. Its first move sets a resting key
on frame one. A single pin translates the layer. Several pins bend it
as one surface. Use separate layers for parts that should move
independently.

The X and Y fields are raster pixels. Place Pins moves the binding on
every frame, preserving its keyed offsets. Pose Pins changes only the
current key. Choose Hold, Linear or Smooth for the outgoing segment.
Key All records the current pose of every pin. Return to Rest sets the
selected control to its binding on the current frame. The diamonds and
Previous Key and Next Key follow the selected pin. In Pose Pins, drag a
diamond to move that pin's key. A drop on another key of the same pin
replaces it. A drag on the blank strip scrubs through the frames.

Use Space for playback, the arrow keys to step, Home or End to jump,
Shift to constrain a drag, the wheel to zoom, the middle button to pan
and F to fit. Undo and Redo in the dialog affect only its draft.
Cancel discards it. OK records one document edit. On a still page the
first change creates a 48-frame timeline at 24 fps in that same edit.
Existing timelines keep their rate and length.

The optional layer property `anim.pins` stores a three-element list.
Version 1 has an integer 1, a Boolean recording whether the rig enabled
layer keyframes and a list of up to 24 bindings. Resting anchors alone
leave painting available. When removing the last pin key, the editor
releases its keyframes switch if no other motion needs it.
Each binding is a list containing a UUID as text and a Vec2 resting
position. The matching Animation channels `layer.pin.<uuid>.x` and
`layer.pin.<uuid>.y` store displacement from rest. Both positions and
offsets are fractions of the raster's width and height. Missing keys
mean zero displacement. The layer keyframes switch also controls pins.
Timeline moves, repeats and frame ranges carry these curves. A paste
requires the matching binding IDs. Graph Editor and motion presets
continue to edit the ordinary layer or camera values.

The CPU compositor samples a bounded inverse grid in raster space,
before layer, folder and camera motion. Posed pixels and masks use the
same mapping on the canvas and in animation output. No warped bitmap
is stored. An unposed frame uses the original raster path. Code that
does not understand the pins can preserve the property and animation
channels while showing the source layer.

### Repeating a frame range

Drag across the frames and tracks to reuse. Choose **Animation > Edit
Track > Repeat Selection** or right-click the selection. Set the number
of extra passes. **Ping-pong** alternates direction and skips the shared
turnaround frame. For example, two extra passes of frames 1, 2, 3 add
frames 2, 1, 2, 3. The dialog shows the inserted range and total length.

Repeating inserts frames directly after the selection and shifts later
exposures and motion on those tracks. Other tracks, including audio,
keep their timing. Exposure runs retain their holds, blanks and links to
the original drawings. A selection can start or end inside a tween. Sue
splits its cubic at the boundary, mirrors the handles on a reverse pass
and pins any handles that automatic smoothing would change at a join.
These edits use the same curves, clips and handle markers as hand edits.
Undo restores the complete selection edit in one step.

Cut, copy, paste, move and delete also handle mixed rows of layer keys,
camera keys and cel exposures. Paste onto matching rows in the same
order or click the first original row to reuse all the source rows.
Drawings stay in their own animation folder. Locked rows, incompatible
destinations and edits past the 100,000 frame limit reject the entire
edit. A locked source can still be copied.

### Motion presets

Pick a layer, animation folder or camera row. **Animation > Edit Track >
Motion Presets** is also available from the row's context menu. Choose
**Save Motion** and give it a name. A selection of two or more frames
captures just that interval, even if it begins inside a tween. A single
picked frame saves the whole motion between the first and last keys.
The preset contains the keyed channels, including shaped handles, source
dimensions and frame rate. The drawing and layer identifiers stay behind.

Choose **Apply Motion** on another row of the same kind. Layers and
animation folders share presets. Cameras have their own. The preview
shows the resulting curve for each channel. Select a range to fit the
motion to it, or start from the playhead and keep the duration, keep the
frame count or set a new one. Sue keeps simultaneous keys together and
rejects a span too short for the distinct poses.

**Start from current pose** adds the recorded changes to the current
values and applies scale changes as ratios. Turn it off for the recorded
values. **Scale positions to canvas** adjusts horizontal and vertical
coordinates and pivots independently. Angles and zoom do not change with
page size. Camera angles use radians internally and appear in degrees.
Applying changes only the preset's channels. Sue preserves the preceding
frames and resumes later keyed motion on the first frame after the range.
Without later keys the final pose holds. Applying turns on layer
keyframes, including previously disabled curves. Undo restores the
original keys, clips and timeline length together.

Motion Presets also offers rename, remove and **Undo Library Change**.
These affect the local library, separately from drawing history. **Export
Motion** and **Import Motion** exchange individual `.suemotion` files.
Duplicate imports receive a numbered name. The Paint data folder stores
`motion_presets.suemotions` as an atomic snapshot of named presets. Each
version 1 entry records seven channels in timeline order with local frame
offsets, native values and cubic handles. A file is limited to 8 MiB and
the library to 2,048 entries or 32 MiB.

### Storyboard and animatic

Open **Animation > Timeline > Storyboard** on a picture with a timeline. **Add
Panel** takes the selected range or holds the current drawing for one
second. **Add Selection to Storyboard** does the same from the timeline.
**From Labels** makes a panel from each label up to the next one, ending
at the last frame of the active timeline. A one-frame label lasts one
source frame. Each panel has a title, notes, source timeline, first and
last frames, and a duration in storyboard frames. Equal endpoints hold
one drawing. Set the last frame earlier than the first to run backwards.
Changing duration samples the range evenly, keeping both endpoints when
the duration exceeds one frame.

Click a card or use Page Up and Page Down. Duplicate, move earlier or
later, or remove the selected card. **Play Animatic** and the frame
slider preview the board at its saved rate. Space toggles playback when
no field has focus. Double-click a card or choose **Go to Drawing** to
accept the board, switch timelines if necessary and jump to the card's
first frame. **Previous Panel** and **Next Panel** outside the dialog
wrap around the board. Accepting the draft, including a timeline switch,
makes one undo step. Escape discards the draft. Export accepts the draft
before opening a file chooser.

The picture property `anim.storyboard` is a map with integer `version`
(3), `rate` and `denominator`, boolean `camera` and ordered list `panels`.
The rate comes from the timeline where the board was started and stays
fixed through timeline changes. Each panel map stores text `id` (a UUID
of its own, which an edit list knows the panel by), `title`, `notes` and
`timeline`, zero-based inclusive integer `first` and `last`, positive
integer `duration`, integer `overlap` with text `transition` (`dissolve`
or `wipe`), and integer `sound_in` and `sound_out`. A copy of a panel
gets a new `id`. A board holds up to 512 panels of at most 100,000
frames each. Removing the final card removes the board.

A panel's `timeline` matches a UUID string in `anim.storyboard.source`,
assigned on the first accepted reference and carried with the timeline
when stored aside or switched. The picture and the storage slot can both
change which timeline they show. The UUID continues to identify the
original timeline even if it is renamed. Panels reference source frame
numbers directly. Editing exposures changes what they show. If a range
no longer fits, adjust the endpoints, choose another timeline or remove
the panel before exporting. Layers, camera keys and motion keys remain
shared across timelines in the picture.

Previews and exports use the output crop and optional camera, omit draft
layers and show transparency over white. The PDF contact sheet shows
six cards per letter page with timing and an excerpt of long notes.
Bookmarks carry each card's title and notes. The Motion JPEG AVI fits
within 640 by 360 pixels and allows 48 MiB including sound and index.
Both exports run on a snapshot, check cancellation and destination
changes, and replace the target only after writing the temporary file.

**Play and export sound** uses each panel's own timeline, with its
clip positions, cuts, fades, volume and mute state. A held panel plays
the dialogue at normal speed from its first frame and falls silent at
the end of that timeline. A moving panel plays the sound between its
inclusive source frames, backwards when the picture runs backwards.
Fitting that interval to a different duration changes speed and pitch.
The preview loads at most eight seconds of stereo samples at a time.
The sound checkbox is a session preference and leaves the board data
unchanged. The PDF never includes audio.

### Edit lists

**Export Edit List** writes the storyboard for an editing program, as
OpenTimelineIO (`.otio`) or CMX3600 (`.edl`). A picture without a
storyboard is sent as its timeline, a shot for each label. The shots are
movies or numbered PNG pictures that hold exactly the frames of their
panel, and every recording that is heard is a WAV in 24 bits (32-bit
float when it goes over full scale). They go in a new folder beside the
list, so no earlier export is written over. Where a system hands out one
file only, the list and its files are one ZIP.

Editing programs know the rates 24, 25, 30, 48, 50 and 60 and their NTSC
forms. A storyboard at a rate that divides one of them (12, 8, 15, 12.5)
goes out at that one, with every frame in the movie or the pictures held
two or more times. A list that comes back is counted down again, and only
lengths that do not fit are rounded and said to be.

The list starts at one hour. In the `.otio`, `metadata.sue` keeps the
exact rate on the timeline as `rate`, `[numerator, denominator]`, and on
each clip `shot` (the panel's `id`), `timeline`, `first`, `last` and
`frames`: the part of which timeline the movie was made from. Notes are a
marker on the clip. A dissolve reaches half of its frames back over the
cut and half past it. The `.edl` counts without dropped frames, has the
fade at the start of the shot it leads to, four sound tracks, and the
panel's `id` in a comment `* SUE SHOT:`.

**Import Edit List** reads either format from any program. A shot is
known by its id, else by the name of its file, else by its title. Only
the order, the lengths, the frames shown, the fades and the names are
taken over, in one undo step, after a list of what changes. What has no
place in a storyboard (gaps, new clips, effects, moved sounds, markers)
is listed. `sue_io::cut` holds the plain model with both formats, and
`sue_picture::anim::storyboard::exchange` turns it into a board and back.

### Mouth timing guides

In Audio Clip Settings, choose an unlocked animation folder under
**Lip cues on**. **Open above** sets the level for O (mouth open).
The guide drops to C (closed) about 6 dB below the opening level.
Check the preview before accepting. The source is the clip's peak
level including trims, gain and fades. Music and other voices will
also trigger labels. The guide does not recognize speech or draw cels.

Existing labels take priority. OK saves ordinary ranges on the folder
track and pending audio changes in a single edit. Undo before trying
a different threshold on the same range. The analysis is limited to
8,192 frames and eight million samples across channels per clip.

### The Audio Mixer

A strip of the mixer (a track, Dialogue, Music, Effects or Master) keeps
its mute and solo beside its track: a track in `muted` and `mix.solo`, the
others in the sequence properties `mix.<group>.mute`, `mix.<group>.solo`
and `mix.master.mute`. The first time a level or a pan moves the strip
gets an entity of the class `sue.paint.mixer_strip`, named by
`mix.strip`, `mix.<group>.strip` or `mix.master.strip`. Its `mix.level`
(decibels, -60 is silent, 12 the most) and `mix.pan` (-1 to 1) are
properties, or the channels of its `Animation` when they are keyed. So
they are keyed, eased, dragged and undone as the values of a layer are.

`anim::audio::Mixer` is the one place where sound is mixed, for playback,
movies and WAV files alike, in f32 at 48 kHz. Any stretch of it is the
same whether it is asked for whole or in pieces. While no strip is moved
the clips are summed as they were before there was a mixer. Pan is a
balance: the near side stays as it is and the far side is turned down in
a straight line, to nothing at the end of the dial. The safety limiter
on Master looks ahead and only works where the mix goes over full scale.
Everywhere else the samples are left as they are.

Muted always wins. While anything is soloed, only what is soloed or goes
to a soloed group is heard.

The effects of a strip are plain numbers beside its mute: `mix.low_cut`
(hertz, 40 to 200), `mix.eq.low`, `mix.eq.mid`, `mix.eq.high` (decibels,
-12 to 12), `mix.compressor`, `mix.reverb` and `mix.reverb.size` (percent)
on a track, and the same names after `mix.<group>.` or `mix.master.` in
the sequence. A value at rest is not written (0, and 50 for the size), so
a strip without effects has nothing and costs nothing. They have no keys.
The sound goes through them in this order, then to the fader.

Filters, the Compressor and the Reverb remember what they heard, yet every
stretch of the mix is the same however it is asked for. The timeline is
cut into parts of a fixed length, and the effects begin each part anew,
long enough before it that what is missing is more than 80 dB down. So a
start in the middle, an export of a few frames and the whole film have
the very same samples. What the Compressor's look ahead delays is made
good. The sound of a timeline ends when its last reverb has. In the file
of one group Master's Compressor follows the full mix, so the files still
add up to it.

### Movie sound

In **File > Export Animation > Movie**, **With the timeline's sound**
includes stereo audio in both MP4 and Motion JPEG AVI. AVI uses 16-bit
PCM at 48 kHz on every platform. Muted tracks, disabled clips and clips
with zero gain contribute nothing. A range without overlapping audible
clips produces a video-only file. The movie mixes the selected range in
blocks and pads a rounded final video frame with silence. At fractional
frame rates the sample boundary is calculated from each absolute frame
number so rounding never accumulates over the edit.

The desktop AVI writer streams one picture and its audio at a time into
a seekable temporary file. It keeps the frame index in memory and fills
the header when the export finishes. Classic RIFF limits the whole file
to just under 4 GiB. In the browser the virtual file store needs a
complete file buffer. A failed or cancelled export leaves the previous
file in place.

## The 2D camera

A camera folder is a layer folder with `folder.camera` set to true. Its
`Animation` extension keys `camera.x` and `camera.y` (the middle of its
view), `camera.scale`, `camera.angle` (radians), `camera.pivot.x` and
`camera.pivot.y` (the centre of rotation; the view's middle when
missing) and `camera.opacity`. A value not keyed is read from the
folder's property of the same name, except the opacity, which only keys
set (without them the folder keeps its own).
