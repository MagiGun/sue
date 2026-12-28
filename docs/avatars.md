# Make a 2D avatar in Sue

Start in Paint. **File → New Avatar Drawing** makes a fresh transparent
portrait with a removable sketch guide and 30 named layers. For existing
art, open your layered Sue drawing or import a PSD. Choose **Animation →
2D Avatar**. You can also search for “VTuber” in the command palette.
The same controls are available on phone and tablet. On a narrow screen
the preview sits above the tools. Scroll the tool area separately.

## Draw for motion

1. Paint the face including areas usually covered by the fringe. Leave a
   little extra at the shoulders and hair roots so movement cannot open a
   gap. Put back hair below the body and neck. Keep bangs above the face.
2. Draw an eye white, iris, lashes, brow and closed lid separately for
   each side. Left and right are the sides you see on the canvas. Hide
   each closed lid in the ordinary drawing. In **Parts**, clip the iris to
   the matching eye white. **Clip irises to eyes** can match both sides
   when their painted areas overlap. Use **Look** to check both extremes.
3. Draw the resting mouth, open mouth and smile in the same place. Hide
   the open and smiling drawings. Sue can use them when speaking and
   smiling. Only draw the parts you need. Empty layers are skipped.
4. Hide or exclude guides and stray background layers. Save the layered
   drawing as a `.sue` file. A single flattened PNG has no separate eyes,
   mouth or hair. Cut those parts out and paint the missing areas first.

## Set up and check the rig

- **Parts** assigns the movement for each layer. Tap the portrait to
  select a drawing. Tap again in the same spot to cycle through overlapping
  parts. Use the layer menu to reach a closed eyelid or another hidden
  alternate. Check the proposed roles before relying on them. **Order
  parts by role** changes the preview and player order without rearranging
  the painting. Switch it off to follow the layer stack.
- **Pose** lets you drag directly to turn the head, look around or tilt.
  Try a wink and check that only one side closes. Link the eyes for a full
  blink. Try motion and Talk together. Hold pose freezes the performance
  for editing. Save useful combinations as named expressions.
- **Warp** edits the selected piece at a particular control value. For
  example, choose a front lock of hair, select the strongest right turn,
  then bend it clear of the eye. Set Reach for a local change. A finer
  mesh gives small adjustments more vertices to move. Reset this shape
  removes the local edit at that value. Check the middle of the turn too.
- Place the face pivot near the base of the skull and the earring pivot
  on the stud. Move a pivot on the resting drawing. If the automatic head
  bounds include a long neck, select the face and use **Use as face area**.
- Use the dialog's Undo and Redo while adjusting. **Keep Rig** records
  your changes as one picture edit. Save the project again. You can
  repaint a layer, rename it and reopen the rig. New layers in an existing
  rig begin excluded. Deleting and recreating a layer gives it a new ID.

The editor uses painted raster layers. Crop and simplify a copy if you
hit the size limit of 16 megapixels, 8192 pixels on either side, 128
active layers or 32 megapixels across the cropped parts. Keep each
clipping base before its children and give it visible paint. Avoid
nested masks. Review any warning about non-normal blending against the
player preview before exporting.

## Animate a performance

Open **Motion**. The strip above the pose controls is one repeating
performance. A dot marks each keyed pose. Start with the pose you want
to keep as your base in the **Pose** tab.

1. Leave the playhead at 1 and choose **Key from Pose**.
2. Scrub to frame 16 and drag the portrait to turn it. The drag records
   a key. Change to **Look** to move the eyes. Choose a saved expression
   and **Key saved expression** if you prefer a pose you drew earlier.
3. Pick a later frame. Use **Key from Pose** to bring the original pose
   back. **Smooth**, **Linear** and **Hold** describe how the selected
   key moves to the next one, including from the last key to the first.
4. Press **Space** to play or pause. Use the single arrows to step frames
   and the double arrows to step between keys. **K** adds a key at the
   displayed pose. A tap on the strip only seeks. Scrubbing never replaces
   a pose. At a key, **Move to** and **Move key** retime it without
   overwriting another key. Use **Delete key** to remove it.
