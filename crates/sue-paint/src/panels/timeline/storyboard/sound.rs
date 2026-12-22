//! The storyboard owns only its own transport clip. Pausing, dismissing
//! the dialog or leaving the page releases the clip and any queued sound.

use super::*;
use std::sync::Arc;
use sue_wm::{Clip, ClipSource};

const OWNER: &str = "sue-paint-storyboard";

#[derive(Clone, Debug, Default)]
pub(super) struct Preview {
    started: Option<(f64, u32)>,
    audible: bool,
}

fn ours(cx: &AppletContext<'_>) -> bool {
    cx.transport.clip().is_some_and(|clip| clip.owner == OWNER)
}

fn stop(cx: &mut AppletContext<'_>) {
    if ours(cx) {
        cx.transport.stop(cx.audio.as_deref_mut());
    }
}

impl SuePaint {
    fn board_form(&mut self) -> Option<&mut Form> {
        let Dialog::Anim(dialog) = self.dialog.as_mut()? else {
            return None;
        };
        let AnimDialog::Board(form) = dialog.as_mut() else {
            return None;
        };
        Some(form)
    }

    pub(crate) fn pause_storyboard(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(form) = self.board_form() {
            form.playing = None;
            form.preview = Preview::default();
        }
        stop(cx);
    }

    pub(crate) fn check_storyboard_owner(&mut self, cx: &mut AppletContext<'_>) {
        let picture = self.picture();
        let Some(form) = self.board_form() else {
            stop(cx);
            return;
        };
        let owner = form.board.picture();
        if picture != Some(owner) || cx.world.arena.get_by_id(owner).is_err() {
            form.playing = None;
            form.preview = Preview::default();
            form.error = Some(tr!("board-changed"));
            stop(cx);
        }
    }

    pub(crate) fn sync_storyboard_sound(&mut self, cx: &mut AppletContext<'_>) {
        let picture = self.picture();
        let Some(form) = self.board_form() else {
            stop(cx);
            return;
        };
        if picture != Some(form.board.picture())
            || form.playing.is_none()
            || !form.sound
            || !form.has_sound
        {
            form.preview = Preview::default();
            stop(cx);
            return;
        }
        form.sync_sound(cx);
    }
}

impl Form {
    fn sync_sound(&mut self, cx: &mut AppletContext<'_>) {
        let first = anim::audio::sample_at(self.time(), self.board.rate());
        if self.preview.started == self.playing {
            if !self.preview.audible {
                return;
            }
            if !ours(cx) {
                // Another studio took the transport.
                self.playing = None;
                self.preview = Preview::default();
            } else if cx.audio.is_some()
                && (cx.transport.position() - first as f64).abs()
                    > f64::from(anim::MIX_RATE) / 10.0
                        + anim::audio::sample_at(1, self.board.rate()) as f64
            {
                cx.transport.seek(first as f64, cx.audio.as_deref_mut());
            }
            return;
        }
        let Some(score) = self.board.score(&cx.world.arena) else {
            self.preview = Preview {
                started: self.playing,
                ..Default::default()
            };
            stop(cx);
            return;
        };
        let Ok(end) = usize::try_from(score.samples()) else {
            self.error = Some(tr!("board-audio-error"));
            self.playing = None;
            self.preview = Preview::default();
            stop(cx);
            return;
        };
        if first >= end as u64 {
            self.playing = None;
            self.preview = Preview::default();
            stop(cx);
            return;
        }
        // One stream keeps the ring continuous across long sequences,
        // edits between panels and changes of direction.
        cx.transport.load(
            Clip {
                source: ClipSource::Blocks {
                    sample_rate: anim::MIX_RATE,
                    render: Arc::new(move |_, at, out| {
                        score.render(at as u64, out);
                        true
                    }),
                },
                start: first as usize,
                end,
                gain: 1.0,
                owner: OWNER.to_owned(),
            },
            cx.audio.as_deref_mut(),
        );
        cx.transport.set_playing(true, cx.audio.as_deref_mut());
        self.preview = Preview {
            started: self.playing,
            audible: true,
        };
    }
}
