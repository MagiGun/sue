//! The window of a shared folder: its pages with who has them open, the
//! earlier versions of a page, and the question before two people open one
//! page. The engine looks at the folder in the background; this only shows
//! what it found.

use std::path::{Path, PathBuf};

use egui::{Rect, RichText, UiBuilder, vec2};

use super::{Shell, ShellIo};
use crate::files::{Thumbs, texture_key};
use crate::icons::Icon;
use crate::shared::{Claim, Earlier, PageSeen, SharedAsk};
use crate::ui::{
    Answer, Dialog, EmptyState, RowAction, ScrollView, Space, TextRole, Thumbnail, ThumbnailCard,
    Tone, confirm,
};
use crate::{ShellRequest, Theme, ago, unix_now};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 440.0;
const COLUMNS: usize = 4;

/// The window while it is open.
pub(super) struct SharedWindow {
    /// The folder, once one was chosen.
    root: Option<PathBuf>,
    /// It is a shared one already.
    shared: bool,
    /// The open project is not in it and can be put there.
    can_put_in: bool,
    /// Its pages; nothing while the engine looks.
    pages: Option<Vec<PageSeen>>,
    error: Option<String>,
    earlier: Option<EarlierList>,
    thumbs: Thumbs,
}

/// The earlier versions of one page.
struct EarlierList {
    page: PathBuf,
    versions: Option<Vec<Earlier>>,
}

/// The question before a page somebody has open is opened.
pub(super) struct SharedQuestion {
    page: PathBuf,
    message: String,
}