5. Use **Edit in Pose** to copy a frame into the Pose tab. Adjust it,
   return to **Motion**, then choose **Key from Pose** to record it.
   Use **Keep Rig**, then save the project to keep all your changes.

A loop has 1 to 360 frames at 1 to 60 fps. Changing the rate keeps the
frame numbers. Move the last key before shortening a loop past it.
The pose keys are separate from the exposure sheet. They use the
picture's animation curves, so one undo restores the prior rig and timing.
With no keys, playback previews the idle motion. A still PNG uses the
Pose tab. Use **Edit in Pose** first for a particular frame.

## Choose a player

**Export** uses the draft in the dialog. Keep Rig and save the project
as well so you can edit it later. Files are self-contained. The two mesh
players start from their resting pose. Still and PNGtuber exports use
the displayed pose. The voice states open and close the mouth and blink
the eyes while retaining the rest of your expression.

| Use | File to choose | What moves |
| --- | --- | --- |
| Inochi Session | `.inp` | Deforming meshes, tracking, idle and pose clips |
| OBS or Streamlabs Browser Source | `.html` | Live meshes, pointer, mic and optional VTube Studio tracking |
| VTube Studio animated item | `.item.zip` | A loop of transparent frames |
| veadotube mini | `.veado` | Voice and blink drawings for one or more expressions |
| PNGTuber Plus | `.save` | Four embedded sprites with voice and blink switches |
| PNGTube Remix | `.pngRemix` | Four embedded drawings with speech bounce |
| Other PNG players | `.zip` | Four PNGs for idle, talking and the two blink states |
| Live2D Cubism Editor | `.psd` | Layered source art for rigging in Cubism |
| Overlay, profile or thumbnail | `.png` | A transparent still |

### Inochi Session

