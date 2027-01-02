## Sue's settings (the rice), as Settings shows them. Each message is a
## setting: its path with a dash for the dot. Its value is the setting's
## name, .description the line under it, and each other attribute the name
## of one choice. A test keeps the English in step with the settings the
## code declares.

## [general]

general-language = Language
    .description = Sue's language, which every studio and tool follows unless set apart (system follows the system's language)
general-your_name = Your name
    .description = Your name, as others see it on review notes and in a shared folder (empty: the name you signed in to the computer with)
general-autosave_seconds = Autosave Every
    .description = Keep unsaved work this often, so Sue START can bring it back (s; 0 turns autosave off)

## [launchpad]

launchpad-open_at_launch = Open At Launch
    .description = Open on Sue START or go straight to the workspace
    .start = Sue START
    .workspace = Workspace

## [display]

display-ui_scale = Interface scale
    .description = Makes everything larger or smaller, on top of the system's scale; Auto follows the size of the monitor (Ctrl+Alt+= and Ctrl+Alt+- step it)
    .auto = Auto
display-interface = Interface
    .description = Which layout Sue uses: Automatic follows the device (touch layouts on tablets and phones)
    .auto = Automatic
    .desktop = Desktop
    .tablet = Tablet
    .phone = Phone
display-app_icon = App icon
    .description = Choose the icon in Sue, its browser tab and supported windows. Installed shortcuts keep the default icon.
    .plume = Plume
    .single-turn = Single Turn
    .nocturne = Nocturne
    .daybreak = Daybreak
display-show_notifications = Show routine notifications
    .description = Show popups after saves, copies and other routine actions. Errors, undo and transfer controls stay visible.
display-dialog_places = Dialog places
    .description = Where each dialog was last put and the size it was made; Sue keeps this itself (empty opens every dialog in the middle again)
display-gpu_preference = Graphics card
    .description = The graphics card that draws the window; Automatic uses the display's (applies after a restart)
    .auto = Automatic
    .integrated = Integrated
    .discrete = Discrete
display-gpu_compositing = GPU compositing
    .description = Composite pictures on the graphics card; auto does where a short measurement at start finds it clearly faster than the processor (Vulkan, Direct3D 12 or Metal, unless the device is low spec)
    .auto = Auto
    .on = On
    .off = Off

## [colors]

colors-void = Page background
    .description = Behind Sue START, the pages and the canvas
colors-panel = Bars and panels
    .description = The top bar, side panels and palettes
colors-pill = Menus and cards
    .description = Menus, boxes and floating surfaces
colors-hover = Hovered controls
    .description = {""}
colors-active = Pressed and chosen controls
    .description = {""}
colors-border = Borders
    .description = {""}
colors-border_active = Borders of focused controls
    .description = Borders of hovered boxes and focused controls
colors-text = Text
    .description = Primary text and active icons
colors-muted = Secondary text
    .description = Hints, descriptions and inactive icons
colors-selection = Selected text
    .description = {""}
colors-selection_text = Text inside a selection
    .description = {""}
colors-grid = Grid lines
    .description = Grid lines in curve editors
colors-shadow = Shadow
    .description = Shadow under floating surfaces

## [typography]

typography-ui_font = Interface font
    .description = The font of menus, buttons and Settings (bundled)

## [input]

input-wheel_line_px = Mouse wheel step
    .description = How far one notch of the mouse wheel scrolls a list

## [io]

io-jpeg_quality = JPEG quality
    .description = {""}
io-convert_dir = Folder for exported files
    .description = Folder for exported and batch converted files (empty saves next to the source)
    .empty = Next to the source file

## [audio]

audio-output_device = Output device
    .description = Output device (empty for the system default)
    .empty = The system default
audio-volume = Volume
    .description = {""}

## [packages]

packages-require_signatures = Only signed packages
    .description = Only accept packages with a valid Ed25519 signature

## [updates]

updates-check_automatically = Check automatically
    .description = Look for a newer Sue every time it starts

## [sue_paint]

sue_paint-materials_dir = Materials folder
    .description = Where Sue Paint keeps its materials and brush tips (empty: its own folder)
    .empty = Sue Paint's own folder
