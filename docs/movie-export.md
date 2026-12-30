# Movie export

How Sue writes movies, for people who build on it and for anyone who
makes presets that name a movie format or quality. Sue Paint's export
dialog (package P4-7 of the v0.0.8 plan) stands on what is described
here.

## The formats

| Stable id | Shown as | Where | Sound | Size |
| --- | --- | --- | --- | --- |
| `mp4-h264` | MP4 (H.264) | Windows, where Windows has an H.264 encoder; Linux, macOS and FreeBSD with an installed ffmpeg; a browser with H.264 in WebCodecs | AAC-LC, 192 kbit/s, 44100 or 48000 Hz, mono or stereo; no sound track when the movie has none | even sides of 34 to 4096 pixels, at most 36864 blocks of 16 by 16 (4096 by 2304, 3840 by 2160 or any picture of that area); an odd side gains one pixel |
| `avi-mjpeg` | AVI (Motion JPEG) | everywhere | 16-bit PCM | 1 to 32767 pixels a side |
| `mov-prores-422-hq` | MOV for editing (422 HQ) | everywhere | 24-bit PCM | 1 to 8192 pixels a side |
| `mov-prores-4444` | MOV for editing, transparent (4444) | everywhere | 24-bit PCM | 1 to 8192 pixels a side |

The ids are saved in presets and in the render queue. A dialog offers
the formats in the order `sue_platform::movie::formats()` gives: MP4
first where the system can write it, then what Sue writes itself, which
is always there.

### MP4 (H.264)

- Sue ships no H.264 and no AAC code. On Windows the encoders are
  Windows' own, reached through Media Foundation's Sink Writer in the
  audited crate `crates/sue-platform/windows` (module `media`), so the
  codec licence sits with the maker of the operating system.
- Video: H.264 High profile, 4:2:0, 8 bit, BT.709 colours in limited
  range with the matching colour tags, a constant frame rate (any
  rational rate, such as 24/1 or 30000/1001), a key frame every two
  seconds, quality based rate control, the software encoder.
- No B frames. With them Windows' encoder shows the first picture one
  frame after it is decoded, and Windows' own player ignores the edit
  list that corrects that, so the pictures ran one frame behind the
  sound (tried on Windows 11 build 26300). Every picture is now shown
  at the time it was pushed, in every player. Should a file still carry
  such an offset, `sue_io::mp4_index_first` adds the edit list
  (`edts`), which ffmpeg and browsers follow.
- The index (`moov`) comes before the picture data, so the file starts
  playing while it loads and upload sites take it as it is. Media
  Foundation's own setting for that (`MF_MPEG4SINK_MOOV_BEFORE_MDAT`)
  wrote files whose chunk offsets pointed into zeros on Windows 11 build
  26300, so Sue moves the index itself, in safe Rust
  (`sue_io::mp4_index_first`).
- Size limits were found by trying the encoder on Windows 11 build 26300:
  a side of 32 is refused and 34 is taken; past 36864 blocks (H.264
  level 5.2) it refuses unless a higher level is named, and at level 6
  it writes 7680 by 4320, but Windows' own decoder then refuses the
  file, so the Windows player could not play it. Sue stops at what
  Windows plays.
