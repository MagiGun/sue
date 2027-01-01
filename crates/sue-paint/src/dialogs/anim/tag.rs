//! Timeline, Timeline Label, Tag: a named run of frames, such as Idle or
//! Walk, that exports can be made of and sprite sheets and Aseprite files
//! carry.

use sue_core::{Arena, EntityId};
use sue_io::ase::Play;

use super::*;
use crate::anim::{
    self,
    tags::{self, Tag},
};
use crate::dialogs::Dialog;

/// The colors new tags get in turn.
const COLORS: [[u8; 3]; 6] = [
    [92, 142, 220],
    [214, 92, 84],
    [96, 176, 104],
    [222, 168, 64],
    [160, 108, 208],
    [72, 176, 184],
];

/// The tag being made or changed.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    /// Which tag it is, `None` for a new one.
    index: Option<usize>,
    /// Its frames are counted from 0.
    tag: Tag,
    /// How many frames the timeline has.
    length: u32,
}

impl Form {
    pub fn title(&self) -> String {
        if self.index.is_some() {
            tr!("tag-edit")
        } else {
            tr!("tag-new")
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let mut outcome = Outcome::Open;
        let mut entered = false;
        let (tag, length) = (&mut self.tag, self.length);
        wm_ui::form_grid(ui, "anim-tag-form", theme, |grid| {
            grid.row(&tr!("name"), |ui| {
                let field = wm_ui::text_field("anim-tag-name", &mut tag.name).show(ui, theme);
                entered = name_field_keys(ui, &field);
            });
            let (mut from, mut to) = (tag.from + 1, tag.to + 1);
            grid.row(&tr!("export-range-from"), |ui| {
                if whole(ui, "anim-tag-from", &mut from, 1..=length, "", theme) {
                    to = to.max(from);
                }
            });
            grid.row(&tr!("export-range-to"), |ui| {
                if whole(ui, "anim-tag-to", &mut to, 1..=length, "", theme) {
                    from = from.min(to);
                }
            });
            (tag.from, tag.to) = (from.max(1) - 1, to.max(1) - 1);
            grid.row(&tr!("tag-play"), |ui| {
                let ways = [
                    tr!("tag-forward"),
                    tr!("tag-reverse"),
                    tr!("tag-ping-pong"),
                    tr!("tag-ping-pong-reverse"),
                ];
                let now = Play::ALL.iter().position(|way| *way == tag.play);
                let mut now = now.unwrap_or_default();
                if wm_ui::dropdown("anim-tag-play", &mut now, &ways)
                    .show(ui, theme)
                    .changed()
                {
                    tag.play = Play::ALL.get(now).copied().unwrap_or_default();
                }
            });
            grid.row(&tr!("tag-repeat"), |ui| {
                let mut times = u32::from(tag.repeat);
                if whole(ui, "anim-tag-repeat", &mut times, 0..=65_535, "", theme) {
                    tag.repeat = u16::try_from(times).unwrap_or(u16::MAX);
                }
            });
            grid.row(&tr!("color"), |ui| {
                let [r, g, b] = tag.color;
                let mut rgba = [r, g, b, 255];
                if sue_wm::color_button(ui, "anim-tag-color", &mut rgba, false, theme).changed {
                    tag.color = [rgba[0], rgba[1], rgba[2]];
                }
            });
        });
        help(ui, &tr!("tag-help"), theme);
        ok_cancel(ui, &mut outcome);
        if entered { Outcome::Ok } else { outcome }
    }

    pub fn apply(self, _: &mut SuePaint, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let mut list = tags::tags(arena, self.picture);
        let named = !self.tag.name.trim().is_empty();
        let label = match self.index {
            Some(index) if index < list.len() => {
                if named {
                    list[index] = self.tag;
                    tr!("tag-edit")
                } else {
                    list.remove(index);
                    tr!("tag-delete")
                }
            }
            _ if named => {
                list.push(self.tag);
                tr!("tag-new")
            }
            _ => return,
        };
        if let Some(edit) = tags::set(arena, self.picture, &list, &label) {
            SuePaint::apply(cx, edit);
        }
    }
}

/// Which of `tags` a click on `frame` means: the shortest over it.
fn over(tags: &[Tag], frame: u32) -> Option<usize> {
    let found = tags.iter().enumerate();
    found
        .filter(|(_, tag)| (tag.from..=tag.to).contains(&frame))
        .min_by_key(|(_, tag)| tag.to - tag.from)
        .map(|(index, _)| index)
}

impl SuePaint {
    /// Asks for a tag over the frames picked, or changes the one that is
    /// there or at the frame shown.
    pub(crate) fn ask_tag(&mut self, cx: &mut AppletContext<'_>) {
        if !self.ask_tag_of(&cx.world.arena) {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
        }
    }

    /// [`Self::ask_tag`], where only the document is at hand. Answers
    /// whether there is a timeline to ask about.
    pub(crate) fn ask_tag_of(&mut self, arena: &sue_core::Arena) -> bool {
        let Some((picture, sequence, length)) = self.timeline_here(arena) else {
            return false;
        };
        let list = tags::of(&sequence);
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let picked = self.picked_frames(arena, picture);
        let index = match picked {
            Some((from, to)) => list.iter().position(|tag| (tag.from, tag.to) == (from, to)),
            None => over(&list, frame),
        };
        let tag = index.map_or_else(
            || {
                let (from, to) = picked.unwrap_or((frame, length.max(1) - 1));
                Tag {
                    from,
                    to,
                    color: COLORS[list.len() % COLORS.len()],
                    ..Tag::default()
                }
            },
            |index| list[index].clone(),
        );
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Tag(Form {
            picture,
            index,
            tag,
            length: length.max(1),
        }))));
        true
    }

    /// The frames picked on the timeline, when they are more than one.
    fn picked_frames(&self, arena: &Arena, picture: EntityId) -> Option<(u32, u32)> {
        let here = self.anim_ui.selection_picture == Some(picture);
        let selection = self.anim_ui.selection.as_ref().filter(|_| here)?;
        let end = selection.end.min(anim::length(arena, picture));
        (end > selection.start + 1).then(|| (selection.start, end - 1))
    }
}
