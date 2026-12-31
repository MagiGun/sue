# Sue Paint Auto Action files

Sue Paint keeps its Auto Actions in `auto_actions.txt` in its data
folder, and Export Set (the Auto Action palette's menu) writes one set to
a `.sueactions` file that anyone can import again with Import Set. Both
are the same plain text format, written in English whatever language Sue
shows, so a set can be made, read and shared without Sue.

## The format

```text
sue-auto-actions 1
set Inking
in-use
[Clean Up the Sketch]
id clean-up-the-sketch
step layer.duplicate
step off filter.grayscale
step filter.gaussian
dialog
settings filter:gaussian=12.5
step layer.move_by.-1
step auto.stroke.subtool.pen.G-pen 120.0,300.5,0.40 160.0,302.0,0.75 200.5,305.0,0.60
step layer.toggle.draft
[Flat Copy]
id flat-copy
off
step layer.merge_visible
```

- The first line is `sue-auto-actions 1`: the format and its version.
- `set <name>` starts a set. A file may hold several sets; an exported
  file holds one. `in-use` right after a `set` line marks the set Sue
  Paint shows (only in `auto_actions.txt`, only when there are several).
- `[<name>]` starts an action of the set above it. A name is one line
  without square brackets.
- `id <id>` is what the action's key is kept under: the key setting
  names the command `auto.run.<id>`. It is made of the name once (lower
  case letters, digits and dashes) and stays when the action is renamed,
  so a renamed action keeps its key. When two actions have the same id,
  Sue Paint adds `-2`, `-3` to the later ones as it reads the file.
- `off` turns the action off: it shows with its box unchecked and cannot
  be played until it is turned on again.
- `step <command>` is one step: the name of a Sue Paint command, the same
  names Shortcut Settings and the command bar use (`layer.new`,
  `filter.grayscale`, `view.fit`). `step off <command>` is a step turned
  off: it stays in the action but is skipped when the action plays.
- `dialog` on the line after a step has that step's dialog show while
  the action plays: the action waits until the dialog is closed with OK,
  and Cancel stops the rest of the action. A step without it takes its
  dialog's settings as they are, as OK would. A Sue Paint that does not
  know the line reads the file and leaves it out.
- `settings <text>` on a line after a step keeps the settings its dialog
  had when the step was recorded (the dialog was closed with OK).
  Played, the dialog takes them: without its `dialog` line the step goes
  on with them at once, with it the dialog opens at them. The text is
  `filter:<filter>` for a filter (a tonal correction as a correction
  layer keeps it, as `hue:20,-10,5`; any other as its name, `=` and its
  values, as `gaussian=12.5`), `select:<kind>,<pixels>` for Expand,
  Shrink, Blur the Border of and Outline Selected Area, and
  `gamut:<tolerance>,<1 for every layer>` for Select Color Gamut.
  Settings Sue Paint cannot read, or that are of another dialog, are
  left out and the dialog's own settings are used.
- Lines Sue Paint does not know are left out when it reads the file.

## Older files

A file without the first line is not read; Sue Paint starts with its
own actions instead.

## What is recorded

While Record is on, every command flagged as recordable that runs is
kept as a step, wherever it was run from: a menu, a key, the command bar,
Quick Access or a palette's button. Commands that only change how Sue
Paint looks (Window, palettes) are not recorded.

Two things done by hand are recorded too, as steps of their own:

- A layer dragged to another place in the Layer palette is
  `layer.move_by.<places>`: played, the current layer moves up (more than
  0) or down by as many places in the stack.
- A stroke drawn on the canvas is `auto.stroke.<sub tool> <points>`: the
  sub tool command it was drawn with (as Shortcut Settings names it),
  then each point as `x,y,pressure`, the place in picture pixels and the
  pen's pressure from 0 to 1, at most a few hundred points. Played, the
  stroke is drawn again with that sub tool on the current layer, as one
  undo step, and the sub tool picked before stays picked.

## Shading Assist

An `edit.shading` step can retain a `shade:v1` setting. Its
comma-separated values follow the version tag in the order angle,
elevation, reach, strength, red, green, blue, detail, bands and regions.
Use degrees clockwise from right, elevation in degrees from the horizon,
reach in pixels, strength and detail in 0 to 1, RGB bytes, 0 for smooth
or 1 through 8 bands, and true or false for color boundaries. When every
flat color gets its own shadow, a last value holds the ramp as
`light/turn/depth`: the light from -1 (cool) to 1 (warm), the most the
shadow's hue turns in degrees (0 to 90) and the depth from 0 to 1, such
as `0.4/30/0.4`. The step uses the layer and selection at playback. It
never stores source pixels.
