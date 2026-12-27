//! The conversion report: per layer, what a `.clip` import or export did
//! with it. The status bar summarizes conversions. Before a lossy write
//! the export review lists every affected layer and document part.

/// What became of one layer, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Outcome {
    /// Converted with nothing lost.
    Exact,
    /// Written in Clip Studio's own storage, so Clip Studio opens it
    /// live (a fill, a gradient, text, vector lines), and kept in Sue's
    /// own tables too for what Clip Studio has no place for.
    Native,
    /// Converted as closely as Sue can (a gray layer painted in color, a
    /// blend mode Sue does not know).
    Approximated,
    /// Written for Clip Studio as the pixels Sue draws for it, with what
    /// it is kept in Sue's own tables of the file, so Sue opens it live
    /// again (text, vector lines, fill and gradient layers, effects).
    Live,
    /// Kept in Sue's own tables of the file for Sue to open live again,
    /// with nothing for Clip Studio to show (a correction layer).
    SueOnly,
    /// Shown as Sue can; what Sue cannot show yet is kept as Clip Studio
    /// data and goes back into the file while the layer is unchanged.
    Kept,
    /// Written as its pixels only (text and vector layers).
    Flattened,
    /// Not written: Clip Studio has nothing it could be (a correction
    /// layer Sue made).
    LeftOut,
}

/// One layer's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The layer's name.
    pub name: String,
    /// What became of it.
    pub outcome: Outcome,
    /// Something of it had no place on the way (said with "approximated"
    /// beside its outcome).
    pub approximated: bool,
}

impl Line {
    /// A line for `name`.
    #[must_use]
    pub fn new(name: impl Into<String>, outcome: Outcome) -> Self {
        Self {
            name: name.into(),
            outcome,
            approximated: false,
        }
    }

    /// The same line, approximated too when `lost`.
    #[must_use]
    pub fn lost(mut self, lost: bool) -> Self {
        self.approximated |= lost;
        self
    }
}

/// A whole report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// One line per layer and folder, bottom first.
    pub lines: Vec<Line>,
    /// One line per part of the picture beyond its layers that was
    /// converted (the timeline, the layer comps, the rulers), named in
    /// words people read.
    pub parts: Vec<Line>,
    /// What the file held beyond its layers had to be left behind (the
    /// canvas changed size).
    pub canvas_dropped: bool,
    /// Compatibility of frame assignments with the retained native mixer.
    /// Only export reports populate this field.
    pub native_timing: Option<sue_io::clip::NativeTiming>,
    /// The writer could not keep some of the animation settings.
    pub timing_loss: bool,
    /// The file already contained contradictory timing at import.
    pub timing_conflict: bool,
}

impl Report {
    /// Avoid replacing the source when native timing and Sue disagree, or
    /// timing details would be lost on reopening even in Sue.
    #[must_use]
    pub fn timing_copy(&self) -> bool {
        self.timing_conflict
            || self.timing_loss
            || self.native_timing == Some(sue_io::clip::NativeTiming::Unsupported)
    }

    /// The names of the layers that came out as `outcome`.
    #[must_use]
    pub fn names(&self, outcome: Outcome) -> Vec<&str> {
        self.lines
            .iter()
            .chain(&self.parts)
            .filter(|line| line.outcome == outcome)
            .map(|line| line.name.as_str())
            .collect()
    }

    /// Whether every layer came out exactly.
    #[must_use]
    pub fn exact(&self) -> bool {
        !self.timing_copy()
            && !self.canvas_dropped
            && self
                .lines
                .iter()
                .chain(&self.parts)
                .all(|line| line.outcome == Outcome::Exact && !line.approximated)
    }

