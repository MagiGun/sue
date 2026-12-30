//! The OLE callback queues a batch and wakes the window that received it.
//! Only a confirmed link goes on a worker. No OLE object leaves this thread.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

use sue_io::{IngestRoute, NativeFormat, sniff_stream};
use sue_windows::drop_target::{Event, Registration};
use windows::Win32::Foundation::HWND;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::fs::image_drop::{self, virtual_file};

mod link;

pub(super) struct Drops {
    _registration: Registration,
    queue: Arc<Mutex<Queue>>,
}

#[derive(Default)]
struct Queue {
    hover: Option<(egui::Pos2, Vec<PathBuf>)>,
    pending: VecDeque<(egui::Pos2, Item, Option<u64>)>,
    downloading: bool,
}

enum Item {
    Files(Vec<PathBuf>),
    Image(&'static str, Vec<u8>),
    Ask(link::ImageLink),
    Failed,
}

/// Virtual files include internet shortcuts. Never trust a name, URL
/// suffix, or content type to select a decoder or launch an applet.
fn picture(bytes: Vec<u8>) -> Option<Item> {
    let IngestRoute::Native(format) = sniff_stream(&bytes) else {
        return None;
    };
    let extension = match format {
        NativeFormat::Png => "png",
        NativeFormat::Jpeg => "jpg",
        NativeFormat::WebP => "webp",
        NativeFormat::Gif => "gif",
        NativeFormat::Bmp => "bmp",
        NativeFormat::Tiff => "tiff",
        NativeFormat::Exr => "exr",
        NativeFormat::JpegXl { .. } => "jxl",
        NativeFormat::Ico => "ico",
        _ => return None,
    };
    Some(Item::Image(extension, bytes))
}

impl Queue {
    fn receive(&mut self, at: egui::Pos2, event: Event) -> bool {
        let item = match event {
            Event::Hover(paths) => {
                self.hover = Some((at, paths));
                return true;
            }
            Event::Move => {
                let Some((point, _)) = &mut self.hover else {
                    return false;
                };
                return std::mem::replace(point, at) != at;
            }
            Event::Leave => {
                self.hover = None;
                return true;
            }
            Event::Files(paths) => Some(Item::Files(paths)),
            Event::Bytes(bytes) => picture(bytes),
            Event::Html(html) => link::from_html(&html),
            Event::Url(url) => link::from_url(&url, false),
        };
        let Some(item) = item else { return false };
        if matches!(item, Item::Ask(_)) && self.downloading {
            return false;
        }
        self.pending.push_back((at, item, None));
        true
    }
}

impl Drops {
    pub(super) fn install(window: &Arc<Window>) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut std::ffi::c_void);
        let queue = Arc::<Mutex<Queue>>::default();
        let target = Arc::clone(&queue);
        let window = Arc::downgrade(window);
        let registration = Registration::install(hwnd, move |point, event| {
            let Some(window) = window.upgrade() else {
                return false;
            };
            let Ok(origin) = window.inner_position() else {
                return false;
            };
            let Some(at) = super::file_point_in_window(
                point,
                [origin.x, origin.y],
                window.scale_factor() as f32,
            ) else {
                return false;
            };
            let accepted = target.lock().is_ok_and(|mut q| q.receive(at, event));
            if accepted {
                window.request_redraw();
            }
            accepted
        })?;
        Some(Self {
            _registration: registration,
            queue,
        })
    }

    pub(super) fn input(
        &self,
        ctx: &egui::Context,
        window: &Arc<Window>,
        raw: &mut egui::RawInput,
    ) {
        let viewport = raw.viewport_id;
        image_drop::set_position(ctx, viewport, None, None);
        let zoom = ctx.zoom_factor().max(0.01);
        let Ok(mut queue) = self.queue.lock() else {
            return;
        };
        if let Some((point, paths)) = &queue.hover {
            raw.events.push(egui::Event::PointerMoved(*point / zoom));
            raw.hovered_files
                .extend(paths.iter().map(|path| egui::HoveredFile {
                    path: Some(path.clone()),
                    ..Default::default()
                }));
        }
        let Some((at, item, downloaded)) = queue.pending.pop_front() else {
            return;
        };
        let more = !queue.pending.is_empty();
        drop(queue);
        if more {
            window.request_redraw();
        }
        match item {
            Item::Files(paths) => raw
                .dropped_files
                .extend(paths.into_iter().map(virtual_file::file)),
            Item::Image(ext, bytes) => raw.dropped_files.push(virtual_file::image(ext, bytes)),
            Item::Ask(link) => {
                let window = Arc::downgrade(window);
                let queue = Arc::downgrade(&self.queue);
                image_drop::ask(
                    ctx,
                    viewport,
                    at / zoom,
                    link.domain().to_owned(),
                    move |request| {
                        fetch(link.clone(), at, request, queue.clone(), window.clone());
                    },
                );
                return;
            }
            Item::Failed => {
                image_drop::failed(ctx, viewport);
                return;
            }
        }
        image_drop::set_position(ctx, viewport, Some(at / zoom), downloaded);
    }
}

fn fetch(
    link: link::ImageLink,
    at: egui::Pos2,
    request: u64,
    queue: Weak<Mutex<Queue>>,
    window: Weak<Window>,
) {
    let Some(queue) = queue.upgrade() else { return };
    if !queue
        .lock()
        .is_ok_and(|mut q| !std::mem::replace(&mut q.downloading, true))
    {
        return;
    }
    let finish = move |item| {
        if let Ok(mut q) = queue.lock() {
            q.downloading = false;
            q.pending.push_back((at, item, Some(request)));
        }
        if let Some(window) = window.upgrade() {
            window.request_redraw();
        }
    };
    let done = finish.clone();
    if std::thread::Builder::new()
        .name("image-drop".into())
        .spawn(move || done(link.fetch().unwrap_or(Item::Failed)))
        .is_err()
    {
        finish(Item::Failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_batch_keeps_order_and_drop_point_and_clears_hover() {
        let mut queue = Queue::default();
        let paths = vec![PathBuf::from("one.jpg"), PathBuf::from("two.png")];
        let at = egui::pos2(123., 45.);
        assert!(queue.receive(egui::Pos2::ZERO, Event::Hover(paths.clone())));
        let over = egui::pos2(80., 31.);
        assert!(queue.receive(over, Event::Move));
        assert!(!queue.receive(over, Event::Move));
        assert_eq!(queue.hover, Some((over, paths.clone())));
        assert!(queue.receive(at, Event::Leave));
        assert!(!queue.receive(over, Event::Move));
        assert!(queue.receive(at, Event::Files(paths.clone())));
        assert!(queue.hover.is_none());
        let Some((point, Item::Files(files), None)) = queue.pending.pop_front() else {
            panic!()
        };
        assert_eq!((point, files), (at, paths));
    }

    #[test]
    fn internet_shortcuts_are_never_imported_as_files() {
        let mut queue = Queue::default();
        let at = egui::pos2(17., 9.);
        assert!(!queue.receive(
            at,
            Event::Bytes(b"[InternetShortcut]\nURL=file://server/a.png".to_vec())
        ));
        assert!(queue.receive(at, Event::Bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec())));
        assert!(
            matches!(queue.pending.pop_front(), Some((point, Item::Image("png", _), None)) if point == at)
        );
        assert!(queue.pending.is_empty());
    }
}
