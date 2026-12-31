//! Dialogs, sheets and forms: the one way Sue asks for something.
//!
//! - [`Dialog`] is the host of every dialog: a title, the caller's body
//!   and a footer whose buttons always stand in the same order. It dims
//!   what is behind it, keeps keyboard focus inside, answers Escape and
//!   Enter, and is drawn either inside the window ([`DialogHost::Embedded`])
//!   or as a window of its own with Sue's frame ([`DialogHost::Window`]).
//! - [`confirm`] is a dialog that asks one question.
//! - [`Sheet`] rises from the bottom edge and is dragged down to send it
//!   away: the dialog of phones and tablets.
//! - [`form_grid`] and [`form_row`] lay out labelled controls.
//!
//! The footer's order, from the leading edge: an extra action on its own
//! (Reset, Help), then, together at the trailing edge, the button that
//! accepts, an alternate answer (Do Not Save), and Cancel last. OK and
//! Cancel are read from the language database.
//!
//! Enter accepts while no control holds keyboard focus, and so does
//! Enter in a one-line text field, which gives focus up. A focused
//! button, check box or slider takes Enter itself. Escape cancels unless
//! a menu or a dropdown list is open, which Escape closes first.

use egui::{
    Align2, Area, Color32, Context, CornerRadius, Frame, Id, InnerResponse, Key, Margin, Modifiers,
    Pos2, Rect, Response, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, UiKind,
    ViewportBuilder, ViewportCommand, ViewportId, WidgetInfo, pos2, vec2,
};

use super::focus::focus_ring;
use super::toast::{Tone, close_button};
use super::tokens::{Density, Elevation, Layer, Radius, Space, TextRole, contrast};
use crate::Theme;

/// How wide a dialog is when it does not say, in points.
const WIDTH: f32 = 440.0;

/// How wide a sheet gets on a wide screen, in points.
const SHEET_WIDTH: f32 = 560.0;

/// The share of its height a sheet has to be dragged down to leave.
const SHEET_LEAVES: f32 = 0.25;

/// A flick down at this speed (points a second) sends a sheet away too.
const SHEET_FLICK: f32 = 700.0;

/// Where a dialog is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DialogHost {
    /// Inside the window, over a scrim.
    #[default]
    Embedded,
    /// In a window of its own, which can be moved anywhere. Where the
    /// system gives Sue one window only (phones, the browser) it is
    /// drawn embedded.
    Window,
}

/// What a dialog was answered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    /// The button that accepts (OK, Save), or Enter.
    Accept,
    /// The other answer (Do Not Save).
    Alternate,
    /// Cancel, the close button, Escape, or closing the window.
    Cancel,
    /// The extra action at the leading edge (Reset).
    Extra,
}

impl Answer {
    /// The answers in the order their buttons stand, from the leading
    /// edge to the trailing one.
    pub const ORDER: [Self; 4] = [Self::Extra, Self::Accept, Self::Alternate, Self::Cancel];
}

/// What showing a dialog gave.
#[derive(Clone, Debug)]
pub struct DialogResponse<R> {
    /// What the body returned.
    pub inner: R,
    /// The answer, in the frame it is given.
    pub answer: Option<Answer>,
    /// Where the dialog was drawn, in the window it was drawn in.
    pub rect: Rect,
    /// Where its footer buttons were drawn.
    buttons: Vec<(Answer, Rect)>,
}

impl<R> DialogResponse<R> {
    /// Where the button of `answer` was drawn, when the dialog has it.
    #[must_use]
    pub fn button_rect(&self, answer: Answer) -> Option<Rect> {
        self.buttons
            .iter()
            .find(|(of, _)| *of == answer)
            .map(|(_, rect)| *rect)
    }
}

/// How a footer button is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The button that accepts: filled with the text color.
    Primary,
    /// The button that accepts in a dialog that destroys: filled with
    /// the danger color (the text color in the shipped themes).
    Danger,
    /// Every other button: a quiet fill and an outline.
    Secondary,
}

/// A dialog. Build it, then [`show`](Self::show) it every frame while it
/// is open.
#[derive(Clone, Debug)]
#[must_use = "a dialog does nothing until it is shown"]
pub struct Dialog<'a> {
    id: Id,
    title: &'a str,
    theme: &'a Theme,
    host: DialogHost,
    width: f32,
    height: Option<f32>,
    resizable: bool,
    accept: Option<String>,
    accept_enabled: bool,
    alternate: Option<String>,
    cancel: Option<String>,
    extra: Option<String>,
    danger: bool,
    close_button: bool,
    own_buttons: bool,
    modal: bool,
    scrim_cancels: bool,
    enter_accepts: bool,
}

/// What the parts of a dialog gave in a frame.
struct Parts<R> {
    inner: R,
    answer: Option<Answer>,
    buttons: Vec<(Answer, Rect)>,
    /// How tall the body's content was.
    body_height: f32,
    /// How far its header was dragged this frame (it moves the dialog).
    dragged: egui::Vec2,
    /// How tall the body's room was drawn.
    body_shown: f32,
}

/// Geometry chosen before laying out the body. A wide child must not
/// move the footer, and a second row of answers needs room of its own.
#[derive(Clone, Copy)]
struct Embedded {
    width: f32,
    outside: f32,
    margin: f32,
    footer_gap: f32,
    split: bool,
    chrome: f32,
}

impl<'a> Dialog<'a> {
    /// A dialog named by `salt` (which has to differ from every other
    /// dialog's on screen) with `title`. It has a close button and no
    /// footer buttons yet.
    pub fn new(salt: impl egui::AsIdSalt, title: &'a str, theme: &'a Theme) -> Self {
        Self {
            id: Id::unique("sue-dialog").with(salt),
            title,
            theme,
            host: DialogHost::Embedded,
            width: WIDTH,
            height: None,
            resizable: false,
            accept: None,
            accept_enabled: true,
            alternate: None,
            cancel: None,
            extra: None,
            danger: false,
            close_button: true,
            own_buttons: false,
            modal: true,
            scrim_cancels: false,
            enter_accepts: true,
        }
    }

    /// Where it is drawn.
    pub fn host(mut self, host: DialogHost) -> Self {
        self.host = host;
        self
    }

    /// How wide it is, in points. It is never wider than the window.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Gives the body exactly `height` points. Without it the dialog is
    /// as tall as its body, up to the window's height, and scrolls past
    /// that.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Lets a dialog in a window of its own be resized; the body takes
    /// the room. [`height`](Self::height) is then its first height.
    pub fn resizable(mut self) -> Self {
        self.resizable = true;
        self
    }

    /// The button that accepts, labelled `label`.
    pub fn accept(mut self, label: impl Into<String>) -> Self {
        self.accept = Some(label.into());
        self
    }

    /// Whether the button that accepts can be used now (it can unless
    /// this says otherwise).
    pub fn accept_enabled(mut self, enabled: bool) -> Self {
        self.accept_enabled = enabled;
        self
    }

    /// The button that accepts, as OK.
    pub fn ok(self) -> Self {
        self.accept(tr!("ok"))
    }

    /// The Cancel button.
    pub fn cancel(self) -> Self {
        self.cancel_as(tr!("cancel"))
    }

    /// The button that cancels, labelled `label` (Close, Not Now).
    pub fn cancel_as(mut self, label: impl Into<String>) -> Self {
        self.cancel = Some(label.into());
        self
    }

    /// OK and Cancel.
    pub fn ok_cancel(self) -> Self {
        self.ok().cancel()
    }

    /// The other answer, labelled `label`.
    pub fn alternate(mut self, label: impl Into<String>) -> Self {
        self.alternate = Some(label.into());
        self
    }

    /// An action on its own at the leading edge, labelled `label`.
    pub fn extra(mut self, label: impl Into<String>) -> Self {
        self.extra = Some(label.into());
        self
    }

    /// Says that accepting destroys something: focus starts on Cancel,
    /// and Enter accepts only once the accepting button holds focus.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Leaves the close button out (the footer has to offer a way out).
    pub fn no_close_button(mut self) -> Self {
        self.close_button = false;
        self
    }

    /// The body draws its own buttons. The close button is there as well,
    /// but the keyboard does not start on it: Enter is the body's.
    pub fn own_buttons(mut self) -> Self {
        self.own_buttons = true;
        self
    }

    /// Lets what is behind the dialog be used while it is open: no
    /// scrim, and focus is free to leave.
    pub fn modeless(mut self) -> Self {
        self.modal = false;
        self
    }

    /// Lets a click on the scrim cancel it. Right for a dialog that
    /// holds nothing a slip of the hand would lose.
    pub fn scrim_cancels(mut self) -> Self {
        self.scrim_cancels = true;
        self
    }

    /// Keeps Enter from accepting: for a body that needs Enter itself.
    pub fn enter_is_the_bodys(mut self) -> Self {
        self.enter_accepts = false;
        self
    }

