# Local Sue MCP

Sue can run a private drawing session for a local agent. Each client starts its own
`sue-cli` process. The client talks to it over standard input and output. There
is no listening port. A session does not attach to an open Sue window.

## Start a session

Create an empty folder for the project. Put copies of any input files there.
In a client that accepts an `mcpServers` configuration, replace the two example paths
with the full path to Sue's console executable and your project folder.

```json
{
  "mcpServers": {
    "sue": {
      "command": "C:/Sue/bin/sue-cli.exe",
      "args": ["mcp", "--workspace", "C:/Art/Flight", "--cpu"],
      "env": { "SUE_THREADS": "1" }
    }
  }
}
```

On a different client, use the same executable, arguments and optional environment
setting for its local stdio configuration. The workspace must already exist.
A source build uses `cargo build --locked -p sue --bin sue-cli`.

Use `--cpu` for a lighter session with canvas and layer images. Omit it to enable
offscreen window screenshots on machines with a compatible GPU. The first tool
call starts the engine. Discovery alone can run without loading the drawing app.

Try this instruction with the connected agent.

> Start a new World Space shot in Sue. Use two drawing planes and one animation
> folder with three cels. Draw on the cels. Pan the camera and move the character
> independently. Show me the first, middle and last frames. Save a new editable
> project called Flight.sue and a proof called Flight.png in the workspace.

## Try a complete scene

The [postcard example](../tools/mcp_postcard.py) uses Python 3 and the
standard library. From the source tree, run this with an empty output
folder. Replace the executable path with your build.

```text
python tools/mcp_postcard.py C:/Sue/bin/sue-cli.exe "My postcard"
```

It draws a sunset with a moving swallow, creates twelve cels, keys the
camera and bird independently and writes an editable `Evening Flight.sue`
and all 24 frames. The sample uses the CPU option and one worker.
Its `Studio` class shows the actual JSON requests and how to handle
tool errors without a separate library.

## Find an action

| Tool | What it does |
| --- | --- |
| `sue_state` | Read the focused picture, canvas size, layers, timeline, revision and pending file choice. |
| `sue_catalog` | Search the installed commands, templates, editable examples or applets. Use `offset` for another page. |
| `sue_action` | Dispatch an exact command ID, open an applet, start a template, undo or redo. |
| `sue_ui` | Find controls by label, click, drag, scroll, type or send keys in the private window. |
| `sue_canvas` | Start a picture of a specific size, add a raster layer or add a timeline. Inspect folders and holds or move a cel boundary. |
| `sue_inspect` | Read sample pixels, bounds, coverage, a palette and text grids for a frame, layer or window. |
| `sue_layer` | Find the paint under a point, select and adjust layers, fold folders and change stacking order. |
| `sue_path` | Paint lines, curves, pressure contours and antialiased fills as one raster edit. |
| `sue_ink` | Search built-in presets and paint real pressure-sensitive strokes on a raster layer. |
| `sue_cel` | Create, inspect, expose, hold and reuse animation drawings. |
| `sue_sheet` | Inspect, preview and edit dialogue and camera columns on the active exposure sheet. |
| `sue_light` | Inspect and key light and fog on standalone 3D models and World members. |
| `sue_playback` | Inspect playback markers and set frame preparation, preview size, timing and the 2D camera view. |
| `sue_storyboard` | Inspect a panel, preview timing, or apply one storyboard edit. |
| `sue_timing` | Inspect actor timing and set independent drawing and movement rates for a range. |
| `sue_motion` | Inspect, preview, add and clear 2D layer and folder keys. |
| `sue_vector` | Create or inspect the editable strokes in a cel. |
| `sue_text` | Inspect, preview and edit native text layers. |
| `sue_between` | Check matches, preview and generate vector inbetweens. |
| `sue_raster_between` | Plan, inspect and insert guided raster cels between two drawings. |
| `sue_color_pins` | Place color marks and exclusions, review an Auto Paint Frames pass and paint linked masks. |
| `sue_camera2d` | Frame a shot and key a 2D camera. |
| `sue_limb` | Set up and pose a two-part arm or leg and an optional hand or foot. |
| `sue_avatar` | Rig layered character art, inspect a pose and export a VTuber avatar or source art. |
| `sue_swatches` | Edit Project Colors, place color keys and save or apply a named look. |
| `sue_timeline_effects` | Sample, preview and key an ordered set of layer effects. |
| `sue_world` | Inspect cameras, planes and models. Animate cels, poses, shared lighting, shadows and camera movement. |
| `sue_preview` | Get a PNG of a frame, raster layer or offscreen window, or save a new PNG. |
| `sue_file` | List files, open a private copy, drop a file, import frames, exchange exposure sheets, export animatics, answer a picker, save a new .sue checkpoint or export .clip, .psd or .psb. |
| `sue_batch` | Run up to 64 ordered calls. Each edit keeps its native undo boundaries. |

Search accepts multiple words in any order. Exact control labels and
command IDs appear before partial matches. For example, searching for
`Fly` finds the camera control ahead of a layer named Flying koi.

The first text block in a successful tool result holds a JSON object. A preview
can add an image block. Pass the returned `revision` back as `if_revision` to
reject an edit based on stale document state. The revision tracks document and
settings changes. It does not identify the current pointer, dialog or playhead.

## Inspect a drawing without images

Call `sue_layer` with `{"action":"list"}` to get layer IDs, names, kinds,
parent folders, offsets, opacity, blend modes, selection, references and
lock information. Read `layers` from bottom to top. When there is a
`next_offset`, request another page with that `offset`. Ask for
`{"action":"inspect","layer":"LAYER"}` to check a single row. An ancestor
may hide a visible layer or protect its contents. The playhead can hide
unexposed cels. Check `effective_visible`, `effective_locked` and
`timeline_hidden` where present.

To find overlapping parts without changing visibility, call `sue_layer`.
For example, try this on frame 6 of Wave in the editing view.

```json
{"action":"at","point":[184,309],"frame":5,"camera":false,
 "drafts":true,"paper":false}
```

Read the result from front to back. `top_layer` is the first hit ID or
null. The `layers` array includes paint covered by other layers at that
pixel. Follow `next_offset` until it is null. Each hit gives you the
nearest parent first in `ancestors`. For exposed cels, check `cel`,
`key`, `held` and the inclusive `first_frame` and `last_frame` before
changing a drawing. Frame and pixel coordinates start at zero. Omitting
the frame uses the playhead. The query leaves the selection, visibility
and playhead alone.

The default view includes paper, applies the camera and skips drafts,
like `sue_inspect`. The editing example above skips paper and includes
drafts. Masks, clipping and exposure affect hits. A rendered World or
a folder with effects can return a single composite hit. The query
omits onion skins and temporary previews. For generated 3D and effect
images, the budget is 16,777,216 pixels each and 33,554,432 total.

Folding a folder changes the palette only. Read `row_hidden` and
`collapsed_ancestor` if a selected layer is missing from the list on
screen. Use `{"action":"update","layer":"FOLDER","expanded":true}`
to open one folder. Use `sue_action` with `kind:"command"` and
`id:"layer.reveal_active"` to open the selected layer's path, or
`id:"layer.collapse_all"` to close every folder.

For a quick check at several locations, send this to `sue_inspect`.
Use at least one sample and leave out `grid`. This skips the summary
statistics. A point still has to lie inside its source and crop.

```json
{"source":"canvas","frame":5,"samples_only":true,
 "samples":[[143,289],[184,309],[221,318],[152,308]]}
```

Use `sue_inspect` to read a small area with exact check points.

```json
{"source":"layer","layer":"LAYER","crop":[20,20,120,100],
 "samples":[[24,24],[72,48],[93,72]],"grid":24}
```

The origin is the top left. Layer pixels are local to the raster before
placement, blending or camera transforms. The crop excludes the right
and bottom edges. Samples stay in the original coordinate system. Up
to 64 points return straight RGBA bytes in request order. A grid of up
to 96 cells on its long side reports two sets of rows, brightness and
alpha, with a legend. A dot in brightness means empty. The palette groups
similar colors. Use the samples for exact comparisons.

Check `content_bounds`, `coverage`, `opaque` and `pinholes` to catch a
missing cel or isolated clear pixels. The pinhole count includes only
one-pixel holes with four opaque neighbors inside the crop. A bright
pixel may also be a deliberate highlight. Keep corrections explicit.

- Use `{"source":"canvas","frame":6,"paper":false,"grid":32}` for the
  composited artwork on a transparent background. Frame numbers start
  at zero. Omitting the frame uses the displayed playhead.
- Use `{"source":"window","grid":40}` for the editor when the session
  has window capture. Use `sue_ui` with `action=list` for labels and
  control bounds even without capture.
- Use `sue_preview` on the same layer or frame to see an image. A
  text-only client can use the preceding calls by themselves.

### Save a PNG with transparency

Call `sue_preview` with `{"name":"Hair.png","paper":false}` to save the
canvas as a transparent PNG. Stills need no timeline. Add `"frame":6` to
select an animation frame and `"side":480` to limit the longest edge.
Painted background layers remain visible. Use `sue_layer` to hide them
first or choose `{"source":"layer","layer":"Hair","name":"Ink.png"}`
to save the original pixels of one named raster. Supply a fresh filename
each time. Omit the name to return the image to the client.

## Paint curves and organize layers

Make a picture, then call `sue_canvas` with
`{"action":"layer","name":"Hair"}`. Pass the returned layer ID to
`sue_path`. The following lock of hair fits a 160 by 140 canvas.

```json
{"layer":"LAYER","seed":81,"paths":[
 {"d":"M 18 24 C 67 3 132 30 122 123 Q 91 60 18 24 Z",
  "fill":"#29223F","stroke":"#19112A","width":2.5},
 {"d":"M 40 27 Q 96 35 110 85","stroke":"#FF966D",
  "width":5,"pressure":[[0,0.05],[0.4,1],[1,0.03]]}
]}
```

Paths use uppercase absolute commands. M moves, L draws a line, Q and
C draw quadratic and cubic curves, and Z closes a contour. Fills use
the even-odd rule and implicitly close open contours. A stroke closes
only with Z or an explicit return to its start. Fill and stroke accept
`#RRGGBB` or `#RRGGBBAA`. The optional opacity multiplies each. Pressure
follows arc length, with two to 64 increasing fraction and pressure
pairs beginning at fraction zero and ending at one. For a textured
stroke, pass a `preset` ID from `sue_ink` in the path. Omit it for a
precise round stroke. Use `sue_ink` for tablet tilt and barrel rotation.

Each successful path batch paints a visible, editable RGBA8 layer,
reports changed pixel bounds and takes one undo. The result is raster
art. Keep path descriptions if you plan to revise their control points.
Split large drawings at natural layer boundaries. The limits are 128
paths, 512 contours, 8192 segments and 65536 pixels of stroke travel per
request. Check a crop with `sue_inspect` after painting.

Use these `sue_layer` actions to keep the project editable.

- `{"action":"folder","name":"Character"}` creates a folder.
- `{"action":"move","layer":"LAYER","folder":"FOLDER"}` places a layer
  at the top of that folder. Use `"root"` for the document root or
  supply `above` with a sibling layer ID to control the stacking order.
- `{"action":"update","layer":"LAYER","name":"Hair ink","opacity":0.85}`
  changes properties together. The same action accepts `visible`,
  `blend`, `clip` and `alpha_locked`. Read the available blend names
  first. Use the timeline controls to change cel exposures.
- `{"action":"select","layer":"LAYER"}` changes the active layer.
  Selection alone leaves the undo history alone.

## Make an animated drawing

1. Call `sue_action` with `{"kind":"template","id":"world"}`. For a custom
   size use `sue_canvas` with `{"action":"new","width":640,"height":360}`,
   then `{"action":"timeline","fps":12,"frames":24}` and `sue_world` with
   `{"action":"new_camera"}`.
2. Call `sue_world` with `{"action":"new_plane","name":"Swallow"}`.
   Use its returned `member` UUID as the target. The `list` action reports
   each member's placement and the cel visible at the requested frame.
