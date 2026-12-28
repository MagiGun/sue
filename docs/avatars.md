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
   using their painted overlap, so an empty outline can sit above the
   eye white. Review the suggested masks. Very little overlap, dark rims
   and translucent artwork may need a manual choice. Use **Look** to
   check both extremes.
3. Draw the resting mouth, open mouth and smile in the same place. Hide
   the open and smiling drawings. Sue can use them when speaking and
   smiling. Only draw the parts you need. Empty layers are skipped.
   For separate teeth, tongue, glints and ink, group the layers by
   expression. Name the folders **Mouth open** and **Mouth smile**.
   Check that the pieces of each expression share the same mouth role.
   The default deformation uses the full width and height of that
   expression. Try 25% speech as well as an open mouth. If a part drifts,
   check its strength, explicit pivot and Warp edits.
4. Keep alternate drawings hidden in the ordinary portrait. Name reference
   and sketch folders **Reference** or **Sketch** to exclude their contents
   on initial setup. Marking a parent folder as draft also excludes it.
   Hide or exclude guides and stray background layers. Save the layered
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
as well so you can edit it later. Inochi Session and the browser
start from their resting pose. The Cubism transfers require a separate
rig. The PNG still and static PNGtuber states use the displayed pose. The voice states open and close the mouth and blink
the eyes while retaining the rest of your expression.

| Use | File to choose | What moves |
| --- | --- | --- |
| VSeeFace or Warudo character | `.vrm` | Front-facing illustrated bust with tracked face and head movement |
| Inochi Session | `.inp` | Deforming meshes, tracking, idle and pose clips |
| OBS or Streamlabs Browser Source | `.html` | Live meshes, pointer, mic and optional VTube Studio tracking |
| OBS or Warudo on this device | Local source URL | Optional VMC input from VSeeFace or Warudo |
| VTube Studio animated item | `.item.zip` | A loop of transparent frames |
| veadotube mini | `.veado` | Voice and blink drawings for one or more expressions |
| Animated veadotube mini | `.motion.veado` | One loop with synchronized talking and blinking |
| PNGTuber Plus | `.save` | Four embedded sprites with voice and blink switches |
| PNGTube Remix | `.pngRemix` | Four embedded drawings with speech bounce |
| Other PNG players | `.zip` | Four PNGs for idle, talking and the two blink states |
| Live2D Cubism Editor | `.psd` | Layered source art for rigging in Cubism |
| Existing Cubism model | `.cubism.zip` | Motion and expression files for standard parameters |
| Overlay, profile or thumbnail | `.png` | A transparent still |

### Inochi Session

