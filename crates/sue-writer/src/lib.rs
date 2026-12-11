//! # sue-writer: Sue's writing engine
//!
//! What is left of Sue Writer, which is no longer a studio of its own:
//! the parts Sue will use for writing elsewhere (story boards, lettering,
//! scripts), with no interface of their own.
//!
//! - Templates are files, not code ([`templates`]): Word-style documents
//!   (a letter, a resume, a report) and presets for long work (a novel, a
//!   screenplay).
//! - A project is the shared manuscript of [`sue_model::manuscript`], its
//!   documents rich text ([`sue_model::TextMarks`]); [`create`] and
//!   [`create_built_in`] make one from a template.
//! - [`compile`] publishes a manuscript to PDF, Word, OpenDocument, EPUB,
//!   HTML, RTF, Markdown and plain text, and [`import`] reads documents
//!   back.
//!
//! Rich text, paragraph formatting, styles, pages and typesetting are
//! `sue-type`'s and `sue-model`'s, fonts are `sue_wm::fonts`, and the
//! publishing formats are `sue-io`'s; this crate puts them together.

/// Text from the language database's `writer` namespace (Sue Writer).
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("writer", $($arg)*) };
}

pub mod compile;
pub mod project;
pub mod templates;

pub use compile::{
    FORMATS, Look, Options, Separator, Titles, compile, import, sections, system_text,
};
pub use project::{create, create_built_in};
