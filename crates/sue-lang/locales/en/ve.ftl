## Sue VE (crates/sue-ve).

## edit.rs

edit-no-sequence = There is no sequence open
edit-no-clip = That clip is no longer there
edit-no-track = That track is no longer there
edit-locked = The track is locked
edit-no-handles = The media has no more frames past that edge
edit-too-short = A clip cannot be shorter than one frame
edit-not-adjacent = The two clips do not meet
edit-sync-conflict = { $track } is sync locked and has a clip in the way
edit-wrong-kind = A video clip goes on a video track and a sound clip on an audio track
edit-nothing = There is nothing to do there

## media

not-media = { $name } is not a movie, a sound or a picture Sue VE takes
not-a-numbered-run = { $name } is not part of a numbered run of pictures
cancelled = Cancelled

## export.rs

target-mp4 = MP4 movie (H.264 and AAC)
target-wav = WAV sound
target-png = PNG frame
target-jpeg = JPEG frame
target-png-sequence = PNG frames, numbered

## Stage 2: effects and compositing (fx/, compose.rs, ui/controls.rs, ui/browser.rs)

fx-category-blur = Blur and Sharpen
fx-category-color = Color Correction
fx-category-stylize = Stylize
fx-category-keying = Keying
fx-category-transform = Transform
fx-blur-gaussian = Gaussian Blur
fx-blur-directional = Directional Blur
fx-blur-sharpen = Sharpen
fx-color-brightness-contrast = Brightness and Contrast
fx-color-hue-saturation = Hue and Saturation
fx-color-levels = Levels
fx-color-curves = Curves
fx-color-balance = Color Balance
fx-stylize-glow = Glow
fx-stylize-drop-shadow = Drop Shadow
fx-stylize-stroke = Stroke
fx-stylize-vignette = Vignette
fx-stylize-grain = Film Grain
fx-stylize-mosaic = Mosaic
fx-key-chroma = Chroma Key
fx-key-luma = Luma Key
fx-key-track-matte = Track Matte Key
fx-transform-crop = Crop
fx-transform-mirror = Mirror
fx-param-radius = Radius
fx-param-angle = Angle
fx-param-length = Length
fx-param-amount = Amount
fx-param-brightness = Brightness
fx-param-contrast = Contrast
fx-param-hue = Hue
fx-param-saturation = Saturation
fx-param-lightness = Lightness
fx-param-in-black = Input Black
fx-param-in-white = Input White
fx-param-gamma = Gamma
fx-param-out-black = Output Black
fx-param-out-white = Output White
fx-param-rgb = Master
fx-param-red = Red
fx-param-green = Green
fx-param-blue = Blue
fx-param-shadow-red = Shadows Red
fx-param-shadow-green = Shadows Green
fx-param-shadow-blue = Shadows Blue
fx-param-mid-red = Midtones Red
fx-param-mid-green = Midtones Green
fx-param-mid-blue = Midtones Blue
fx-param-high-red = Highlights Red
fx-param-high-green = Highlights Green
fx-param-high-blue = Highlights Blue
fx-param-threshold = Threshold
fx-param-strength = Strength
fx-param-color = Color
fx-param-distance = Distance
fx-param-softness = Softness
fx-param-opacity = Opacity
fx-param-width = Width
fx-param-size = Size
fx-param-roundness = Roundness
fx-param-feather = Feather
fx-param-animated = Moves Each Frame
fx-param-key-color = Key Color
fx-param-spill = Spill Suppression
fx-param-tolerance = Tolerance
fx-param-side = Key Out
fx-param-track = Matte Track
fx-param-mode = Mode
fx-param-invert = Invert
fx-param-left = Left
fx-param-top = Top
fx-param-right = Right
fx-param-bottom = Bottom
fx-choice-left = Left onto Right
fx-choice-right = Right onto Left
fx-choice-top = Top onto Bottom
fx-choice-bottom = Bottom onto Top
fx-choice-flip-x = Flip Across
fx-choice-flip-y = Flip Down
fx-choice-alpha = Alpha
fx-choice-luma = Luma
fx-choice-dark = The Dark Parts
fx-choice-bright = The Bright Parts
preset-not-a-preset = This file is not a Sue VE effect preset
lut-bad-line = A line of the LUT is not three numbers: { $line }
lut-wrong-count = The LUT should hold { $want } colors but holds { $got }
lut-too-large = The LUT is larger than 129 points a side
lut-no-size = The file does not say how large its LUT is
## Stage 2: the Color page (grade.rs, scopes.rs, ui/color_page.rs)

scope-waveform = Waveform
scope-parade = Parade
scope-vectorscope = Vectorscope
scope-histogram = Histogram
