## The shell (crates/sue-wm): the top bar, the Sue menu, Sue START, the
## notices, the command palette and the shared widgets.

## The Sue menu

hub = Sue START
studios = Studios
tools = Tools
new = New
new-file-kind = New { $category }: { $label }
menu-file = File
menu-project = Project
menu-send-to = Send To
open-file = Open File
open-file-ellipsis = Open File...
open-project = Open Project
open-project-ellipsis = Open Project...
save-project = Save Project
save-project-as = Save Project As
save-project-as-ellipsis = Save Project As...
recovery-points = Recovery Points
recovery-unavailable = Sue needs a work folder to keep recovery points.
recovery-list-failed = Sue could not list recovery points. { $error }
recovery-name = Name a point for the whole project
recovery-example = Before changing the lighting
recovery-name-length = Use a single line of up to 100 characters.
recovery-create = Create Recovery Point
recovery-retention = Sue keeps the newest { $count } points per project. Creating a point leaves your last save unchanged.
recovery-saved = Recovery points on this device
recovery-unreadable = Sue skipped { $count } incomplete or unreadable entries.
recovery-empty = No recovery points yet
recovery-hint = Select a point to save a separate .sue file. Your open work stays in place.
recovery-copy = Save a Copy...
check-for-updates = Check for Updates
settings = Settings
quit-sue = Quit Sue
command-palette-item = Command Palette
# Sue's language, chosen in Settings.
language-system = System ({ $language })
language-follow-sue = Follow Sue ({ $language })
could-not-change-language = Could not change the language: { $error }
# The Sue menu's Interface submenu: which layout the whole app uses.
could-not-change-interface = Could not change the interface: { $error }

## The Sue button

sue-hub-every-studio-tool-files = The Sue menu: the command palette, updates and Settings

## The command palette

type-command-mode-entity-action = Type a command, mode or entity action
nothing-matches = Nothing matches
go-to-the-hub = Sue START
open-settings = Open Settings
undo = Undo
redo = Redo

## Messages

there-no-studio-tool-called = There is no studio or tool called { $id }
that-is-gone = That is gone
is-not-available = { $command } is not available
nothing-to-redo = Nothing to redo
nothing-to-undo = Nothing to undo
undo-failed = Undo failed: { $error }

## Windows, dialogs and widgets

close-esc = Close (Esc)
files = Files
pick-a-color = Pick a color
none = None
curve-pen-pressure = Pen pressure
curve-output = Output
color-wheel-show-triangle = Show the HLS triangle
color-wheel-show-square = Show the HSV square
color-wheel-picker = Color wheel picker
color-code = Color code
color-code-help = Enter #abc, #aabbcc or rgb(170, 187, 204). Press Enter to apply or Escape to cancel.
color-code-opacity-help = Enter an RGB color or include opacity as #rgba or #rrggbbaa. RGB keeps the current opacity.
window-minimize = Minimize
window-maximize = Maximize
window-restore = Restore Down
window-close = Close

## shell.rs

in-folder = { $lead } in { $folder }
saved-in-folder = {" "}in { $folder }
saved-file = Saved { $name }{ $note }{ $folder }
show-in-folder = Show in Folder
open-recent = Open Recent
recent = Recent
files-projects-you-open-save-show = Files and projects you open or save show up here.
saved-projects = Saved Projects
projects-you-save-sue-menu-project = Projects you save (Sue menu, Project, Save Project) show up here.
unsaved-work = Unsaved Work
work-sue-keeps-you-before-saved = Work Sue keeps for you before it is saved shows up here, to recover or discard.
saved-2 = Saved
opened = Opened
kept-newer-than = Kept { $value }, newer than { $value2 }
kept-never-saved = Kept { $value }, never saved
really-discard = Really Discard
discard = Discard
recover = Recover

## How long ago (Sue START's list)

ago-just-now = just now
person-unnamed = Someone
ago-yesterday = yesterday
ago-minutes = { $count ->
    [one] a minute ago
   *[other] { $count } minutes ago
}
ago-hours = { $count ->
    [one] an hour ago
   *[other] { $count } hours ago
}
ago-days = { $count ->
    [one] a day ago
   *[other] { $count } days ago
}
untitled = Untitled