/// What `path` is called: the file name without its ending.
fn name_of(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// `Bob on STUDIO-2, opened 12 min ago`.
fn who(claim: &Claim) -> String {
    let now = unix_now();
    tr!(
        "shared-who",
        name = claim.person,
        computer = claim.computer,
        ago = ago(now.saturating_sub(claim.open_for()), now)
    )
}

/// `Ann, 5 min ago`.
fn saved_by(person: &str, at: u64) -> String {
    let when = ago(at, unix_now());
    if person.is_empty() {
        when
    } else {
        tr!("shared-saved-by", name = person, ago = when)
    }
}

impl PageSeen {
    /// The line under its name.
    fn line(&self) -> String {
        if self.look.broken {
            return tr!("shared-not-whole");
        }
        if let Some(claim) = self.open.first() {
            // The whole of it is in the hover: a card has room for a name.
            return tr!("shared-has-it", name = claim.person);
        }
        match &self.look.saved {
            Some(saved) if saved.at > 0 => saved_by(&saved.person, saved.at),
            _ => ago(self.page.modified, unix_now()),
        }
    }

    /// Everything there is to say, for a hover.
    fn tip(&self) -> String {
        let mut lines = vec![self.page.name.clone()];
        if self.look.broken {
            lines.push(tr!("shared-not-whole-tip"));
        }
        if let Some(saved) = self.look.saved.as_ref().filter(|saved| saved.at > 0) {
            lines.push(tr!(
                "shared-saved-tip",
                name = saved.person,
                computer = saved.computer,
                ago = ago(saved.at, unix_now())
            ));
        }
        for claim in &self.open {
            lines.push(tr!("shared-open-tip", who = who(claim)));
        }
        if let Some(newer) = &self.look.newer {
            lines.push(tr!("shared-newer-tip", name = newer.person));
        }
        lines.join("\n")
    }
}

impl Shell {
    /// Opens the window at `root`, a shared folder already or not.
    pub fn open_shared(&mut self, root: Option<PathBuf>, shared: bool, can_put_in: bool) {
        self.dismiss_overlays();
        self.shared = Some(SharedWindow {
            root,
            shared,
            can_put_in,
            pages: None,
            error: None,
            earlier: None,
            thumbs: Thumbs::new(None),
        });
    }

    /// `true` while the window is open and has no folder yet.
    #[must_use]
    pub fn shared_wants_folder(&self) -> bool {
        self.shared
            .as_ref()
            .is_some_and(|window| window.root.is_none())
    }

    /// The shared folder whose pages the window lists, while it does.
    #[must_use]
    pub fn shared_root(&self) -> Option<&Path> {
        self.shared
            .as_ref()
            .filter(|window| window.shared)
            .and_then(|window| window.root.as_deref())
    }

    /// The pages of `root` as they were found just now.
    pub fn show_shared(&mut self, root: &Path, found: Result<Vec<PageSeen>, String>) {
        let Some(window) = self
            .shared
            .as_mut()
            .filter(|window| window.root.as_deref() == Some(root))
        else {
            return;
        };
        match found {
            Ok(pages) => {
                window.pages = Some(pages);
                window.error = None;
            }
            Err(error) => window.error = Some(error),
        }
        self.touch();
    }

    /// Turns the window to the earlier versions of `page`, which
    /// [`Self::show_earlier`] brings.
    pub fn list_earlier(&mut self, page: &Path) {
        if let Some(window) = self.shared.as_mut() {
            window.earlier = Some(EarlierList {
                page: page.to_path_buf(),
                versions: None,
            });
            self.touch();
        }
    }

    /// The earlier versions of `page` as they were found.
    pub fn show_earlier(&mut self, page: &Path, found: Result<Vec<Earlier>, String>) {
        let Some(window) = self.shared.as_mut() else {
            return;
        };
        let Some(list) = window.earlier.as_mut().filter(|list| list.page == page) else {
            return;
        };
        match found {
            Ok(versions) => list.versions = Some(versions),
            Err(error) => {
                window.earlier = None;
                window.error = Some(error);
            }
        }
        self.touch();
    }

    /// Closes the window, as a page of it opens.
    pub fn close_shared(&mut self) {
        self.shared = None;
        self.touch();
    }

    /// Asks before `page` is opened, which `others` have open.
    pub fn ask_open_shared(&mut self, page: &Path, others: &[Claim]) {
        let Some(first) = others.first() else {
            return;
        };
        self.shared_question = Some(SharedQuestion {
            page: page.to_path_buf(),
            message: tr!("shared-warning", page = name_of(page), who = who(first)),
        });
        self.touch();
    }

    pub(super) fn shared_ui(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        self.shared_question_ui(ctx, io, theme);
        let Some(window) = self.shared.as_mut() else {
            return;
        };
        let title = window.earlier.as_ref().map_or_else(
            || tr!("shared-folder"),
            |list| tr!("shared-earlier-of", page = name_of(&list.page)),
        );
        let choose = tr!("shared-choose");
        // A dialog stays where it was first put: the small one and the one
        // with the pages each have a place.
        let id = if window.shared {
            "sue-shared-pages"
        } else {
            "sue-shared-folder"
        };
        let mut dialog = Dialog::new(id, &title, theme)
            .width(WIDTH.min(ctx.content_rect().width() - 32.0))
            .cancel_as(tr!("about-close"));
        dialog = match (&window.earlier, &window.root) {
            (Some(_), _) => dialog.extra(tr!("shared-back")),
            (None, None) => dialog.accept(choose),
            (None, Some(_)) if !window.shared => dialog.accept(tr!("shared-begin")).extra(choose),
            (None, Some(_)) if window.can_put_in => {
                dialog.accept(tr!("shared-put-in")).extra(choose)
            }
            (None, Some(_)) => dialog.extra(choose),
        };
        let result = dialog.show(ctx, |ui| window.body(ui, io, theme));
        let mut ask = result.inner;
        match result.answer {
            Some(Answer::Extra) if window.earlier.is_some() => window.earlier = None,
            Some(Answer::Extra) => ask = Some(SharedAsk::Choose),
            Some(Answer::Accept) => {
                ask = Some(match &window.root {
                    None => SharedAsk::Choose,
                    Some(root) if !window.shared => SharedAsk::Begin(root.clone()),
                    Some(root) => SharedAsk::PutIn(root.clone()),
                });
            }
            Some(_) => self.shared = None,
            None => {}
        }
        if self
            .shared
            .as_mut()
            .is_some_and(|window| window.thumbs.poll())
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if result.answer.is_some() || ask.is_some() {
            self.touch();
        }
        if let Some(ask) = ask {
            io.requests.push(match ask {
                // Opened like any other file, with the question before it.
                SharedAsk::Open(page) => ShellRequest::OpenFile(page),
                ask => ShellRequest::Shared(ask),
            });
        }
    }

    fn shared_question_ui(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        let Some(question) = &self.shared_question else {
            return;
        };
        let title = tr!("shared-warning-title");
        let dialog = Dialog::new("sue-shared-open", &title, theme)
            .accept(tr!("shared-open-anyway"))
            .cancel();
        let answer = confirm(ctx, dialog, Tone::Warning, &question.message);
        if answer == Some(Answer::Accept) {
            io.requests.push(ShellRequest::Shared(SharedAsk::OpenAnyway(
                question.page.clone(),
            )));
        }
        if answer.is_some() {
            self.shared_question = None;
            self.touch();
        }
    }
}

impl SharedWindow {
    fn body(
        &mut self,
        ui: &mut egui::Ui,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) -> Option<SharedAsk> {
        let caption = |text: String| {
            RichText::new(text)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.text_muted())
        };
        let Some(root) = &self.root else {
            ui.label(tr!("shared-explained"));
            return None;
        };
        ui.add(egui::Label::new(caption(sue_platform::shown_path(root))).truncate());
        if !self.shared {
            ui.label(tr!("shared-begin-explained"));
            return None;
        }
        if let Some(error) = &self.error {
            ui.label(tr!("shared-unreachable", error = crate::plain_error(error)));
        }
        ui.add_space(theme.space(Space::P4));
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
        let mut inner = ui.new_child(UiBuilder::new().id_salt("shared-list").max_rect(rect));
        let ui = &mut inner;
        if let Some(list) = &self.earlier {
            let versions = list.versions.as_ref()?;
            if versions.is_empty() {
                EmptyState::new("shared-no-earlier", &tr!("shared-no-earlier")).show(ui, theme);
                return None;
            }
            let page = list.page.clone();
            let cards: Vec<Card> = versions
                .iter()
                .map(|one| {
                    let title = if one.saved.person.is_empty() {
                        tr!("shared-somebody")
                    } else {
                        one.saved.person.clone()
                    };
                    let line = ago(one.at, unix_now());
                    let tip = tr!("shared-go-back");
                    Card {
                        path: one.path.clone(),
                        title,
                        line,
                        tip,
                        whole: true,
                    }
                })
                .collect();
            let (picked, _) = grid(ui, &mut self.thumbs, &cards, false, io, theme);
            return picked.map(|version| SharedAsk::GoBack { page, version });
        }
        let pages = self.pages.as_ref()?;
        if pages.is_empty() {
            EmptyState::new("shared-no-pages", &tr!("shared-no-pages"))
                .detail(&tr!("shared-no-pages-detail"))
                .show(ui, theme);
            return None;
        }
        let cards: Vec<Card> = pages
            .iter()
            .map(|seen| Card {
                path: seen.page.path.clone(),
                title: seen.page.name.clone(),
                line: seen.line(),
                tip: seen.tip(),
                whole: !seen.look.broken,
            })
            .collect();
        let (picked, earlier) = grid(ui, &mut self.thumbs, &cards, true, io, theme);
        earlier
            .map(SharedAsk::Earlier)
            .or_else(|| picked.map(SharedAsk::Open))
    }
}

