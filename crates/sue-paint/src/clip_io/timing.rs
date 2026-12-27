//! Match the final exported layer tree to retained native cel assignments.
//! Comparing Sue's path-indexed parts alone misses renamed drawings.
use super::{Outcome, Report};
use sue_io::clip::{ClipDocument, NativeTiming};

pub(super) mod guides;

#[cfg(test)]
mod tests;

pub(super) const CONFLICT: &str = "clip.source_timing_conflict";

pub(super) fn reconcile(
    doc: &mut ClipDocument,
    report: &mut Report,
    timeline: Option<usize>,
    conflicted: bool,
) {
    // A different application may have edited only the native mixer after
    // Sue exported this file. Never use stale parts to undo those edits.
    let timing = if conflicted {
        if doc.native_timing_state() == NativeTiming::Identical {
            NativeTiming::Identical
        } else {
            report.timing_conflict = true;
            NativeTiming::Unsupported
        }
    } else {
        doc.sync_native_timing()
    };
    if timing == NativeTiming::NoNative && doc.timeline.is_none() {
        return;
    }
    report.native_timing = Some(timing);
    if matches!(timing, NativeTiming::Identical | NativeTiming::Changed)
        && let Some(line) = timeline.and_then(|index| report.parts.get_mut(index))
    {
        line.outcome = Outcome::Native;
    }
}