## work.rs: labels

label-work = Work

## transfers.rs

transfer-import = Import
transfer-export = Export
transfer-copy = Copy
unsaved-save-it = { $name } has been changed. Do you want to save it?
do-not-save = Do Not Save
save-all = Save All
unsaved-save-them = These have been changed. Do you want to save them?
save = Save
cancel = Cancel
shortcuts-custom = Keys of commands that have no default key

## files/: the files browser (copied from paint.ftl, which keeps its own until Sue Paint's start page goes)

start-data-transfers = Data Transfers
start-discard = Discard this unsaved work
start-open = Open
start-thumbnail = Thumbnail
start-type-picture = Picture
start-type-project = Project
start-type-unsaved = Unsaved work
## ui/input.rs, ui/slider.rs

field-clear = Clear
field-choices = Choices
range-start = Start of { $name }
range-end = End of { $name }
dial-angle-help = Drag around the middle to turn. Shift turns finely, Ctrl snaps to steps; the wheel and the arrow keys step it.
dial-knob-help = Drag up or right for more, down or left for less. Shift goes finely, Ctrl snaps to stops; the wheel and the arrow keys step it.
dial-middle-help = Click the middle: { $action }
dial-default-help = Ctrl+click or double-click the ring to put it back to its default.
reset-to-default = Reset to Default
reset-to-default-keys = Ctrl+Click
## menubar.rs: the menus every studio shares, and notes on menu items

menu-edit = Edit
menu-view = View
menu-window = Window
menu-help = Help
menu-new = New...
menu-open = Open...
menu-open-recent = Open Recent
menu-close = Close
menu-save = Save
menu-save-as = Save As...
menu-export = Export...
menu-print = Print...
menu-settings = Settings...
menu-back-to-hub = Sue START
menu-quit = Quit Sue
menu-undo = Undo
menu-redo = Redo
menu-cut = Cut
menu-copy = Copy
menu-paste = Paste
menu-select-all = Select All
menu-guide = { $studio } Guide
menu-keyboard-shortcuts = Keyboard Shortcuts
menu-check-for-updates = Check for Updates
menu-about = About Sue
menu-note-coming-later = Coming later
menu-note-needs-selection = Needs a selection
## ui/dialog.rs, ui/toast.rs

ok = OK
dialog-close = Close
toast-dismiss = Dismiss
notices = Notices
# The button over notices folded behind the newest: it shows them all.
# The same button once they show: it folds them again.
## icons/pack.rs: what an icon pack could not read, and why a pack
## action failed. { $file } is a file of the pack, as it is named there.

icon-pack-not-text = { $file } is not a text file, so it is not an SVG.
icon-pack-too-large = { $file } is too large for an icon ({ $bytes } bytes).
icon-pack-no-svg = { $file } has no svg element.
icon-pack-empty = { $file } draws nothing Sue can read.
icon-pack-path-data = In { $file }, the path data of a { $element } cannot be read from byte { $at } on; what comes before it is drawn.
icon-pack-bad-value = In { $file }, the { $attribute } of a { $element } cannot be read.
icon-pack-not-drawn = In { $file }, the { $element } is not drawn: Sue draws paths and shapes only.
icon-pack-ignored = In { $file }, { $attribute } is not used; the shape is drawn without it.
icon-pack-style-sheet = In { $file }, style sheets and classes are not read; write fill and stroke as attributes.
icon-pack-plain-ink = In { $file }, gradients and patterns are drawn in the one ink of the theme.
icon-pack-no-mask = In { $file }, the mask { $id } is not found; what it would hide is drawn.
icon-pack-too-deep = In { $file }, elements are nested more than { $most } deep; what lies deeper is left out.
icon-pack-too-detailed = { $file } has more than { $most } path segments; the shapes after them are left out.
icon-pack-no-manifest = The pack { $file } has no icon-pack.txt; its folder name stands for its name.
icon-pack-manifest-line = Line { $line } of { $file } is not key = value.
icon-pack-unknown-key = { $file } has a key Sue does not know: { $key }.
icon-pack-no-name = { $file } gives the pack no name.
icon-pack-no-format = { $file } names no format; format 1 is assumed.
icon-pack-newer-format = { $file } is for pack format { $format }, newer than this Sue reads; what Sue can read is used.
icon-pack-unknown-icon = { $file } is named after no icon of Sue ({ $name }).
icon-pack-no-solid-twin = { $file } is not used: the icon { $name } has no filled twin.
icon-pack-no-solid = { $file } replaces { $name } but not its filled twin, so Sue's own filled twin is drawn.
icon-pack-skipped = { $file } is no part of an icon pack and was left out.
icon-pack-too-many-files = The pack { $file } has more files than a pack may hold; the rest were left out.
icon-pack-chosen-missing = The icon pack { $id } is no longer installed, so Sue's own icons are drawn.
icon-pack-bad-id = { $id } cannot name an icon pack.
icon-pack-not-installed = No icon pack { $id } is installed.
icon-pack-not-a-pack = This is not an icon pack: it has no icon-pack.txt and no icon Sue knows.
icon-pack-archive = The archive cannot be read. { $why }
icon-pack-pack-too-large = The icon pack is too large.
icon-pack-icon-no-solid = The icon { $name } has no filled twin to replace.
icon-pack-unusable = The SVG cannot be used. { $why }
icon-pack-io = A file could not be read or written: { $why }