    /// The report in one line of the language in use.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        match self.native_timing {
            _ if self.timing_conflict => parts.push(tr!("clip-report-timing-conflict")),
            Some(sue_io::clip::NativeTiming::Unsupported) => {
                parts.push(tr!("clip-report-stale-timing"))
            }
            Some(sue_io::clip::NativeTiming::Changed) => parts.push(tr!("clip-report-retimed")),
            _ => {}
        }
        let exact = self
            .lines
            .iter()
            .filter(|line| line.outcome == Outcome::Exact)
            .count();
        if exact > 0 {
            parts.push(tr!("clip-report-exact", count = exact));
        }
        let approximated: Vec<&str> = self
            .lines
            .iter()
            .chain(&self.parts)
            .filter(|line| line.outcome == Outcome::Approximated || line.approximated)
            .map(|line| line.name.as_str())
            .collect();
        if !approximated.is_empty() {
            parts.push(tr!(
                "clip-report-approximated",
                names = listed(&approximated)
            ));
        }
        let layers_as = |outcome: Outcome| -> Vec<&str> {
            self.lines
                .iter()
                .filter(|line| line.outcome == outcome)
                .map(|line| line.name.as_str())
                .collect()
        };
        let native = layers_as(Outcome::Native);
        if !native.is_empty() {
            parts.push(tr!("clip-report-native", names = listed(&native)));
        }
        let live = layers_as(Outcome::Live);
        if !live.is_empty() {
            parts.push(tr!("clip-report-live", names = listed(&live)));
        }
        let sue_only = layers_as(Outcome::SueOnly);
        if !sue_only.is_empty() {
            parts.push(tr!("clip-report-sue-only", names = listed(&sue_only)));
        }
        // The picture's own parts have no pixels: Clip Studio does not
        // read them yet, Sue does.
        let for_sue: Vec<&str> = self
            .parts
            .iter()
            .filter(|line| matches!(line.outcome, Outcome::Live | Outcome::SueOnly))
            .map(|line| line.name.as_str())
            .collect();
        if !for_sue.is_empty() {
            parts.push(tr!("clip-report-parts-for-sue", names = listed(&for_sue)));
        }
        let kept = self.names(Outcome::Kept);
        if !kept.is_empty() {
            parts.push(tr!("clip-report-kept", names = listed(&kept)));
        }
        let flattened = self.names(Outcome::Flattened);
        if !flattened.is_empty() {
            parts.push(tr!("clip-report-flattened", names = listed(&flattened)));
        }
        let left_out = self.names(Outcome::LeftOut);
        if !left_out.is_empty() {
            parts.push(tr!("clip-report-left-out", names = listed(&left_out)));
        }
        if self.canvas_dropped {
            parts.push(tr!("clip-report-canvas-dropped"));
        }
        if parts.is_empty() {
            return tr!("clip-report-empty");
        }
        parts.join("; ")
    }
}

/// Up to three names, then how many more.
fn listed(names: &[&str]) -> String {
    let shown = names
        .iter()
        .take(3)
        .map(|name| {
            if name.is_empty() {
                tr!("clip-report-unnamed")
            } else {
                (*name).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > 3 {
        tr!("clip-report-more", names = shown, count = names.len() - 3)
    } else {
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, outcome: Outcome) -> Line {
        Line::new(name, outcome)
    }

    #[test]
    fn the_summary_names_what_was_not_exact() {
        let mut report = Report::default();
        assert_eq!(report.summary(), "nothing to convert");
        report.lines = vec![
            line("Back", Outcome::Exact),
            line("Ink", Outcome::Exact),
            line("Gray", Outcome::Approximated),
            line("Tone", Outcome::Kept),
        ];
        assert!(!report.exact());
        assert_eq!(
            report.summary(),
            "2 layers converted exactly; approximated: Gray; \
             kept as Clip Studio data: Tone"
        );
        report.lines = vec![line("Only", Outcome::Exact)];
        assert!(report.exact());
        assert_eq!(report.summary(), "1 layer converted exactly");
        report.lines = vec![
            line("Ink", Outcome::Exact),
            line("Words", Outcome::Live).lost(true),
            line("Warm", Outcome::SueOnly),
        ];
        report.parts = vec![line("the timeline", Outcome::Live)];
        assert!(!report.exact());
        assert_eq!(
            report.summary(),
            "1 layer converted exactly; approximated: Words; in Clip Studio as \
             their pixels, live again when Sue opens the file: Words; kept for \
             Sue only, empty in Clip Studio: Warm; for Sue, not read by Clip \
             Studio yet: the timeline"
        );
    }
}