sue_paint-save_format = Save format
    .description = How Save keeps a picture: a Clip Studio Paint .clip file, or a Sue project
    .clip = Clip Studio Paint (.clip)
    .sue = Sue project (.sue)
sue_paint-touch_mode = On phones and tablets
    .description = Sue Paint on phones and tablets: Simple Mode or Studio Mode
    .simple = Simple
    .studio = Studio
sue_paint-custom_key_1 = Studio Mode key T1
    .description = {""}
sue_paint-custom_key_2 = Studio Mode key T2
    .description = {""}
sue_paint-custom_key_3 = Studio Mode key T3
    .description = {""}
sue_paint-custom_key_4 = Studio Mode key T4
    .description = {""}
sue_paint-custom_key_5 = Studio Mode key T5
    .description = {""}
sue_paint-custom_key_6 = Studio Mode key T6
    .description = {""}
sue_paint-custom_key_7 = Studio Mode key T7
    .description = {""}
sue_paint-pen_pressure = Pen pressure curve
    .description = The curve Pen Pressure Settings draws, as pressure,output points
sue_paint-shift_line = Shift for straight lines
    .description = Shift and drag draws a straight line; Shift and a click draws one from the end of the last stroke
sue_paint-finger_draws = Draw with fingers
    .description = A finger on the canvas draws with the tool; off, fingers only move, zoom and turn the view and the pen draws
sue_paint-two_finger_swipe = Two-finger swipe
    .description = What two fingers moving together on the canvas do
    .move = Move the canvas
    .none = Nothing
sue_paint-two_finger_pinch = Two-finger pinch
    .description = What pinching two fingers on the canvas does
    .scale = Zoom the canvas
    .none = Nothing
sue_paint-two_finger_rotation = Two-finger rotation
    .description = What turning two fingers on the canvas does
    .rotate = Turn the canvas
    .none = Nothing
sue_paint-two_finger_tap = Two-finger tap
    .description = What a quick tap of two fingers on the canvas does
    .undo = Undo
    .none = Nothing
sue_paint-three_finger_tap = Three-finger tap
    .description = What a quick tap of three fingers on the canvas does
    .redo = Redo
    .none = Nothing
sue_paint-brush_cursor = Brush cursor
    .description = The pointer over the canvas while painting: the brush's outline, a crosshair or a dot
    .brush = Brush shape
    .crosshair = Crosshair
    .dot = Dot
sue_paint-vertical_gutter = Vertical gutter
    .description = Space in pixels between left and right panels
sue_paint-horizontal_gutter = Horizontal gutter
    .description = Space in pixels between upper and lower panels
sue_paint-selection_layer_opacity = Opacity of selection layers
    .description = Opacity of a new selection layer
sue_paint-smart_shape_hold = Hold to create figures
    .description = Holding the pen still at the end of a stroke makes the figure it was meant to be
sue_paint-smart_shape_hold_seconds = Length of long-press
    .description = How long the pen is held before the figure is made (seconds; Preferences, Tools, Smart Shape)
sue_paint-rotate_step = Rotation step
    .description = How far Rotate Left and Rotate Right turn the view (degrees)
    .description = How far Rotate Left and Rotate Right turn the view (degrees; Preferences, Canvas)
sue_paint-layout_style = Layout Style
    .description = How Sue Paint's workspace is designed: which palettes there are and where they sit (Window, Layout Style)
    .classic = Clip Studio
    .sue_paint = Sue Paint (Coming Later)
sue_paint-remember_layout = Remember the palette layout
    .description = Sue Paint opens with its palettes where they were left (Window, Workspace)
sue_paint-language = Language
    .description = Same as Sue, or a language of its own

## [keys]

keys-command_palette = Command Palette
    .description = {""}
keys-command_palette_alt = Command Palette, Second Key
    .description = {""}
keys-open_settings = Open Settings
    .description = {""}
keys-open_file = Open a File
    .description = {""}
keys-save = Save
    .description = {""}
keys-quit = Quit
    .description = {""}
keys-undo = Undo
    .description = {""}
keys-redo = Redo
    .description = {""}