## Manage Fonts: the shared font library as a list
search-fonts = Search fonts
finding-installed-fonts = Finding the fonts installed on this device...
font-families-count = { $count ->
    [one] { $count } font family
   *[other] { $count } font families
}
font-sample = The quick brown fox jumps over the lazy dog 0123456789
font-bundled = Comes with Sue
font-faces = Faces: { $faces }
fonts-come-from-the-device = These are the fonts of this device and the ones you add to Sue.
add-font = Add Font...
add-font-hint = Choose a TTF or OTF file. Sue keeps a copy.
remove-font = Remove
remove-font-hint = Take this font out of Sue. Text set in it changes to Sue's own font.
font-no-folder = Sue has no folder to keep fonts in.
font-not-a-font = Not a font Sue can use. Choose a TTF or OTF file.

## fonts/characters.rs: every character of a font
font-characters = All of This Font
font-characters-search = Character or code, like U+2764
font-characters-count = { $count ->
    [one] { $count } character
   *[other] { $count } characters
}
font-characters-missing = Not in this font

## shell/hub.rs, shell/hub/*.rs, shell/bar.rs: the Hub's places

hub-home = Home
hub-files = Files
hub-welcome = Welcome to Sue
hub-new = New
hub-new-hint = Start something new in any studio
hub-open = Open
hub-open-hint = Open a file from your computer
hub-jump-back-in = Jump Back In
hub-all-files = All Files
hub-your-work = Your Work
hub-projects = Projects
hub-unsaved-work = Unsaved Work
hub-favorites = Favorites
hub-folder = Folder
hub-folder-detail = Sue's folder, in your file manager
hub-count = { $count ->
    [0] Nothing yet
    [one] { $count } item
   *[other] { $count } items
}
hub-to-recover = { $count ->
    [one] { $count } to recover
   *[other] { $count } to recover
}
hub-file-gone = { $path } is gone; it is taken off the list
hub-upkeep = More
hub-rebuild-thumbnails = Rebuild Thumbnails
hub-thumbnails-rebuilt = The thumbnails are drawn again
hub-forget-missing = Forget Files That Are Gone
hub-forgot = { $count ->
    [0] Every file on the list is still there
    [one] One file that is gone was taken off the list
   *[other] { $count } files that are gone were taken off the list
}
hub-search = Search or run a command
hub-search-files = Search files
hub-search-hint = Find a command, a setting or a studio (Tab)
# Home while there is no work to jump back into: kinds of work that
# start with one click, then three tiles of what is good to know.
hub-start-new = Start Something New
hub-start-new-tip = A new { $kind } in { $studio }
hub-good-to-know = Good to Know
hub-tip-search = Find Any Command
hub-tip-search-detail = Search at the top, or press { $key }
hub-tip-search-plain = Search at the top of the Hub
hub-tip-open = Open Your Files
hub-tip-open-detail = Drop pictures and documents on Sue to open them
hub-tip-yours = Make Sue Yours
hub-tip-yours-detail = Themes, icon packs, layouts and keys