    /// The height someone gave the body of this resizable dialog, drawn
    /// in the window, while it is open; `None` until they size it. A body
    /// that lays itself out in a height of its own reads it.
    #[must_use]
    pub fn sized_body_height(&self, ctx: &Context) -> Option<f32> {
        ctx.data(|data| data.get_temp::<egui::Vec2>(self.id.with("sue-dialog-sized")))
            .filter(|_| self.resizable)
            .map(|size| size.y)
    }

    /// The viewport of this dialog when it is a window of its own.
    #[must_use]
    pub fn viewport(&self) -> ViewportId {
        ViewportId::from_hash_of(self.id)
    }

    /// Draws the dialog for this frame.
    pub fn show<R>(mut self, ctx: &Context, body: impl FnOnce(&mut Ui) -> R) -> DialogResponse<R> {
        self.width += ctx
            .data(|data| data.get_temp::<f32>(self.wider_id()))
            .unwrap_or_default();
        if self.host == DialogHost::Window && !ctx.embed_viewports() {
            self.show_window(ctx, body)
        } else {
            self.show_embedded(ctx, body)
        }
    }

    /// The fill of a dialog: bars and panels.
    fn fill(&self) -> Color32 {
        self.theme.surface(1)
    }

    /// `true` when it has any footer button.
    fn has_footer(&self) -> bool {
        self.accept.is_some()
            || self.alternate.is_some()
            || self.cancel.is_some()
            || self.extra.is_some()
    }

    /// The label of the button of `answer`.
    fn label(&self, answer: Answer) -> Option<&str> {
        match answer {
            Answer::Accept => self.accept.as_deref(),
            Answer::Alternate => self.alternate.as_deref(),
            Answer::Cancel => self.cancel.as_deref(),
            Answer::Extra => self.extra.as_deref(),
        }
    }

    /// The id of the button of `answer`.
    fn button_id(&self, answer: Answer) -> Id {
        self.id.with(("sue-dialog-button", answer))
    }

    /// Where it is kept how much wider than asked its body has to be.
    fn wider_id(&self) -> Id {
        self.id.with("sue-dialog-wider")
    }

    /// Makes the dialog as wide from the next frame on as its body turned
    /// out to be: long words or another language must not run past its
    /// edge. Once: a body that always asks for more must not let it grow
    /// on and on.
    fn widen(&self, ctx: &Context, by: f32) {
        let key = self.wider_id();
        if by > 1.5 && ctx.data(|data| data.get_temp::<f32>(key)).is_none() {
            ctx.data_mut(|data| data.insert_temp(key, by.ceil()));
            ctx.request_repaint();
        }
    }

    /// The id of the close button.
    fn close_id(&self) -> Id {
        self.id.with("sue-dialog-close")
    }

    /// Height outside the body, excluding the host's title and border.
    fn chrome(&self, density: Density, margin: f32, gap: f32, split: bool) -> f32 {
        let mut height = margin * 2.0;
        if self.has_footer() {
            height += gap + density.control_height();
            if split {
                height += self.theme.space(Space::P8) + density.control_height();
            }
        }
        height
    }

    fn embedded(&self, ctx: &Context, wanted: f32) -> Embedded {
        let screen = ctx.content_rect();
        let theme = self.theme;
        let density = touch_or(ctx, Density::Regular);
        let touch = density == Density::Touch;
        let compact = touch && screen.width().min(screen.height()) < 480.0;
        let gap = theme.space(Space::P8);
        let outside = if compact {
            gap
        } else {
            theme.space(Space::P16)
        };
        let margin = if compact { gap } else { theme.dialog_margin() }.round();
        let width = wanted.min(screen.width() - outside * 2.0).max(outside);
        let stroke = theme.hairline().width * 2.0;
        let room = width - stroke - margin * 2.0;
        let split = touch && self.has_footer() && {
            let labels = self.footer_labels(ctx);
            labels.len() > 1 && Self::footer_width(&labels, gap) > room
        };
        let footer_gap = if compact {
            gap
        } else {
            theme.space(Space::P16)
        };
        let chrome = title_bar_height(density, theme)
            + stroke
            + self.chrome(density, margin, footer_gap, split);
        Embedded {
            width,
            outside,
            margin,
            footer_gap,
            split,
            chrome,
        }
    }

    /// How tall the dialog drawn inside the window is around its body:
    /// its header, margins, footer and outline. A body given the height
    /// of a sheet less this fills that sheet exactly.
    #[must_use]
    pub fn chrome_height(&self, ctx: &Context) -> f32 {
        self.embedded(ctx, self.width).chrome
    }