3. Find a brush with `sue_ink` and `{"action":"list","query":"pencil"}`.
   Each result lists the supported [brush media](#brush-media-in-sue_ink)
   settings and their defaults.
   Replace `LAYER` below with the actual raster UUID. This paints in source
   pixels. Pressure is optional and ranges from zero to one.

   ```json
   {"layer":"LAYER","color":"#18406F","size":15,
    "points":[[40,100,0.2],[112,64,1],[185,108,0.3]]}
   ```

   To model a pen, add both tilt axes after pressure, then optional twist.
   Each tilt axis ranges from -1 to 1. Twist is in degrees from 0 to 360.
   Omitted angles retain the last values in the stroke. The first point
   starts upright unless you give angles. The optional `speed` is in
   layer pixels per second, from 100 to 12000. The default is 1500.

   ```json
   {"layer":"LAYER","preset":"sue.pencil.pencil","size":28,
    "controls":{"size":{"input":"tilt","min":0.2},
                "flow":{"input":"pressure","min":0.1}},
    "points":[[18,48,0.2,0,0],[92,25,1,-0.6,0.5],[190,72,0.45,0,0]]}
   ```

   Look up the available controls and inputs in the live `sue_ink`
   schema. Each override replaces the preset's bindings for just that
   parameter. The endpoints multiply the base amount, except for
   `angle`, which adds degrees. Swap endpoints to reverse a response.
   A `strokes` entry can change individual controls inherited from a
   batch. These settings affect this call only. A round, uniform tip
   can look the same at any rotation. Try `sue.pen.calligraphy` with
   `"controls":{"angle":{"input":"twist"}}` to see barrel rotation.

   A paint response includes a `seed`. To reuse the same texture and pressure
   variations on another layer, send that integer back at the top level with
   the same points, style and stroke order. A seed can be 0 to 4294967295.
   Mixing brushes also depend on the underlying pixels. Leave the seed out
   for a fresh deposit on each edit.

4. Call `sue_world` with `{"action":"animate_plane","member":"LAYER"}`.
   The returned member now denotes the folder. Use it for placement, facing,
   and `new_cel`. Use the returned cel UUID for ink. A held drawing is shared
   by all its frames. Use `duplicate_cel` for an independent copy. Give the
   animated member and a zero-based frame. Check the returned frame before
   editing, as occupied assignments advance. `mark_cel` takes the same target
   and a role of `key`, `breakdown`, `between` or `clear`. Check `drawing_role`
   with `list`. Duplicates begin unmarked. Converting a plane preserves
   the trimmed exposures, gaps and rates of other timelines in the project.
   The original drawing can be hidden at frame zero. Use `sue_canvas` with
   `action=exposures` and the new folder ID to check the current take.
5. Use `key_placement` for folder motion and `key_camera` for the shot.
   Frames start at zero, and angles use degrees. Unspecified numeric channels
   retain their evaluated values. Here is a camera move using `sue_batch`.

   ```json
   {"steps":[
     {"tool":"sue_world","arguments":{"action":"key_camera","frame":0,"yaw":0}},
     {"tool":"sue_world","arguments":{"action":"key_camera","frame":12,"yaw":12}}
   ]}
   ```

6. Inspect frame six with `sue_preview` and `{"frame":6,"side":480}`.
   Omitting `side` gives a full-resolution canvas render. Set `name` to a
   new PNG filename to publish the image. A smaller proof uses a white ground.
7. **Save before disconnecting.** Use `sue_file` with
   `{"action":"save","name":"Flight.sue"}`. To verify the result, start
   a second session and open it with `{"action":"open","name":"Flight.sue"}`.

### Live artwork in World Space

In the active picture, use `sue_layer` to find an unlocked vector layer, text layer or ordinary layer folder. Keep the camera outside the folder. Call `sue_world` once per line, replacing the placeholders with the returned IDs.

```json
{"action":"attach","camera":"CAMERA","member":"FOLDER"}
{"action":"list","camera":"CAMERA","frame":0}
{"action":"place","camera":"CAMERA","member":"FOLDER","x":0.25,"z":-1.5}
{"action":"facing","camera":"CAMERA","member":"FOLDER","facing":"fixed"}
```

The original layers stay in the picture. The camera sees one plane for the entire folder. `list` still reports `kind` as `plane` and identifies a live source with `live_source` and `source_kind`. For these sources, `source_kind` is `text`, `vector` or `folder`. On an attached child, `sue_layer` shows the owning camera as `world` and the root plane as `world_member`.

Use a live folder's root ID for placement. The four actions `place`, `key_placement`, `facing` and `detach` also accept an editable child's ID. The reply identifies the root in `member` and the submitted child in `requested_layer`. Changes affect the whole folder. Exposure cels still require the animated member's ID.

For a picture with a timeline, set `key_placement` on the plane and `key_camera` on the camera at zero-based frames. Use `sue_preview` to inspect the shot. `animate_plane` is reserved for raster drawings. Append strokes to a native vector source in its own layer coordinates with `sue_vector`. In Sue Paint, **Edit source** opens the flat artwork, and **Back to World Space** shows the result through the camera.

To return a source to ordinary compositing, first release any World Space parent links with `release`. Then call `sue_world` with `{"action":"detach","camera":"CAMERA","member":"FOLDER"}`. Detach keeps the original layer hierarchy and the stored placement curves. The curves take effect again on reattachment.

To attach an existing animation, pass the raster animation folder ID to
`attach`. Each timeline needs a matching exposure row. A frame-specific
`list` reply identifies that member as `animated_plane` and its source
as `animation`. Look up `held_cel` for the drawing on that frame or
null in a gap. Use that cel ID for ink and the folder ID for transform
keys, facing and detach. Use `animate_plane` only when converting a
single drawing into a new animation.

## Reuse a view and make a cut

The `sue_world` list includes this camera's `shots` and `camera_keys`.
A shot stores a lens, angles, pan and travel. Layer positions, poses and
lighting stay independent. Camera keys are zero-based frame numbers. They
exclude object transforms, opacity and drawing changes.

- `{"action":"save_shot","name":"Courtyard","frame":0}` remembers the
  sampled camera and returns a zero-based shot index. A camera can have
  64 views with different names of up to 80 characters.
- `{"action":"use_shot","shot":0,"frame":12,"ease":"smooth"}` keys a
  move to that view. An existing key keeps its interpolation. On a still
  picture, omit frame to set the camera directly.
- `{"action":"cut_shot","shot":0,"frame":24}` cuts to the selected framing.
  Sue preserves earlier frames and holds each camera channel until its
  next key. A key can appear on frame 23 to finish the previous move.
- `replace_shot` takes a shot index and a frame. `rename_shot` takes a shot
  index and a name. `delete_shot` takes the shot index. These operations
  keep existing keys intact. Refresh `list` after removing a shot.

## Attach artwork to a figure

In a World Space camera, call `sue_world` with these actions. Use each
returned member ID in place of the labels below.

1. Add a figure with `{"action":"add_model","model":"figure"}`. Use the
   result as ACTOR. Ask for `{"action":"rig","member":"ACTOR"}` to
   discover its presets and zero-based joints. Angle triples are bend,
   twist and swing in degrees, in the joint's own coordinate system.
2. Call `{"action":"pose","member":"ACTOR","preset":"Wave"}` or supply
   a `joint` and one or more of `bend`, `twist`, `swing`. Angles respect
   joint limits. On an unkeyed figure, omitting the frame sets a static pose.
   Use `key_figure` to start animating.
3. Use `new_plane` with `sue_ink` or add a small model. Use that layer as
   PROP. To move it to joint 7 of the built-in figure, call
   `{"action":"bind","member":"PROP","parent":"ACTOR","joint":7,"snap":true}`.
   Omit `snap` to keep its position or omit `joint` to follow the layer.
4. The `list` result shows editable local `placement`, evaluated
   `world_placement`, `parent`, `joint` and `broken_parent`. Use `place` or
   `key_placement` on PROP to edit its offset, or key ACTOR to move both.
5. With a moving parent, specify the sample frame when binding or releasing.
   `{"action":"release","member":"PROP","frame":8}` keeps its position
   at frame 8. A child with its own placement keys must keep its current
   parent until those keys are removed, even if keys are disabled.

## Animate a body, hands and props

Create a timeline with `sue_canvas` first. With ACTOR from the previous
section, send each line separately to `sue_world`. Frame indices start at
zero. Sue's timeline displays the first frame as 1.

```json
{"action":"key_figure","member":"ACTOR","frame":0,"preset":"Stand","right_hand":"Holding","ease":"smooth"}
{"action":"key_figure","member":"ACTOR","frame":12,"preset":"Wave","right_hand":"Holding","ease":"hold"}
{"action":"pose","member":"ACTOR","frame":6,"joint":8,"swing":-60}
{"action":"rig","member":"ACTOR","frame":6,"joint":10}
```

- Use `rig` to look up joint IDs, rotation ranges, body presets and
  `hand_presets` before posing a different model. With a joint ID, the
  reply includes its evaluated `socket` in world coordinates. Left and
  right always refer to the figure's own hands.
- `key_figure` records the visible pose and intrinsic model placement.
  A body preset applies first, then the optional `left_hand` and
  `right_hand` presets, then individual joint angles. Omitting the
  preset keeps the other joints at their sampled angles. A pose on an
  animated figure needs a frame. Editing a key keeps its existing ease.
- Check `figure_keys`, `figure_keyed`, `figure_ease` and `partial_pose`
  with `rig`. Key frames include stops for individual joint curves.
  `figure_ease` is null between keys and `mixed` when the keyed axes use
  different interpolation. To change how the pose leads to the next one,
  call `{"action":"ease_figure","member":"ACTOR","frame":6,"ease":"linear"}`.
  Use `hold` for stepped motion or `smooth` for curves.
- `{"action":"remove_figure_key","member":"ACTOR","frame":6}` removes the
  pose at that time. After the last pose key is gone, the original
  model pose shows again. World placement, camera motion and the cels
  of an attached drawing stay independent. Use `sue_preview` on two
  frames and check that the prop follows the intended joint.

## Working inside the app

A command may open a dialog. Check its result and inspect `sue_ui` before you
continue. A successful dispatch alone does not mean the document changed.
Use `{"action":"list","query":"OK"}` to find a button and
`{"action":"click","control":"ID"}` with its current token. Controls belong
to one layout. Search again after editing, resizing or switching panels.
Static text such as instructions or warnings appears as read-only
`Label` rows. The value of a text field is not used as its name.
UI positions are window points. The initial viewport is 1440 by 900. Use `canvas_bounds`
from `sue_state` when positioning a drop. Use `sue_file` to answer or cancel
a pending picker. Folder selection is unsupported.

For gestures on a particular painted pixel, read `sue_state.canvas_transform`.
Each row `[a,b,c]` of `picture_to_ui` gives one coordinate as
`a*x + b*y + c`. For column 20 and row 9 use the center `[20.5,9.5]`.
Use `ui_to_picture` for the reverse mapping. The coordinates refer to the
whole picture. Layer-local pixels may differ after a transform. This
Python example uses the result of `sue_state` in `state`.

```python
matrix = state["canvas_transform"]["picture_to_ui"]
x, y = [a * 20.5 + b * 9.5 + c for a, b, c in matrix]
left, top, right, bottom = state["canvas_bounds"]
assert left <= x < right and top <= y < bottom
```

Check that no floating control covers the point. Refresh the state after
changing the view, playhead, layout or active tab. If `canvas_unavailable`
appears, follow its instructions. Close a modal or finish an active edit
first. After changes, call `sue_ui` with `action=wait` and read a fresh
state. Never reuse bounds or matrices from another view. The example
targets the active flat picture. Use plane-local drawing tools to edit
the source of a 3D projection.

A drop can open a review without changing any pixels. For example, use
`sue_file` with `{"action":"drop","name":"Juniper.suebrush"}`. When
`pending_review` is true, inspect the controls with `sue_ui`. Review the
tools and any eraser warning before choosing Add to Sub Tool or Cancel.
New brushes belong to this session's private profile. Repeated errors
report on the call that raised them, even if an older notice is visible.

Drop one `.sut`, `.abr`, `.gbr` or `.gih` on an open canvas with
`sue_file`, for example `{"action":"drop","name":"Kite Reed.sut"}`.
A successful installation returns `brush_import` even when `changed` is
false. Check `added` and `skipped`, then `tool` (tool ID) and `picked`
(selected sub tool display name, shortened over 256 characters).
`preview`, `missing` and `temporary` count added tools with substituted
previews, missing materials or unsaved resources. Counts can overlap.
`file` and the session-local `serial` distinguish repeated imports.
The palette belongs to this private session. Installing a brush alone
adds no drawing undo step. Use `sue_ui` to draw with the selected brush.

Use `{"action":"drop","name":"Tide pool.suepack"}` for a material pack.
Opening the pack also starts a review. Inspect `sue_ui` for the pictures,
tags and possible conflicts. Review the selected items and choose Add to
Library or Cancel. The library belongs to the private profile. Placing a
material on the page is a separate edit that you can undo. Save the pack
through the picker to share the materials with another session.

A batch stops on its first error. Earlier edits and published files remain.
Check the state before retrying. Use `strokes` in a single `sue_ink`
call to group up to 64 strokes on one layer into one undo step.
The tools accept up to 4096 points across those strokes.

## Scope and limits

Use this with trusted local clients and trusted project inputs. A session
uses a private profile and works on staged input copies. File tools accept
simple workspace filenames and create fresh outputs. They refuse path
traversal, existing outputs and symbolic link inputs. Standard application
Save operations may stay in temporary storage. Explicitly publish work with
`sue_file`. The profile is temporary and may be lost at exit.

The agent process disables normal system clipboard, screen picker, physical
camera, external viewer and native file picker helpers. Package downloads
are offline. These safeguards do not provide an operating-system sandbox.
Commands that require real devices, native windows, unsupported pickers or
external services may be unavailable. Long synchronous actions finish before
the next request can be read. Keep each session to a single trusted writer.

## Extending Sue

Register a public Paint command in its existing command registry or supply
another applet's public palette entries. Canvas templates and optional studies come
from the applets themselves. Label accessible controls so an agent can find them.
New public commands appear in the next build without a second MCP command
list. A parameterized family still needs a concrete member ID. Hidden
commands stay private. A new dedicated structured tool needs its own schema,
handler and tests.

The protocol module accepts legacy initialization and per-request discovery
over stdio. See the official [version negotiation](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning),
[stdio transport](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio)
and [tool contract](https://modelcontextprotocol.io/specification/2026-07-28/server/tools).

## Moving a shot between applications

On an open canvas use `sue_file` to add an animation folder. List workspace
filenames in playback order. Consecutive frames with exactly equal source
pixels can hold the first drawing. A drawing that reappears after a different
drawing stays independently editable. Omit `hold_identical` for one cel per
source frame. Existing timelines keep their rate. For new ones, `fps` sets
the rate from 1 to 120, with 12 as the default.

```json
{"action":"import_frames","files":["1.png","1.png","2.png"],"name":"Walk","fps":24,"hold_identical":true}
```

The answer includes the folder ID, track index, frame count, drawing count
and actual frame rate. Each request accepts up to 4096 entries and 512 MiB
of retained fitted pixels. Decoding failures leave the old timeline intact.
`sue_state.timeline.playback` gives the first and last playback frame,
inclusive. The full timeline can be longer than this range.

Drop an MP4 or MOV from the workspace to trace over it:
`{"action":"drop","name":"Walk.mp4"}`. It becomes one layer of kind `Movie`
in `sue_layer` that starts at the playhead, with its sound on an audio
track. Previews and exports show the
movie's exact picture for their frame. Windows only for now.

To render a shot, call `sue_file` once. Sue streams PNGs into a new ZIP.
The timeline playhead stays where it was. Set `paper` to false to omit the
paper layer. Other layers can still cover the background. A configured
output frame crops the canvas by default. Set `crop` to false to retain
overflow. The `camera` option defaults to true and applies 2D camera
motion. Set it to false for artwork without the 2D camera transform.
World Space cameras, figures and attached artwork retain their own motion.

```json
{"action":"export_frames","name":"Lift.zip","frame":6,"last_frame":23,"paper":false}
```

Both endpoints are inclusive and zero based. Omit both for the playback
range. This example writes 18 images named `000007.png` through
`000024.png`, matching the frame numbers in the timeline. The answer
includes the original frame rate in `source_fps`, the output rate in
`fps`, the output `size`, the number of images in `frames` and how many
needed rendering in `rendered`. Held
drawings still have a file for every frame. A request can cover up to
4096 frames of 33,554,432 pixels each, within the classic ZIP size limit
of 4 GiB. Split longer shots into ranges. Audio is separate.

For an export at a different rate, set `fps` to a whole number between
1 and 240. The original rate is retained when omitted. The following
request samples 24 frames at 12 fps and writes 60 images at 30 fps.
Each output uses the drawing visible at its timestamp. No new drawings
are generated. File numbering starts at the first selected frame.

```json
{"action":"export_frames","name":"Tide.zip","frame":0,"last_frame":23,"fps":30}
```

For an ordinary layered canvas, save the native project first, then export
a fresh handoff copy. `frame` is zero based. The default is the playback
range start. Save and export both refuse to overwrite an existing file.

```json
{"action":"save","name":"Walk.sue"}
{"action":"export","name":"Walk.psd","frame":2}
{"action":"export","name":"Walk.clip","frame":2}
```

Read `report` and `poster_frame` in the answer. Photoshop receives a still
with other cels hidden and retained. A Clip Studio cover can show one frame
while Sue keeps the live exposures. For Clip Studio files, check
`report.native_timing` before handing the file to another artist.

| Status | What the file contains |
| --- | --- |
| `unchanged` | The native assignments match the editor. |
| `retimed` | Sue updated the existing native cel times and checked both precisions when present. |
| `sue_only` | Only Sue has the live timeline, as on a fresh .clip export. |
| `unsupported` | The original native animation could differ. Use a separate review copy. |
| null | No relevant animation timing was found. |

A true `timing_conflict` flags disagreement already present at import.
A true `timing_loss` flags details the export cannot reproduce. Keep
the .sue project for all of those cases. Timeline labels, drawing roles
and track notes use Sue's extension. Other applications can ignore it.
Render a World Space shot with `sue_preview` before exchanging its pixels.

## Checking another layout

The initial viewport is 1440 by 900. A `sue_ui` viewport change resizes
only the private session. The same picture stays open. Use
`{"action":"viewport","width":390,"height":844,"interface":"phone","mode":"studio"}`
to inspect Studio at phone width, or switch to a tablet at 1180 by 820.
Use a width and height between 240 and 2560 and no more than 4,194,304
pixels. Omit interface and mode to keep the current choices. Restore the
desktop with `{"action":"viewport","width":1440,"height":900,"interface":"desktop"}`.
This simulates the layout. Input remains a single pointer. Use
`sue_state.project_revision` to check for artwork changes. The session
`revision` used by `if_revision` also tracks layout settings.

After switching panels or changing a control, list controls again.
A row with `focused: true` has focus. The optional fields `selected`,
`expanded` and `toggled` report the states that the widget supplies.
A toggle can also say `"mixed"`. Missing states are unknown. For
example, on phone Home the Home button reports `toggled: true`, while
Projects and More report false. Draw is a separate action. Read the
fresh row before changing a switch, so an agent can leave an already
enabled option alone. The flags never include the contents of a field.

To skip unrelated controls, request
`{"action":"list","state":"active"}` for selected or switched-on
controls. The other filters are `inactive`, `mixed`, `expanded`,
`collapsed` and `focused`. Only explicit off or unselected states count
as inactive. Filtering works together with text search. Always use
control IDs from the new result.

List the controls again after resizing. To inspect a menu before choosing
an item, send `{"action":"hover","control":"ID"}`. Hover also accepts
window coordinates. Use `{"action":"leave"}` to move off the window or the
Escape key to dismiss a menu. GPU sessions can capture the window with
`sue_preview`. CPU sessions can still list controls and render the artwork.

## Shade, relight and keep variations

Use `sue_canvas` with the UUID of a drawing or isolated Normal folder.
For example,
`{"action":"shade","layer":"LAYER","angle":225,"elevation":35,"bands":2,"color":"#655489","strength":0.72}`.
To give every flat color its own shadow, send `ramp` instead of `color`:
a name (`"ramp":"skin"`, or `hair`, `cloth`, `metal`, `leaves`) or values
(`"ramp":{"light":0.5,"turn":40,"depth":0.5}`). Light runs from -1 (cool,
shadows turn warm) to 1 (warm, shadows turn cool). Turn is the most a
shadow's hue moves, in degrees from 0 to 90. Depth runs from 0 to 1. With
`start` in the values, the others change that named ramp. Sending `color`
later goes back to one color.

The result identifies the clipped shadow layer and its source. Its
`blend` is `multiply` for one color and `normal` for a ramp. Angles name
the light source and run clockwise from the right. Use zero bands,
detail near 0.5 and regions false for a photograph. The layer action
works on all the raster's painted pixels subject to its mask. To work
inside a live canvas selection use the command `edit.shading` and its
dialog.

To light adjacent, visible flat colors together, use
`{"action":"shade","layers":["BODY","TRIM"],"angle":145}`.
On success the originals sit in a Normal folder with one shadow above.
Use the shadow UUID in a later request to update it in place. Omitted
settings keep their previous values. Read the `light` and `light_source`
fields on a shadow in `sue_state`. Relighting preserves the layer name,
opacity and masks. Layer rows include `folder` (null for the root),
`clip`, and, where present, `mask`, `mask_enabled` and `mask_linked`. Use `keep_previous:true` for a variation. This hides
the previous shadow and keeps it editable. An attempt to replace
hand-painted pixels without this flag is refused. The reply indicates
whether the existing layer was updated or an earlier one was kept.

To read the colors alone, send
`{"action":"ramp","color":"#F5CBA7","ramp":"skin"}`. This changes nothing
and needs no open picture. `colors` lists them from light to dark, each
with a `name` and a `color`: highlight, light, base, half tone, shadow and
deep shadow. Add `steps` from 2 to 8 for that many flat colors.

## Move the editor playhead

Use `sue_canvas` with `{"action":"seek","frame":47}` to stop playback
and show displayed frame 48. This follows the same cel or lock as
scrubbing. It leaves the artwork and undo history alone. Read
`active_layer`, `timeline.frame`, `timeline.playing` and
`timeline.enabled` in the reply or in `sue_state`. Positions are
zero-based. A disabled timeline, unfinished edit or out-of-range
position rejects the request. For a matching proof pass the returned
frame to `sue_preview`. Its default remains frame zero.

## Set up playback

On a picture with a timeline, call `sue_playback` with
`{"action":"inspect"}`. The reply gives the timeline's `fps` and total
`frames`. The zero-based playback range includes `start` and excludes
`end`. Its length is `playback_frames`. The last frame in
`sue_state.timeline.playback` is inclusive, so it equals `end - 1`.

Preview a half-resolution setup, then repeat the settings with `apply`
and the preview's `revision` as `if_revision`. Replace 172 with that revision.

```json
{"action":"preview","preview_divisor":2,"real_time":false}
{"action":"apply","preview_divisor":2,"real_time":false,"if_revision":172}
```

`preview_divisor` accepts 1 for full, 2 for half or 4 for quarter size
on each axis. Setting it turns on frame preparation unless you also
supply `"render_first":false`. Set `real_time` to true to allow skipping
late frames or false to request every frame. Use `render_camera` to
toggle the 2D camera view. Other settings keep their values.

`preview_size` rounds each dimension up. For a 33 by 25 canvas at half
resolution, the preview is 17 by 13 pixels and `raw_bytes_per_frame`
is 884. This estimate uses four uncompressed RGBA bytes per preview
pixel, even with preparation off. Actual cache use and coverage vary.

Preview reports `would_change` without rendering or saving anything.
Apply makes one undo step when settings change. Repeating the same
settings gives `applied:false` and leaves history alone. These calls never start
playback, seek or move the markers.

## Inspect and move one exposure

Use `sue_canvas` with `{"action":"exposures"}` to list linked animation
folders. Use the returned folder UUID for `layer`. Both list forms
return up to 80 rows. Continue with `offset` set to `next_offset`
until the latter is null. `sue_state.timeline` also gives the scene,
shot and guide division. Its optional `output_frame` is the left,
top, width and height of the output in canvas pixels.

```json
{"action":"exposures","layer":"FOLDER"}
{"action":"move_exposure","layer":"FOLDER","frame":12,"to_frame":11}
```

Each exposure includes the inclusive zero-based `frame` and
`last_frame`, the drawing UUID or null for a blank, the drawing name,
an optional drawing role and the inclusive `move_range`. The example
moves the assignment on displayed frame 13 to frame 12 in one undo
step. A hold, an occupied destination, crossing a neighbor, a locked
track or a stale `if_revision` rejects the edit. Use an actual start
frame and an available destination. The same actions work on a World
drawing plane converted to animation cels.

## Make drawings, paint a sequence and check a shot

MCP uses zero-based frames. Frame 0 here appears as frame 1 in Paint.
Use `sue_canvas` with `{"action":"timeline","frames":24,"fps":12}` on a
new picture. Send the following calls to `sue_cel`. Replace FOLDER with
the `layer` returned by the first call.

```json
{"action":"folder","name":"A   Key poses"}
{"action":"new","layer":"FOLDER","frame":0,"name":"A1"}
{"action":"new","layer":"FOLDER","frame":4,"name":"A2"}
```

A drawing holds up to the next exposure or the end. Draw a separate ink
contour in each `ink` layer with `sue_path` or `sue_ink` when `ink_editable`
is true. For a small test, send the path below with INK set to the first
ink UUID. For the second drawing, change the UUID and shift both vertical
edges right by four pixels.

```json
{"layer":"INK","paths":[{"d":"M10 10 L70 10 L70 50 L10 50 Z","stroke":"#30203F","width":3}]}
```

Use `sue_cel` actions `list` and `inspect` to find the saved UUIDs. To
show A1 again at frame 8, use `assign` with the A1 `cel` UUID. To create
an independent copy use `duplicate`. A `blank` stops a hold. The `hold`
action removes a boundary and extends the preceding drawing. An existing
assignment needs `replace:true`. Check the key before replacing it.
These edits leave the playhead in place.

### Time an actor independently of the composite

Start with a 60-frame, 60 fps timeline, an animation folder and a separate
background layer. Ask `sue_timing` for `{"action":"list","frame":0}`.
Match the folder's layer UUID with its row index. Use `next_offset` for
more rows. Up to 64 rows can change together. Only animation folders
support the drawing grid. Ordinary layers can use movement.

For a folder on row 3, preview this edit. Review the ticks, exposures and
moved assignments. Apply with the same parameters, supplying the returned
revision as `if_revision`. Here 172 is an example revision. Inspect again
after undo, a take change or any edit by the artist.

```json
{"action":"preview","rows":[3],"start":0,"end":25,"drawings":12,"motion":12}
{"action":"apply","rows":[3],"start":0,"end":25,"drawings":12,"motion":12,"if_revision":172}
```

Repeat preview and apply on [45,60). Leave [25,45) at full speed. To clear
an earlier override in this section, set its rates to 0. Omitting either
rate preserves that lane. Local rates are integer fps up to the project
rate. Each edited range starts a new beat. The grid changes New Animation
Cel. Exact assignments from `sue_cel` keep their requested times. Include
`"respace":true` with a drawings rate to move existing starts. If the
drawings cannot fit before the next blank or the end, the edit fails
without dropping a drawing. Check truncation flags on longer previews.

Use `sue_motion` to key a layer or folder by UUID. All requests below
are examples for this separate tool. Send the key preview as an apply
request with the returned revision to commit it. Position offsets and
centers use picture pixels, rotation uses clockwise degrees, scale 1 is
normal size, and opacity runs from 0 to 1.

```json
{"action":"preview","layer":"FOLDER","keys":[{"frame":0,"x":0,"y":0,"ease":"smooth"},{"frame":25,"x":20},{"frame":45,"x":-32,"opacity":1},{"frame":59,"opacity":0}]}
{"action":"list","layer":"FOLDER","frame":49}
{"action":"preview","layer":"FOLDER","clear":{"start":45,"end":60,"channels":["opacity"]}}
{"action":"preview","layer":"FOLDER","move":{"start":25,"end":46,"channels":["x"],"first":20,"last":50}}
```

On frame 49 the turn has settled. Expect `motion_frame` 45 and
`opacity_frame` 49. Check `pose` for the displayed result. The paged
`keys` array retains exact project times even between marks. To change
the visible position while held, target the displayed movement frame.
A layer's keys are shared across takes. Timing overrides are local to the
take. A batch can set up to 512 different frames. Merge edits at one
frame into one item. Include `"replace":true` when overwriting keys, and
omit ease to preserve their manual handles. A clear request only removes
keys on its specified channels inside the half-open range. A move request
edits the keys in its range together, as dragging them in the Graph
Editor does. Use `frames` and `add` to shift them, `first` and `last` to
spread them over other frames, or `scale` with `pivot` for their values.
It fails when a key would meet or pass one outside the range.

### Light a held character

Use `sue_light` on a picture with a timeline. Run `list` and replace
`MODEL` with a returned `layer` UUID. In World Space this is the model's
`member` from `sue_world`. On a 60 fps shot, a character moving at 12 fps
can hold its pose for five frames while a moving light changes every frame.

```json
{"action":"list"}
{"action":"key","layer":"MODEL","frame":0,"light":-75,"intensity":0.25,"ease":"linear"}
{"action":"key","layer":"MODEL","frame":10,"light":45,"intensity":1.5,"fog":0.3}
{"action":"inspect","layer":"MODEL","frame":7}
```

Frame numbers start at zero. For a 12 fps movement span starting at zero,
expect `motion_frame` 5 and lighting at `frame` 7. Check `values` or call
`sue_preview` for the same canvas frame. Each edit is one undo step.
Use the last reply's `revision` as `if_revision` to reject stale edits.

Each key captures six controls. Omitted values keep their sampled settings.
`light` is azimuth from -180 to 180 degrees and `light_height` is elevation
from -89 to 89 degrees. `intensity` runs from 0 to 2. The ranges for
`ambient`, `fog` and `fog_height` are 0 to 1. Fog height is a fraction of
the model's height. Shadows and Follow Camera on the individual
model remain static. Use the World camera for a shared light that
can follow an animated angle.

A first key after frame zero anchors the stored lighting at zero.
`reset` keys the stored settings at the requested frame. Add
`"replace":true` to `key` or `reset` to overwrite an occupied frame.
Replacement keeps outgoing easing and manual handles. Use `set_ease`
with `hold`, `linear` or `smooth` to change interpolation. Confirm with
`"replace":true` when this would reset manual handles. `remove` clears only
the light and fog keys at that frame. Use `next_offset` as `offset` for
additional models or pages of `inspect` key frames.

### Share one light across a World camera

Send these calls to `sue_world`. Use `list` to find the camera UUID, then
replace `CAMERA` in each example. Supplying the camera explicitly keeps edits
on the intended shot when a picture has several World cameras. The default
is the topmost camera. Frames start at zero.

```json
{"action":"list","frame":0}
```

`list` includes the camera's sampled `lighting`, `light_keyed` and
`light_at_key`. Use `light` to see the camera's stored settings,
sampled settings, effective direction, key frames and editing permissions.

```json
{"action":"light","camera":"CAMERA","frame":0}
```

Shared lighting starts off. Each model keeps its own light and fog.
With shared lighting on, models use the camera's common light direction,
intensity and ambient light. A model can cast shadows onto other models
and painted planes. Use `sue_light` to inspect or edit an individual
model's own settings. Its `shared_lighting` flag indicates that the
camera controls the common illumination.

#### Choose which members cast and receive shadows

`list` reports `casts`, `receives` and `shadows_editable` on each member.
Models cast by default. A drawing plane casts only after opting in, using
the sampled artwork's alpha. All members receive by default. On a drawing,
transparent areas stay clear. These switches apply to shadows cast between
members when shared lighting is enabled. They can be set while the shot
uses local lighting.

To focus on a single layer, use `light` with `member`. Supply a direct
member from `list`, a source inside a live folder or a cel inside an
animated plane. For a nested source, the reply identifies the selected
`requested_layer` and the direct `member` that owns the switches.

```json
{"action":"light","camera":"CAMERA","member":"DRAWING"}
```

For example, let a painted foreground cutout cast its silhouette while
keeping it free of shadows from other members. Replace 39 with the
revision returned by inspection.

```json
{"action":"set_shadows","camera":"CAMERA","member":"DRAWING","casts":true,"receives":false,"if_revision":39}
```

To stop a model from casting and leave its receiving setting intact,
send only `casts`. Replace 40 with the latest revision.

```json
{"action":"set_shadows","camera":"CAMERA","member":"MODEL","casts":false,"if_revision":40}
```

These static settings cover the entire member, including all drawings
on an animated plane. Omit `frame`. Each change takes one undo even
when both switches change. Repeating the current settings leaves history
unchanged. A light preview uses the member switches currently stored on
the camera's sources. Use the pixel probes below to check their effect.

#### Compare settings before editing

On a 960 by 540 canvas, compare two points on a drawing and one on
a nearby model. Choose pixels that matter to the shot. First request
a reference without any proposed settings.

```json
{
  "action": "preview_light",
  "camera": "CAMERA",
  "frame": 0,
  "points": [[290,395],[480,405],[540,260]]
}
```

Now try a warm shadow with the light coming from the left. Use the
`revision` returned by the reference in place of 42. Omit `side` to keep
the response text-only. Omit both `points` and `side` to inspect only the
light controls and derived values without rendering any pixels.

```json
{
  "action": "preview_light",
  "camera": "CAMERA",
  "frame": 0,
  "if_revision": 42,
  "lighting": {
    "enabled": true, "angle": -55, "elevation": 35,
    "intensity": 1, "ambient": 0.25, "follow": 0.5,
    "opacity": 0.8, "softness": 0.15, "tint": [0.3,0.12,0.05]
  },
  "points": [[290,395],[480,405],[540,260]],
  "side": 640
}
```

`current` is the unedited light at the requested frame. `lighting` is the
proposed light, ready to send back as one object. Unspecified fields retain
their sampled values. These previews create no keys, change no layers and
leave the playhead in place.

- `angle` ranges from -180 to 180 degrees. Zero lights from +Z and 90
  from +X. `elevation` is -89 to 89 degrees above the ground plane.
- `intensity` is 0 to 2. `ambient`, `follow`, `opacity` and `softness`
  are fractions from 0 to 1. `follow` adds that fraction of `camera_yaw`
  to the angle. With yaw 20, the example gives an `azimuth` of -45 degrees.
  `direction` is a unit vector pointing toward the light in World coordinates.
- `tint` multiplies the receiver color by an sRGB triplet with each value
  from 0 to 1. Black makes the darkest shadow. `shadow_strength` is the
  maximum opacity after direct and ambient light. The example gives
  about 0.6. Actual coverage depends on the scene and the soft edge.
- Request 1 to 64 integer `points` in original picture coordinates from
  the top left. `pixels` returns each `at` coordinate with straight
  `rgba` bytes. These samples come from the native projection before
  any PNG resizing. The PNG fits within `side` pixels, from 1 to 1024,
  without enlarging the picture. Image requests run outside `sue_batch`.
- Both outputs show the isolated World camera. They omit paper,
  camera-layer effects and the surrounding layer stack. Use `sue_preview`
  for the complete canvas after editing. Pixel and PNG previews require
  a native canvas of at most 8,388,608 pixels and must fit the session's
  combined camera and effect budget.

#### Save the light and animate the cast shadows

For a camera without light keys, send the reviewed `lighting` object to
`set_light`. Omit `frame` because this edits the whole shot. Use the
review's revision in `if_revision`. Each successful change takes one undo.
If a revision is stale, inspect and preview again.

```json
{
  "action": "set_light",
  "camera": "CAMERA",
  "if_revision": 42,
  "lighting": {
    "enabled": true, "angle": -55, "elevation": 35,
    "intensity": 1, "ambient": 0.25, "follow": 0.5,
    "opacity": 0.8, "softness": 0.15, "tint": [0.3,0.12,0.05]
  }
}
```

With a timeline of at least 13 frames, add a light key on frame 12.
Replace 43 with the latest revision. The first key after zero anchors
the saved settings at frame zero. This creates a linear sweep past the
camera while making the shadows softer and lighter.

```json
{
  "action": "key_light",
  "camera": "CAMERA",
  "frame": 12,
  "if_revision": 43,
  "ease": "linear",
  "lighting": {"angle":65,"opacity":0.5,"softness":0.35,"tint":[0.2,0.25,0.4]}
}
```

```json
{"action":"light","camera":"CAMERA","frame":6}
```

Halfway through this example, `lighting.angle` is 5 and `lighting.opacity`
is about 0.65. The light follows project frames even while a drawing holds.
`key_light` captures all ten numeric channels, including the three tint
channels. Omit `lighting` to key the exact sampled settings. New keys
default to smooth interpolation. Each key action requires an explicit
frame. `key_frames` pages through 64 frames at a time. Use `next_offset`
as `offset` on `light`. Check `keyed_fields` and `manual_fields` at a key
and `off_grid_channel_keys` for channel keys outside the current frame grid.

`enabled` always affects the **whole shot**, even when sent with
`key_light`. To return to local lighting while preserving the animation,
send just the switch. Set it to true to bring the shared light back.
While light keys exist, `set_light` accepts this switch alone.

```json
{"action":"set_light","camera":"CAMERA","lighting":{"enabled":false}}
```

#### Revise an existing key

Check `light` before editing. `editable` governs the switch,
`static_editable` the stored numbers and `key_editable` the timeline
controls. `active` indicates active animation channels and
`lighting.enabled` says whether the shared light is in use.
Use the current `revision` as `if_revision` for each edit.
The following examples are independent alternatives for the sweep.

```json
{"action":"key_light","camera":"CAMERA","frame":12,"lighting":{"elevation":20},"replace":true}
```

```json
{"action":"ease_light","camera":"CAMERA","frame":0,"ease":"hold"}
```

```json
{"action":"reset_light","camera":"CAMERA","frame":12,"replace":true}
```

```json
{"action":"remove_light_key","camera":"CAMERA","frame":12}
```

Replacing values preserves outgoing interpolation and manual handles.
Set `replace` to true only when overwriting an existing key or confirming
that `ease_light` may discard manual handles. Interpolation choices are
`hold`, `linear` and `smooth`. Reset keys the factory numeric defaults and
preserves the switch. Removal affects only the shared light keys on that
frame. Removing the final one restores the stored values. Lens, placement
and model lighting keys are independent. Use `sue_action` with
`{"kind":"undo"}` or `{"kind":"redo"}` to reverse or restore an edit.

### Auto Paint Frames

Use `sue_color_pins` with the animation folder UUID. A pin in this
protocol is a color mark in **Animation > Auto Paint Frames**. The
stable command ID is `anim.color_pins`.

```json
{"action":"candidates","layer":"FOLDER","frame":0}
{"action":"preview","layer":"FOLDER","pins":[{"color":"#D58768","marks":[{"frame":0,"x":34,"y":25}]}]}
```

`candidates` supplies interior points and bounds in ink pixels before
transforms. It can help a text-only agent locate a shape. `preview`
reports unique drawings, targets, scores and unresolved regions. Inspect
`summary.issues` and the issue list even when the first drawing looks
correct. Use `offset` and `issue_offset` for later pages. Test a guide
mark on a later frame of the same drawing sequence when a feature moves.
A new pin can also have `"exclude":true` to reserve a highlight or a
`swatch` UUID from `list` in place of a literal color.

Repeat the selected preview request with action `apply`, no pagination
and `if_revision` set to the preview revision. This saves the marks and
writes the resolved areas as editable, masked fill layers below the ink.
The source lines remain editable. One undo reverses the pass. Reused
drawings show the same result at every exposure, even outside the range.
Unresolved regions keep existing paint. Check sample pixels with
`sue_inspect`, or render selected frames with `sue_preview`.

Use `proof` with the same proposed marks and range to check the whole
layer stack at a `frame` before applying. Include `"samples":[[360,452]]`
to check the visible color of the neck under the jaw or `"image":true`
for an inline PNG. Both options work together. The points use picture
coordinates, including layer transforms. This view uses paper and leaves
the camera and onion skins off. It follows the requested frame even on a
hold. The longest edge is limited to 1024 pixels. When `reduced` is true,
the sample describes the nearest proof pixel and can miss small details.
Use `sue_inspect` for precise verification of the committed result.
Only text replies can be batched.

Use `save_marks` to record instructions without tracking or painting.
It returns `tracked:false`. A new mark receives a persistent ID on save
or apply. Later corrections include that `id`, for example
`{"id":1,"marks":[{"frame":4,"x":43,"y":24}]}`.
`start_frame` and `end_frame` bound one pass inclusively. If a cut
exceeds the reported drawing or memory limits, follow the shorter range
in the error. `reverse:true` starts at the other end. Use a gap value of
0 to 3 pixels where small breaks in the ink need closing.

To remove generated paint for one saved mark, call `preview_clear` with
`layer`, `pin` and the desired frame range. Check `fills` and
`shared_drawings`. Repeat with `clear_fills` and `if_revision`. This
keeps the mark, timing, ink and other fills. A modified or protected
result can block the operation. Inspect the layers before retrying.

### Move a 2D camera

Use `sue_camera2d` for 2D Camera Folder shots. On a separate 1280 by
960 picture with a timeline, start with
`{"action":"new_camera","width":928,"height":580}`. Only the first
camera can choose the shared output size. Pass the returned camera UUID
as `folder` to `sue_layer` with `action:"move"` and the UUID of a single
art layer or a whole unlocked animation folder. Moving a complete track
keeps all drawing identities, blanks, holds and reused exposures. Move
folders in order from back to front. A lock on a different take can
protect a shared drawing. Inspect `effective_locked` when a move fails.
Use `sue_cel` for individual assignments. Then send the following to
`sue_camera2d`.

```json
{"action":"key_camera","camera":"CAMERA","frame":0,"x":640,"y":480,"scale":1,"ease":"linear"}
{"action":"key_camera","camera":"CAMERA","frame":12,"x":620,"y":444,"scale":1.16,"angle":-1.2}
{"action":"inspect","camera":"CAMERA","frame":6}
```

The camera center uses picture pixels. Positive angles rotate the camera
clockwise. Check `item.output_quad` for the four corners of the view
before export. Inspection does not seek. Existing keys require
`replace:true`. Use `remove_camera_key` to remove all camera channels
at one exact frame. For 3D drawing planes use `sue_world`.

## Edit native lettering

Call `sue_text` in the active Paint picture. Use a text layer ID from
`sue_layer` for an update. To create a layer on top of the stack, omit
`layer` and supply `text`, `x` and `y`. For a station sign, preview the
lettering in a picture large enough for the specified coordinates.

```json
{"action":"preview","text":"MIRA","x":580,"y":344,"size":30,"color":"#fff7eb","bold":true,"center":true}
```

Read `bounds` as left, top, right and bottom in source picture pixels.
The outline bounds include the supported inline settings and readings,
before canvas clipping and World Space projection. `clipped` flags ink
extending beyond the canvas. `missing` counts missing characters.
A successful proposal has `blocked` set to null. Preview changes no
layer or history. A new preview returns a null `layer`.

Resend the fields to apply. Replace 17 with the preview's `revision`.
Use the returned `layer` UUID in subsequent requests.

```json
{"action":"apply","if_revision":17,"text":"MIRA","x":580,"y":344,"size":30,"color":"#fff7eb","bold":true,"center":true}
```

Inspect the layer or change just the supplied fields. Each request is
separate. Replace the sample ID and revision with your current values.

```json
{"action":"inspect","layer":"7d051b39-9b57-401e-ab4d-cc198daa5042"}
```

```json
{"action":"preview","layer":"7d051b39-9b57-401e-ab4d-cc198daa5042","text":"MIRA 2","tracking":0.08}
```

```json
{"action":"apply","if_revision":18,"layer":"7d051b39-9b57-401e-ab4d-cc198daa5042","text":"MIRA 2","tracking":0.08}
```

Each changed apply is one undo step. An update retains the layer ID,
layer name, membership and camera placement. For live artwork the reply
includes `camera` and `world_member`. When the source belongs to a
projected folder, use the text child's ID to edit its lettering.

Choose a family with `font`, including bundled Inter or Hack. An empty
font selects the default. Use `size` 6 to 400 in pixels, `color` in
opaque `#RRGGBB`, and any of `bold`, `italic`, `underline` or `strike`.
Use `vertical` for columns. `center` positions the block around its
anchor. `justify` aligns the lines within it using `start`, `middle` or
`end`. Tracking ranges from -0.3 to 1.5 em and leading from 0.5 to 3
times the font spacing. Set leading to 0 for the default.

Use up to 4,096 printable characters including line breaks. The editing
limit is 33,554,432 source pixels. Locked groups, curve text and unsupported
metadata are protected. Unchanged words can move with their inline styles
and readings. Use the Text tool to change the annotated words themselves.

## Draw and animate vector ink

Use `sue_vector` to create strokes you can still reshape in Correct Line. Make a
new animation folder with `sue_cel`. This example uses a 240 by 180 canvas and
a timeline of at least 15 frames. Keep the folder ID in `track`.

```python
for frame, x in [(0, 85), (12, 145)]:
    s.call("vector", action="new_cel", folder=track, frame=frame,
           strokes=[{"color": "#302146", "width": 3.5, "closed": True,
                     "corners": True, "points": [[x, 44], [x + 20, 78],
                                                 [x, 112], [x - 20, 78]]}])

opts = dict(layer=track, frame=0, frames=[2, 4, 6, 8, 10], timing="smooth")
plan = s.call("between", action="plan", **opts)
assert len(plan["pairs"]) == 1
s.call("between", action="apply", if_revision=plan["revision"], **opts)
```

`new_layer` creates a regular vector layer. Use `convert` with a blank raster
`layer` or a new cel's ink ID to retain its identity. Conversion refuses any
existing pixel data. `append` adds strokes. Points are layer pixels and can
include a third number for pressure between 0 and 1. A single point is a dot.
Use `inspect` first. Page through the strokes using `next_offset` and request
a particular `stroke` and `point_offset` for full precision.

### Check a match before generating drawings

The playhead can sit anywhere on the first hold. Use the absolute frame
numbers for the new exposures. Pairs use zero-based stroke indices. To guide
a bend, send the same `pairs` to plan, preview and apply.

```json
[{"from":0,"to":0,"reverse":false,"anchors":[{"from":0.5,"to":0.5,"offset":[0,-8]}]}]
```

Anchor positions are fractions of the length of each stroke. The offset
guides the middle of the motion in picture pixels. Use a negative Y to bend
up. The returned `first_points` and `last_points` provide numeric samples.
Use `action: "preview"` with `preview_frame` to inspect the intermediate
drawing. Its `held_frame` identifies the drawing shown on a hold. Include
`size: [480,360]` for an image outside of `sue_batch`. The preview clips
at the canvas edge. Stroke geometry outside the canvas stays editable.

Use `frame_limit` to
check how many drawings fit. Generated drawings have independent geometry.
Undo once to restore the original hold. For keys colored with Auto Paint
Frames, `first` and `last` identify the cel folders, and `ink_layers`
identifies the two original vector layers. If `ink_only` is true, review the
new drawings with `sue_color_pins`, then apply the saved marks to extend
the fills. The inbetween step never copies a painted mask to a new shape.

#### Drawings with different strokes

Keys need at least one compatible pair. A dot may give way to a line
even when the total stays the same. Keep the number of recorded strokes
the same on equal-sized keys. `stroke_counts` returns
the first and last counts. `first_only` and `last_only` list unpaired native
indices. Review all `strokes` pages with `next_offset`. Real matches come
first. Unpaired entries have a null `from` or `to` and previews report
`visible`. A displayed stroke has an `index` in the preview drawing.
Collect the `pairs` from every page. Resend both lists of extra strokes when replaying a plan.

Set `switch_at` from 0 to 1 to change extra ink and stacking order at that
fraction of eased motion. A generated frame at that exact fraction shows
the last key's extras. The default is 0.5. Set `follow` to false to
hold extra lines in place. By default each moves with a nearby matched
point. Resend these settings and pair edits for preview and apply. Use a
new `from` and `to` combination to trade an unpaired stroke for a matched
one. A stroke without a partner cannot receive anchors or a direction.

#### Separate and rejoin details

Use `first_only` or `last_only` on `sue_between` to separate a false match.
Each supplied array lists **all** unpaired indices on that key, including
automatic extras. Omit a side to infer it. Pair changes run first. Keep at
least one compatible match. A repeated or out-of-range index, a conflicting
pair edit or two inconsistent lists will stop the request.

Suppose first stroke 0 was matched to last stroke 1 and first stroke 1 to
last stroke 0. Add these fields to preview a blink where the first detail
disappears and the other appears three quarters of the way through.

```json
{
  "first_only": [0],
  "last_only": [1],
  "pairs": [{"from": 1, "to": 0, "reverse": false, "anchors": []}],
  "switch_at": 0.75,
  "follow": false
}
```

For apply, resend both lists with the collected `pairs` from all pages,
the same frame settings and `if_revision`. Each request starts from the
automatic matches. To rejoin these two details, set both lists to `[]` and
include `{"from":0,"to":1,"anchors":[]}` alongside the retained pair.

### Guide a raster inbetween

Use `sue_raster_between` on a held raster cel followed by a different
drawing. Get the animation folder UUID from `sue_cel` list. Replace
`FOLDER` below with that UUID. Frame numbers start at zero.

```json
{"action":"plan","layer":"FOLDER","frame":5}
```

The plan finds the held key and its successor. It returns `first` and
`last` cel IDs, `start_frame`, `end_frame`, the actual `moving_layers`,
`canvas_size` and two `key_bounds` boxes around visible moving ink.
The boxes use picture pixels in left, top, right, bottom order and exclude
the right and bottom edges. The default guide joins their centers.
`frames` suggests new drawing starts within the gap. Keep them strictly
increasing and use at most `frame_limit` entries.

Use unlocked, visible, canvas-sized RGBA8 rasters with ordinary layer
settings. Matching flat cel folders can contain one to eight raster
layers. One pair moves and the other layers must match in stack order
and pixels. Aligned matching static masks can stay editable. A blank,
a planned key, moved artwork, linked fills, mixed artwork, nested folders
or effects can prevent generation.

#### Match, bend and separate parts

Suppose the keys start at 2 and 10 on a 96 by 64 pixel picture and the
plan returned revision 42. Move a detail from (16, 32) to (48, 32) with
an eight-pixel upward bend halfway through. Keep the other ink still.

```json
{
  "action": "preview",
  "layer": "FOLDER",
  "frame": 5,
  "frames": [4, 6, 9],
  "preview_frame": 7,
  "timing": "smooth",
  "if_revision": 42,
  "regions": [{
    "first_mask": [[8,24],[24,24],[24,40],[8,40]],
    "last_mask": [[40,24],[56,24],[56,40],[40,40]],
    "guides": [{"from":[16,32],"to":[48,32],"offset":[0,-8]}],
    "switch_at": 0.75
  }]
}
```

Coordinates start at the top left with positive x right and positive y
down. Pixel centers are half integers. One guide translates a region.
More guides deform it. The optional `offset` reaches its full value
at half motion and fades to zero at both keys. Use up to 16 distinct
guide pairs per region. An empty guide list keeps that part still.
Keep a guide in at least one region.

Supply up to eight regions, back to front. A front region owns overlapping
source pixels and covers parts behind it. Each selection needs a simple
polygon of 3 to 128 vertices on each key. Omit the repeated closing point
and keep guide endpoints inside their respective polygons. Only the first
region can omit both polygons or use two empty arrays to move all remaining
ink. If every region has polygons, unselected pixels hold the first key.
The canvas clips moving pixels and gaps can stay transparent. Review the
result before applying, especially around overlaps and newly exposed areas.

`timing` accepts `linear` (default), `ease_in`, `ease_out` or `smooth`.
A region switches to the last key's pixels when the eased motion reaches
`switch_at`, by default 0.5. Both exact keys keep their original pixels.
In this example frame 7 holds frame 6, `weight` is 0.5 and
`region_samples` reports the first silhouette at guide position (32, 24).

#### Review and insert cels

Preview can show either key or any frame in the gap. A text-only preview
reports `proof_pixels.size`, visible pixel count, nontransparent bounds
and alpha-weighted mean RGB bytes for the isolated cel, including eligible
static layers and masks. Empty proofs have null bounds and color. These
measurements use the proof's pixels, with exclusive right and bottom edges.
The default proof fits within 256 by 256 and can miss fine marks.
`proof_bounds` gives the whole viewport in picture pixels, including
transparent margins. Add `"size":[96,64]` to request a PNG and numeric
measurements at that resolution. Each side can be 1 to 2048. Request
images outside `sue_batch` and reduce the size if the PNG exceeds 6 MiB.

For a turn, give a region two or more distinct landmarks and set
`turn_about` to the zero-based index of the pivot in its `guides` array.
Only this pivot may carry a custom `offset`. For example, match the
wrist first and a knuckle second, then set `turn_about` to 0. The
returned region spells out the fitted offsets, ready for review
and manual changes. This fits the midpoint, so check intermediate frames.

Plan and preview leave the document unchanged. Every request starts fresh.
To insert drawings, send the reviewed `layer`, `frame`, `frames`, `timing`
and the complete returned `regions` array with `action` set to `apply`
and `if_revision` set to the review's `revision`. Omit `preview_frame` and
`size`. Omitting `regions` restores the automatic whole-drawing guide.
Apply requires explicit frame starts and the current revision. If the
revision is stale, plan and review again. A projection can fail at a
different frame even after one preview succeeds. Apply prepares the whole
sequence before inserting any cels. The result lists each `inserted` frame
and cel ID. Both keys stay intact and one undo removes the generated cels.

### Import several pictures for review

Drop a group with `sue_file` and one `files` array. Keep the files in the
session workspace and omit `name`. The same Import Pictures dialog used on
the canvas lets the artist choose layers, animation drawings or separate
canvases. Inspect controls with `sue_ui` before choosing. Use a group of 2 to
4096 picture files, up to 512 MiB combined. For one file use `name`.
For a known sequence in a specific playback order without a dialog, use
`import_frames`.

## Rig a 2D avatar

Call `sue_avatar` with `{"action":"list"}` for role IDs, control axes,
built-in expressions and export formats. Open a layered picture in Paint or start
a new blank one with `{"action":"template","name":"Host","width":1200,"height":1350}`.
Template creates a picture with 30 named parts and an excluded draft
guide. It returns their IDs and opens the Face layer. Use the returned
`picture` as a guard in later calls. Dimensions can be 128 to 4096 on
each side. A new template has no paint yet, so preview and export will
report an empty rig until you draw on a bound layer.

Call `{"action":"inspect"}` to get raster UUIDs from `layers`, in source
order from the back. A new picture initially shows suggestions based on
layer and folder names. Hidden alternate mouth and blink drawings can be
included. A saved rig keeps its own assignments. Newly added layers start
as `ignore` in a saved rig. An ignored part keeps its pivot, mesh and
forms when disabled. To clear those settings explicitly, include
`"replace":true` with `"role":"ignore"`.

Use `{"action":"inspect","layer":"EYE_UUID"}` to see the part, its custom
forms and the raw raster's alpha bounds when available. Replace example
UUIDs with the actual IDs from your picture. Pass `next_offset` back as
`offset` for more layers or, with a layer selected, more forms. A
`capture_issue` explains why a rig cannot yet render. Check for empty
drawings, unusable clipping bases or a missing active role. When the
irises overlap unmasked eyes, `suggested_eye_clips` provides candidate
`bindings` for a preview. Existing clips stay untouched.

```json
{"action":"preview","bindings":[{"layer":"FACE_UUID","role":"face"},{"layer":"EYE_UUID","role":"eye_l","grid":12},{"layer":"IRIS_UUID","role":"iris_l","clip":"EYE_UUID"}],"quick":"smile","pose":{"head_yaw":15},"edge":640}
```

Positions and shifts are original picture pixels from the top left, x right
and y down. Left and right refer to the canvas sides. Rectangles are
`[left,top,right,bottom]` with exclusive right and bottom edges. The player
texture `bounds` include padding. `posed_bounds` cover deformed vertices
before clipping. `index` gives player draw order from the back. An enabled
clip needs an earlier, nonempty and unclipped base. Set `clip`, `pivot`
or `head` to null to clear an override. `sort:true` uses suggested role order.

For a numerical preview omit `edge` and `image`. `samples:[[30,26],[42,26]]`
returns exact straight RGBA at full-size picture pixels even with a smaller
PNG. `edge` requests a transparent image up to 1024 pixels on the long side.
`image:true` defaults to 768. Keep image previews outside `sue_batch`.

Send the proposal again with `action:"apply"`, omit `edge`, `image`, `samples`
and `frame`, and use the preview's `revision` as `if_revision`. Set `picture`
to the active UUID for a focus guard. Applying makes one undo step and leaves
source pixels and visibility intact. Save the editable picture with
`sue_file` as a `.sue` project. `suggest` previews fresh assignments.
`reset:true` starts a proposal from those suggestions, discarding saved
bindings, pivots, head and forms while retaining the pose, expressions and take.

### Shape and pose

```json
{"action":"preview","layer":"IRIS_UUID","forms":[{"layer":"IRIS_UUID","channel":"head_yaw","stop":4,"shift":[3,-1],"angle":5,"pins":[{"position":[52,36],"shift":[1,0],"radius":8}]}],"pose":{"head_yaw":30},"save_expression":"Side glance","samples":[[52,36]]}
```

A form adds local movement at a zero-based control axis `stop`. For
`head_yaw` the five stops are -30, -15, 0, 15 and 30 degrees. Angles are
clockwise. A pin moves nearby vertices with a pixel falloff radius. Use
`replace:true` within a form to change only the supplied fields, `pins:[]`
to clear its pins, or `remove:true` with only layer, channel and stop to
delete it.

Start from the stored pose, a built-in `quick` expression or a named
`recall`. The tool then applies `pose` overrides and finally samples optional
`perform` movement. `perform.follow` is a canvas point and `talk` runs from
0 to 1. Applying stores the sampled pose. Use `save_expression` to keep it
under a name, `replace_expression:true` to overwrite an existing name, or
`remove_expression` to remove one by exact name.

```json
{"action":"preview","recall":"Side glance","perform":{"seconds":1.25,"follow":[60,40],"talk":0.6},"image":true}
```

### Performance takes

`sue_avatar` stores a looping performance with the rig. Use `list` for
limits and `inspect` for `take.fps`, `take.frames`, `take.key_count` and
up to eight keys with their poses. Pass `take.next_offset` back as
`key_offset` until it is null. This pages keys independently of layers
and forms. New takes have 72 frames at 12 fps. Choose 1 to 360 frames
and 1 to 60 fps.

Try this on an empty take. The preview shows the in-between at frame 4.5.

```json
{"action":"preview","take":{"fps":12,"frames":24,"keys":[{"op":"insert","frame":1,"quick":"neutral","ease":"linear"},{"op":"insert","frame":8,"quick":"smile","pose":{"head_yaw":12},"ease":"hold"},{"op":"insert","frame":12,"quick":"smile","pose":{"head_yaw":12}}]},"frame":4.5,"edge":512}
```

To keep the proposal, resend the same `take` with `action:"apply"` and
the preview's `revision` as `if_revision`. Omit the top-level `frame`,
`edge`, `image` and `samples`. Otherwise discard the preview. Sue validates
up to 360 edits in order and applies them together in one undo step.
A rejected edit leaves the whole rig unchanged.

- `insert` needs an empty frame. It starts from the draft pose with
  `smooth` easing. `replace` needs an existing key and keeps omitted values.
- Either operation can start from a built-in `quick` expression or a saved
  `recall` name, then override individual `pose` channels. A key stores
  the resulting pose. Its `ease` controls the segment to the next key,
  including across the loop boundary. Choose `smooth`, `linear` or `hold`.
- `shift` moves a key to an empty frame. `delete` removes one key.
  Move or delete trailing keys in the same proposal before shortening
  a loop. Resetting rig assignments preserves the take.

After applying the first example, try these edits together.

```json
{"action":"preview","take":{"keys":[{"op":"replace","frame":8,"ease":"smooth"},{"op":"shift","frame":8,"to":10},{"op":"delete","frame":12}]},"frame":10,"image":true}
```

Use a top-level `frame` starting at 1 to sample the loop in a preview or
a transparent PNG. Fractional frames and later laps work too. Omit
top-level `quick`, `recall`, `pose`, `perform` and `save_expression` when
sampling. This leaves the saved pose, timeline and artwork untouched.

```json
{"action":"export","name":"Glance.png","frame":4.5,"edge":512}
```

```json
{"action":"export","name":"Glance.item.zip","edge":512}
```

Use `.item.zip` for an animated VTube Studio item. Extract the archive
to get one folder of numbered transparent PNGs.
The default maximum edge is 512 pixels and the limit is 768. When there
are no keys the pose idles at the configured timing. A keyed loop uses
its stored poses, so omit pose overrides. The reply gives `source`
(`take` or `idle`), `fps`, `frame_count` and `size`. If the export exceeds
the 96 MiB buffer limit, reduce `edge` or shorten the loop. A plain
`.zip` still exports four PNGtuber states.

### Export an avatar

```json
{"action":"export","name":"Host.inp"}
```

```json
{"action":"export","name":"Host.html"}
```

```json
{"action":"export","name":"Host.veado","edge":1024,"include_expressions":true}
```

Use a new simple filename inside the configured workspace. The file
extension selects one of the following outputs.

| Extension | Output |
| --- | --- |
| `.inp` | Inochi2D puppet, tracking assignments, idle and named animation clips |
| `.html` | Local OBS browser source with all saved poses and the keyed performance |
| `.item.zip` | Folder of transparent animation frames for VTube Studio |
| `.psd` | Layered source artwork for rigging in Cubism Editor |
| `.veado` | veadotube mini, optionally with up to 15 saved poses plus the current one |
| `.vrm` | A front-facing VRM 0.x portrait for external tracking. Read the returned expression list. |
| `.motion.veado` | A synchronized loop in one Mini state, using the performance or idle |
| `.cubism.zip` | Standard Cubism parameter motion and expressions for a separate runtime rig |
| `.save` | PNGTuber Plus, default maximum edge 648 |
| `.pngRemix` | PNGTube Remix, maximum edge 2048 |
| `.zip` | Four transparent PNGs, with idle and talking variants of open and blinking eyes |
| `.png` | The displayed pose on transparency |

Image exports support `edge` and optional pose overrides. Omit the
overrides for keyed `.item.zip` and `.motion.veado` loops. Use `frame` only on `.png` and preview.
The `.inp` also includes Performance when the take has keys. Send
`include_expressions:true` only for mini. The reply gives the effective
size. Export uses the active picture's saved rig or its suggestions
and leaves the picture unchanged. Use `apply` first to include new mesh
edits. See [2D avatars](avatars.md) for player setup and limitations.

To export an Inochi puppet with smaller individual textures, send
`{"action":"export","name":"Host-small.inp","inochi_texture":1024}`.
This option accepts 64 to 8192 pixels per part. Omit it for full detail.
The rig and its canvas size are unchanged. `inochi.clips` lists the actual
Session names, including the automatic idle, a keyed performance if
present and the saved poses. With `inochi_live` enabled by default,
expressions with brows, blinks or a smile receive extra additive Live
clips for use during speech. Send `inochi_live:false` to omit those
extras. Check `inochi.live_count`, `inochi.reduced_count`,
`inochi.largest_texture` and `inochi.texture_bytes`. The byte estimate
is decoded part art before mipmaps, thumbnail and player overhead.
The Python example takes `--inochi-texture 1024` and `--inochi-poses-only`.

For a front-facing portrait, send `{"action":"export","name":"Mira.vrm","vrm_author":"Artist name"}`.
The optional artist credit is a single line up to 80 characters. Blank
uses Anonymous. The export defaults to author use only, with commercial
use and redistribution prohibited. Use `vrm_user` to set the performer
permission to `OnlyAuthor`, `ExplicitlyLicensedPerson` or `Everyone`.
The command-line example supports the same names after `--vrm-user`. Only send `vrm_commercial:true` at
the artist's request. These fields apply only to `.vrm`.

Read `vrm.expressions` and `vrm.missing_tracking` in the result. For
missing gaze, check the iris roles and eye clipping. For missing vowels,
check the mouth layers. VRM uses the character's left and right, opposite
the layer labels in Sue. `vrm.atlas` gives the texture sheet dimensions
and `vrm.reduced` reports downsampling. The top-level size remains the
original drawing size. The CPU example accepts `--only vrm` with
`--vrm-author "Artist name"` and optional `--vrm-commercial`.
Loose hair, earrings and ribbons follow motion by default. Set
`vrm_springs:false` or pass `--vrm-still` to keep them fixed to their
parent. The result reports the number of active springs in `vrm.springs`.
See [illustrated VRM](avatars.md#illustrated-vrm-for-vseeface-and-warudo)
for support and camera limits.

For a temporary local browser source, an artist can run
`sue-cli avatar-live "drawing.sue"` separately from the MCP process.
Add `--vmc 39539` to receive local VMC pose data. The process prints a
new local URL and stops on Enter or end of input. Keep the address out
of shared logs. An ordinary avatar export starts no listeners. See
[the setup steps](avatars.md#local-source-for-vseeface-warudo-and-obs).

Each entry in `formats` includes `resizable` and `motion_loop`. Select the
full suffix, such as `Host.motion.veado`. Both image loops use a default maximum of 512 px. Omit `edge` to fit the
file budget even when the drawings compress poorly. They report the actual
`size`, `frame_count` and `fps`. The `.cubism.zip` uses a separate rig's
artwork. Its reported `size` refers to the source canvas.

### Batch export without opening a window

With Python 3.10 or newer, run this from the repository root. The output
folder must be new or empty. Keep the two Python files together if you move
them from `tools/`.

```sh
python tools/mcp_avatar.py path/to/sue-cli new-empty-folder path/to/Mira.sue --only inp html pngRemix
```

Omit `--only` to write every format in Sue's live catalog. Add
`--mini-poses` to include the saved expressions in the mini avatar.
`--pose Wink` selects a named expression for the raster outputs.
The script copies the drawing into the output folder and writes
`Parts.json` and `Exports.json` for inspection. It leaves the source alone.

## Pose cutout layers

Call `sue_layer` with `{"action":"list"}` and choose sibling parts. A
little extra paint at each joint prevents a hole when the pieces rotate.
Place the back hair first, then the neck and collar. Draw the face and
fringe above them. Keep the moving hand separate from the sleeve.

Use `sue_limb` with `{"action":"inspect","layer":"UPPER","frame":0}` to
read possible links or check the saved rig. Substitute real UUIDs. A
saved arm can be inspected by any of its direct parts. This example is
for a 616 by 496 drawing on a 32-frame timeline.

```json
{"action":"preview","layer":"UPPER","lower":"LOWER","end":"HAND","frame":5,"rest":[[318,335],[438,416],[476,238]],"follow":true,"max_bend":145,"keys":[{"frame":0,"goal":[476,238]},{"frame":4,"goal":[449,227],"twist":-5.5,"ease":"smooth"},{"frame":7,"goal":[459,226],"twist":-12}],"side":480}
```

Points are in the common parent's coordinates before camera motion.
`rest` runs from shoulder to elbow to wrist, or hip to knee to ankle.
A `goal` is a desired endpoint. Read the resulting `joints`, `reached`
and `bend` before applying. Use `root` to move the whole limb and `flip`
to change bend direction. Hand or foot twist is clockwise in degrees.
Choose outgoing `hold`, `linear` or `smooth` easing.

Omit `side` for numerical results alone. To commit, remove `side`, set
`action` to `apply` and send the preview revision as `if_revision`. One
request can write up to 64 poses in one undo step. A still gets a timeline
when the rig is applied. Reuse the saved parts on later calls. Changing
the rest pose affects every frame and needs `rebind:true`. Give a key
`replace:true` only to overwrite a pose at the exact same time. To move
or remove one existing key use `"move_key":{"from":4,"to":6}` or
`"delete_key":4` in place of `keys`. Check for off-grid keys before
editing on a timeline with a different rate.

## Animate Project Colors

Use `sue_swatches` after opening a picture in Paint. A swatch is a shared
color in the project. Use its UUID as the `swatch` of a color mark in
`sue_color_pins`. It then controls the color of every linked fill. Inspect
`uses`, `usages` and `pins` before changing it. The samples below assume a
timeline with at least 25 frames.

```json
{"action":"add","colors":[{"name":"Glass","color":"#20C1BF"},{"name":"Shade","color":"#085177"}]}
{"action":"inspect","swatch":"GLASS","sample_frames":[0,8,12,24]}
{"action":"key","swatch":"GLASS","frame":0,"color":"#20C1BF","transition":"linear"}
{"action":"key","swatch":"GLASS","frame":24,"color":"#FFFEDB","transition":"hold"}
```

These are separate requests. Read IDs from `swatches` using the `swatch`
field. `recolor` changes the base. `key` sets a timed color. Use eight hex
digits for explicit opacity. A six-digit key keeps the current alpha.
Stills and the time before the first key use the base. A 12 fps frame 6
and a 24 fps frame 12 share the same instant. A held drawing can change
color during its hold. `move_key` and `copy_key` need `frame` and an empty
`to_frame`. `unkey` removes one exact key. Check reported unsupported
channel data and locks before editing. A locked fill can belong to a
different picture or timeline.

### Reuse a color combination

Use these `sue_swatches` calls to save a pair of sampled colors and check
the affected layers before creating keys. Inspect the destination first.

```json
{"action":"save_look","name":"Sun flare","frame":24,"swatches":["GLASS","SHADE"]}
{"action":"looks","name":"Sun flare","frame":10}
{"action":"apply_look","name":"Sun flare","frame":10,"transition":"linear"}
```

Saving and applying need a timeline. To save all colors, omit `swatches`.
An explicit subset takes up to 256 UUIDs. `looks` alone lists saved
variants. With a name it reports each member, its saved and current
colors, usage, locks, key conflicts and `next_offset`. Counts include
members on later pages. Pass the inspected revision as `if_revision`.
Replacing an existing name or keys needs `replace:true`. For `apply_look`,
`base:true` keys the members' current base colors. `forget_look` deletes
the named combination and keeps its keys. Use `sue_action` with
`{"kind":"command","id":"color.project.undo"}` or `color.project.redo`
for project palette history. Canvas undo is separate.

## Key effects on a layer

Send `sue_timeline_effects` an `inspect` request for one layer and
zero-based frame. Read `available` for the parameter names, ranges and
defaults from the running engine. Each stage occurs at most once.
`stages` lists the current sample in processing order. `keys` lists
key times and channels. Follow `next_offset` with `offset` for more.

```json
{"action":"inspect","layer":"LIGHTS","frame":8}
{"action":"preview","layer":"LIGHTS","frame":8,"edits":[{"op":"key","stage":"glow","frame":0,"values":{"radius":6,"strength":15},"ease":"linear"},{"op":"key","stage":"glow","frame":16,"values":{"strength":145}},{"op":"key","stage":"blur","frame":0,"values":{"radius":2}},{"op":"order","stages":["glow","blur"]}],"size":[480,360]}
```

Use an empty layer stack for that example. Omit `size` to work with
numbers. A preview with a size includes a PNG on white. To apply, drop
`size`, keep the same edits and change the action to `apply`. Send
`if_revision` from the preview. The list can contain up to 64 edits and
creates one undo step. The preview and edit leave the playhead in place.

A stage key writes its parameters together. Omitted settings use the
sample at that time or the defaults on a new stage. To replace a key,
set `replace:true` on that edit. `order` lists every current stage once.
`{"op":"enable","stage":"glow","enabled":false}` keeps the animation
while bypassing the effect. `delete_key` removes a stage key at a frame.
Deleting the last key or using `remove` removes that stage.

Image proofs from these tools have a maximum side of 1024. Use a single
tool call for each image. Numerical previews can run in `sue_batch`.
For large scenes request the numbers first and use a frame export to
check the whole shot.

## Exchange cel timing and sheet cues

Use `sue_file` with an open picture and timeline. A sheet uses existing
drawings by name and preserves the timeline rate. Import can extend the
timeline. Export to a fresh filename and keep the original file. The
limit is 16 MiB. Frame indices in tool calls and XDTS start at zero.

### Inspect and edit cues

Call `sue_sheet` with `{"action":"list"}`. Track numbers start at zero
within each of `dialogue` and `camera`. Names can repeat or be empty.
Append at the field's column count or rename an existing track. Send
each example separately. Replace the revisions with the actual values
returned by preview.

```json
{"action":"preview","field":"dialogue","track":0,"heading":"Voice"}
```

```json
{"action":"apply","field":"dialogue","track":0,"heading":"Voice","if_revision":41}
```

```json
{"action":"preview","field":"dialogue","track":0,"frame":2,"values":["Pax","Now!"]}
```

```json
{"action":"apply","field":"dialogue","track":0,"frame":2,"values":["Pax","Now!"],"if_revision":42}
```

`preview` and `apply` show the prior heading or record, the proposal and
`would_change`. Apply requires the current `if_revision`. Each change
takes one undo. Use `sue_action` with `{"kind":"undo"}` or
`{"kind":"redo"}`. On a stale revision read and preview again.

```json
{"action":"read","field":"dialogue","track":0,"frame":2}
```

Omit `frame` for sparse rows. Pass `next_offset` as `offset` to page
through rows or columns, 16 at a time. A missing row has `present:false`.
A stored row with no instruction has `present:true` and `values:[]`.
Extension counts report retained properties at each level. Null means
the object is absent. List entries use short text. Read one frame for
up to 64 KiB per instruction. Avoid replaying truncated snippets.

Use `move_to` to move a whole column with its records, or
`remove_empty:true` to remove a column for which read reports
`can_remove_empty:true`. A destination is the new zero-based position
in the same field. Refresh list after each move or removal, since
numbered slots can change. Apply the same change with the returned
revision after reviewing the preview.

```json
{"action":"preview","field":"dialogue","track":1,"move_to":0}
```

```json
{"action":"preview","field":"camera","track":2,"remove_empty":true}
```

Dialogue takes a speaker and optional line. For a camera column, enter
direction, x, y, magnification percent, angle and center x and y as
strings. Trailing values can be omitted. Keep empty strings and exact
number spelling. These notes drive neither audio nor camera movement.

```json
{"action":"preview","field":"camera","track":0,"frame":4,"values":["PAN LEFT","001.0","","105.50","-3","32","18"]}
```

Use `["SYMBOL_HYPHEN"]` to continue the preceding instruction on the
next frame. Camera continuations may include their own parameters.
Use `[]` to clear one instruction. Check `restart_frame` for a following
continuation restarting as a new instruction.

### Import one table or publish a copy

On `sue_file`, preview an XDTS book to see table numbers, names and
durations. Use `table_offset` for the next page. For several tables,
choose by number and preview again to validate the selected instructions.
Replace `STAMP` with the returned `source_stamp` to catch file changes.

```json
{"action":"import_sheet","name":"Book.xdts","preview":true}
```

```json
{"action":"import_sheet","name":"Book.xdts","table":1,"preview":true,"if_source":"STAMP"}
```

```json
{"action":"import_sheet","name":"Book.xdts","table":1,"if_source":"STAMP","if_revision":43}
```

Single-table files need no `table`. Only the chosen table enters the
picture. Explicit tracks replace rows within its duration. Unspecified
tracks and later frames remain. Unsupported instructions that cannot
be preserved stop the import. Check `changed` before undoing.

```json
{"action":"export_sheet","name":"Take.xdts"}
```

XDTS exports one active timeline, including dialogue, camera notes,
key and breakdown marks and timing ticks. CSV exports only drawing timing.
Preview first to see `warnings`, `omitted_marks` and `omitted_cue_columns`.
If `has_omissions` is true, publication requires `allow_omissions:true`.
This applies even to empty reserved cue columns in CSV and unsupported
drawing marks in XDTS.

```json
{"action":"export_sheet","name":"Timing.csv","preview":true}
```

```json
{"action":"export_sheet","name":"Timing.csv","allow_omissions":true,"if_revision":44}
```

In Sue CSV use a Frame header followed by folder names. Rows start at
frame **1**. Empty entries and skipped rows hold. A lowercase x clears
the cel. Prefix a drawing literally named x with an apostrophe. CSV
import replaces each listed drawing track in full and leaves cues intact.

### Bristle gaps in sue_ink

In `action=list`, the `bristles` field gives the default separation as a
number from 0 through 1. A null value identifies an incompatible preset.
Override it on a batch or one stroke. An incompatible override fails the
whole request before editing. This is a temporary override.

```json
{"layer":"LAYER","preset":"sue.brush.dry_ink","bristles":0.76,"seed":841,"size":32,"points":[[35,52,0.12,0,0],[86,35,1,0.2,0.5],[160,52,0.3,0.1,0.4]]}
```

Use the returned seed and identical points, colors, stroke order and
settings for repeatable contacts. A smaller tip softens the fine gaps.

### Brush media in sue_ink

Use `{"action":"list","query":"wet wash"}` to see a preset's `medium`
defaults. Only the listed fields work for that preset. An empty object in
the result means there are no medium overrides. Leave `medium` out to
keep the defaults. Settings are temporary and each stroke inherits
individual fields from the batch.

`paper` sets the strength of the preset's paper from 0 through 1. Zero
removes the paper while keeping the brush tip. Choose either `paper` or a
`controls.texture_strength` driver. These pencil lines share pressure and
speed, with the second drawn without paper.

```json
{"layer":"LAYER","preset":"sue.pencil.pencil","seed":418,"speed":500,"size":14,"medium":{"paper":0.85},"strokes":[
  {"points":[[15,25,0.4],[120,46,0.72],[220,30,1]]},
  {"medium":{"paper":0},"points":[[15,75,0.4],[120,96,0.72],[220,80,1]]}
]}
```

`edge` keeps or disables the preset's watercolor rim. A stroke with
`edge:false` drops inherited pooling. Explicit `pooling` requires an enabled
rim and ranges from 0 (standard rim) to 1. Round and Flat watercolor
glaze the layer. Wet wash can also pick up earlier color on the same
layer, including strokes in this batch. Use `mixing` to choose `rgb` or
`pigment`, an approximation using a red, yellow and blue color wheel.

```json
{"layer":"LAYER","seed":871,"strokes":[
  {"preset":"sue.pen.g_pen","color":"#ffdd00","size":65,"points":[[110,10],[110,118]]},
  {"preset":"sue.brush.wet_wash","color":"#1746df","size":44,"medium":{"paper":0.28,"edge":true,"pooling":0.82,"mixing":"pigment"},"points":[[24,64],[224,64]]}
]}
```

For a controlled comparison, repeat the batch on a fresh identical layer
with the same seed and stroke order, changing only one setting. If an
inherited setting is incompatible with a stroke, the entire batch fails.
For mixed presets, put each setting on the strokes that support it.

### Checking a protected outline

In `sue_color_pins`, `open_outline_id` on an issue or target identifies
the Keep Clear mark that may have opened into an adjacent region. A null
value means there is no such diagnosis. The existing `problem` code
remains `conflict` when paint competes for the area. The exclusion can
also be `lost` when no paint competes for it. A preview ID for a new mark
becomes persistent only on save or apply.

Look up that ID on the affected drawing and check its predicted position
and neighbors with `proof`. Try a small `gap` or repair the outline. In
a short retry range supply marks on a drawing inside the range. Check
`summary.unseeded_ids` and the revised preview before applying.
Unresolved areas keep previous paint. Reused cels share their fills.

### Exact frame rates

Use `fps` for a whole number or a preset. Use `rate` for an exact
`[numerator, denominator]` pair of positive 32-bit integers. Supply at most
one of these fields. For example, `"fps":29.97` selects `[30000,1001]`,
while `"rate":[2997,100]` keeps that exact decimal fraction.

| Preset in `fps` | Exact `rate` |
| --- | --- |
| 23.976 | `[24000,1001]` |
| 29.97 | `[30000,1001]` |
| 59.94 | `[60000,1001]` |

On a still picture, this `sue_canvas` request creates a 120-frame timeline.

```json
{"action":"timeline","frames":120,"fps":23.976}
```

New timelines accept 1 to 120 fps. The default is 24 fps for `sue_canvas`
and 12 fps when `sue_file` creates a timeline through `import_frames`.
An existing timeline keeps its rate on import. Read the exact pair from
`sue_state.timeline.rate` or from `rate` in a `sue_playback` reply.
Both still include the numeric `fps` field.

For `sue_file` actions `export_frames` and `export_movie`, omit both rate
fields to keep the timeline rate. Choose 1 to 240 fps to convert. Sue
samples the picture visible at each output timestamp and rounds the total
duration to the nearest output frame, keeping at least one frame. Each
reply includes `source_rate` and `rate`, plus `source_fps` and `fps`.

On a 12 fps timeline this request writes 60 PNGs from 24 source frames.
File numbering starts at the first selected frame.

```json
{"action":"export_frames","name":"Tide.zip","frame":0,"last_frame":23,"fps":30}
```

### Exporting a movie

Use `sue_file` with a fresh `.avi` filename for Motion JPEG. Use `.mp4`
for H.264 on a system with the required encoder. Both use the playback
range by default. Supply `frame` and `last_frame` for a different cut.
Both endpoints are inclusive and zero based.
When using the exclusive `end` from `sue_playback`, subtract one for
`last_frame`.

```json
{"action":"export_movie","name":"Lift.avi","frame":6,"last_frame":23,"rate":[30000,1001]}
```

Movies include the paper, use the configured output frame and apply 2D
camera motion. Set `camera` to false to omit that camera transform.
Sue includes timeline audio when the cut contains sound. Set `sound` to
false for a silent file. The reply gives `sound` for the actual output and
`encoded_size` for the final dimensions, including any MP4 padding.

Both frame and movie exports allow up to 4,096 source frames and 4,096
output frames per call. Canvas and output sizes each have a limit of
33,554,432 pixels. Individual encoders can have lower limits.

## Time a storyboard and export an animatic

Use `sue_storyboard` with `{"action":"inspect"}` on an open Paint canvas with a timeline. The reply includes the active source, its length, the board's exact rate, the total panel count and the effective frame count. For an existing board, include `"panel":1` to inspect the second panel. Panel indices and source frames are zero-based. Both endpoints are inclusive. Set `last` below `first` to play the source backwards, or omit `last` on append to hold one frame.

For example, on a new empty board with a timeline of at least 24 frames, first preview a panel from the active timeline.

```json
{"action":"preview","append":true,"first":0,"last":11,"duration":12,"title":"Arrival"}
```

Check `would_change`, `frames` and the returned `panel`. Repeat the same request with `"action":"apply"` and supply the returned revision as `if_revision`. One apply creates at most one undo step. Repeat this preview and apply process for the incoming shot.

```json
{"action":"preview","append":true,"first":12,"last":23,"duration":12,"title":"Reaction","transition":"dissolve","overlap":3,"sound_in":-2}
```

The second shot starts at board frame 9 and the whole board plays for 21 frames. `transition` is `cut`, `dissolve` or `wipe`. A cut uses zero overlap. A dissolve or wipe needs at least one shared frame. Each shot needs one frame of its own after its incoming and outgoing overlaps. Inspect `panel.max_overlap` for the incoming limit. Adjust an existing panel by index.

```json
{"action":"preview","panel":1,"transition":"wipe","overlap":2,"sound_in":-3,"sound_out":-1}
```

Duration, overlap and both sound offsets use storyboard frames. Negative `sound_in` starts audio before the picture cut. Positive `sound_out` continues audio after the picture ends. The sound window may close to silence when `sound_in` equals `duration + sound_out`. Each offset can range from -100000 to 100000. The source timelines retain their own frame rates and keys.

After applying the edits, request a new workspace file with `sue_file`.

```json
{"action":"export_animatic","name":"Reaction.mp4"}
```

The name ends in `.mp4` where the system has an encoder, or `.avi`. The defaults are full size and source sound when available. Full size uses the animation output frame or canvas. To produce a quiet review copy bounded by 640 x 360, give the file a new name.

```json
{"action":"export_animatic","name":"Reaction-review.mp4","full":false,"sound":false}
```

The export covers the entire saved board at its own rate and camera setting. The reply includes `frames`, `panels`, `rate`, `full`, `camera`, `sound`, `file` and `bytes`. Here `sound` reports an actual audio stream. MCP allows 1 to 4096 board frames per export. The native AVI size, output dimensions and frame-rate limits also apply. Existing files stay untouched. Finish any open storyboard dialog before publishing.

### Create an editable study from the catalog

Call `sue_catalog` with `{"kind":"templates","query":"sample."}`.
Entries with `sample: true` are editable studies. Home only lists
canvas presets and personal work. Use the returned
`applet` and `id` with `sue_action` and `kind: "template"`. Each
opening creates a fresh picture. Read `sue_layer` with
`{"action":"list"}` to find the named parts. Toggling a layer,
painting a detail and saving a copy all use the ordinary drawing
actions. No window capture is needed.

For a local copy using Python's standard library, run
`python tools/mcp_samples.py C:/Sue/bin/sue-cli.exe NewStudy`.
Use an empty folder each time. Inspect `Samples.json` and
`Layers.json`. You can use `--list` to get only the catalog.
For example, pass `--sample sample.evening --hide "Eyes and expression"`
in an English session to save a copy with that layer hidden.
Use `--no-preview` to skip the PNG. Layer names follow the active
language. Layer IDs belong to the opened drawing.
