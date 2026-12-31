# Professional production plan for Sue

The working target is an anime cut with characters switching between 12 and
60 drawings per second, continuous backgrounds, effects, lighting and sound
at 60 fps, and multiple views of the same set. A single illustrator should
be able to finish a shot. A team should be able to revise a whole episode.

This plan starts at local checkpoint `23c86da3` (milestone 70). It is an
ordered backlog, not a release promise. Each row names an artist task and
the evidence needed to close it. **Extend** means part of the workflow
already works. **Build** means the integrated workflow is missing.
**Protect** means keep the existing capability working as other tools change.
**Check** means gather evidence before changing behavior. A subtask landing
does not close a whole row. Record delivered parts and open gaps in the
milestone history.

## 1. Drawing and brush response

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| D1 | Extend | Give clean pens, pencils, chalk and natural media distinct contact shapes at small and large sizes. Compare eyes, tapered hair, quick flicks, slow curves and crossed hatching against the previous build and reference strokes. Inspect narrow ends at actual size. |
| D2 | Extend | Keep separate bristle tracks and believable load, spread, tilt, pressure, rotation, lift and dry gaps along a stroke. Vary fresh strokes, reproduce the same seed, avoid repeated circular texture stamps and keep clean inking precise. |
| D3 | Check | Compare graphite tooth and watercolor pickup, flow, pigment, wet edges and mixing with real marks. Test with paper disabled and at different zooms, drawing speeds and tablet sample rates. Check vector replay, preview and export against the painted result. |
| D4 | Extend | Import CSP brush material layers, referenced tips, texture and dual brush settings faithfully. Verify primary and secondary composites against known fixtures. Warn about fallback behavior and preserve unrecognized data on exchange. |

## 2. Animation drawings, color and timing

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| A1 | Extend | Pair unequal vector drawings, handle appearing, disappearing and split lines, keep hidden sections during overlaps and allow manual repairs. Test a blinking eye and a turning head with moving bangs. Preserve keys, line weight, stroke order and editable results. |
| A2 | Build | Generate raster inbetweens and handle perspective changes with motion guides, occlusion and per-region corrections. Check a foreshortened hand against hand-drawn breakdowns. Make masked and layered artwork safe to work with. |
| A3 | Extend | Auto Paint Frames should follow colors through rotations, perspective changes, merged and split regions, occlusion, reappearance and fast motion. Keep highlights clear and linked colors editable. Flag uncertainty before painting. Check holds, reused cels, overlapping hair and neck, blank frames and targeted retries. |
| A4 | Extend | Give the exposure sheet dialogue, camera and drawing columns. Exchange complete supported XDTS content and preserve unsupported data or report it before a lossy edit. Test a production sheet through import, edits, save and export. |
| A5 | Extend | Keep 24000/1001, 30000/1001 and 60000/1001 exact when creating, changing or renaming a timeline, importing, playing, syncing sound and exporting. Keep custom rational rates. Verify long cuts for drift and undo. |
| A6 | Extend | Edit curves for transforms, camera, effects, light, deformation, audio and other animated properties in a consistent view. Test multi-key edits, interpolation, limits, easing, reusable keys and undo. |

## 3. World Space and 3D

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| W1 | Protect | Keep drawing directly on spatial planes, face camera, restore original orientation, align and frame a whole plane, key poses and camera moves. Reopen and scrub a multiview set with independent character timing and animated model light. |
| W2 | Extend | Keep full model detail in final renders with bounded memory. Compare one model at 3840 by 2160 and six at 1920 by 1080 against full resolution, checking silhouettes, seams, depth and outlines. Allow lower sampling during interactive previews. |
| W3 | Extend | Share lights and cast shadows between models and onto painted planes. Animate lights, shadow properties and camera following. Test light moving across an actor, a wall and a ground plane, with optional stylized shadow control. |
| W4 | Build | Place live vector layers, editable text and layered folders as planes. Preserve editable children, masks and effects. Test the same scene viewed from the front, side and moving camera. |
| W5 | Extend | Preserve normal layer blend modes and opacity inside World Space. Verify Multiply, Screen and additive passes in depth order against a flat reference, including crossing transparent planes and masks. |
| W6 | Extend | PSD, PSB and CLIP hold what the camera sees as a layer of its own, its drawings hidden beside it and all other layers as they are. The scene stays intact. Open: each drawing on a layer of its own as the camera sees it. |