    /// The dialog inside the window: a scrim and a panel in its middle.
    /// Its header moves it, a resizable one is sized from its bottom
    /// right corner, and it opens where it was last put ([`places`]).
    fn show_embedded<R>(self, ctx: &Context, body: impl FnOnce(&mut Ui) -> R) -> DialogResponse<R> {
        let theme = self.theme;
        let screen = ctx.content_rect();
        let (appeared, settled) = entered(ctx, self.id);
        // Once it has come in it keeps its top where it stood: a body that
        // grows or shrinks (a list, a row shown or hidden) moves only its
        // bottom, never the controls under the pointer. Only while it would
        // run past the screen's bottom does it stand higher.
        let kept = self.id.with("sue-dialog-kept");
        let home_key = self.id.with("sue-dialog-home");
        // Where someone put it and the size they made it (its width and
        // its body's height), while it is open; it opens where it was
        // last left.
        let moved_key = self.id.with("sue-dialog-moved");
        let sized_key = self.id.with("sue-dialog-sized");
        if appeared {
            let remembered = places::remembered(ctx, self.id);
            ctx.data_mut(|data| {
                data.remove::<(Rect, f32)>(kept);
                data.remove::<f32>(home_key);
                data.remove::<Pos2>(moved_key);
                data.remove::<egui::Vec2>(sized_key);
                if let Some(place) = remembered {
                    data.insert_temp(moved_key, place.at);
                    if let Some(size) = place.size.filter(|_| self.resizable) {
                        data.insert_temp(sized_key, size);
                    }
                }
            });
        }
        let last: Option<(Rect, f32)> = ctx.data(|data| data.get_temp(kept));
        let placed = last.map(|(rect, _)| rect);
        let home: Option<f32> = ctx.data(|data| data.get_temp(home_key));
        let moved: Option<Pos2> = ctx.data(|data| data.get_temp(moved_key));
        let sized: Option<egui::Vec2> = ctx.data(|data| data.get_temp(sized_key));
        let embedded = self.embedded(ctx, sized.map_or(self.width, |size| size.x));
        let Embedded {
            width,
            outside: margin,
            chrome,
            ..
        } = embedded;
        let room = (screen.height() - margin * 2.0 - chrome).max(0.0);
        let same_width = last.is_some_and(|(_, last)| (last - width).abs() < 0.5);
        let largest = vec2((screen.width() - margin * 2.0).max(margin), room);
        let sized = sized.map(|size| size.min(largest));
        let area = Area::new(self.id)
            .kind(UiKind::Modal)
            .order(Layer::Dialog.order());
        let area = match (moved, placed) {
            // A remembered desktop position or a rotation must leave
            // the answers and the title bar in reach on touch screens.
            _ if crate::widgets::is_touch(ctx) && (moved.is_some() || settled) => {
                let height = sized
                    .map(|size| size.y)
                    .or(self.height)
                    .map(|height| height.min(room) + chrome)
                    .or_else(|| placed.map(|rect| rect.height().min(room + chrome)));
                if let (Some(at), Some(height)) = (moved.or_else(|| placed.map(|r| r.min)), height)
                {
                    let safe = screen.shrink(margin);
                    let end = safe.max - vec2(width, height);
                    area.fixed_pos(at.min(end).max(safe.min))
                } else {
                    area.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
                }
            }
            (Some(at), _) => {
                let size = placed.map_or(vec2(self.width, chrome), |rect| rect.size());
                area.fixed_pos(keep_in(at, size, screen, chrome.min(size.y)))
            }
            (None, Some(last)) if settled => {
                let room = theme.space(Space::P16);
                // As wide as it now is it may be another height than the
                // one it had, which egui would hold to the screen.
                let height = if same_width { last.height() } else { 0.0 };
                let top = home
                    .unwrap_or(last.top())
                    .min(screen.bottom() - room - height)
                    .max(screen.top() + room);
                let left = (last.left())
                    .min(screen.right() - margin - width)
                    .max(screen.left() + margin);
                area.fixed_pos(pos2(left, top)).constrain(false)
            }
            _ => area.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO),
        };
        let area = area
            .sense(Sense::hover())
            .interactable(true)
            .fade_in(false)
            .accessible_name(self.title);
        let top = if self.modal {
            ctx.memory_mut(|memory| {
                memory.set_modal_layer(area.layer());
                memory.top_modal_layer() == Some(area.layer())
            }) || appeared
        } else {
            // Behind a question the keys are the question's.
            ctx.memory(|memory| memory.is_above_modal_layer(area.layer()))
        };
        let popup_open = egui::Popup::is_any_open(ctx);
        let frame = Frame::new()
            .fill(self.fill())
            .stroke(theme.hairline())
            .corner_radius(theme.corner(Radius::Xl))
            .shadow(theme.elevation(Elevation::Modal));
        let shown_area = area.show(ctx, |ui| {
            let mut scrim_clicked = false;
            if self.modal {
                let mut scrim = ui.new_child(
                    UiBuilder::new()
                        .sense(Sense::CLICK | Sense::DRAG)
                        .max_rect(screen),
                );
                scrim.set_min_size(screen.size());
                ui.painter().rect_filled(screen, 0.0, theme.scrim());
                scrim_clicked = scrim.response().clicked();
            }
            // The panel takes the clicks on it, so they do not reach the
            // scrim.
            let panel =
                ui.scope_builder(UiBuilder::new().sense(Sense::CLICK | Sense::DRAG), |ui| {
                    frame
                        .show(ui, |ui| {
                            // The outline is part of the width asked for.
                            ui.set_width(width - frame.stroke.width * 2.0);
                            match sized {
                                Some(size) => self.parts(ui, Some(embedded), size.y, true, body),
                                None => {
                                    let height =
                                        self.height.map_or(room, |height| height.min(room));
                                    self.parts(
                                        ui,
                                        Some(embedded),
                                        height,
                                        self.height.is_some(),
                                        body,
                                    )
                                }
                            }
                        })
                        .inner
                });
            let mut parts = panel.inner;
            let rect = panel.response.rect;
            // A resizable one is sized from its bottom right corner.
            let resize = if self.resizable {
                resize_corner(ui, self.id, rect, theme)
            } else {
                egui::Vec2::ZERO
            };
            if scrim_clicked && self.scrim_cancels && parts.answer.is_none() {
                parts.answer = Some(Answer::Cancel);
            }
            self.keys(ui.ctx(), top && !popup_open, &mut parts.answer);
            if appeared {
                self.first_focus(ui);
            }
            (parts, rect, resize)
        });
        let (parts, rect, resize) = shown_area.inner;
        // Not in its first frames: egui learns its size then, and it
        // may not stand in its place yet.
        if settled {
            ctx.data_mut(|data| {
                data.insert_temp(kept, (rect, width));
                if home.is_none() {
                    data.insert_temp(home_key, rect.top());
                }
            });
        }
        if parts.dragged != egui::Vec2::ZERO || resize != egui::Vec2::ZERO {
            let at = keep_in(rect.min + parts.dragged, rect.size(), screen, chrome);
            let min = vec2(
                (self.width * 0.6).min(theme.space(Space::P48) * 6.0),
                theme.space(Space::P48) * 2.0,
            );
            let size = (resize != egui::Vec2::ZERO)
                .then(|| {
                    (vec2(rect.width(), parts.body_shown) + resize)
                        .max(min)
                        .min(largest)
                })
                .or(sized);
            ctx.data_mut(|data| {
                data.insert_temp(moved_key, at);
                if let Some(size) = size {
                    data.insert_temp(sized_key, size);
                }
            });
            places::remember(ctx, self.id, places::Place { at, size });
            ctx.request_repaint();
        }
        DialogResponse {
            inner: parts.inner,
            answer: parts.answer,
            rect,
            buttons: parts.buttons,
        }
    }

    /// The dialog as a window of its own, with Sue's title bar where Sue
    /// draws the frames. It opens centered on the window that showed it,
    /// or where it was last put; its title bar moves it, and one that is
    /// resizable can be made any size from its edges. Its place and the
    /// size it was made are remembered ([`places`]).
    fn show_window<R>(self, ctx: &Context, body: impl FnOnce(&mut Ui) -> R) -> DialogResponse<R> {
        let theme = self.theme;
        let viewport = self.viewport();
        if self.modal {
            self.block_parent(ctx, viewport);
        }
        let own_frame = crate::widgets::own_frames(ctx);
        let bar = if own_frame {
            crate::widgets::TITLE_BAR
        } else {
            0.0
        };
        let density = touch_or(ctx, Density::Regular);
        let one_row = bar
            + self.chrome(
                density,
                theme.dialog_margin(),
                theme.space(Space::P16),
                false,
            );
        // What is known of the window while it is open: where it was put,
        // how tall its body turned out, the size last asked of it and
        // whether someone resized it.
        let memory = self.id.with("sue-dialog-window");
        // Shown in the last pass; one not shown since opens afresh.
        let pass = ctx.cumulative_pass_nr();
        let known: Option<Placed> = ctx
            .data(|data| data.get_temp::<Placed>(memory))
            .filter(|known| known.pass + 1 >= pass);
        let kept = places::remembered(ctx, self.id);
        // The monitor size is already in UI points. A wide form can exceed
        // even a desktop screen at a large zoom or high display density.
        let monitor = ctx.input(|input| input.viewport().monitor_size);
        let width = monitor.map_or(self.width, |screen| {
            self.width
                .min((screen.x - 2. * theme.space(Space::P16)).max(1.))
        });
        // The native footer stacks buttons when their row no longer fits.
        let labels = self.footer_labels(ctx);
        let gap = theme.space(Space::P8);
        let row_width = Self::footer_width(&labels, gap) + 2. * theme.dialog_margin().round();
        let frame_height = |width: f32| {
            if width < row_width {
                one_row + labels.len().saturating_sub(1) as f32 * (density.control_height() + gap)
            } else {
                one_row
            }
        };
        let chrome = frame_height(width);
        let tallest = monitor.map_or(f32::INFINITY, |screen| {
            (screen.y * 0.85 - chrome).max(theme.space(Space::P48) * 2.0)
        });
        let parent = ctx
            .input(|input| input.viewport().outer_rect)
            .unwrap_or_else(|| ctx.content_rect());
        let fitted = |body_height: f32| vec2(width, chrome + body_height.min(tallest));
        let user_size = kept.and_then(|kept| kept.size).filter(|_| self.resizable);
        let mut builder = ViewportBuilder::default()
            .with_title(self.title)
            .with_resizable(self.resizable)
            .with_decorations(!own_frame);
        let mut placed = known.unwrap_or_else(|| {
            // Opening: where it was last put (kept on the screens around
            // the window that shows it), else centered on that window.
            let size = user_size
                .unwrap_or_else(|| fitted(self.height.unwrap_or(theme.space(Space::P48) * 3.0)));
            let at = kept.map_or_else(
                || parent.center() - size / 2.0,
                |kept| on_screen(kept.at, size, parent, monitor),
            );
            Placed {
                at,
                body_height: self.height.unwrap_or(theme.space(Space::P48) * 3.0),
                asked: size,
                asked_at: 0,
                user_sized: user_size.is_some(),
                frames: 0,
                centered: kept.is_some() || self.height.is_some(),
                pass,
            }
        });
        // Only what Sue means to change is asked of the window: a window
        // told its place every frame could not be moved by anyone else.
        if placed.frames == 0 {
            builder = builder
                .with_position(placed.at)
                .with_inner_size(placed.asked);
        } else if !placed.user_sized {
            // As tall as what it holds, until someone sizes it.
            let size = fitted(self.height.unwrap_or(placed.body_height));
            if (size - placed.asked).length() >= 1.0 {
                placed.asked = size;
                placed.asked_at = placed.frames;
            }
            builder = builder.with_inner_size(placed.asked);
            if !placed.centered {
                // The first frames do not know how tall the body is (the
                // first measures it in a room it does not have yet): put
                // it again around the parent's middle at the size it
                // turned out to have, until that size holds for a frame.
                placed.at = parent.center() - placed.asked / 2.0;
                builder = builder.with_position(placed.at);
                let steady = known.is_some_and(|known| {
                    (known.asked - placed.asked).length() < 1.0 && known.frames > 1
                });
                placed.centered = steady || placed.frames > 8;
            }
        }
        if self.resizable {
            builder = builder.with_min_inner_size(vec2(
                (self.width * 0.6)
                    .min(theme.space(Space::P48) * 6.0)
                    .min(width),
                chrome + theme.space(Space::P48) * 2.0,
            ));
        }
        let appeared = known.is_none();
        let mut body = Some(body);
        let mut out = None;
        ctx.show_viewport_immediate(viewport, builder, |ui, _| {
            let Some(body) = body.take() else {
                return;
            };
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, self.fill());
            let mut closed = false;
            if own_frame {
                let top = Rect::from_min_size(rect.min, vec2(rect.width(), bar));
                closed = crate::widgets::title_bar(ui, top, self.title, false, theme);
                ui.add_space(bar);
            }
            let room = (rect.height() - frame_height(rect.width())).max(0.0);
            let height = if placed.user_sized {
                room
            } else {
                self.height
                    .unwrap_or(placed.body_height)
                    .min(tallest)
                    .min(room)
            };
            let fixed = placed.user_sized || self.height.is_some();
            let popup_open = egui::Popup::is_any_open(ui.ctx());
            let mut parts = self.parts(ui, None, height, fixed, body);
            let mut resized = false;
            if own_frame && self.resizable {
                resized = crate::widgets::resize_edges(ui, rect);
            }
            closed |= ui.input(|input| input.viewport().close_requested());
            if closed && parts.answer.is_none() {
                parts.answer = Some(Answer::Cancel);
            }
            self.keys(ui.ctx(), !popup_open, &mut parts.answer);
            if appeared {
                self.first_focus(ui);
            }
            let actual = ui.input(|input| {
                let info = input.viewport();
                info.outer_rect.zip(info.inner_rect)
            });
            out = Some((parts, rect, resized, actual));
        });
        let (parts, rect, resized, actual) =
            out.expect("the window's contents are drawn in the call");
        placed.body_height = parts.body_height;
        placed.frames += 1;
        placed.pass = pass;
        if let Some((outer, inner)) = actual {
            // Resized by its edges, or (with the system's frame) found at
            // another size than asked well after asking: someone sized it.
            let settled = placed.frames.saturating_sub(placed.asked_at) > 3;
            let other = (inner.size() - placed.asked).length() >= 2.0;
            if self.resizable && (resized || (settled && other && !own_frame)) {
                placed.user_sized = true;
            }
            placed.at = outer.min;
            places::remember(
                ctx,
                self.id,
                places::Place {
                    at: outer.min,
                    size: placed.user_sized.then_some(inner.size()),
                },
            );
        }
        if parts.answer.is_some() {
            // Answered: the next time it opens, it opens where it was
            // left.
            ctx.data_mut(|data| data.remove::<Placed>(memory));
        } else {
            if known.is_some_and(|known| known.body_height != placed.body_height) {
                // Its body grew or shrank: the window follows.
                ctx.request_repaint();
            }
            ctx.data_mut(|data| data.insert_temp(memory, placed));
        }
        DialogResponse {
            inner: parts.inner,
            answer: parts.answer,
            rect,
            buttons: parts.buttons,
        }
    }

    /// Dims the window a dialog of its own window belongs to and takes
    /// its input; a click on it brings the dialog to the front.
    fn block_parent(&self, ctx: &Context, viewport: ViewportId) {
        let screen = ctx.content_rect();
        let area = Area::new(self.id.with("sue-dialog-parent"))
            .kind(UiKind::Modal)
            .order(Layer::Dialog.order())
            .fixed_pos(screen.min)
            .constrain(false)
            .sense(Sense::hover())
            .fade_in(false);
        ctx.memory_mut(|memory| memory.set_modal_layer(area.layer()));
        area.show(ctx, |ui| {
            let response = ui.allocate_rect(screen, Sense::CLICK | Sense::DRAG);
            ui.painter().rect_filled(screen, 0.0, self.theme.scrim());
            if response.clicked() || response.drag_started() {
                ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
            }
        });
    }

    /// The header (when asked for), the body and the footer, top down in
    /// `ui`. The body gets up to `height` points, or exactly that when
    /// `fixed`.
    fn parts<R>(
        &self,
        ui: &mut Ui,
        embedded: Option<Embedded>,
        height: f32,
        fixed: bool,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> Parts<R> {
        let theme = self.theme;
        let regular = touch_or(ui.ctx(), Density::Regular);
        regular.scope(ui, |ui| {
            let density = Density::of(ui);
            let margin = embedded.map_or(theme.dialog_margin(), |frame| frame.margin);
            let width = ui.available_width();
            let mut answer = None;
            let mut dragged = egui::Vec2::ZERO;
            ui.spacing_mut().item_spacing = vec2(theme.space(Space::P8), 0.0);
            if embedded.is_some() {
                // The title bar: DIALOG_TITLE_HEIGHT (36) high, the title
                // in Title at the body's margin, the close button square
                // at the right end.
                let pad = theme.space(Space::P4);
                let bar = title_bar_height(density, theme);
                let (_, whole) = ui.allocate_space(vec2(width, bar));
                let side = density.icon_button().min(bar);
                let row = Rect::from_center_size(whole.center(), vec2(whole.width(), side));
                let close = Rect::from_min_size(
                    pos2(row.right() - pad - side, row.top()),
                    vec2(side, side),
                );
                let room = if self.close_button {
                    close.left() - pad
                } else {
                    row.right() - margin
                } - (row.left() + margin);
                // The header is its title bar: dragging it moves the
                // dialog. The close button, drawn after, keeps its clicks.
                let grip = ui.interact(
                    Rect::from_min_max(
                        whole.min,
                        pos2(row.left() + margin + room.max(0.0), whole.bottom()),
                    ),
                    self.id.with("sue-dialog-grip"),
                    Sense::DRAG,
                );
                if grip.dragged() {
                    dragged = grip.drag_delta();
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                let title = one_line(ui, self.title, TextRole::Title, theme.text, room, theme);
                ui.painter().galley(
                    pos2(
                        super::snap(row.left() + margin),
                        super::cap_centered_top(row.center().y, TextRole::Title.size()),
                    ),
                    title,
                    theme.text,
                );
                if self.close_button
                    && close_button(ui, self.close_id(), close, &tr!("dialog-close"), theme)
                        .clicked()
                {
                    answer = Some(Answer::Cancel);
                }
                // A hairline parts the title bar from the body, whose
                // padding is the dialog margin (16) on every side.
                ui.painter().hline(
                    whole.x_range(),
                    super::snap(whole.bottom()) - super::hairline_width() / 2.0,
                    theme.hairline(),
                );
                ui.add_space(margin);
            } else {
                ui.add_space(margin);
            }
            let mut body_height = 0.0;
            let mut body_shown = 0.0;
            let inner = Frame::new()
                .inner_margin(Margin::symmetric(margin.round().clamp(0.0, 127.0) as i8, 0))
                .show(ui, |ui| {
                    // A vertical-only scroll area grows as wide as its
                    // widest child. Allow scrolling when a desktop form
                    // cannot wrap inside a touch screen or a narrow window.
                    // A horizontal bar takes space *inside* this height.
                    let height = height.max(0.0);
                    let offered = ui.available_width();
                    let touch = embedded.is_some() && density == Density::Touch;
                    let narrow_window = embedded.is_none() && width + 1. < self.width;
                    let scroll = if touch || narrow_window {
                        ui.set_max_height(height);
                        let scroll = ScrollArea::both()
                            .min_scrolled_width(0.0)
                            .min_scrolled_height(0.0);
                        if touch {
                            scroll.scroll_source(egui::scroll_area::ScrollSource::ALL)
                        } else {
                            scroll
                        }
                    } else {
                        // All of its room, not only what the area around
                        // it had the frame before: a body that is long, or
                        // grows, would stay cut.
                        ScrollArea::vertical().min_scrolled_height(height)
                    }
                    .auto_shrink([false, !fixed])
                    .id_salt(self.id.with("sue-dialog-body"))
                    .max_height(height);
                    // A body taller than its room says so: its scrollbar
                    // always shows (egui's own floats in on hover only),
                    // and it is shaded where it is cut. People did not
                    // notice that a dialog went on below.
                    let scroll_style = ui.spacing().scroll;
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                    let shown = scroll.show(ui, |ui| {
                        ui.spacing_mut().scroll = scroll_style;
                        ui.spacing_mut().item_spacing =
                            vec2(theme.space(Space::P8), theme.form_row_gap());
                        let result = body(ui);
                        if touch {
                            self.follow_focus(ui);
                        }
                        result
                    });
                    ui.spacing_mut().scroll = scroll_style;
                    body_height = shown.content_size.y;
                    if !touch && (width - self.width).abs() < 4.0 {
                        self.widen(ui.ctx(), shown.content_size.x - offered);
                    }
                    // The room it was offered; it took no more than it is.
                    let mut seen = shown.inner_rect;
                    if !fixed {
                        seen.max.y = seen.max.y.min(seen.top() + body_height);
                    }
                    body_shown = seen.height();
                    let hidden_above = shown.state.clamped_offset().y;
                    let hidden_below = shown.content_size.y - seen.height() - hidden_above;
                    let fade = theme.space(Space::P24).min(seen.height() / 3.0);
                    if hidden_above > 1.0 {
                        cut_fade(ui, seen, fade, true, theme.scrim());
                    }
                    if hidden_below > 1.0 {
                        cut_fade(ui, seen, fade, false, theme.scrim());
                    }
                    shown.inner
                })
                .inner;
            let mut buttons = Vec::new();
            if self.has_footer() {
                ui.add_space(embedded.map_or(theme.space(Space::P16), |frame| frame.footer_gap));
                let split = embedded.is_some_and(|frame| frame.split);
                let footer = Frame::new()
                    .inner_margin(Margin::symmetric(margin.round().clamp(0.0, 127.0) as i8, 0))
                    .show(ui, |ui| self.footer(ui, density, split))
                    .inner;
                answer = answer.or(footer.0);
                buttons = footer.1;
            }
            ui.add_space(margin);
            Parts {
                inner,
                answer,
                buttons,
                body_height,
                dragged,
                body_shown,
            }
        })
    }

    /// The on-screen keyboard can reduce the viewport *after* a field
    /// takes focus. Revisit that field when the screen changes, but never
    /// fight someone deliberately scrolling away from it.
    fn follow_focus(&self, ui: &Ui) {
        let screen = ui.ctx().content_rect();
        let key = self.id.with("sue-dialog-screen");
        let resized = ui.data_mut(|data| {
            let previous = data.get_temp::<Rect>(key);
            if previous != Some(screen) {
                data.insert_temp(key, screen);
            }
            previous.is_some_and(|before| before != screen)
        });
        if let Some(id) = ui.memory(|memory| memory.focused())
            && id != self.close_id()
            && !Answer::ORDER
                .iter()
                .any(|answer| id == self.button_id(*answer))
            && let Some(field) = ui.ctx().read_response(id)
            && field.layer_id == ui.layer_id()
            && (resized || field.gained_focus())
            && ui.min_rect().intersects(field.rect)
        {
            field.scroll_to_me(None);
        }
    }

    fn footer_labels(&self, ctx: &Context) -> Vec<(Answer, &str, f32)> {
        let theme = self.theme;
        let font = theme.text_font(TextRole::BodyStrong);
        Answer::ORDER
            .into_iter()
            .filter_map(|answer| {
                let label = self.label(answer)?;
                let text = ctx.fonts_mut(|fonts| {
                    fonts.layout(label.to_owned(), font.clone(), theme.text, f32::INFINITY)
                });
                let width = (text.size().x + super::BUTTON_PADDING * 2.0)
                    .max(super::BUTTON_MIN_WIDTH)
                    .ceil();
                Some((answer, label, width))
            })
            .collect()
    }

    fn footer_width(labels: &[(Answer, &str, f32)], gap: f32) -> f32 {
        labels.iter().map(|(_, _, width)| *width).sum::<f32>()
            + gap * labels.len().saturating_sub(1) as f32
    }

    /// The footer's buttons, in their one order. Returns the button
    /// pressed and where each was drawn.
    fn footer(
        &self,
        ui: &mut Ui,
        density: Density,
        split: bool,
    ) -> (Option<Answer>, Vec<(Answer, Rect)>) {
        let theme = self.theme;
        let height = density.control_height();
        let gap = theme.space(Space::P8);
        let labels = self.footer_labels(ui.ctx());
        let room = ui.available_width();
        let needed = Self::footer_width(&labels, gap);
        let mut places = Vec::with_capacity(labels.len());
        if split {
            // Two rows at most on touch. Preserve reading order, with
            // the last two answers together and Cancel last.
            let first = (labels.len() / 2).max(1);
            for row in [&labels[..first], &labels[first..]] {
                let (_, line) = ui.allocate_space(vec2(room, height));
                if row.len() == 1 {
                    places.push(line);
                } else {
                    let space = (room - gap).max(0.0);
                    let hand = height.min(space / 2.0);
                    let (a, b) = (row[0].2, row[1].2);
                    let left = if a + b <= space {
                        (space / 2.0).clamp(a, (space - b).max(a))
                    } else {
                        (space * a / (a + b)).clamp(hand, space - hand)
                    };
                    places.push(Rect::from_min_size(line.min, vec2(left, height)));
                    places.push(Rect::from_min_max(
                        pos2(line.left() + left + gap, line.top()),
                        line.max,
                    ));
                }
                if places.len() < labels.len() {
                    ui.add_space(gap);
                }
            }
        } else if needed <= room {
            // One row: the extra action at the leading edge, the others
            // together at the trailing one.
            let (_, row) = ui.allocate_space(vec2(room, height));
            let mut right = row.right();
            for (answer, _, width) in labels.iter().rev() {
                if *answer == Answer::Extra {
                    places.push(Rect::from_min_size(row.min, vec2(*width, height)));
                } else {
                    places.push(Rect::from_min_size(
                        pos2(right - width, row.top()),
                        vec2(*width, height),
                    ));
                    right -= width + gap;
                }
            }
            places.reverse();
        } else {
            // Too narrow for a row: one under the other, the accepting
            // button first and the extra action last.
            let count = labels.len() as f32;
            let (_, column) = ui.allocate_space(vec2(room, height * count + gap * (count - 1.0)));
            let mut top = column.top();
            let mut rows = vec![Rect::NOTHING; labels.len()];
            let extra_last = labels
                .iter()
                .enumerate()
                .filter(|(_, (answer, ..))| *answer != Answer::Extra)
                .chain(
                    labels
                        .iter()
                        .enumerate()
                        .filter(|(_, (answer, ..))| *answer == Answer::Extra),
                );
            for (index, _) in extra_last {
                rows[index] = Rect::from_min_size(pos2(column.left(), top), vec2(room, height));
                top += height + gap;
            }
            places = rows;
        }
        let mut pressed = None;
        let mut drawn = Vec::with_capacity(labels.len());
        for ((answer, label, _), place) in labels.iter().zip(places) {
            let (kind, enabled) = match answer {
                Answer::Accept if self.danger => (Kind::Danger, self.accept_enabled),
                Answer::Accept => (Kind::Primary, self.accept_enabled),
                _ => (Kind::Secondary, true),
            };
            let button = action_button(
                ui,
                self.button_id(*answer),
                place,
                label,
                kind,
                enabled,
                theme,
            );
            if button.clicked() && enabled {
                pressed = Some(*answer);
            }
            drawn.push((*answer, place));
        }
        (pressed, drawn)
    }

    /// Escape and Enter, when `listening` and nothing answered yet.
    fn keys(&self, ctx: &Context, listening: bool, answer: &mut Option<Answer>) {
        if answer.is_some() || !listening {
            return;
        }
        let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            *answer = Some(Answer::Cancel);
            return;
        }
        // A control that holds focus takes Enter itself; a one-line text
        // field has given focus up by now.
        let accepts = self.enter_accepts
            && !self.danger
            && self.accept.is_some()
            && self.accept_enabled
            && ctx.memory(|memory| memory.focused()).is_none();
        if accepts && pressed(Key::Enter) {
            *answer = Some(Answer::Accept);
        }
    }

    /// Gives keyboard focus to the dialog on the frame it appears, unless
    /// its body took it: to the button that accepts, or to Cancel when
    /// accepting destroys something.
    fn first_focus(&self, ui: &Ui) {
        let ctx = ui.ctx();
        let layer = ui.layer_id();
        let inside = ctx
            .memory(|memory| memory.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|response| response.layer_id == layer);
        if inside {
            return;
        }
        let accept = (self.accept.is_some() && self.accept_enabled).then_some(Answer::Accept);
        let cancel = self.cancel.is_some().then_some(Answer::Cancel);
        let first = if self.danger {
            cancel.or(accept)
        } else {
            accept.or(cancel)
        };
        let id = match first {
            Some(answer) => self.button_id(answer),
            None if self.close_button && !self.own_buttons => self.close_id(),
            None => return,
        };
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
}

/// Shades the top (`above`) or the bottom `fade` points of `seen`, a
/// scrolled body's room, with `shade`, deepest at the edge: the body
/// goes on under it that way. (A shade of black only: a fade to the
/// dialog's own fill came out as a gray band where it was half clear.)
fn cut_fade(ui: &Ui, seen: Rect, fade: f32, above: bool, shade: Color32) {
    // In bands, each a little more of the fill toward the cut edge.
    const BANDS: usize = 12;
    let painter = ui.painter().with_clip_rect(seen);
    let band = fade / BANDS as f32;
    for index in 0..BANDS {
        let cover = (index + 1) as f32 / BANDS as f32;
        let from = fade - band * (index + 1) as f32;
        let rect = if above {
            Rect::from_min_max(
                pos2(seen.left(), seen.top() + from),
                pos2(seen.right(), seen.top() + from + band),
            )
        } else {
            Rect::from_min_max(
                pos2(seen.left(), seen.bottom() - from - band),
                pos2(seen.right(), seen.bottom() - from),
            )
        };
        painter.rect_filled(rect, 0.0, shade.gamma_multiply(cover * cover));
    }
}

/// Where a dialog of `size` put at `at` stands in `screen`: its header
/// (`header` tall) always on it, so it can be moved back.
fn keep_in(at: Pos2, size: egui::Vec2, screen: Rect, header: f32) -> Pos2 {
    let grip = size.x.min(screen.width() / 4.0);
    pos2(
        at.x.min(screen.right() - grip)
            .max(screen.left() - size.x + grip),
        at.y.min(screen.bottom() - header).max(screen.top()),
    )
}

/// The grip at the bottom right corner of a resizable dialog drawn in the
/// window: how far it was dragged this frame.
fn resize_corner(ui: &mut Ui, id: Id, rect: Rect, theme: &Theme) -> egui::Vec2 {
    let side = Density::of(ui).min_hit() / 2.0;
    let corner = Rect::from_min_max(rect.max - egui::Vec2::splat(side), rect.max);
    let grip = ui.interact(corner, id.with("sue-dialog-resize"), Sense::DRAG);
    if grip.hovered() || grip.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    // Two short diagonal lines, as a window's size grip.
    let inset = theme.space(Space::P4).max(1.0);
    let tip = rect.max - egui::Vec2::splat(inset + theme.corner(Radius::Xl).se as f32 / 3.0);
    let stroke = Stroke::new(theme.border_width.max(1.0), theme.text_muted());
    for reach in [side / 2.0, side / 4.0] {
        ui.painter()
            .line_segment([tip - vec2(reach, 0.0), tip - vec2(0.0, reach)], stroke);
    }
    if grip.dragged() {
        grip.drag_delta()
    } else {
        egui::Vec2::ZERO
    }
}

/// What is known of a dialog's own window while it is open.
#[derive(Clone, Copy, PartialEq)]
struct Placed {
    /// Where it is, on the screen.
    at: Pos2,
    /// How tall its body turned out.
    body_height: f32,
    /// The size last asked of the window.
    asked: egui::Vec2,
    /// The frame that size was asked in.
    asked_at: u32,
    /// Someone resized it: its size is theirs from then on.
    user_sized: bool,
    /// How many frames it has been shown.
    frames: u32,
    /// It was put around the parent's middle at its real size (or never
    /// needs to be).
    centered: bool,
    /// The pass of egui it was last shown in.
    pass: u64,
}

/// Where a dialog of `size` last put at `at` opens now: kept to the
/// screens around the window that shows it (`parent`), each `monitor`
/// big as far as Sue can tell, with at least a grip of its title bar on
/// one.
fn on_screen(at: Pos2, size: egui::Vec2, parent: Rect, monitor: Option<egui::Vec2>) -> Pos2 {
    let Some(monitor) = monitor else {
        return at;
    };
    let reach = parent.expand2(monitor);
    let grip = size.x.min(size.y).min(reach.width() / 4.0);
    pos2(
        at.x.min(reach.right() - grip)
            .max(reach.left() - size.x + grip),
        at.y.min(reach.bottom() - grip).max(reach.top()),
    )
}

/// The touch density on a touch layout, else `other`.
/// How tall a dialog's title bar is: [`DIALOG_TITLE_HEIGHT`] (36), or
/// on touch a finger-sized close button with a little room around it.
///
/// [`DIALOG_TITLE_HEIGHT`]: super::DIALOG_TITLE_HEIGHT
fn title_bar_height(density: Density, theme: &Theme) -> f32 {
    if density == Density::Touch {
        density.icon_button() + theme.space(Space::P4) * 2.0
    } else {
        super::DIALOG_TITLE_HEIGHT
    }
}

fn touch_or(ctx: &Context, other: Density) -> Density {
    if crate::widgets::is_touch(ctx) {
        Density::Touch
    } else {
        other
    }
}

/// `text` on one line of `role`, cut short with an ellipsis to fit
/// `room`.
fn one_line(
    ui: &Ui,
    text: &str,
    role: TextRole,
    color: Color32,
    room: f32,
    theme: &Theme,
) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), theme.text_font(role), color);
    job.wrap.max_width = room.max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// What [`entered`] remembers of something on screen.
