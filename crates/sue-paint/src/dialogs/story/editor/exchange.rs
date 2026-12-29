//! The visible language lives in normal text.content and text.ruby.
//! Only inactive versions need extra properties on the same layer.
//! The table and its review are temporary until the user stages words.

mod table;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use sue_core::codec::{Reader, Writer};
use sue_core::txn::SetProperty;
use sue_core::{Arena, ComponentType, Entity, Value};
use sue_io::DelimitedFormat;
use sue_model::TextMarks;
use sue_wm::AppletContext;

use super::{Dialog, Entry, StoryEditor, SuePaint, doc, lettering};
use table::Sheet;

const ACTIVE: &str = "sue.paint.script.language";
const SOURCE: &str = "sue.paint.script.original";
const DRAFT: &str = "sue.paint.script.draft.";
const RUBY: &str = "sue.paint.script.ruby.";

/// Language tags are short, case insensitive names, such as es or pt-BR.
fn language_tag(tag: &str) -> Option<String> {
    let tag = tag.trim();
    (!tag.is_empty()
        && tag.len() <= 48
        && tag.as_bytes()[0].is_ascii_alphabetic()
        && tag
            .split('-')
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric())))
    .then(|| tag.to_ascii_lowercase())
}

fn words_key(tag: &str) -> String {
    if tag.is_empty() {
        SOURCE.to_owned()
    } else {
        format!("{DRAFT}{tag}")
    }
}

fn ruby_key(tag: &str) -> String {
    if tag.is_empty() {
        format!("{RUBY}original")
    } else {
        format!("{RUBY}draft.{tag}")
    }
}

fn marks_key(tag: &str) -> String {
    if tag.is_empty() {
        "sue.paint.script.marks.original".to_owned()
    } else {
        format!("sue.paint.script.marks.draft.{tag}")
    }
}

fn saved_marks(value: &Value) -> Option<TextMarks> {
    let Value::Bytes(data) = value else {
        return None;
    };
    let mut input = Reader::new(data);
    let version = input.u32().ok()?;
    if version != TextMarks::VERSION {
        return None;
    }
    let marks = TextMarks::decode(version, &mut input).ok()?;
    input.is_empty().then_some(marks)
}

#[derive(Clone, Debug)]
pub(super) struct Language {
    /// An empty tag means the original.
    active: String,
    pub(super) selected: String,
    original: Option<String>,
    staged_readings: usize,
}

impl Language {
    pub(super) fn of(entity: &Entity) -> Self {
        let active = entity
            .property(ACTIVE)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let original = entity
            .property(SOURCE)
            .and_then(Value::as_str)
            .map(str::to_owned);
        Self {
            selected: active.clone(),
            active,
            original,
            staged_readings: 0,
        }
    }

    pub(super) fn switched(&self) -> bool {
        self.active != self.selected
    }

    pub(super) fn reset(&mut self) {
        self.selected.clone_from(&self.active);
    }

    fn intact(&self) -> bool {
        if self.active.is_empty() {
            self.original.is_none()
        } else {
            self.original.is_some() && language_tag(&self.active).as_ref() == Some(&self.active)
        }
    }
}

impl Entry {
    pub(super) fn source(&self) -> &str {
        self.language.original.as_deref().unwrap_or(&self.original)
    }

    pub(super) fn lost_readings(&self) -> bool {
        let before = if self.language.switched() {
            self.language.staged_readings
        } else {
            self.readings.len()
        };
        self.draft.ruby.len() < before
    }

    fn saved_words<'a>(&'a self, entity: &'a Entity, tag: &str) -> Option<&'a str> {
        if tag == self.language.active {
            Some(&self.original)
        } else {
            entity.property(&words_key(tag)).and_then(Value::as_str)
        }
    }

    /// The incoming draft takes its own readings, never those of a
    /// different language. Follow changes to an existing translation.
    fn stage(&mut self, entity: &Entity, tag: &str, text: &str) {
        let before = self.saved_words(entity, tag).unwrap_or_default().to_owned();
        self.draft.marks = if tag == self.language.active {
            self.marks.clone()
        } else {
            entity
                .property(&marks_key(tag))
                .and_then(saved_marks)
                .unwrap_or_default()
        };
        self.draft.ruby = if tag == self.language.active {
            self.readings.clone()
        } else {
            entity
                .property(&ruby_key(tag))
                .and_then(Value::as_str)
                .map(lettering::decode_readings)
                .unwrap_or_default()
        };
        self.language.staged_readings = self.draft.ruby.len();
        self.language.selected = tag.to_owned();
        self.draft.content = text.to_owned();
        if tag != self.language.active {
            // The fit is of the words shown now, not of a translation.
            self.draft.fit = None;
        }
        self.draft.follow_edit(&before);
        self.updated();
    }