/// A page or a version as a card.
struct Card {
    path: PathBuf,
    title: String,
    line: String,
    tip: String,
    /// It can be opened.
    whole: bool,
}

/// The cards in columns that scroll. Returns the one clicked, and the one
/// whose Earlier Versions button was (`with_earlier`).
fn grid(
    ui: &mut egui::Ui,
    thumbs: &mut Thumbs,
    cards: &[Card],
    with_earlier: bool,
    io: &mut ShellIo<'_>,
    theme: &Theme,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let gap = theme.space(Space::P8);
    let (mut picked, mut earlier) = (None, None);
    ScrollView::vertical("shared-cards").show(ui, theme, |ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        let columns = COLUMNS.min(((ui.available_width() / 150.0) as usize).max(1));
        let room = ui.available_width() - gap * (columns - 1) as f32;
        let size = ThumbnailCard::size_for((room / columns as f32).floor(), true);
        let label = tr!("shared-earlier");
        for row in cards.chunks(columns) {
            let (line, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), size.y), egui::Sense::hover());
            // Only what is in sight asks for its picture.
            if !ui.is_rect_visible(line) {
                continue;
            }
            for (column, card) in row.iter().enumerate() {
                let at = line.min + egui::Vec2::RIGHT * (column as f32 * (size.x + gap));
                let mut cell = ui.new_child(
                    UiBuilder::new()
                        .id_salt(&card.path)
                        .max_rect(Rect::from_min_size(at, size)),
                );
                let picture = thumbs
                    .get(&card.path)
                    .and_then(|(revision, thumb)| {
                        io.textures
                            .texture(
                                texture_key(&card.path.display().to_string()),
                                revision.max(1),
                                thumb.size,
                                4,
                                &thumb.pixels,
                                false,
                            )
                            .map(|texture| Thumbnail::Picture(texture, thumb.size))
                    })
                    .unwrap_or(Thumbnail::Placeholder(Icon::Picture));
                let actions = [RowAction::new(Icon::History, &label)];
                let output = ThumbnailCard::new(("shared-card", &card.path), &card.title)
                    .detail(&card.line)
                    .thumbnail(picture)
                    .size(size)
                    .enabled(card.whole)
                    .actions(if with_earlier { &actions } else { &[] })
                    .actions_always()
                    .show(&mut cell, theme);
                if output.action.is_some() {
                    earlier = Some(card.path.clone());
                } else if output.response.clicked() {
                    picked = Some(card.path.clone());
                }
                output.response.on_hover_text(&card.tip);
            }
        }
    });
    (picked, earlier)
}