#[derive(Clone, Copy)]
struct Shown {
    /// The frame it was last drawn in.
    frame: u64,
    /// The frame it appeared in.
    first: u64,
}

/// How many frames egui takes to size a new area and stand it in place.
const SETTLE_FRAMES: u64 = 3;

/// Follows something that is drawn every frame while it is open.
/// Returns whether it appeared in this frame, and whether egui has had
/// the frames it needs to size it and stand it in its place.
fn entered(ctx: &Context, id: Id) -> (bool, bool) {
    let id = id.with("sue-entered");
    let frame = ctx.cumulative_frame_nr();
    let known: Option<Shown> = ctx.data(|data| data.get_temp(id));
    let appeared = known.is_none_or(|known| frame > known.frame + 1);
    let first = match known {
        Some(known) if !appeared => known.first,
        _ => frame,
    };
    ctx.data_mut(|data| data.insert_temp(id, Shown { frame, first }));
    (appeared, frame >= first + SETTLE_FRAMES)
}

/// A footer button at `rect`: the accepting one filled with the text
/// color, the others quiet with an outline.
fn action_button(
    ui: &Ui,
    id: Id,
    rect: Rect,
    label: &str,
    kind: Kind,
    enabled: bool,
    theme: &Theme,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let radius = theme.radius(Radius::Md);
    let surface = theme.surface(1);
    let lit = if enabled && response.hovered() {
        1.0
    } else {
        0.0
    };
    let down = enabled && response.is_pointer_button_down_on();
    let (fill, edge, text) = match kind {
        _ if !enabled => (
            theme.surface(2),
            Stroke::NONE,
            theme.text_disabled(theme.surface(2)),
        ),
        Kind::Primary | Kind::Danger => {
            // The text color (or the danger color) as the fill, and as
            // the text whichever of the page and text colors reads best
            // on it: the strongest thing in a monochrome dialog. Hover
            // and press take it a step toward the panel.
            let base = if kind == Kind::Danger {
                theme.danger()
            } else {
                theme.text
            };
            let step = if down { 0.28 } else { 0.14 * lit };
            let fill = base.lerp_to_gamma(surface, step);
            let text = if contrast(theme.void, base) >= contrast(theme.text, base) {
                theme.void
            } else {
                theme.text
            };
            (fill, Stroke::NONE, text)
        }
        Kind::Secondary => {
            let fill = if down {
                theme.fill_pressed()
            } else {
                theme.surface(2).lerp_to_gamma(theme.fill_hover(), lit)
            };
            (
                fill,
                Stroke::new(theme.border_width, theme.border_strong_on(surface)),
                theme.text,
            )
        }
    };
    let painter = ui.painter();
    painter.rect(rect, radius, fill, edge, StrokeKind::Inside);
    let galley = one_line(
        ui,
        label,
        TextRole::Body,
        text,
        rect.width() - theme.space(Space::P8) * 2.0,
        theme,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, text);
    focus_ring(ui, &response, radius, theme);
    response
}

