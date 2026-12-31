//! Places: views of an endless canvas kept under a name, to go back to.
//! What was drawn deep in shows as nothing from further out, so this is
//! how one finds it again.

use egui::Ui;
use sue_picture::endless::places::{keep, kept};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, ListRow, RowAction, Space, button, empty_state, list_row, text_field};
use sue_wm::{AppletContext, Theme};

use super::Place;
use super::place::zoom_text;
use crate::dialogs::{Dialog, Outcome, bare};
use crate::studio::SuePaint;

/// How many of them show at once.
const ROWS: f32 = 6.0;

/// The Places dialog: the one chosen and the name being typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlacesDialog {
    chosen: Option<usize>,
    name: String,
}

impl SuePaint {
    /// Shows the places kept of the canvas in front, if it is endless.
    pub(crate) fn endless_places(&mut self, cx: &AppletContext<'_>) {
        if self.endless(&cx.world.arena) {
            self.dialog = Some(Dialog::Places(PlacesDialog::default()));
        }
    }

    /// Places: the ones kept, to go to, rename or delete, and the view as
    /// it is now to keep. Every change is one undo step.
    pub(crate) fn places_ui(
        &mut self,
        ui: &mut Ui,
        dialog: &mut PlacesDialog,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        let (Some(picture), Some(here)) = (self.picture(), self.endless_place()) else {
            return Outcome::Cancel;
        };
        let mut spots = kept(&cx.world.arena, picture);
        dialog.chosen = dialog.chosen.filter(|chosen| *chosen < spots.len());
        let mut go = None;
        let mut change = None;
        let mut movie = false;
        let height = ListRow::height(theme, Density::of(ui), false);
        egui::ScrollArea::vertical()
            .id_salt("sue-paint-places-list")
            .max_height(height * ROWS)
            .show(ui, |ui| {
                if spots.is_empty() {
                    empty_state("sue-paint-places-empty", &tr!("places-none")).show(ui, theme);
                }
                let delete = tr!("places-delete");
                for (index, spot) in spots.iter().enumerate() {
                    let close = zoom_text(Place::of(spot, self.viewport).depth());
                    let row = list_row(("sue-paint-place", index), &spot.name)
                        .note(&close)
                        .actions(&[RowAction::new(Icon::Delete, &delete)])
                        .selected(dialog.chosen == Some(index))
                        .show(ui, theme);
                    if row.action.is_some() {
                        change = Some((delete.clone(), Some(index)));
                    } else if row.response.double_clicked() {
                        go = Some(index);
                    } else if row.response.clicked() {
                        dialog.chosen = Some(index);
                        dialog.name.clone_from(&spot.name);
                    }
                }
            });
        let label = bare(tr!("name"));
        // The first number that is not taken.
        let next = (1..)
            .map(|number| tr!("places-number", number = number))
            .find(|name| spots.iter().all(|spot| spot.name != *name))
            .unwrap_or_default();
        text_field("sue-paint-place-name", &mut dialog.name)
            .label(&label)
            .hint(&next)
            .show(ui, theme);
        let typed = dialog.name.trim();
        let new = !typed.is_empty() && spots.iter().all(|spot| spot.name != typed);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
            let label = tr!("places-keep");
            if button("sue-paint-place-keep", &label)
                .show(ui, theme)
                .clicked()
            {
                let name = if new { typed.to_owned() } else { next.clone() };
                spots.push(here.spot(name, self.viewport));
                change = Some((label, None));
            }
            if button("sue-paint-place-go", &tr!("places-go"))
                .enabled(dialog.chosen.is_some())
                .show(ui, theme)
                .clicked()
            {
                go = dialog.chosen;
            }
            let label = tr!("rename");
            if button("sue-paint-place-rename", &label)
                .enabled(new && dialog.chosen.is_some())
                .show(ui, theme)
                .clicked()
                && let Some(spot) = dialog.chosen.and_then(|chosen| spots.get_mut(chosen))
            {
                typed.clone_into(&mut spot.name);
                change = Some((label, None));
            }
            // From one place to another there have to be two.
            if button("sue-paint-place-movie", &tr!("zoom-movie-ellipsis"))
                .enabled(spots.len() > 1)
                .show(ui, theme)
                .clicked()
            {
                movie = true;
            }
        });
        if movie {
            self.zoom_movie(spots);
            return Outcome::Cancel;
        }
        if let Some((label, gone)) = change {
            if let Some(gone) = gone {
                spots.remove(gone);
                dialog.chosen = None;
            }
            dialog.name.clear();
            Self::apply(cx, keep(picture, &spots, &label));
        }
        match go.and_then(|index| spots.get(index)) {
            Some(spot) => {
                self.endless_fly(Place::of(spot, self.viewport));
                Outcome::Cancel
            }
            None => Outcome::Open,
        }
    }
}