1. Load the `.inp` model into [Inochi Session](https://inochi2d.com/download/).
   Choose your tracker in Session. Start facing forward. Check turn,
   individual blinks, smile, mouth and gaze before going on air.
2. The file targets the 0.8 generation. It includes editable starting
   assignments for OpenSeeFace and the VTS adapter. Recalibrate a range or
   invert the appropriate axis in Session if your camera is mirrored. The
   body, hair and accessories have small delayed responses to head motion.
3. In [Session 0.8.7](https://github.com/Inochi2D/inochi-session/releases/tag/v0.8.7)
   use **Animations** to play a saved pose or choose **Performance**
   for a keyed Motion loop. Stop the clip to return control
   to your tracker. The automatic `tracking_lost` clip has a short lead-in,
   a breathing and blink loop, and a release. The player starts it when the
   active tracking zone goes to sleep. An older 0.8.1 installation can run
   the idle loop but lacks the newer manual clip controls.

The model uses the [Inochi2D 0.8 container](https://github.com/Inochi2D/inochi2d/blob/v0.8.6/source/inochi2d/fmt/package.d)
and Session's [tracking and animation sections](https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/scene/package.d).
Keep your original project for edits. These files do not target INP2.

### Browser source, with or without VTube Studio

1. Add a [Browser Source](https://obsproject.com/kb/browser-source),
   choose **Local file** and browse to the exported HTML. Set the source
   width and height to your portrait's aspect ratio. Use **Interact** to
   focus the player. You can also open the file directly in a browser.
2. Click the portrait or press **H** for controls. Drag or use the arrow
   keys to turn. Press **B** to blink. Hold **Space** to talk. Keys
   **1–5** choose built-in expressions. **6–9** and **0** select the first
   five saved poses. **[** and **]** cycle through all your poses.
   **Escape** hides the controls and their preview backdrop.
   If you keyed a performance, **K** plays or pauses it. Use the frame
   control to scrub and **Stop** to resume live input. Entering playback
   turns off an active mic. Include `#take=1` at the end of the local
   file URL to start right in the loop. Hiding the source pauses time.
3. Enable the mic only if you want voice response. Adjust sensitivity.
   **X** turns the mic off. If the browser source denies device access,
   try the local file in a browser that allows mic permission.
4. To drive this HTML avatar with VTube Studio, enable the
   [plugin API](https://github.com/DenchiSoft/VTubeStudio#api-details)
   in VTube Studio. From the player's controls open **VTube Studio**,
   match the local port, choose **Connect** and approve the request in
   VTube Studio. Face forward and use **Set neutral**. Check Mirror.
   **T** disconnects. You can revoke the plugin in VTube Studio.
5. The HTML file contains the artwork and rendering code. It works
   offline. The optional tracker connection goes only to this computer.
   The player starts with its mic and tracking off. Saved browser settings
   exclude the access token. A hidden source drops the live connection.

**Loading inside VTube Studio** requires a
[Cubism runtime model](https://github.com/DenchiSoft/VTubeStudio/wiki/Loading-your-own-Models).
Sue's HTML player receives tracking from VTube Studio. The PSD route
below is for artists who want to finish a native Cubism model.

### Use an animation as a VTube Studio item

1. Choose **VTube Studio item** and export the `.item.zip` file.
   With no pose keys, Sue exports an idle movement at the chosen rate
   and length. A 6-second loop at 12 fps contains 72 images.
2. Unzip once. Rename the inner folder for your character if you like.
   Keep the numbered PNGs in order. Drag the **folder** into the desktop
   version of VTube Studio and set its speed to match the fps in Sue.
3. Choose where to place the [animated item](https://github.com/DenchiSoft/VTubeStudio/wiki/Item-System).
   You can pin it to a model or leave it in the scene. The first frame
   determines where the item can be grabbed. Give it a visible silhouette.

This is a looping prop. For a character that responds to tracking, use
Inochi Session or the HTML source. VTube Studio's own model loader needs
a Cubism runtime model. The item export uses at most 768 px on its longer
side and a 96 MiB archive budget. At high resolutions, the decoded frames
can take much more memory in the player. Try 384 px or a shorter loop.

### PNGtubers

- Open the `.veado` in [veadotube mini](https://veado.tube/). Choose
  **Include saved expressions** for up to 15 named poses plus the current
  state. Check the output size, which can shrink with the number of states.
- Use **Load** in [PNGTuber Plus](https://kaiakairos.itch.io/pngtuber-plus)
  and pick the `.save`. Select **00-Move model** in the sprite list
  or grab the centre handle to move all four sprites together. Leave
  Edit mode to judge the result. Set background
  alpha to zero and adjust bounce in the player. The default long edge of
  648 leaves room for motion. Larger choices go up to 2048.
- In [PNGTube Remix 1.4.7](https://github.com/MudkipWorld/PNGTuber-Remix/releases/tag/v1.4.7)
  choose **File → Open** and pick the `.pngRemix`. Use Preview mode and
  set your audio input. The project includes a small bounce on speech.
- For another player, unzip the four PNGs. Keep identical positions and
  scale. Assign them by filename. Check silence, talking, a silent blink
  and a blink while speaking.

### Cubism and VTube Studio

Import the layered PSD as a new model in Cubism Editor. Check the layer
order and the hidden alternate drawings. Where clipping cut away artwork,
an extra hidden layer ending in `[full]` preserves it. For a moving iris,
use that complete layer and set its [Clipping ID](https://docs.live2d.com/en/cubism-editor-manual/clipping-mask/)
to the eye white. Hide the baked copy. The source PSD carries the
undeformed drawing. Create your ArtMeshes, parameters and physics in
Cubism Editor, then export its runtime files for VTube Studio. See
[PSD import](https://docs.live2d.com/en/cubism-editor-manual/psd-import/).

For scripted drawing, pose editing, inspection without vision and
player export, see [the local MCP guide](local-mcp.md#rig-a-2d-avatar).