- Where Windows has no H.264 encoder (Windows N editions without
  Microsoft's free Media Feature Pack) MP4 is not offered and opening it
  reports "this system has no MP4 (H.264) encoder"; the AVI still is.
- Android and iOS have no MP4 route yet.

#### Linux, macOS and FreeBSD: an installed ffmpeg

`crates/sue-platform/src/movie/ffmpeg.rs` looks for the `ffmpeg` program
on PATH and in the usual folders, asks it once which H.264 encoders it
has (libx264, then OpenH264, then macOS' own) and whether it has AAC,
and offers MP4 when there is one. Sue ships nothing of it and links to
nothing.

- Raw NV12 frames go to its standard input, already in BT.709. A pipe
  carries one stream, so the sound waits in a file and a second, short
  run joins it to the finished pictures.
- Both work in a temporary folder that goes with the movie. The picked
  name is written only when the program ended well. A cancel, a crash of
  the program or a full disk leaves nothing behind.
- `movie/ffmpeg/tests.rs` runs all of it on any system with an ffmpeg on
  PATH, Windows too.

#### A browser: WebCodecs

`crates/sue-platform/src/web/movie.js` holds the encoders and
`web/movie.rs` calls it. A real picture and a real sound are encoded once
after the page has loaded; MP4 is offered only when that worked.

- The encoders answer between frames of the page, so an export is a
  future on the page's event loop (`movie::run`) and the page goes on
  drawing. `movie::Mp4` is the same on a desktop, where it never waits.
- Sue puts the packets into the MP4 itself (`sue_io::Mp4Packets`), the
  index first.
- An AAC encoder puts some silence before the first sample and does not
  say how much. Two short noises are encoded and decoded once to measure
  it, and the edit list leaves it out, so sound and picture begin
  together.
- The timelapse stays AVI or GIF in a browser.

### AVI (Motion JPEG)

Sue's own writer (`sue_io::MjpegAvi`): each frame is a whole JPEG, every
frame a key frame, an `idx1` index at the end, sound as 16-bit PCM.

### MOV for editing

Sue's own encoder (`sue_io::ProRes`), written from the public document
SMPTE RDD 36, in a QuickTime file by `sue_io::ProResMov`.

- 422 HQ: 10 bit, opaque, transparent pixels over white. 4444: 12 bit,
  with 8 or 16 bit straight alpha and no Paper, for a compositor.
- BT.709 matrix, primaries and curve, in the frames and in the `colr`
  box. The exact rational rate, 24000/1001 too. Sound as 24-bit PCM.
- Every frame stands on its own. One quantizer scale for a frame is
  searched so the frame fits the data rate Apple publishes for the
  profile; flat drawings stay far below it. The slices of a frame are
  made in parallel.
- 8-bit, 16-bit and float rows (`FramePixels`), so deeper pictures keep
  their depth.
- The file is written as it grows; only the index waits for the end. A
  movie past 4 GB gets 64-bit places.
- Editing programs open these files as Apple ProRes. ProRes is a
  trademark of Apple Inc., which keeps a list of licensed products. Sue is
  not on it, and Apple has not tested or approved Sue's encoder. So Sue
  calls the formats MOV for editing, names itself `sue0` in the frames and
  says "Sue 422 HQ" or "Sue 4444" where a file names its encoder.

| 1920 by 1080, 16 threads | flat | gradient | line art | grain | noise |
| --- | --- | --- | --- | --- | --- |
| 422 HQ, ms a frame | 3.1 | 3.0 | 16.4 | 23.2 | 32.4 |
| 4444, ms a frame | 4.0 | 3.4 | 17.7 | 24.1 | 35.2 |

PSNR after ffmpeg's decoder, against the source in the format's own
colours: flat 67 dB or more, gradient 76 dB, line art 65 to 75 dB, grain
52 to 66 dB, noise 29 dB. Alpha comes back exact.

## Qualities

| Stable id | Shown as | H.264 quality (1 to 100) | JPEG quality |
| --- | --- | --- | --- |
| `small` | Small file | 60 | 75 |
| `normal` | Normal | 75 | 90 |
| `high` | High quality | 90 | 97 |

Measured on Windows 11 build 26300 (the ignored test
`measure_movie_qualities` in `crates/sue-platform/src/movie.rs` prints
the table): two seconds of 1280 by 720 at 24 frames a second with a
stereo tone. "flat" is flat colour shapes and black lines moving over
paper, as cel animation is; "painted" is soft gradients with a fine
grain that changes every frame, about the hardest a painting gets.

| Clip | Quality | KiB | Mean luma PSNR (dB) | Worst frame (dB) |
| --- | --- | --- | --- | --- |
| flat | small | 117 | 51.1 | 45.9 |
| flat | normal | 157 | 53.2 | 37.4 |
| flat | high | 166 | 54.5 | 37.2 |
| painted | small | 698 | 34.1 | 33.9 |
| painted | normal | 4965 | 37.2 | 37.1 |
| painted | high | 9296 | 41.2 | 41.0 |

On flat colour every frame but one stays within a few dB of the mean;
the worst is the second frame, the first one predicted from the key
frame (37 dB at "normal" and "high", still clean to the eye). Looked at
two times enlarged, faint streaks trail the moving lines over flat
colour at "small" and "normal" and are hardly there at "high"; at
normal size they do not show. On grain that changes every frame the
encoder spends what it takes, so files grow fast with the quality.

## The render queue

`crates/sue-paint/src/studio/queue.rs`. Add to Queue in the export dialogs
puts an export in line. It has a folder of its own in Sue's work folder:

| File | What it is |
| --- | --- |
| `picture.sue` | the document as it was when the job was added |
| `job.txt` | what to make, and how the picked file looked then; written last, so a job with this file is whole |
| `frames-<version>` | finished frames with their checksums, for the formats whose frames stand alone (AVI, ProRes, pictures) |
| `failed` | why it could not be made |
| `tries` | one sign for each time it was begun; after two that never ended the job waits for Retry |
| `lock` | held by the Sue that works on it |

- One job renders at a time on a worker. Drawing goes on.
- After a stop or a crash the frames that are whole are kept and the rest
  is made. MP4, GIF, APNG and WebP begin again.
- The file is put in place in one step, and only over the one that was
  there when the job was added. A newer one is left alone and the job
  says so.
- Desktops only. A browser and a phone hand Sue one file at a time.

## For code: the sink

`sue_io::MovieSink` is the trait every writer implements: begin (each
sink's constructor, from `MovieSettings`), `push_frame` (straight 8-bit
RGBA of the movie's size, transparent pixels over white), `push_sound`
(interleaved float samples; before, between or after the frames, the
sink keeps them in time order, and sound past the last frame is cut),
`finish` (the file's bytes, written by the caller with
`sue_platform::write_atomic`). `sue_platform::movie::open(format,
settings)` opens one; a sink stays on the thread that opened it.

`sue_io::rgba_to_nv12` is the picture conversion every system encoder
takes (BT.709, limited range, the chroma of each 2 by 2 block from its
average colour, odd sides padded by repeating the edge).
