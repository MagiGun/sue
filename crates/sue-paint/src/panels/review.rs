//! The Review palette: the notes on the pictures of a film or a comic, in
//! page and frame order. A click goes to a note's page and frame and
//! shows its drawing over the canvas; under the picked note stand its
//! text, its answers and Draw.

use egui::{Rect, RichText, Ui, pos2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, EmptyState, ListRow, RowAction, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use crate::review::{self, Note};
use crate::studio::SuePaint;

/// What a click in the list asks for.
enum Ask {
    Pick(Note),
    Done(Note),
    Delete(Note),
}

/// Where a note is and who wrote it: `Page 3, frame 12, Ann`.
fn place(note: &Note, page: Option<usize>) -> String {
    let mut parts = Vec::new();
    if let Some(page) = page {
        parts.push(tr!("review-page", page = page));
    }
    if let Some(frame) = note.frame {
        parts.push(tr!("review-frame", frame = frame + 1));
    }
    if !note.author.is_empty() {
        parts.push(note.author.clone());
    }
    parts.join(", ")
}

impl SuePaint {
    pub(crate) fn review_tab(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let body = body.shrink(theme.space(Space::P8));
        let gap = theme.space(Space::P8);
        let height = Density::of(ui).control_height();
        let arena = &cx.world.arena;
        let pages = self.review_pages(arena);
        let copy = review::is_copy(arena, picture);
        let story = self.story_here(arena).is_some();
        let notes: Vec<(Note, Option<usize>)> = pages
            .iter()
            .enumerate()
            .flat_map(|(index, page)| {
                let page_number = story.then_some(index + 1);
                review::notes(arena, *page)
                    .into_iter()
                    .map(move |note| (note, page_number))
            })
            .collect();

        // The buttons stay in sight under the list.
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - height), body.max);
        let list = Rect::from_min_max(body.min, pos2(body.right(), foot.top() - gap));
        let mut inner = super::child(ui, list, "review");
        let mut ask = None;
        if notes.is_empty() {
            EmptyState::new("review-empty", &tr!("review-empty"))
                .detail(&tr!("review-empty-detail"))
                .show(&mut inner, theme);
        } else {
            sue_wm::ui::ScrollView::vertical("sue-paint-review")
                .on(theme.panel)
                .show(&mut inner, theme, |ui| {
                    for (note, page) in &notes {
                        let picked = self.notes.picked == Some(note.id);
                        if let Some(asked) = note_row(ui, note, *page, picked, theme) {
                            ask = Some(asked);
                        }
                        if picked {
                            self.picked_note(ui, note, cx, theme);
                        }
                    }
                });
        }

        let mut buttons = super::child(ui, foot, "review-foot");
        buttons.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let new = tr!("review-new-note");
            if sue_wm::ui::button("sue-review-new", &new)
                .show(ui, theme)
                .clicked()
            {
                self.add_note(cx);
            }
            // A copy goes back by saving it and handing the file over.
            if copy {
                ui.label(
                    RichText::new(tr!("review-is-copy"))
                        .font(theme.text_font(TextRole::Caption))
                        .color(theme.text_muted()),
                );
            } else if sue_wm::ui::button("sue-review-send", &tr!("review-send-ellipsis"))
                .show(ui, theme)
                .clicked()
            {
                self.ask_send_review(cx);
            }
        });
        match ask {
            Some(Ask::Pick(note)) => self.pick_note(&note, cx),
            Some(Ask::Done(note)) => self.set_note_done(&note, cx),
            Some(Ask::Delete(note)) => self.delete_note(&note, cx),
            None => {}
        }
    }

    /// The picked note under its row: its text, what was answered, an
    /// answer of one's own and its drawing.
    fn picked_note(&mut self, ui: &mut Ui, note: &Note, cx: &mut AppletContext<'_>, theme: &Theme) {
        let pad = theme.space(Space::P8);
        ui.spacing_mut().item_spacing = egui::Vec2::DOWN * theme.space(Space::P4);
        ui.add_space(theme.space(Space::P4));
        let mut text = match &self.notes.text {
            Some((id, text)) if *id == note.id => text.clone(),
            _ => note.text.clone(),
        };
        let field = sue_wm::ui::text_field(("review-text", note.id), &mut text)
            .lines(3)
            .hint(&tr!("review-text-hint"))
            .label(&tr!("review-note"))
            .show(ui, theme);
        if std::mem::take(&mut self.notes.focus) {
            field.request_focus();
        }
        if field.changed() {
            self.notes.text = Some((note.id, text));
        }
        if field.lost_focus() {
            self.keep_note_text(cx);
        }
        for reply in &note.replies {
            let said = if reply.author.is_empty() {
                reply.text.clone()
            } else {
                tr!("review-said", name = reply.author, text = reply.text)
            };
            ui.add(
                egui::Label::new(
                    RichText::new(said)
                        .font(theme.text_font(TextRole::Body))
                        .color(theme.text_muted()),
                )
                .wrap(),
            );
        }
        let answer = sue_wm::ui::text_field(("review-reply", note.id), &mut self.notes.reply)
            .hint(&tr!("review-reply-hint"))
            .label(&tr!("review-reply"))
            .show(ui, theme);
        if answer.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            self.answer_note(cx);
        }
        let (label, icon) = if self.marking() {
            (tr!("review-drawn"), Icon::Check)
        } else {
            (tr!("review-draw-on"), Icon::Draw)
        };
        if sue_wm::ui::button("sue-review-draw", &label)
            .icon(icon)
            .show(ui, theme)
            .clicked()
        {
            if self.marking() {
                self.finish_marks(cx);
            } else {
                self.start_marks(cx);
            }
        }
        ui.add_space(pad);
    }
}

/// One note of the list.
fn note_row(
    ui: &mut Ui,
    note: &Note,
    page: Option<usize>,
    picked: bool,
    theme: &Theme,
) -> Option<Ask> {
    let first = note.text.lines().find(|line| !line.trim().is_empty());
    let title = first.map_or_else(|| tr!("review-untold"), str::to_owned);
    let (done, delete) = (tr!("review-done-tick"), tr!("review-delete-note"));
    let actions = [
        RowAction::new(Icon::Check, &done).on(note.done),
        RowAction::new(Icon::Delete, &delete),
    ];
    let output = ListRow::new(("review-note", note.id), &title)
        .detail(&place(note, page))
        .actions(&actions)
        .selected(picked)
        .show(ui, theme);
    match output.action {
        Some(0) => Some(Ask::Done(note.clone())),
        Some(_) => Some(Ask::Delete(note.clone())),
        None => output.response.clicked().then(|| Ask::Pick(note.clone())),
    }
}
