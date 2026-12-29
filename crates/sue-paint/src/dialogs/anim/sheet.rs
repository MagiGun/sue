//! Resolve sheet exchange choices before committing an import or asking
//! the platform for a CSV save destination.

use super::{AnimDialog, Outcome};
use crate::anim::xdts;
use crate::dialogs::Dialog;
use crate::studio::SuePaint;
use std::sync::Arc;
use sue_core::{Arena, EntityId};
use sue_wm::{AppletContext, FilePick, ShellRequest, Theme, ui as wm};

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    revision: u64,
    choice: Choice,
}

#[derive(Clone, Debug)]
enum Choice {
    Table {
        bytes: Arc<Vec<u8>>,
        names: Arc<Vec<String>>,
        selected: usize,
    },
    Csv {
        count: usize,
        pick: Box<FilePick>,
    },
}

impl SuePaint {
    pub(crate) fn ask_sheet_table(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        bytes: Vec<u8>,
        tables: Vec<xdts::TableInfo>,
    ) {
        let names = tables
            .into_iter()
            .enumerate()
            .map(|(index, table)| {
                tr!(
                    "sheet-table-item",
                    index = index + 1,
                    name = table.name,
                    frames = table.duration
                )
            })
            .collect();
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Sheet(Form {
            picture,
            revision: arena.revision(),
            choice: Choice::Table {
                bytes: Arc::new(bytes),
                names: Arc::new(names),
                selected: 0,
            },
        }))));
    }

    pub(crate) fn ask_sheet_csv(&mut self, cx: &mut AppletContext<'_>, pick: FilePick) {
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        match Self::csv_cue_count(arena, picture) {
            Ok(0) => cx.request(ShellRequest::PickFile(pick)),
            Ok(count) => {
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Sheet(Form {
                    picture,
                    revision: arena.revision(),
                    choice: Choice::Csv {
                        count,
                        pick: Box::new(pick),
                    },
                }))));
            }
            Err(error) => cx.fail(error),
        }
    }
}