    pub(super) fn keep_language(&self, edit: doc::Edit) -> doc::Edit {
        if !self.language.switched() {
            return edit;
        }
        let id = self.layer;
        let from = &self.language.active;
        let to = &self.language.selected;
        let mut edit = edit.then(SetProperty::new(id, words_key(from), self.original.clone()));
        if !self.marks.marks().is_empty() {
            let mut data = Writer::new();
            data.u32(TextMarks::VERSION);
            self.marks.encode(&mut data);
            edit = edit.then(SetProperty::new(
                id,
                marks_key(from),
                Value::Bytes(data.into_bytes()),
            ));
        }
        if !self.readings.is_empty() {
            edit = edit.then(SetProperty::new(
                id,
                ruby_key(from),
                lettering::encode_readings(&self.readings),
            ));
        }
        edit.then(SetProperty::remove(id, words_key(to)))
            .then(SetProperty::remove(id, ruby_key(to)))
            .then(SetProperty::remove(id, marks_key(to)))
            .then(if to.is_empty() {
                SetProperty::remove(id, ACTIVE)
            } else {
                SetProperty::new(id, ACTIVE, to.clone())
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ready,
    Same,
    Locked,
    Stale,
    NoDraft,
    Editing,
    Other,
}

#[derive(Clone, Debug)]
struct Proposal {
    number: usize,
    entry: Option<usize>,
    text: String,
    state: State,
    selected: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Exchange {
    targets: String,
    saved: Vec<String>,
    sheet: Option<Sheet>,
    chosen: usize,
    proposals: Vec<Proposal>,
    inspecting: usize,
    notice: Option<Result<String, String>>,
}

impl Exchange {
    pub(super) fn new(editor: &StoryEditor, arena: &Arena) -> Self {
        let mut tags = BTreeSet::from([String::new()]);
        for entry in &editor.entries {
            if let Ok(entity) = arena.get_by_id(entry.layer) {
                tags.extend(language_tag(&entry.language.active));
                for (key, _) in entity.properties().iter() {
                    if let Some(tag) = key.strip_prefix(DRAFT).and_then(language_tag) {
                        tags.insert(tag);
                    }
                }
            }
        }
        let mut exchange = Self {
            targets: String::new(),
            saved: tags.into_iter().collect(),
            sheet: None,
            chosen: 0,
            proposals: Vec::new(),
            inspecting: 0,
            notice: None,
        };
        exchange.review(editor, arena);
        exchange
    }

    fn choices(&self) -> &[String] {
        self.sheet
            .as_ref()
            .map_or(&self.saved, |sheet| &sheet.languages)
    }

    fn review(&mut self, editor: &StoryEditor, arena: &Arena) {
        let tag = &self.choices()[self.chosen];
        let mut proposals = Vec::new();
        let mut add = |number: usize, index: Option<usize>, text: Option<&str>, conflict: bool| {
            let state = match index.map(|i| &editor.entries[i]) {
                None => State::Other,
                Some(entry) if entry.locked || lettering::locked(arena, entry.layer) => {
                    State::Locked
                }
                Some(entry) if conflict || !entry.valid(arena) || !entry.language.intact() => {
                    State::Stale
                }
                Some(entry) if entry.words_changed() => State::Editing,
                Some(_) if text.is_none() => State::NoDraft,
                Some(entry)
                    if tag == &entry.language.active && text == Some(entry.original.as_str()) =>
                {
                    State::Same
                }
                Some(_) => State::Ready,
            };
            proposals.push(Proposal {
                number,
                entry: index,
                text: text.unwrap_or_default().to_owned(),
                state,
                selected: state == State::Ready,
            });
        };
        if let Some(sheet) = &self.sheet {
            let by_id: BTreeMap<_, _> = editor
                .entries
                .iter()
                .enumerate()
                .map(|(i, entry)| (entry.layer, i))
                .collect();
            for record in &sheet.rows {
                let index = by_id.get(&record.layer).copied();
                let conflict = index.is_some_and(|at| {
                    let entry = &editor.entries[at];
                    record.page != entry.page
                        || record.source != entry.source().replace("\r\n", "\n")
                        || !arena.get_by_id(entry.layer).is_ok_and(|entity| {
                            let current = entry.saved_words(entity, tag);
                            record.bases[self.chosen] == table::version(entry.layer, tag, current)
                        })
                });
                let draft = &record.drafts[self.chosen];
                add(
                    record.number,
                    index,
                    (!draft.trim().is_empty()).then_some(draft),
                    conflict,
                );
            }
        } else {
            for (index, entry) in editor.entries.iter().enumerate() {
                let text = arena
                    .get_by_id(entry.layer)
                    .ok()
                    .and_then(|entity| entry.saved_words(entity, tag));
                add(index + 1, Some(index), text, false);
            }
        }
        self.inspecting = proposals
            .iter()
            .position(|p| p.selected)
            .unwrap_or_default();
        self.proposals = proposals;
    }

    /// Review and staging do not write entities. Recheck the candidates
    /// as a group, including locks that changed after preview.
    fn stage(&self, editor: &mut StoryEditor, arena: &Arena) -> Result<(), String> {
        let mut ready = Vec::new();
        for row in self
            .proposals
            .iter()
            .filter(|row| row.selected && row.state == State::Ready)
        {
            let at = row.entry.ok_or_else(|| tr!("script-stale-export"))?;
            let entry = &editor.entries[at];
            if !entry.valid(arena)
                || entry.words_changed()
                || crate::story::story_of(arena, entry.page) != editor.story
            {
                return Err(tr!("script-stale-export"));
            }
            let entity = arena
                .get_by_id(entry.layer)
                .map_err(|_| tr!("script-stale-export"))?;
            ready.push((at, entity, row.text.as_str()));
        }
        let first = ready.first().ok_or_else(|| tr!("script-none-ready"))?.0;
        let tag = &self.choices()[self.chosen];
        for (at, entity, text) in ready {
            editor.entries[at].stage(entity, tag, text);
        }
        editor.previous.clear();
        editor.select(first);
        Ok(())
    }

    fn picked(
        &mut self,
        editor: &StoryEditor,
        arena: &Arena,
        path: &Path,
        import: bool,
    ) -> Result<String, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let format = DelimitedFormat::for_name(&name).ok_or_else(|| tr!("script-extension"))?;
        if import {
            if sue_platform::fs::metadata(path)
                .is_ok_and(|meta| meta.len() > table::MAX_BYTES as u64)
            {
                return Err(tr!("script-too-big"));
            }
            let mut data = Vec::new();
            sue_platform::fs::open(path)
                .and_then(|file| {
                    file.take(table::MAX_BYTES as u64 + 1)
                        .read_to_end(&mut data)
                })
                .map_err(|error| tr!("cannot-read-it", error = crate::why(&error)))?;
            let sheet = Sheet::read(&format, &data)?;
            self.sheet = Some(sheet);
            self.chosen = 0;
            self.review(editor, arena);
            Ok(tr!("script-loaded", file = name))
        } else {
            let languages = table::targets(&self.targets)?;
            let bytes = table::export(&format, editor, arena, &languages)?;
            sue_platform::write_atomic(path, &bytes)
                .map_err(|error| tr!("cannot-write-it", error = crate::why(&error)))?;
            Ok(tr!("script-exported", file = name))
        }
    }
}

impl SuePaint {
    pub(crate) fn story_script_picked(
        &mut self,
        cx: &mut AppletContext<'_>,
        purpose: &str,
        path: &Path,
    ) {
        let Some(Dialog::StoryEditor(editor)) = &mut self.dialog else {
            return;
        };
        let Some(mut exchange) = editor.exchange.take() else {
            return;
        };
        let import = purpose == "story-script-import";
        let result = exchange.picked(editor, &cx.world.arena, path, import);
        if result.is_ok() {
            self.last_dir = path.parent().map(Path::to_path_buf);
        } else if import {
            // An older preview must never look like the file that failed.
            exchange.sheet = None;
            exchange.chosen = 0;
            exchange.proposals.clear();
        }
        exchange.notice = Some(result);
        editor.exchange = Some(exchange);
    }
}