## 4. Compositing and effects

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| C1 | Extend | Node Compositor for cuts and pictures, shown in every export. A graph can be copied to another cut, which finds its layers by name. Named groups hold nodes together, and a node or a group can be skipped. Open: several outputs. Compare intermediate results, bypass a group, detect cycles and reopen without losing connections. |
| C2 | Extend | OpenEXR has color, ink, light, shadow, depth and object ID passes of a World Space, and they add up to the picture. Open: the same passes for flat layers and for the Node Compositor. Isolate a single actor without repaints. |
| C3 | Extend | Cryptomatte and motion passes come with the OpenEXR export. Open: check selections and motion direction in Nuke, After Effects or Blender, with held art, camera moves and occlusions. |
| C4 | Extend | Use a neon street cut to control ink, skin, rim light, shadows, fog, reflections, glow, depth blur and grading independently. Reuse the setup on another shot while keeping the original editable. |

## 5. Color and high precision

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| P1 | Extend | A picture can have 16 bits a channel for painting, blending, filters, saving and export. Open: 32-bit float, light above white on the canvas, and the parts that still work in 8 bits (text, 3D layers, dust removal, color match, Eyedropper). Check gradients, repeated grades, transparent edges and memory use. |
| P2 | Build | Integrate OpenColorIO configurations, scene-linear and ACES workflows, input, working, view and display transforms, and HDR mastering. Verify against reference transforms on supported displays and flag unavailable modes. |
| P3 | Extend | Opens and writes OpenEXR pictures and numbered sequences with named channels, half and float depth. Checked with the official library. Open: metadata of other programs and a check in the programs themselves. |
| P4 | Extend | Keep ICC proofing and CMYK PDF output. Pure black prints with black ink alone, plates can be viewed one by one, colors picked by their inks keep them, and TIFF, PSD and PSB are read and written in CMYK. Open: a canvas that is CMYK itself, spot colors, and a print shop's own check. |
| P5 | Extend | RGB files keep 16 bits and CMYK files are read and written. Preserve masks, blending, profiles and supported adjustment and editable layers. Open: more kinds of editable layers. Warn before unsupported conversions. |

## 6. Episodes, storyboards, editing and sound

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| E1 | Extend | The Cut List shows the cuts of an episode with their length, stage and retake, and reorders, renames, adds and exports them. Open: scenes and sequences above the cuts, takes and versions of a cut side by side, tracing an edit back to the original scene, and conforming timing across a revision. |
| E2 | Protect | Animatics go out as MP4 or AVI, full size or small for review, with transitions, overlapping shots and independent picture and sound cuts. Open: one animatic over the storyboards of several cuts. |
| E3 | Extend | Select, move, split, trim, fade, overlap, scrub and sync individual audio clips on one track. Show correct waveforms and lip cues. Check a dialogue line starting before a cut and effects continuing after it. |
| E4 | Extend | Audio Mixer with Dialogue, Music, Effects and Master, level and pan keys, meters, a limiter, and stems. Low Cut, Equalizer, Compressor and Reverb on every strip. Open: plug-ins and keys on effects. |
| E5 | Extend | Edit lists go out and come back as OpenTimelineIO and EDL, with the changes shown first. Open: AAF, and a check in Resolve, Premiere and Avid. Test media relinking, handles, fractional rates, transitions and a revised cut. |

