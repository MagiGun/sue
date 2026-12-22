# Write a Sue Paint Auto Action set

Use `tools/paint_actions.py` to make a set in a text editor. The compiler
runs offline with Python 3.8 or newer and its standard library. Sue imports
the resulting [Auto Action file](paint-auto-action-files.md). The source
script stays outside Sue. It can only describe the steps listed below.

## Make three studies from one painting

Save this as `paper-studies.txt` in UTF-8. Each action starts by copying
the active layer so you can compare the study with your original.

```text
set Paper Studies

# Reduce a composition to four values.
action Four Value Study
  duplicate
  grayscale
  gaussian radius=1.5
  posterize levels=4

# Separate dark strokes from a light page.
action Ink on Paper
  duplicate
  grayscale
  brightness amount=0.04 contrast=0.20
  binarize threshold=0.55

# Soften distracting detail behind a subject.
action Distant Background
  duplicate
  gaussian radius=5
  hue degrees=0 saturation=-0.30 luminosity=0.08
```

From the repository root, run

```sh
python tools/paint_actions.py paper-studies.txt paper-studies.sueactions
```

In Sue Paint, choose **Import Set** from the Auto Action palette menu and
open `paper-studies.sueactions`. Select one visible raster layer, leave
mask editing and select **Four Value Study**. Use **Preview and Edit Action**
to inspect the sample. Adjust the levels and choose **Apply Once** to make
the copy, or **Save a Copy** to keep the adjusted action. Select the original
layer again before trying another study. Clear any selection first if you
want the filters to affect the whole layer.

The compiler checks the entire script before creating a file. On a script
error, fix the reported line and try again. If the output already exists,
choose a fresh `.sueactions` name.

## Script reference

Start with `set` and a name. Each `action` line starts a new named action.
Names use the rest of the line without quotes. Indentation is optional.
Blank lines and lines beginning with `#` after indentation are ignored.
Write one step per line in lowercase. Supply each listed parameter exactly
once as `name=value`, in any order. Separate parameters with spaces.

| Example step | Accepted values, inclusive |
| --- | --- |
| `duplicate` | Optional, only as the first step of an action |
| `brightness amount=0.1 contrast=-0.2` | Both from -1 to 1 |
| `hue degrees=15 saturation=0.2 luminosity=0` | Degrees from -180 to 180, both other values from -1 to 1 |
| `gaussian radius=2.5` | 0.5 to 100 pixels |
| `posterize levels=6` | Whole numbers from 2 to 32 |
| `binarize threshold=0.5` | 0 to 1 |
| `mosaic size=12` | Whole numbers from 2 to 200 pixels |

`invert`, `grayscale`, `sharpen`, `sharpen_strong`, `blur` and `blur_strong`
take no parameters. Without `duplicate`, filters change the active layer.
For example, this second script makes one action for a disposable test layer.

```text
set Color Checks
action Check Large Color Shapes
  mosaic size=24
  blur
```

Use ordinary decimal notation with digits before the decimal point and at
most 24 characters per number. Use digits alone for whole numbers. The
compiler rejects expressions, file commands, unknown steps and raw Sue
settings. It accepts one set of up to 64 uniquely named actions, each with
1 to 128 steps. Names can contain up to 96 printable characters without
square brackets or tabs. The script may be up to 65,536 bytes with LF or
CRLF line endings. Sue assigns shortcuts by action ID. The compiler derives
these IDs from the names and adds a numeric suffix on collisions.

Run the compiler tests with `python -B tools/test_paint_actions.py`.