impl Form {
    pub(super) fn title(&self) -> String {
        match self.choice {
            Choice::Table { ref names, .. } => tr!("sheet-table-import-count", count = names.len()),
            Choice::Csv { .. } => tr!("sheet-csv-confirm"),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Outcome {
        match &mut self.choice {
            Choice::Table {
                names, selected, ..
            } => {
                ui.label(tr!("sheet-table-help"));
                wm::dropdown("sheet-table", selected, names.as_slice())
                    .label(&tr!("sheet-table-select"))
                    .width(ui.available_width())
                    .show(ui, theme);
                let name = &names[*selected];
                let width = ui
                    .painter()
                    .layout_no_wrap(
                        name.clone(),
                        theme.text_font(wm::TextRole::Body),
                        theme.text,
                    )
                    .size()
                    .x;
                if width + wm::Density::of(ui).control_height() * 2. > ui.available_width() {
                    ui.label(name);
                }
            }
            Choice::Csv { count, .. } => {
                ui.label(tr!("sheet-csv-loss", count = *count));
            }
        }
        Outcome::Open
    }

    pub(super) fn apply(self, paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        if paint.picture() != Some(self.picture) || arena.revision() != self.revision {
            cx.fail(tr!("sheet-cue-changed"));
            return;
        }
        match self.choice {
            Choice::Table {
                bytes, selected, ..
            } => {
                let change = xdts::import_table(arena, self.picture, bytes.as_slice(), selected);
                paint.finish_sheet_import(cx, change);
            }
            Choice::Csv { pick, .. } => cx.request(ShellRequest::PickFile(*pick)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{anim, canvas::with_test_layers};
    use sue_platform::fs;

    fn take(paint: &mut SuePaint) -> Form {
        let Some(Dialog::Anim(dialog)) = paint.dialog.take() else {
            panic!("sheet dialog")
        };
        let AnimDialog::Sheet(form) = *dialog else {
            panic!("exchange choice")
        };
        form
    }

    #[test]
    fn selecting_one_of_two_identically_named_tables_is_a_single_undoable_import() {
        const XDTS: &str = r#"exchangeDigitalTimeSheet Save Data
{"version":5,"timeTables":[
  {"name":"Cut","duration":16,"timeTableHeaders":[{"fieldId":5,"names":["Pan"]}]},
  {"name":"Cut","duration":24,"timeTableHeaders":[{"fieldId":3,"names":["Voice"]}],
   "fields":[{"fieldId":3,"tracks":[{"trackNo":0,
   "frames":[{"frame":19,"data":[{"id":0,"values":["S","Second"]}]}]}]}]}]}"#;
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let add = anim::new_timeline(&cx.world.arena, picture, 24, 8);
            assert!(SuePaint::apply(cx, add));
            let depth = cx.history.depth();
            let path = std::env::temp_dir().join(format!("sue-table-{picture}.xdts"));
            sue_platform::write_atomic(&path, XDTS.as_bytes()).unwrap();
            paint.import_exposure_sheet(cx, &path);
            fs::remove_file(path).unwrap();
            let mut form = take(paint);
            assert_eq!(form.title(), tr!("sheet-table-import-count", count = 2));
            let Choice::Table {
                names, selected, ..
            } = &mut form.choice
            else {
                panic!("tables")
            };
            assert_eq!(names.len(), 2);
            assert_ne!(names[0], names[1]);
            *selected = 1;
            assert_eq!(cx.history.depth(), depth);
            form.apply(paint, cx);
            assert_eq!(cx.history.depth(), depth + 1);
            assert_eq!(anim::length(&cx.world.arena, picture), 24);
            let cues = xdts::Cues::of(anim::timeline(&cx.world.arena, picture).unwrap()).unwrap();
            assert!(cues.names(xdts::CueKind::Camera).is_empty());
            assert_eq!(
                cues.cell(xdts::CueKind::Dialogue, 0, 19).unwrap(),
                ["S", "Second"]
            );
            assert!(cx.undo(false).unwrap());
            assert_eq!(anim::length(&cx.world.arena, picture), 8);
            assert_eq!(SuePaint::csv_cue_count(&cx.world.arena, picture), Ok(0));
        });
    }

    #[test]
    fn csv_warns_before_picking_and_reports_even_reserved_columns_on_save() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let (add, _, _) = anim::add_folder(&cx.world.arena, picture, None);
            assert!(SuePaint::apply(cx, add));
            paint.ask_sheet_csv(cx, FilePick::default());
            assert!(matches!(cx.requests.pop(), Some(ShellRequest::PickFile(_))));
            for kind in [xdts::CueKind::Dialogue, xdts::CueKind::Camera] {
                let add = xdts::set_heading(&cx.world.arena, picture, kind, 0, "")
                    .unwrap()
                    .unwrap();
                assert!(SuePaint::apply(cx, add));
            }
            let depth = cx.history.depth();
            let before = cx.requests.len();
            let csv = FilePick::default().types(vec![sue_wm::FileType::new("CSV", &["csv"])]);
            paint.ask_sheet_csv(cx, csv);
            let form = take(paint);
            assert!(matches!(form.choice, Choice::Csv { count: 2, .. }));
            assert_eq!(cx.requests.len(), before);
            form.apply(paint, cx);
            let Some(ShellRequest::PickFile(csv)) = cx.requests.pop() else {
                panic!("confirmed CSV")
            };
            let path = std::env::temp_dir().join(format!("sue-report-{picture}.csv"));
            let digital = FilePick::default().types(vec![sue_wm::FileType::new("XDTS", &["xdts"])]);
            sue_platform::write_atomic(&path, b"previous contents").unwrap();
            paint.export_exposure_sheet(cx, &path, &digital);
            assert!(
                matches!(cx.requests.pop(), Some(ShellRequest::Fail(message))
                if message == tr!("sheet-csv-renamed"))
            );
            assert_eq!(fs::read(&path).unwrap(), b"previous contents");
            paint.export_exposure_sheet(cx, &path, &csv);
            fs::remove_file(&path).unwrap();
            assert!(
                matches!(cx.requests.pop(), Some(ShellRequest::Saved { note, .. })
                if note == tr!("sheet-csv-omitted", count = 2))
            );
            assert_eq!(cx.history.depth(), depth);
            assert_eq!(SuePaint::csv_cue_count(&cx.world.arena, picture), Ok(2));
        });
    }
}