## 7. Rendering, playback and delivery

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| R1 | Protect | Verify transparent PNG sequences, animated GIF, Motion JPEG AVI and available MP4 H.264 exports. Preserve source cadence, frame range, audio where supported and deterministic results after save. |
| R2 | Extend | MP4 with sound through Windows, an installed ffmpeg or the browser, and ProRes 422 HQ and 4444 everywhere. Open: DNxHR, HDR, and runs on real Linux and macOS computers. Validate color tags, alpha, rate and audio sync independently. |
| R3 | Extend | The Render Queue makes exports one after another, goes on after a restart and leaves changed files alone. The Cut List sends a whole episode to it, a file for each cut or one movie of all. Open: jobs that wait for each other, and several at once. |
| R4 | Build | Distribute rendering across authorized machines. Verify assets, fonts, configuration and versions, recover failed work, assemble ordered frames and compare results against a local render. |
| R5 | Check | Benchmark preparation time, cache size, GPU upload, presentation, sound latency, dropped frames, responsiveness and RAM. Cover 4K, hundreds of layers, long cuts, many characters, moving backgrounds, complex lighting and sustained 60 fps. Separate unloaded and stressed runs, real time and every-frame review, proxies and full export. |
| R6 | Check | Repeat on physical tablets and phones as well as Windows, web, Linux and macOS where available. Measure touch response, thermal slowdown, persistence and memory pressure. Label simulations and compile checks separately. |

## 8. Animation rigs and live avatars

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| V1 | Extend | Solve multi-bone chains, constraints and reusable deformer networks. Test limbs, flexible spines and tails under control points, limits, parent transforms and undo. |
| V2 | Extend | Build editable deformation, mesh weight, expression, tracking and secondary physics authoring for hair, cloth and accessories. Check extreme angles and correct back hair, neck and face order. |
| V3 | Extend | Preserve Inochi outputs and player interoperability. Support a native Cubism runtime model workflow for VTube Studio through permitted tooling. Verify actual model loading separately from motion files and item export. Record dependencies and licensing limits. |
| V4 | Build | Generate a full-body 3D VRM character from layered artwork with editable geometry, proportions, skeleton, expressions and physics. Test in target players. Preserve the existing illustrated portrait option. |

## 9. Teams and production management

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| T1 | Extend | A comic or film can live in a shared folder: a file for each page, who has it open, both kept when two people save, and earlier versions. Open: a check with two real computers and with cloud folders, and the same on tablets, phones and the web. Test two accounts editing related cuts. |
| T2 | Extend | The Cut List gives each cut an artist, a stage, a retake and its open notes, filters by them, and shows all cuts of a shared folder in one list, with who has one open. Open: changing a cut that is not open, deadlines, approvals, and a history of who changed what. |
| T3 | Extend | Review notes with drawings, answers and a done mark sit on their page or frame, stay with their drawing when frames are retimed, and go to others as one small file. Open: a way for people without Sue to answer. |
| T4 | Build | Version reusable assets across episodes. Track dependencies, show affected shots, pin approved assets, preview changes and roll back a shared model, background or color script. |

## 10. Illustration, CSP exchange and publishing

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| I1 | Extend | Preserve SVG fills, curves, editable text, gradients, patterns, transforms, masks and clipping. Compare rendered and editable imports against representative originals. |
| I2 | Extend | Improve CLIP editing and round trips. Preserve unfamiliar data as far as possible, including after editing known fields, and show an accurate loss report. Check multiple text boxes on a single layer. |
| I3 | Extend | Fit lettering to hand-drawn balloons, respect margins and flow, and keep text boxes individually editable through story revisions. |
| I4 | Extend | The lettering of a book can be searched and copied in its PDF, and an EPUB reads it aloud. Open: vector artwork kept as such in PDF. Keep ICC print options, check fonts, and improve fixed-layout EPUB where raster pages lose useful information. |
| I5 | Protect | Keep Classic layout usable alongside CSP EX v5 tutorials. Verify menu paths, shortcuts, discoverability and imported presets across desktop and touch Studio. Preserve saved layouts, Simple mode and quiet defaults. |

## How to verify each delivery

- Use the real editor, saved files and exports. Compare a fixed input against
  the prior checkpoint and a known reference. Use blinded review for visual
  choices and retain evidence of failed comparisons. State what remains.
- Check keyboard, stylus and touch where applicable. Preserve shared editor
  behavior, undo, save and reopen. Expose relevant changes through the local
  MCP for both text-only and vision agents, with equivalent edit guards.
- Run focused regression tests and the repository checks. Keep headless
  runs and builds within available memory. Label partial test runs honestly.
- Commit each milestone locally and provide a separate test folder. Update
  the progress log and handoff with its commit, checks, limits and next task.
  Publishing and version 0.0.9 require the artist's confirmation.