keys-redo_alt = Redo, Second Key
    .description = {""}

## [sue_paint_keys]

sue_paint_keys-sub_tool_find = Sub tool find
    .description = Find in Sue Paint
sue_paint_keys-help_shortcuts = Help shortcuts
    .description = Keyboard Shortcuts
sue_paint_keys-file_preferences = File preferences
    .description = Preferences
sue_paint_keys-file_shortcuts = File shortcuts
    .description = Shortcut Settings
sue_paint_keys-file_modifiers = File modifiers
    .description = Modifier Key Settings
sue_paint_keys-file_save_as = File save as
    .description = Save As
sue_paint_keys-file_print = File print
    .description = Print
sue_paint_keys-layer_new = Layer new
    .description = Raster Layer
sue_paint_keys-file_new = File new
    .description = New
sue_paint_keys-file_close = File close
    .description = Close
sue_paint_keys-edit_transform_free = Edit transform free
    .description = Free Transform
sue_paint_keys-edit_transform_scale = Edit transform scale
    .description = Scale/Rotate
sue_paint_keys-filter_hue = Filter hue
    .description = Hue/Saturation/Luminosity
sue_paint_keys-select_invert = Select invert
    .description = Invert Selected Area
sue_paint_keys-filter_invert = Filter invert
    .description = Reverse Gradient
sue_paint_keys-edit_cut = Edit cut
    .description = Cut
sue_paint_keys-edit_copy = Edit copy
    .description = Copy
sue_paint_keys-edit_paste = Edit paste
    .description = Paste
sue_paint_keys-edit_paste_here = Edit paste here
    .description = Paste to Shown Position
sue_paint_keys-edit_clear = Edit clear
    .description = Delete
sue_paint_keys-edit_fill = Edit fill
    .description = Fill
sue_paint_keys-edit_clear_outside = Edit clear outside
    .description = Delete Outside Selection
sue_paint_keys-layer_toggle_clip = Layer toggle clip
    .description = Clip to Layer Below
sue_paint_keys-layer_folder_insert = Layer folder insert
    .description = Create Folder and Insert Layer
sue_paint_keys-layer_merge_visible_here = Layer merge visible here
    .description = Merge Visible Layers
sue_paint_keys-layer_ungroup = Layer ungroup
    .description = Ungroup Layer Folder
sue_paint_keys-layer_merge_selected = Layer merge selected
    .description = Merge Selected Layers
sue_paint_keys-layer_merge_down = Layer merge down
    .description = Merge with Layer Below
sue_paint_keys-layer_select_above = Layer select above
    .description = Select Layer Above
sue_paint_keys-layer_select_below = Layer select below
    .description = Select Layer Below
sue_paint_keys-layer_order_up = Layer order up
    .description = Move Up
sue_paint_keys-layer_order_down = Layer order down
    .description = Move Down
sue_paint_keys-layer_toggle_layer_color = Layer toggle layer color
    .description = Switch Using Layer Color
sue_paint_keys-select_again = Select again
    .description = Reselect
sue_paint_keys-select_all = Select all
    .description = Select All
sue_paint_keys-select_none = Select none
    .description = Deselect
sue_paint_keys-view_actual = View actual
    .description = 100%
sue_paint_keys-view_fit = View fit
    .description = Fit to Screen
sue_paint_keys-view_rotate_reset = View rotate reset
    .description = Reset Rotation
sue_paint_keys-view_zoom_in = View zoom in
    .description = Zoom In
sue_paint_keys-view_zoom_out = View zoom out
    .description = Zoom Out
sue_paint_keys-view_ruler_bar = View ruler bar
    .description = Ruler Bar
sue_paint_keys-view_snap_ruler = View snap ruler
    .description = Snap to Ruler
sue_paint_keys-view_snap_special = View snap special
    .description = Snap to Special Ruler
sue_paint_keys-view_snap_grid = View snap grid
    .description = Snap to Grid
sue_paint_keys-view_special_ruler_snapping = View special ruler snapping
    .description = Toggle Special Ruler Snapping
sue_paint_keys-view_rotate_left = View rotate left
    .description = Rotate Left
