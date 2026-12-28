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
| W6 | Build | Export layered PSD, PSB and CLIP from projects with World Space. Keep surrounding layers editable, identify the rendered camera result, report limitations and keep the source scene intact. |

## 4. Compositing and effects

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| C1 | Build | A visual node compositor with independent branches, editable connections, reusable effect groups and multiple outputs. Compare intermediate or final results, bypass a group, detect cycles and reopen without losing connections. |
| C2 | Build | Render separate color, ink, light, shadow, depth and object ID passes. Recompose the beauty image and isolate a single actor without repaints. |
| C3 | Build | Export Cryptomatte and motion vector passes for moving and held art, models, camera animation and occlusions. Check selections and motion direction in an independent compositor. |
| C4 | Extend | Use a neon street cut to control ink, skin, rim light, shadows, fog, reflections, glow, depth blur and grading independently. Reuse the setup on another shot while keeping the original editable. |

## 5. Color and high precision

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| P1 | Build | Paint, blend, filter, composite and save at 16 bits per channel and 32-bit float without silent 8-bit stages. Check gradients, repeated grades, negative and bright linear values, transparent edges and memory use. |
| P2 | Build | Integrate OpenColorIO configurations, scene-linear and ACES workflows, input, working, view and display transforms, and HDR mastering. Verify against reference transforms on supported displays and flag unavailable modes. |
| P3 | Build | Read and write production OpenEXR images and multilayer sequences including named channels, half and float depth, alpha and metadata. Validate round trips outside Sue. |
| P4 | Extend | Keep ICC proofing and CMYK PDF output. Add native CMYK editing, separation checks and profile-aware conversion and exchange. Compare print and soft-proof behavior on known profiles. |
| P5 | Extend | Round-trip layered RGB 16-bit and CMYK PSD and PSB without reducing precision. Preserve masks, blending, profiles and supported adjustment and editable layers. Warn before unsupported conversions. |

## 6. Episodes, storyboards, editing and sound

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| E1 | Build | Organize episodes, sequences, scenes, cuts, versions, retakes and production stages. Reorder cuts, switch takes, trace edits to the original scene and conform timing across a revision. |
| E2 | Extend | Export full-size animatics beyond the current 640 by 360 and 48 MiB preview path, with transitions, overlapping shots and independent picture and sound cuts. Keep quick review exports. |
| E3 | Extend | Select, move, split, trim, fade, overlap, scrub and sync individual audio clips on one track. Show correct waveforms and lip cues. Check a dialogue line starting before a cut and effects continuing after it. |
| E4 | Build | Add mixer routing, groups, stems, level and pan automation, metering and effects. Reopen and export separate dialogue, music and effects mixes with sample timing intact. |
| E5 | Build | Exchange editorial timelines through OpenTimelineIO, EDL and AAF. Test media relinking, timecode, handles, fractional rates, transitions and a revised cut. Report unsupported edits before conversion. |

## 7. Rendering, playback and delivery

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| R1 | Protect | Verify transparent PNG sequences, animated GIF, Motion JPEG AVI and available MP4 H.264 exports. Preserve source cadence, frame range, audio where supported and deterministic results after save. |
| R2 | Extend | Provide MP4 H.264 and audio on supported desktop, web and mobile platforms with clear capability detection. Add ProRes, DNxHR and production HDR outputs via supported encoders. Validate color tags, alpha where supported, rate and audio sync independently. |
| R3 | Build | Queue multiple cuts, outputs and passes with persistent jobs, dependency checks, bounded workers, progress, cancellation, retries, crash recovery and reliable resume. Do not overwrite changed destinations. |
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
| T1 | Build | Collaborate on shared projects, handle offline changes, check shots in and out, detect conflicts and recover revisions without silent overwrites. Test two accounts editing related cuts. |
| T2 | Build | Assign artists and responsibilities. Track status, deadlines, approvals, changes and retakes for scenes and shots on a production dashboard. |
| T3 | Build | Share frame-specific review notes, draw-overs and annotations with replies and resolution. Keep feedback tied to the reviewed version through retiming. |
| T4 | Build | Version reusable assets across episodes. Track dependencies, show affected shots, pin approved assets, preview changes and roll back a shared model, background or color script. |

## 10. Illustration, CSP exchange and publishing

| ID | Start | Outcome and acceptance check |
| --- | --- | --- |
| I1 | Extend | Preserve SVG fills, curves, editable text, gradients, patterns, transforms, masks and clipping. Compare rendered and editable imports against representative originals. |
| I2 | Extend | Improve CLIP editing and round trips. Preserve unfamiliar data as far as possible, including after editing known fields, and show an accurate loss report. Check multiple text boxes on a single layer. |
| I3 | Extend | Fit lettering to hand-drawn balloons, respect margins and flow, and keep text boxes individually editable through story revisions. |
| I4 | Extend | Export Paint books with searchable, selectable lettering and retained vector artwork in PDF. Keep ICC print options, check fonts, and improve fixed-layout EPUB where raster pages lose useful information. |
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
