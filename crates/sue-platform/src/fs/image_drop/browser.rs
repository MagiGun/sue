//! The page captures the view before fetching a URL, preparing an image
//! or reading a File. Every completed batch carries its own destination,
//! even when two files have the same name and finish in reverse order.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use egui::{Context, Pos2, Rect, ViewportId};

type Remember = Rc<dyn Fn(&Context, u64, Pos2)>;

pub(crate) struct Release {
    request: u64,
    at: Pos2,
    remember: Option<Remember>,
}

#[derive(Default)]
pub(crate) struct Drops {
    next: u64,
    zoom: f32,
    views: Vec<(Rect, Remember)>,
    preparing: BTreeMap<i32, Release>,
    ready: VecDeque<(Release, Vec<PathBuf>)>,
}

impl Drops {
    pub(crate) fn track(&mut self, rect: Rect, remember: impl Fn(&Context, u64, Pos2) + 'static) {
        self.views.push((rect, Rc::new(remember)));
    }

    fn capture(&mut self, css: Pos2) -> Release {
        self.next = self.next.wrapping_add(1);
        let at = css / self.zoom.max(0.01);
        // A floating canvas is drawn over the main view.
        let remember = self
            .views
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(at))
            .map(|(_, remember)| Rc::clone(remember));
        Release {
            request: self.next,
            at,
            remember,
        }
    }

    /// A link, paste or unnamed file needs preparation in the page
    /// before it can be delivered to the regular drop listener.
    pub(crate) fn start(&mut self, ticket: i32, css: Pos2) {
        let release = self.capture(css);
        self.preparing.insert(ticket, release);
    }

    pub(crate) fn cancel(&mut self, ticket: i32) {
        self.preparing.remove(&ticket);
    }

    pub(crate) fn receive(&mut self, ticket: i32, css: Pos2) -> Release {
        if ticket == 0 {
            // Ordinary local files arrive directly from the browser.
            return self.capture(css);
        }
        // Without the original target the files open independently.
        self.preparing.remove(&ticket).unwrap_or_else(|| {
            let mut release = self.capture(css);
            release.remember = None;
            release
        })
    }

    pub(crate) fn ready(&mut self, release: Release, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.ready.push_back((release, paths));
        }
    }

    pub(crate) fn has_more(&self) -> bool {
        !self.ready.is_empty()
    }

    /// Run one batch per frame and start the next list of visible views.
    pub(crate) fn frame(&mut self, ctx: &Context) -> (Option<Pos2>, Vec<PathBuf>) {
        self.views.clear();
        self.zoom = ctx.zoom_factor();
        let Some((release, paths)) = self.ready.pop_front() else {
            super::set_position(ctx, ViewportId::ROOT, None, None);
            return (None, Vec::new());
        };
        if let Some(remember) = release.remember {
            remember(ctx, release.request, release.at);
        }
        super::set_position(
            ctx,
            ViewportId::ROOT,
            Some(release.at),
            Some(release.request),
        );
        (Some(release.at), paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::image_drop::{is_download, position, request_id};
    use egui::{pos2, vec2};
    use std::cell::RefCell;

    #[test]
    fn delayed_batches_with_the_same_filename_keep_distinct_views_and_release_points() {
        let mut drops = Drops::default();
        let ctx = Context::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let track = |drops: &mut Drops, view: usize| {
            let seen = Rc::clone(&seen);
            drops.track(
                Rect::from_min_size(Pos2::ZERO, vec2(300., 300.)),
                move |_, request, at| {
                    seen.borrow_mut().push((view, request, at));
                },
            );
        };
        let _ = drops.frame(&ctx);
        track(&mut drops, 1);
        track(&mut drops, 2); // Floating view above the first.
        drops.zoom = 2.;
        drops.start(21, pos2(100., 200.));
        let _ = drops.frame(&ctx);
        track(&mut drops, 3);
        drops.start(22, pos2(95., 75.));
        // The second download finishes first. The view has changed again.
        let _ = drops.frame(&ctx);
        track(&mut drops, 4);
        let second = drops.receive(22, Pos2::ZERO);
        let first = drops.receive(21, Pos2::ZERO);
        let one = PathBuf::from("1/drawing.png");
        let two = PathBuf::from("2/drawing.png");
        drops.ready(second, vec![two.clone()]);
        drops.ready(first, vec![one.clone()]);
        assert_eq!(drops.frame(&ctx).1, [two]);
        assert!(is_download(&ctx) && drops.has_more());
        let newer = request_id(&ctx).unwrap();
        assert_eq!(position(&ctx), Some(pos2(95., 75.)));
        assert_eq!(drops.frame(&ctx).1, [one]);
        assert!(is_download(&ctx) && !drops.has_more());
        let older = request_id(&ctx).unwrap();
        assert_ne!(newer, older);
        assert_eq!(position(&ctx), Some(pos2(50., 100.)));
        assert_eq!(
            *seen.borrow(),
            [(3, newer, pos2(95., 75.)), (2, older, pos2(50., 100.))]
        );
        assert_eq!(drops.frame(&ctx), (None, Vec::new()));
        assert!(!is_download(&ctx));
        assert_eq!(request_id(&ctx), None);
    }

    #[test]
    fn local_file_reads_freeze_the_view_and_missing_tickets_never_retarget() {
        let mut drops = Drops::default();
        let ctx = Context::default();
        let _ = drops.frame(&ctx);
        drops.track(Rect::EVERYTHING, |_, _, _| {});
        drops.start(1, Pos2::ZERO);
        drops.cancel(1);
        assert!(drops.receive(1, Pos2::ZERO).remember.is_none());
        let local = drops.receive(0, pos2(10., 20.));
        let _ = drops.frame(&ctx);
        assert!(local.remember.is_some());
        assert!(drops.receive(0, Pos2::ZERO).remember.is_none());
    }
}