## export.rs: the export settings dialog

export-accept = Export
export-format = Format
export-output-size = Output size
export-size-keep = Keep the size
export-size-scale = Scale
export-size-width = Width
export-size-height = Height
export-size-fit = Fit inside
export-size-exact = Exact size
export-px = {" "}px
export-resampling = Resampling
export-colors = Colors
export-colors-color = Color
export-colors-grays = Grays
export-background = Background
export-fill-transparency = Fill transparency
export-no-transparency = This format holds no transparency, so the background fills it.
export-quality = Quality
export-effort = Effort
export-effort-hint = Higher is smaller and slower
export-layers = Layers
export-layers-hint = Every layer and folder by itself, next to the finished picture
export-world = World passes
export-world-hint = Color, light, shadow, ink, depth, object ids and motion of the World Space camera
export-written-at = Written at { $width } by { $height } pixels.
export-fit-note = { $format } pictures are at most { $max } by { $max } pixels; bigger ones are fitted into that.
export-bits = Bits
export-bits-16 = 16-bit (CD)
export-bits-24 = 24-bit (studio)
export-bits-float = 32-bit float
export-sample-rate = Sample rate
export-rate-keep = Keep the rate
export-rate-hz = { $rate } Hz
export-rate-cd = { $rate } Hz (CD)
export-channels = Channels
export-channels-keep = Keep the channels
export-channels-mono = Mono
export-channels-stereo = Stereo
export-channels-count = { $count } channels
export-normalize = Normalize the loudest peak to -1 dB
export-stems = Also write Dialogue, Music and Effects as files of their own

## job_list.rs: the batch list of Batch Convert Pictures

batch-pictures = Pictures
batch-add-files = Add Files
batch-add-folder = Add a Folder
batch-clear = Clear
batch-empty = No pictures yet
batch-empty-detail = Add picture files, or a folder of them, to convert them all at once.
batch-remove = Take it off the list
batch-show-in = Show it in { $manager }
batch-becomes = Waiting: { $format }
batch-converting = Converting...
batch-done = Done: { $value } ({ $note })
batch-failed = Failed: { $why }
batch-written-note = { $width } by { $height } pixels, { $size }
batch-size-bytes = { $size } B
batch-size-kib = { $size } KiB
batch-size-mib = { $size } MiB
batch-save-to = Save to
batch-folder = Folder
batch-next-to-each = Next to each file
batch-one-folder = One folder
batch-chosen-folder = Chosen folder
batch-change = Change
batch-picked-copies = Sue works on copies of files you pick one by one, so it first asks which folder the results go to.
batch-file-name = File name
batch-pattern-hint = {"{"}name{"}"} is the original's name, as in {"{"}name{"}"}-small
batch-if-it-exists = If it exists
batch-keep-both = Keep both
batch-replace = Replace it
batch-reveal-after = Show the result in { $manager } when done
batch-change-every = Change every picture
batch-action = Auto Action
batch-action-none = None
batch-action-hint = Runs one of your actions on every picture. Only actions made of tonal corrections and filters are listed.
batch-turn = Turn
batch-turn-none = None
batch-turn-right = 90° right
batch-turn-half = 180°
batch-turn-left = 90° left
batch-mirror = Mirror
batch-left-to-right = Left to right
batch-top-to-bottom = Top to bottom
batch-brightness = Brightness
batch-contrast = Contrast
batch-saturation = Saturation
batch-convert-to = Convert to
batch-close = Close
batch-convert = Convert
batch-convert-count = { $count ->
    [one] Convert 1 Picture
   *[other] Convert { $count } Pictures
}
batch-nothing-converted = Nothing converted: { $failed } failed
batch-converted-one = Converted into { $value }
batch-converted-into = { $count ->
    [one] 1 picture converted into { $value }
   *[other] { $count } pictures converted into { $value }
}
batch-converted-next-to = { $count ->
    [one] 1 picture converted next to its file
   *[other] { $count } pictures converted next to their files
}
batch-and-failed = { $text }, { $failed } failed
# The notice of work running in the background, with its progress.
exporting-file = Exporting { $name }
importing-file = Bringing in { $name }
copying-file = Copying { $name }
# Quitting while an export runs.
keep-exporting = Keep Exporting
stop-and-quit = Stop and Quit
quit-stops-export = { $name } is still being exported. If Sue quits now, the export stops and nothing of it is written.
quit-stops-exports = { $count } exports are still running. If Sue quits now, they stop and nothing of them is written.
# Optional packages: files Sue can use but does not ship (Settings,
# Packages, and the dialogs that need one).
package-installed = Installed
package-not-installed = Not installed
package-installing = Installing
package-installing-name = Installing { $name }
package-size = { $size }
package-version = version { $version }
package-licence = licence { $licence }
package-from = From: { $author }
package-install = Install ({ $size })
package-install-hint = Downloads the package's files, checks each one and puts them in Sue's packages folder. You can cancel at any time.
package-try-again = Try Again
package-cancel = Cancel
package-uninstall = Uninstall
package-uninstall-hint = Removes the package's files from this computer. It can be installed again later.
package-progress = { $done } of { $total }
package-progress-speed = { $amount }, { $speed } a second
package-offline = Sue could not reach the server. Check the internet connection, then try again: the download carries on from where it stopped.
package-damaged = The download did not match what the package names, so it was thrown away. Try again.
package-disk = A file could not be written: { $why }
package-failed = The package could not be installed: { $why }