sue_paint_keys-view_rotate_right = View rotate right
    .description = Rotate Right
sue_paint_keys-window_prev_tab = Window prev tab
    .description = Previous Canvas
sue_paint_keys-window_next_tab = Window next tab
    .description = Next Canvas
sue_paint_keys-window_hide_menus = Window hide menus
    .description = Hide Menu Bar
sue_paint_keys-window_hide_all = Window hide all
    .description = Hide All Palettes
sue_paint_keys-tool_zoom = Tool zoom
    .description = Zoom Tool
sue_paint_keys-tool_hand = Tool hand
    .description = Hand Tool
sue_paint_keys-tool_rotate = Tool rotate
    .description = Rotate Tool
sue_paint_keys-tool_operation = Tool operation
    .description = Operation Tool
sue_paint_keys-tool_move_layer = Tool move layer
    .description = Move Layer Tool
sue_paint_keys-tool_selection = Tool selection
    .description = Selection Tool
sue_paint_keys-tool_auto_select = Tool auto select
    .description = Auto Select Tool
sue_paint_keys-tool_eyedropper = Tool eyedropper
    .description = Eyedropper Tool
sue_paint_keys-tool_pen = Tool pen
    .description = Pen and Pencil Tools
sue_paint_keys-tool_brush = Tool brush
    .description = Brush, Airbrush and Decoration Tools
sue_paint_keys-tool_eraser = Tool eraser
    .description = Eraser Tool
sue_paint_keys-tool_blend = Tool blend
    .description = Blend Tool
sue_paint_keys-tool_fill = Tool fill
    .description = Fill and Gradient Tools
sue_paint_keys-tool_figure = Tool figure
    .description = Figure, Frame Border and Ruler Tools
sue_paint_keys-tool_text = Tool text
    .description = Text and Balloon Tools
sue_paint_keys-tool_correct_line = Tool correct line
    .description = Correct Line Tool
sue_paint_keys-tool_previous = Tool previous
    .description = Previous Tool
sue_paint_keys-tool_next = Tool next
    .description = Next Tool
sue_paint_keys-tool_previous_sub = Tool previous sub
    .description = Previous Sub Tool
sue_paint_keys-tool_next_sub = Tool next sub
    .description = Next Sub Tool
sue_paint_keys-color_swap = Color swap
    .description = Switch Between Main and Sub Color
sue_paint_keys-color_transparent = Color transparent
    .description = Drawing or Transparent Color
sue_paint_keys-brush_smaller = Brush smaller
    .description = Smaller Brush
sue_paint_keys-brush_bigger = Brush bigger
    .description = Bigger Brush
sue_paint_keys-window_quick_access_at_pointer = Quick Access at Pointer
    .description = Hold the key to show the first eight buttons of the Quick Access set around the pointer; move toward one and let go of the key to run it
sue_paint_keys-custom = Custom
    .description = Keys of commands that have no default key

sue_paint-tool_color_icon = Tool color icon
    .description = The Tool palette shows the main and sub colors under its tools (Tool palette menu, Show Color Icon)
sue_paint-palette_in_folder = Palette colors in parent folder
    .description = A folder's row shows the palette colors of the layers in it (Layer, Layer Settings)
sue_paint-palette_on_canvas = Palette colors on canvas
    .description = Each layer with a palette color shows its drawing in that color on the canvas; the picture itself is unchanged (Layer, Layer Settings)
sue_paint-sharp_vector_lines = Sharp vector lines
    .description = Closer than 100 %, the lines of vector layers show as sharp as the screen; off, as the pixels they are in the picture (View)
sue_paint-webtoon_guides = Webtoon screen guides
    .description = The canvas shows where each screen of a reader's device ends (View, Webtoon Display Settings)
sue_paint-webtoon_screen = Webtoon read on
    .description = The device a webtoon is read on, which sets how tall one screen is (View, Webtoon Display Settings)
    .tall-phone = Tall phone
    .phone = Phone
    .tablet = Tablet
    .desktop = Desktop
sue_paint-theme_density = Adjust density
    .description = Adjust density of the interface color: above 0 darker, below 0 lighter; text always stays readable (%; Preferences, Interface)