/// Asks one question: `dialog` (its title and buttons; OK and Cancel
/// when it names none) around the glyph of `tone` and `message`. Returns
/// the answer in the frame it is given.
pub fn confirm(ctx: &Context, dialog: Dialog<'_>, tone: Tone, message: &str) -> Option<Answer> {
    let theme = dialog.theme;
    let dialog = if dialog.has_footer() {
        dialog
    } else {
        dialog.ok_cancel()
    };
    dialog
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                let side = theme.space(Space::P32);
                let (mark, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                tone.paint(ui.painter(), mark, theme);
                ui.add_space(theme.space(Space::P8));
                ui.vertical(|ui| {
                    // The first line sits level with the middle of the
                    // glyph.
                    let line = theme.text_size(TextRole::Body);
                    ui.add_space(((side - line) / 2.0 - 2.0).max(0.0));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(message)
                                .font(theme.text_font(TextRole::Body))
                                .color(theme.text),
                        )
                        .wrap(),
                    );
                });
            });
        })
        .answer
}

/// A sheet: a panel that rises from the bottom edge over a scrim. Drag
/// its top down, click beside it or press Escape to send it away.
#[derive(Clone, Debug)]
#[must_use = "a sheet does nothing until it is shown"]
pub struct Sheet<'a> {
    id: Id,
    title: &'a str,
    theme: &'a Theme,
    max_width: f32,
    touch_header: bool,
    large_header: bool,
    palette_height: Option<f32>,
    adjust: Option<(bool, bool)>,
}