## shell/hub.rs: Sue START, the recent projects (v0.0.9)

# The page's name is two words drawn apart: "Sue" in the title color,
# "START" in silver.
start-title-sue = Sue
start-title-start = START
start-no-recent = No recent projects
# The count at the right of the page's name.
start-count = { $count ->
    [one] { $count } project
   *[other] { $count } projects
}
# The line of keys under the cards: a key, then what it does.
start-key-new = New
start-key-open = Open
start-key-palette = Command Palette
# The side bar's buttons reuse the names above (and Settings, About
# Sue); these are the help lines of their tooltips.
start-new-hint = Make a new canvas
start-open-hint = Open a picture or a project from a file
start-palette-hint = Find any command by its name
start-settings-hint = Change how Sue looks and works
start-about-hint = The version, the license and the source code
# A card's second line: the picture's size in pixels, then when it was
# last opened.
start-size-ago = { $width } x { $height }, { $ago }
start-menu-show-in-folder = Show in Folder
start-discard-menu = Discard
start-missing = File not found
start-not-saved = Not saved, kept { $ago }
start-remove = Remove from the List
start-removed-from-list = Removed { $name } from the list
start-copy-path = Copy Path
start-recover = Recover

## Errors in plain words (plain.rs)

error-permission-denied = Sue is not allowed to use that file or folder. Pick another place, or check its permissions.
error-disk-full = The disk is full. Free some space, or save somewhere else.
error-read-only = That disk or folder is read-only. Pick another place.
error-in-use = Another program has the file open. Close it there and try again.
error-not-found = The file or its folder is not there any more.
error-damaged = The file is damaged or is not what its name says.
error-work-kept = Your work is unchanged and still open.
## shell/about.rs: the About Sue dialog. The copyright and attribution
## lines are fixed in code (about.rs) and are not translated.
about-sue = About Sue
about-version = Version { $version }
about-free-software = Sue is free software: you may use, change and share it under the GNU Affero General Public License, version 3 or (at your option) any later version. It comes with no warranty, to the extent the law allows.
about-contributors = Contributors
about-contributors-code = Code: { $names }
about-contributors-ideas = Reports and ideas: { $names }
about-license = License
about-source-code = Source code
about-close = Close
about-back = Back