1. Export an `.inp`. Open a copy with **File → Open** in
   [Inochi Session](https://inochi2d.com/download/). Click the puppet to
   select it. Keep the original export. Saving tracking or animation
   changes from Session can write to the file you opened.
2. Under [View → Virtual Space](https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/windows/spaceedit.d),
   create and select a named zone. Add a source and choose the adapter.
   Put your face tracker first. The [first source](https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/tracking/vspace.d)
   determines whether the zone is awake.
   - For [OpenSeeFace](https://github.com/emilianavt/OpenSeeFace/blob/master/facetracker.py)
     on this computer, start the tracker separately. Set `osf_bind_ip` to
     `127.0.0.1` and `osf_bind_port` to `11573` for its default sender.
   - For the mobile [VTubeStudio adapter](https://github.com/Inochi2D/facetrack-d/blob/v0.8.0/source/ft/adaptors/vtsproto.d),
     enter your phone's address in `phoneIP` and set `pollingFactor` to
     `1`. Leaving that field blank can prevent the adapter from starting.
     This connection is separate from the desktop plugin API below.
3. Choose **Save Changes** for the source, then **Save** for the zone.
   In **View → Tracking**, check turn, wink, smile, speech and gaze.
   The file includes starting assignments. Adjust input ranges or invert
   individual ratio controls as necessary. Body, hair and accessory
   motion follow the head with a short delay.
4. In [Session 0.8.7](https://github.com/Inochi2D/inochi-session/releases/tag/v0.8.7),
   select the puppet and open **Animations**. Pick a clip to play.
   - **Live - Wink** lets you wink while talking and turning your head.
     This kind of clip adds the saved smile, brows and eyelid offsets
     to the current tracking. The player limits the result to the rig's
     range. The other eye can still blink. Stop the clip to clear it.
   - **Wink** holds the complete saved pose. **Performance** plays your
     keyed Motion loop. Each controls the full puppet. Try one at a time.
     Pause holds the current frame. Stop can play through the remaining
     loop. For an immediate release, hold **Shift** when you first click
     [Stop](https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/panels/animations.d).
   - **tracking_lost** breathes and blinks when the zone goes to sleep.
     The idle loop resets the last tracked smile and raised brows.
     Stop any manual clips to see the idle by itself. Session 0.8.1
     supports idle playback but lacks the newer manual controls.

**Export options.** Leave **Include live expressions** on to get an
extra Live clip for each saved pose that changes a brow, eyelid or smile.
The original full poses remain available. An expression called
`Performance` becomes `expr.Performance` when your take also needs that
name. Sue similarly protects `tracking_lost` and reserved clip prefixes.

**Original textures** preserves full detail. On a lower-memory machine,
try **Textures up to 1024 px**. The limit applies separately to each
cropped part. Meshes, movement and drawing size stay the same. The memory
estimate counts decoded artwork only. Allow extra room for the preview,
player mipmaps and rendering. Go back to a larger size if fine lashes
or stray hairs get too soft.

For limited editing in [Inochi Creator 0.8.6](https://github.com/Inochi2D/inochi-creator/blob/v0.8.6/source/creator/widgets/mainmenu.d)
use **File → Import → Inochi2D Puppet**, then save a new `.inx` project.
Keep your source `.sue` drawing for repainting and rig edits.

The model uses the [Inochi2D 0.8 container](https://github.com/Inochi2D/inochi2d/blob/v0.8.6/source/inochi2d/fmt/package.d)
and Session's [tracking and animation sections](https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/scene/package.d).
Keep your original project for edits. These files do not target INP2.
For keyed motion the exported player clock can run faster than the
drawing rate. This gives the player a finer loop boundary and leaves
time for a clean release. The source keys and duration stay the same.
Very long loops can still drift slightly with the player's update rate.

### Browser source, with or without VTube Studio

1. Add a [Browser Source](https://obsproject.com/kb/browser-source),
   choose **Local file** and browse to the exported HTML. Set the source
   width and height to your portrait's aspect ratio. Use **Interact** to
   focus the player. You can also open the file directly in a browser.
2. Click the portrait or press **H** for controls. Drag or use the arrow
   keys to turn. Press **B** to blink. Hold **Space** to talk. Keys
   **1 to 5** choose built-in expressions. **6 to 9** and **0** select the first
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

**Loading a native model in VTube Studio** requires a
[Cubism runtime model](https://github.com/DenchiSoft/VTubeStudio/wiki/Loading-your-own-Models).
Sue's HTML player receives tracking from VTube Studio. The PSD route
below is for artists who want to finish a native Cubism model.

### Illustrated VRM for VSeeFace and Warudo

Choose **Export > Illustrated VRM** to make a self-contained `.vrm`
portrait for a VRM 0.x player. The character can nod, turn, lean, wink,
look around and speak. It is a head-and-shoulders illustration on a
shallow curved surface. Frame it from the front and keep turns modest.
The skeleton has a rest pose for tracking, with no painted arms or legs.
A side or rear camera can show thin edges or reversed expression pieces.

1. In Parts, check the face, neck, separate eye whites, irises, brows
   and mouth. Clip each iris to its eye. Put lashes above the irises,
   with closed eyelids and the open mouth on their own hidden layers.
   Paint the skin behind the eyes, including under the irises. Recheck
   both half and full blinks. A rig with opaque skin and clipped irises
   can move the lids over the round irises. Without these layers Sue
   falls back to narrowing the eye drawings.
2. Set an artist credit or leave it empty for **Anonymous**. The artist is
   the only permitted performer by default. For a commission, choose
   **With permission** to include performers the artist authorizes.
   **Anyone** permits all performers. Redistribution stays prohibited.
   Only enable commercial use when the artist has the necessary rights. These choices go into this export. Your computer's
   account name is never used as a credit.
3. In [VSeeFace](https://www.vseeface.icu/), add a local avatar and
   select the file. In [Warudo](https://docs.warudo.app/docs/tutorials/getting-started),
   copy it into the **Characters** folder in Warudo's data folder and
   choose it as the character source. Zoom to the head and shoulders.
4. Test each eye, look in both directions, talk, then try a smile while
   talking. Use the player's ordinary VRM face tracking. The five vowel
   shapes come from one open mouth drawing. The custom groups for brows
   and surprise depend on the host. No 52-shape ARKit set is supplied.
   Left and right in the file follow the character. In Sue, the layer
   names refer to the left and right sides of the drawing.

Hair, earrings and ribbons follow the head or chest in hosts with
spring physics. Set the pivot at the attachment point. Set a part's
strength to zero to keep it still or turn off **Hair and accessory
motion** in Export to use the skeleton alone.

The file carries the facial part of saved expressions under **Sue -**
names, with brow motion averaged across the two sides. An expression
that only turns the head has no facial controls to transfer. The host
animates the skeleton. To play Sue's own Motion take and precisely
reproduce the hand-edited head turns, choose Inochi Session or HTML.

One unlit, transparent sheet keeps the layer order stable. Very large
drawings are reduced to fit a 4096 by 4096 texture. The edit stays at
its original resolution. Use a separate project copy if you want to
simplify a dense drawing.

### Local source for VSeeFace, Warudo and OBS

Use this when your tracker sends [VMC](https://protocol.vmc.info/english.html)
or when a browser screen needs a URL. Run the sender and viewer on the
same computer as Sue. Your 2D character runs in the browser screen.
The other app supplies tracking. You can continue to use your existing
3D character in that app.

1. In the desktop avatar editor open **Export**. Choose **OBS and
   Streamlabs (.html)**. Scroll to **Local browser source**. Leave
   **Follow VMC motion** off for a plain player or turn it on for tracking.
2. For tracking, set the [VSeeFace](https://www.vseeface.icu/) VMC sender
   or the [Warudo VMC Sender](https://docs.warudo.app/docs/assets/vmc-sender)
   to `127.0.0.1` and the same UDP port as Sue. Start with `39539`.
   Choose a free port if another receiver is using it. Use one sender.
3. Press **Start local source**, then **Copy source address**. Paste it in
   the URL field of an [OBS Browser Source](https://obsproject.com/kb/browser-source)
   with Local file off or a [Warudo Browser screen](https://docs.warudo.app/docs/assets/screen).
   Match the width and height to your drawing. Add `#take=1` to the URL if
   you want a keyed performance to play as soon as the page opens.
4. Interact with the source and press **H**. In **Local VMC**, check for
   **Live**. Face forward with your eyes open and mouth closed. Press
   **Set neutral**. Check a wink and use **Mirror** if needed. A take or
   an active VTube Studio face overrides VMC. Stop the take or disconnect
   the other tracker to give VMC control again.
5. Keep the avatar editor open. The source shows the snapshot it started
   with. **Stop local source** or close the editor to end the link. Restart
   to include new edits. Paste the new address into your viewer each time.

For a longer stream, save the project and run the following command from
the folder containing Sue's executable. You can keep working in Sue.
Press Enter in the terminal to stop the source.

```powershell
.\sue-cli.exe avatar-live "C:\Art\Mira.sue" --vmc 39539
```

Omit `--vmc 39539` for a URL with no tracking input. Add `--picture UUID`
to choose a page in a project with several pictures. The terminal reader
accepts a project file up to 512 MiB. Use the editor for larger files.

The source listens on this computer only. Keep its address private.
A local program with the address can read the player, including the artwork
and optional live values. Another local program can send UDP values to an
enabled receiver. Use the exported HTML for offline playback after closing
Sue. Saving the HTML never starts a server.

Sue reads head and neck rotation, torso tilt, eye motion, blinks, brows,
smile and mouth opening. Results depend on the bones and expression names
the sender supplies. When the signal stops, Sue releases the affected
controls after about 0.6 seconds. Full-body motion, camera controls and
sender commands are ignored.

### Switch four drawings in VTube Studio

Export both the **OBS and Streamlabs (.html)** and **Four PNG states (.zip)** from Sue. The browser supplies the live mouth and blink signals. VTube Studio displays the four drawings as an [animated item](https://github.com/DenchiSoft/VTubeStudio/wiki/Item-System). Its native model loader still needs a Cubism runtime model.

1. Unzip the four PNGs together into an otherwise empty folder. Leave the numbered filenames in order. Drag the **folder** into desktop VTube Studio. Choose a recognizable name if you have several copies.
2. Open the exported HTML in a browser or interact with its OBS Browser Source. Press **H**. In **VTube Studio**, choose **Connect** and approve Sue Avatar. Connecting alone only reads tracking. A face tracker is optional for this workflow.
3. Open **Four-frame item** and choose **Scan scene**. Select your folder and check the order and instance ID. The [scene list](https://github.com/DenchiSoft/VTubeStudio#requesting-list-of-available-items-or-items-in-scene) reports loaded folders and their frame counts. It cannot confirm the drawings or their order, so check that the folder contains the four Sue states.
4. Choose **Link item**. The player [pauses that instance and switches frames](https://github.com/DenchiSoft/VTubeStudio#controling-items-and-item-animations) for idle, speech, blinking and speech during a blink. Test with **Space**, **B**, then both. The same switches follow the displayed pose during mic use, face tracking or performance playback. A one-eye wink leaves the eyes-open drawing visible.
5. **Stop link** keeps tracking connected. **T** disconnects both. Either leaves the item paused on its last frame. Hiding the source or losing the connection also stops control. Reconnecting never relinks an item. Scan again to choose a target. The player stores neither the selection nor access credentials.

For continuous playback of a rendered animation, use the separate **VTube Studio item (.item.zip)** export. Four-state switching expects the numbered drawings in **Four PNG states (.zip)**.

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
can take much more memory in the player. Automatic keeps the whole sequence within the file budget. Try a shorter loop for a larger picture.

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

### Move and speak in veadotube mini

Use **Animated Mini** for a `.motion.veado` file. Load it as a normal
Mini avatar. Turn the mic on in Mini. You should see the same head turn,
hair and accessory movement during a blink or when the mouth opens.
The [animated images](https://veado.tube/docs/usage/mini/#using-animated-images)
share the performance timing. A keyed wink remains part of the performance.
The mic chooses between open and closed mouth drawings. With no keys the
four drawings follow the idle instead.

This export makes one animated state. For quick changes among multiple
expressions, choose the ordinary `.veado` export. The size on the Export
tab accounts for the [four image tracks](https://veado.tube/docs/tech/file/miniavatar/).
At 512 px square, 60 frames need about 240 MiB once decoded. Automatic starts at 512 px and reduces the size to leave room for all
four tracks within the 96 MiB file limit, even with detailed art. Choose
an explicit size to try a larger portrait. Sue limits the four decoded
tracks to 256 MiB. Shorten the loop if you need more resolution.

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

### Play Sue motion on an existing Cubism model

Use the Cubism motion ZIP if you already have a runtime model rigged with
matching [standard parameters](https://docs.live2d.com/en/cubism-editor-manual/standard-parameter-list/).
The model supplies the artwork, meshes, deformations and physics. This export
does not generate a `.moc3` file.

1. Back up your model. Unzip the archive into an empty folder. Look in
   `sue/motions` for one [motion](https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/motion3.json.md)
   and in `sue/expressions` for one numbered
   [expression](https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/exp3.json.md)
   per saved pose. With no saved expressions you get the current pose.
   Match names to files in `file-references.json`.
2. In VTube Studio, put the `.motion3.json` and `.exp3.json` files in a
   new subfolder of the model folder. Use **Play Animation** to test a
   [one-shot](https://github.com/DenchiSoft/VTubeStudio/wiki/Animations)
   or select it as the idle animation to loop. Try a **Set/Unset Expression**
   [hotkey](https://github.com/DenchiSoft/VTubeStudio/wiki/Expressions-%28a.k.a.-Stickers-or-Emotes%29)
   separately. While active, a pose overrides all 16 exported controls,
   including mouth and eyes.
3. If your host uses [model file references](https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/model3.json.md),
   copy the whole `sue` folder next to your `.model3.json`. Merge just the
   new motion group and expression entries into its `FileReferences`.
   Keep existing entries. Resolve any name or folder conflicts first.

Test a wink and look up. Sue's canvas-left blink becomes the character's
right eye closing. Pitch and vertical gaze change sign. See `README.txt`
for all IDs and ranges. Smile uses the positive half of mouth form.
Lean drives body tilt. The three hair controls share one sway value.
Accessory motion stays in Sue. Tracking or physics can override curves.

The motion keeps authored holds, linear moves and smooth turns, including
the transition back to frame 1. With no keys it samples the idle once per
frame. Check your host's [loop playback settings](https://docs.live2d.com/en/cubism-sdk-manual/motion/)
if it plays only once or adds a beat at the end.