/// What showing a sheet gave.
#[derive(Clone, Debug)]
pub struct SheetResponse<R> {
    /// What the body returned.
    pub inner: R,
    /// The sheet was sent away and has slid out: stop showing it.
    pub dismissed: bool,
    /// Where the sheet was drawn.
    pub rect: Rect,
    /// Where its top can be grabbed to drag it.
    pub grip: Rect,
    /// The title's resize button or an upward/downward drag was used.
    pub toggle_expansion: bool,
}

/// What a sheet remembers between frames.
#[derive(Clone, Copy)]
struct SheetState {
    /// How far down it is dragged.
    offset: f32,
    /// How tall it was drawn last.
    height: f32,
}

impl<'a> Sheet<'a> {
    /// A sheet named by `salt` with `title` (which may be empty).
    pub fn new(salt: impl egui::AsIdSalt, title: &'a str, theme: &'a Theme) -> Self {
        Self {
            id: Id::unique("sue-sheet").with(salt),
            title,
            theme,
            max_width: SHEET_WIDTH,
            touch_header: false,
            large_header: false,
            palette_height: None,
            adjust: None,
        }
    }

    /// How wide it gets on a wide screen. On a narrow one it spans the
    /// screen.
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = width;
        self
    }

    /// Put a finger-sized Close button beside the title and combine
    /// title and drag grip into a single row. Other sheets keep their
    /// usual margins and height limit.
    pub fn touch_header(mut self) -> Self {
        self.touch_header = true;
        self
    }

    /// Use larger touch controls, named actions and a tappable drag handle.
    /// A tap on the heading changes size only on an expandable sheet.
    pub fn large_touch_header(mut self) -> Self {
        self.large_header = true;
        self.touch_header()
    }

    /// Give a palette which scrolls its own contents a bounded body of
    /// up to `height` points. The sheet does not add a second scroller.
    pub fn palette_height(mut self, height: f32) -> Self {
        self.palette_height = Some(height.max(0.0));
        self
    }

    /// Offer a compact and an expanded size for a palette. The caller
    /// retains its current choice and decides the room it needs. On a wide
    /// display, tuck the compact palette against the right side.
    pub fn expandable(mut self, expanded: bool, landscape: bool) -> Self {
        self.adjust = Some((expanded, landscape));
        self
    }

    /// Draws the sheet for this frame.
    pub fn show<R>(self, ctx: &Context, body: impl FnOnce(&mut Ui) -> R) -> SheetResponse<R> {
        let theme = self.theme;
        let screen = ctx.content_rect();
        let (appeared, _) = entered(ctx, self.id);
        let memory = self.id.with("sue-sheet-state");
        let mut state = ctx
            .data(|data| data.get_temp::<SheetState>(memory))
            .filter(|_| !appeared)
            .unwrap_or(SheetState {
                offset: 0.0,
                height: 0.0,
            });

        let (expanded, side) = self.adjust.unwrap_or_default();
        let beside = side && !expanded;
        let mut toggle_expansion = false;
        // The drag can also request the next size. Keep the bottom
        // attached to the screen when pulling up to expand.
        let down = state.offset.max(0.);
        let there = if state.height > 0.0 {
            (1.0 - down / state.height).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let area = Area::new(self.id)
            .kind(UiKind::Modal)
            .order(Layer::Dialog.order())
            .anchor(
                if beside {
                    Align2::RIGHT_BOTTOM
                } else {
                    Align2::CENTER_BOTTOM
                },
                vec2(0.0, down),
            )
            .constrain(false)
            .sense(Sense::hover())
            .interactable(true)
            .fade_in(false)
            .accessible_name(self.title);
        let top = ctx.memory_mut(|memory| {
            memory.set_modal_layer(area.layer());
            memory.top_modal_layer() == Some(area.layer())
        }) || appeared;
        let popup_open = egui::Popup::is_any_open(ctx);
        let density = touch_or(ctx, Density::Regular);
        let width = self.max_width.min(screen.width());
        let round = theme.corner(Radius::Xl);
        let frame = Frame::new()
            .fill(theme.surface(1))
            .stroke(theme.hairline())
            .corner_radius(CornerRadius {
                nw: round.nw,
                ne: round.ne,
                sw: 0,
                se: 0,
            })
            .shadow(theme.elevation(Elevation::Modal));
        let margin = if self.touch_header {
            theme.space(Space::P8)
        } else {
            theme.dialog_margin()
        };
        let grip_height = theme.space(if self.large_header {
            Space::P12
        } else if self.touch_header {
            Space::P8
        } else {
            Space::P24
        });
        let title_height = if self.large_header {
            theme.space(Space::P48)
        } else if self.touch_header {
            Density::Touch.control_height()
        } else if self.title.is_empty() {
            0.0
        } else {
            density.control_height()
        };
        let limit = if beside {
            screen.height() - frame.stroke.width * 2.
        } else if self.touch_header {
            (screen.height() - theme.space(Space::P16)).min(screen.height() * 0.94)
                - frame.stroke.width * 2.0
        } else {
            screen.height() * 0.85
        };
        let room = (limit - grip_height - title_height - margin).max(0.0);
        let mut leave = false;
        let shown_area = area.show(ctx, |ui| {
            let mut scrim = ui.new_child(
                UiBuilder::new()
                    .sense(Sense::CLICK | Sense::DRAG)
                    .max_rect(screen),
            );
            scrim.set_min_size(screen.size());
            ui.painter().rect_filled(
                screen,
                0.0,
                theme.scrim().gamma_multiply(
                    there
                        * if self.adjust.is_some() && !expanded {
                            0.18
                        } else {
                            1.
                        },
                ),
            );
            leave |= scrim.response().clicked();
            let panel =
                ui.scope_builder(UiBuilder::new().sense(Sense::CLICK | Sense::DRAG), |ui| {
                    frame
                        .show(ui, |ui| {
                            // The outline is part of the width: a sheet
                            // as wide as a phone ends at its edges.
                            let width = width - frame.stroke.width * 2.0;
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing = vec2(theme.space(Space::P8), 0.0);
                            let (_, top) =
                                ui.allocate_space(vec2(width, grip_height + title_height));
                            let mut drag = top;
                            if self.touch_header {
                                let side = if self.large_header {
                                    title_height
                                } else {
                                    Density::Touch.icon_button()
                                }
                                .min(top.width());
                                let close = Rect::from_min_size(
                                    pos2(top.right() - side, top.bottom() - side),
                                    vec2(side, side),
                                );
                                drag.max.x = close.left();
                                if self.adjust.is_some() && drag.width() > side * 2. {
                                    let mut button = close.translate(vec2(-side, 0.));
                                    if self.large_header && top.width() >= 280. {
                                        button.min.x -= theme.space(Space::P16);
                                    }
                                    drag.max.x = button.left();
                                    let (symbol, label) = if expanded {
                                        (crate::icons::Icon::ChevronDown, tr!("sheet-reduce"))
                                    } else {
                                        (crate::icons::Icon::ChevronUp, tr!("sheet-enlarge"))
                                    };
                                    let resize = super::icon_button(
                                        self.id.with("sheet-adjust"),
                                        symbol,
                                        &label,
                                    );
                                    toggle_expansion = if self.large_header {
                                        let caption = if expanded {
                                            tr!("sheet-small")
                                        } else {
                                            tr!("sheet-large")
                                        };
                                        resize
                                            .min_icon_size(theme.space(Space::P24))
                                            .strong_caption(&caption)
                                            .show_at(ui, button, theme)
                                    } else {
                                        resize.show_at(ui, button, theme)
                                    }
                                    .clicked();
                                }
                                leave |= if self.large_header {
                                    let label = tr!("dialog-close");
                                    super::icon_button(
                                        self.id.with("sue-sheet-close"),
                                        crate::icons::Icon::Close,
                                        &label,
                                    )
                                    .min_icon_size(theme.space(Space::P24))
                                    .strong_caption(&label)
                                    .show_at(ui, close, theme)
                                } else {
                                    close_button(
                                        ui,
                                        self.id.with("sue-sheet-close"),
                                        close,
                                        &tr!("dialog-close"),
                                        theme,
                                    )
                                }
                                .clicked();
                            }
                            let tappable = self.large_header && self.adjust.is_some();
                            let sense = if tappable {
                                Sense::click_and_drag()
                            } else {
                                Sense::DRAG
                            };
                            let grip = ui.interact(drag, self.id.with("sue-sheet-grip"), sense);
                            if self.large_header && !self.title.is_empty() {
                                grip.widget_info(|| {
                                    WidgetInfo::labeled(
                                        if tappable { Role::Button } else { Role::Label },
                                        true,
                                        self.title,
                                    )
                                });
                            }
                            if tappable && !popup_open && grip.clicked() {
                                toggle_expansion = true;
                            }
                            let bar = Rect::from_center_size(
                                pos2(top.center().x, top.top() + grip_height / 2.0),
                                vec2(
                                    if self.large_header {
                                        theme.space(Space::P32) * 2.
                                    } else {
                                        theme.space(Space::P48)
                                    },
                                    theme.space(Space::P4),
                                ),
                            );
                            ui.painter().rect_filled(
                                bar,
                                theme.radius(Radius::Md),
                                theme.border_strong_on(theme.surface(1)),
                            );
                            if !self.title.is_empty() {
                                let title = one_line(
                                    ui,
                                    self.title,
                                    if self.large_header {
                                        TextRole::Heading
                                    } else {
                                        TextRole::Title
                                    },
                                    theme.text,
                                    (drag.width() - margin * 2.0).max(0.0),
                                    theme,
                                );
                                let row = Rect::from_min_max(
                                    pos2(top.left(), top.top() + grip_height),
                                    top.max,
                                );
                                ui.painter().galley(
                                    pos2(
                                        row.left() + margin,
                                        row.center().y - title.size().y / 2.0,
                                    ),
                                    title,
                                    theme.text,
                                );
                            }
                            let inner = Frame::new()
                                .inner_margin(Margin::symmetric(
                                    margin.round().clamp(0.0, 127.0) as i8,
                                    0,
                                ))
                                .show(ui, |ui| {
                                    if let Some(height) = self.palette_height {
                                        let (_, rect) = ui.allocate_space(vec2(
                                            ui.available_width(),
                                            height.min(room),
                                        ));
                                        let mut inner =
                                            ui.new_child(UiBuilder::new().max_rect(rect));
                                        inner.set_clip_rect(rect.intersect(ui.clip_rect()));
                                        inner.spacing_mut().item_spacing =
                                            vec2(theme.space(Space::P8), theme.form_row_gap());
                                        return body(&mut inner);
                                    }
                                    ScrollArea::vertical()
                                        .id_salt(self.id.with("sue-sheet-body"))
                                        .max_height(room)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.spacing_mut().item_spacing =
                                                vec2(theme.space(Space::P8), theme.form_row_gap());
                                            body(ui)
                                        })
                                        .inner
                                })
                                .inner;
                            ui.add_space(margin);
                            (inner, grip)
                        })
                        .inner
                });
            (panel.inner, panel.response.rect)
        });
        let ((inner, grip), rect) = shown_area.inner;
        state.height = rect.height();

        // The drag, Escape and the scrim. Let go too early, it is back in
        // place at once.
        if grip.dragged() {
            let min = if self.adjust.is_some() && !expanded {
                -state.height
            } else {
                0.
            };
            state.offset = (state.offset + grip.drag_delta().y).max(min);
        }
        if grip.drag_stopped() {
            let speed = ctx.input(|input| input.pointer.velocity().y);
            if self.adjust.is_some()
                && ((!expanded && state.offset < -32.) || (expanded && state.offset > 36.))
            {
                toggle_expansion = true;
                state.offset = 0.;
            } else if state.offset > state.height * SHEET_LEAVES || speed > SHEET_FLICK {
                leave = true;
            } else {
                state.offset = 0.0;
            }
        }
        if top
            && !popup_open
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            leave = true;
        }
        let dismissed = leave;
        if dismissed {
            ctx.data_mut(|data| data.remove::<SheetState>(memory));
        } else {
            ctx.data_mut(|data| data.insert_temp(memory, state));
        }
        SheetResponse {
            inner,
            dismissed,
            rect,
            grip: grip.rect,
            toggle_expansion,
        }
    }
}