# Moving palettes
dock-tab-here = Add as tab
dock-place-before = Split above
dock-place-after = Split below
dock-place-left = Split left
dock-place-right = Split right
dock-column-left = New left column
dock-column-right = New right column
dock-row-top = Dock at top
dock-row-bottom = Dock at bottom
dock-to-strip = Collapse to icon
dock-float-here = Float
dock-no-space = No room here
dock-keep-place = Keep in place
dock-drag-help = Ctrl to float, Esc to cancel
dock-drag-cancel = Esc to cancel
dock-choose-tab = Choose a palette in this group
dock-pin-left = Pin on left
dock-drag-stack-help = Shift for the group, Ctrl to float, Esc to cancel
dock-stack-count = { $count } palettes

sheet-reduce = Show more canvas
sheet-enlarge = Expand panel

## Sue START
start-draw = Draw
start-draw-hint = Open Sue Paint or return to your canvas
start-recovery-hint = Open a copy of an earlier save
start-return = Back to canvas
start-return-name = { $project } ({ $canvas })
start-active = Open in Sue Paint
start-quick-canvas = New canvas
start-canvas-size = { $width } by { $height } px
start-recents = Recent projects
start-find-project = Search recent projects
start-no-result = No matching projects
start-first-hint = Your recent files will appear here.
start-browse = Open file
start-startup = Show Sue START at launch
start-startup-help = Open directly in the workspace when this is off
start-save-failed = Could not change the startup setting. { $error }
start-as-list = Show as a list
start-as-grid = Show as thumbnails
start-find-short = Search recent files

start-recent-short = Recent
start-star-on = Add to Favorites
start-star-off = Remove from Favorites
start-star-toggle = Toggle Favorite
start-find-starred = Search favorites
start-find-labels = Search files or labels
start-label-edit = Edit project labels
start-label-filter = Browse and edit labels
start-label-all = All labels
start-label-hint = Use a project's tag button to edit its labels
start-label-help = Select existing labels or add one. Labels stay on this device.
start-label-new = New label
start-star-empty = Star a project to see it here
start-show-more = Show more ({ $count })

start-custom-size = Custom

sheet-large = Expand
sheet-small = Reduce

## keepsakes.rs: a copy of the person's own things, before an update

keep-projects = Projects
keep-unsaved = Unsaved work
keep-projects-back = Every version of Sue opens the .clip files, and so does Clip Studio Paint. The .sue file is the whole project, for the version of Sue that made it. A .clip has no World Space cameras: there, a layer shows what the camera sees, and its drawings are beside it, hidden.
keep-stopped = Saving was stopped. The unfinished folder is gone again.
keep-about-file = About this folder.txt
keep-about = Your own things, saved from Sue. Keep this folder as long as you like. Sue does not change it.
keep-about-left = These could not be saved:
keep-left = { $name }: { $error }

shared-folder = Shared Folder
shared-folder-item = Shared Folder...
shared-explained = Several people can draw one comic or film in a folder they all see, such as a network drive or a Dropbox or Syncthing folder. Choose that folder.
shared-choose = Choose Folder...
shared-begin = Share This Folder
shared-begin-explained = Sue will show here who has a page open, and keep earlier versions of every page. The files in the folder stay as they are.
shared-put-in = Put This Project Here
shared-back = Back
shared-earlier = Earlier Versions
shared-earlier-of = Earlier Versions of { $page }
shared-go-back = Opens this version. The page changes only when you save.
shared-no-earlier = No Earlier Versions Yet
shared-no-pages = No Pages Yet
shared-no-pages-detail = Save a project into this folder, or put the open one here.
shared-somebody = Unknown
shared-unreachable = Sue cannot read this folder. { $error }
shared-who = { $name } on { $computer }, opened { $ago }
shared-has-it = { $name } has it open
shared-saved-by = { $name }, { $ago }
shared-saved-tip = Saved by { $name } on { $computer }, { $ago }
shared-open-tip = Open now: { $who }
shared-newer-tip = A newer version by { $name } is on its way.
shared-not-whole = Still copying
shared-not-whole-tip = The file is still being copied, or is broken. Earlier Versions has what it was before.
shared-warning-title = Somebody Has This Page Open
shared-warning = { $page } is open: { $who }. If you both draw on it, each of you gets a file of your own.
shared-open-anyway = Open Anyway