/// A form's label as it is shown: without the colon some labels end
/// with (the column says what is a label).
fn bare_label(label: &str) -> &str {
    label.trim_end_matches([':', '\u{FF1A}', ' '])
}

/// One row of a form: `label` in a column `label_width` wide, then the
/// control `add` draws, on one line and level with each other. The
/// response is the label's, for
/// [`labelled_by`](egui::Response::labelled_by).
pub fn form_row<R>(
    ui: &mut Ui,
    label: &str,
    label_width: f32,
    theme: &Theme,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let label = bare_label(label);
    let height = Density::of(ui).control_height();
    let font = theme.text_font(TextRole::Body);
    let font_size = font.size;
    let color = theme.text_muted();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
        let text = ui
            .painter()
            .layout(label.to_owned(), font, color, label_width);
        let (rect, response) =
            ui.allocate_exact_size(vec2(label_width, height.max(text.size().y)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        // One line of label shares the control's middle by its capitals;
        // a label that wraps stands centered as a block.
        let top = if text.rows.len() <= 1 {
            super::cap_centered_top(rect.center().y, font_size)
        } else {
            rect.center().y - text.size().y / 2.0
        };
        ui.painter().galley(pos2(rect.left(), top), text, color);
        ui.add_space(theme.label_gap() - theme.space(Space::P8));
        ui.set_min_height(height);
        InnerResponse::new(add(ui), response)
    })
    .inner
}

/// The rows of a [`form_grid`].
pub struct FormGrid<'u, 't> {
    ui: &'u mut Ui,
    theme: &'t Theme,
    /// The width of the label column this frame.
    label_width: f32,
    /// The widest label met this frame.
    widest: f32,
    /// Labels stand over their controls: the form is too narrow for two
    /// columns.
    stacked: bool,
}

impl FormGrid<'_, '_> {
    /// A row: `label`, then the control `add` draws. The response is the
    /// label's.
    pub fn row<R>(&mut self, label: &str, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        let label = bare_label(label);
        let theme = self.theme;
        let font = theme.text_font(TextRole::Body);
        let natural = self
            .ui
            .painter()
            .layout_no_wrap(label.to_owned(), font.clone(), theme.text_muted())
            .size()
            .x;
        self.widest = self.widest.max(natural.ceil());
        if !self.stacked {
            return form_row(self.ui, label, self.label_width, theme, add);
        }
        let height = Density::of(self.ui).control_height();
        self.ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
                let response = ui.add(
                    egui::Label::new(
                        egui::RichText::new(label)
                            .font(font)
                            .color(theme.text_muted()),
                    )
                    .wrap(),
                );
                let inner = ui
                    .horizontal(|ui| {
                        ui.set_min_height(height);
                        add(ui)
                    })
                    .inner;
                InnerResponse::new(inner, response)
            })
            .inner
    }

    /// A row without a label, its control in the control column: a check
    /// box, a note.
    pub fn wide<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        if self.stacked {
            return self.ui.horizontal(add).inner;
        }
        form_row(self.ui, "", self.label_width, self.theme, add).inner
    }

    /// A heading over the rows that follow, with a hairline to its
    /// right.
    pub fn section(&mut self, title: &str) {
        let theme = self.theme;
        let ui = &mut *self.ui;
        if ui.min_rect().height() > 0.0 {
            ui.add_space(theme.space(Space::P8));
        }
        let text = ui.painter().layout_no_wrap(
            title.to_owned(),
            theme.text_font(TextRole::BodyStrong),
            theme.text,
        );
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), text.size().y), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
        let line = rect.left() + text.size().x + theme.space(Space::P8);
        ui.painter().galley(rect.min, text, theme.text);
        if line < rect.right() {
            ui.painter()
                .hline(line..=rect.right(), rect.center().y, theme.hairline());
        }
    }

    /// A heading that folds the rows after it away: a chevron and
    /// `title`, with a hairline to its right. A click (or Space and
    /// Enter while it holds the focus) flips `open`; the caller draws the
    /// rows only while it is open. Returns whether it flipped.
    pub fn disclosure(&mut self, title: &str, open: &mut bool) -> bool {
        let theme = self.theme;
        let ui = &mut *self.ui;
        let density = Density::of(ui);
        let font = theme.text_font(TextRole::BodyStrong);
        let text = ui
            .painter()
            .layout_no_wrap(title.to_owned(), font.clone(), theme.text);
        let icon = density.icon();
        let gap = theme.space(Space::P4);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), density.control_height()),
            Sense::click(),
        );
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, *open, title));
        let hot = response.hovered() || response.has_focus();
        let color = if hot { theme.text } else { theme.text_muted() };
        let chevron = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - icon / 2.0),
            vec2(icon, icon),
        );
        crate::icons::paint(
            ui.painter(),
            super::snap_rect(chevron),
            if *open {
                crate::icons::Icon::ChevronDown
            } else {
                crate::icons::Icon::ChevronRight
            },
            color,
        );
        let left = chevron.right() + gap;
        let top = super::cap_centered_top(rect.center().y, font.size);
        let line = left + text.size().x + theme.space(Space::P8);
        ui.painter().galley(pos2(left, top), text, theme.text);
        if line < rect.right() {
            ui.painter()
                .hline(line..=rect.right(), rect.center().y, theme.hairline());
        }
        focus_ring(ui, &response, theme.radius(Radius::Md), theme);
        let flipped = response.clicked();
        if flipped {
            *open = !*open;
        }
        flipped
    }

    /// The `Ui` the rows are drawn in, for anything that spans both
    /// columns.
    pub fn ui(&mut self) -> &mut Ui {
        self.ui
    }
}

/// A form: rows of a label and a control, the labels in one column as
/// wide as the widest of them. Where the room is too narrow for two
/// columns, each label stands over its control. `salt` names the form
/// among those of the same `ui`.
pub fn form_grid<R>(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    theme: &Theme,
    add: impl FnOnce(&mut FormGrid<'_, '_>) -> R,
) -> R {
    let memory = ui.scope_id().with(("sue-form", Id::unique(salt)));
    let known: Option<f32> = ui.data(|data| data.get_temp(memory));
    let room = ui.available_width();
    // A label column is as wide as the longest label, at most
    // FORM_LABEL_MAX_WIDTH (160) and 45 percent of the form: longer
    // labels wrap.
    let label_width = known
        .unwrap_or(0.0)
        .min(super::FORM_LABEL_MAX_WIDTH)
        .min(room * 0.45);
    // A control needs 160 points beside its label: a number box and
    // its unit, or a short dropdown.
    let control_room = theme.space(Space::P8) * 20.0;
    let stacked = known.is_some_and(|_| room - label_width - theme.label_gap() < control_room);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = theme.form_row_gap();
        let mut form = FormGrid {
            ui,
            theme,
            label_width,
            widest: 0.0,
            stacked,
        };
        let inner = add(&mut form);
        let widest = form.widest;
        if known != Some(widest) {
            // The labels changed (or this is the first frame): lay the
            // form out again with the column they need.
            ui.data_mut(|data| data.insert_temp(memory, widest));
            ui.ctx().request_discard("sue form labels");
        }
        inner
    })
    .inner
}

pub mod places;

#[cfg(test)]
mod compact_tests;

#[cfg(test)]
pub(super) mod tests;
