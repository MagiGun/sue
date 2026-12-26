//! A browser can supply an image with no file on disk. Give each such
//! image a transient path for the usual file routing, valid while the
//! dropped-file handle lives. It must never become a save destination.

use std::path::Path;
use std::sync::Arc;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod browser;

/// The browser can start reading a file between frames. Its targets
/// need the view that was actually shown at the time of release.
pub const TRACK_VIEWS: bool = cfg!(target_arch = "wasm32");

/// Register the displayed view for drops until the next frame. The
/// callback replays the captured view on delivery, before the app reads
/// the files. Keep only coordinates and stable IDs in the callback.
pub fn track_view(rect: egui::Rect, remember: impl Fn(&egui::Context, u64, egui::Pos2) + 'static) {
    #[cfg(target_arch = "wasm32")]
    crate::web::page::track_view(rect, remember);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (rect, remember);
}

/// Borrow the encoded bytes of a virtual drop on the UI thread.
#[must_use]
pub fn bytes(path: &Path) -> Option<Arc<Vec<u8>>> {
    #[cfg(target_os = "windows")]
    {
        virtual_file::bytes(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        None
    }
}

#[cfg(any(target_os = "windows", all(test, not(target_arch = "wasm32"))))]
pub(crate) mod virtual_file {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Weak;
    use std::sync::atomic::{AtomicU64, Ordering};

    thread_local! {
        static IMAGES: RefCell<HashMap<PathBuf, Weak<Vec<u8>>>> = RefCell::default();
    }

    #[derive(Debug)]
    struct Dropped {
        path: PathBuf,
        image: Option<Arc<Vec<u8>>>,
    }

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.path
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            if let Some(bytes) = &self.image {
                return Ok(bytes.as_ref().clone());
            }
            crate::fs::read(&self.path).map_err(|error| error.to_string())
        }
    }

    pub(crate) fn file(path: PathBuf) -> egui::DroppedFileHandle {
        Arc::new(Dropped { path, image: None })
    }

    pub(crate) fn image(extension: &'static str, data: Vec<u8>) -> egui::DroppedFileHandle {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        // Angle brackets cannot name a real directory on Windows.
        let path = Path::new("<image-drop>").join(format!(
            "Image-{}.{extension}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let image = Arc::new(data);
        IMAGES.with_borrow_mut(|images| {
            images.retain(|_, bytes| bytes.strong_count() != 0);
            images.insert(path.clone(), Arc::downgrade(&image));
        });
        Arc::new(Dropped {
            path,
            image: Some(image),
        })
    }

    pub(super) fn bytes(path: &Path) -> Option<Arc<Vec<u8>>> {
        IMAGES.with_borrow(|images| images.get(path)?.upgrade())
    }

    #[test]
    fn only_the_current_virtual_drop_has_in_memory_bytes() {
        let one = image("png", vec![1, 2]);
        let two = image("png", vec![3, 4]);
        let path = one.path().to_owned();
        assert_ne!(path, two.path());
        assert_eq!(bytes(&path).unwrap().as_slice(), [1, 2]);
        assert!(bytes(file(PathBuf::from("Image-1.png")).path()).is_none());
        drop(one);
        assert!(bytes(&path).is_none());
        assert_eq!(bytes(two.path()).unwrap().as_slice(), [3, 4]);
    }
}

fn key(viewport: egui::ViewportId) -> egui::Id {
    viewport.0.with("sue-image-drop")
}

#[derive(Clone, Copy)]
struct Landing {
    at: egui::Pos2,
    request: Option<u64>,
    downloaded: bool,
}

fn landing(ctx: &egui::Context) -> Option<Landing> {
    let id = key(ctx.viewport_id());
    ctx.data(|d| d.get_temp(id))
}

/// Location in this window's points at release, even for a delayed answer.
#[must_use]
pub fn position(ctx: &egui::Context) -> Option<egui::Pos2> {
    landing(ctx).map(|event| event.at)
}

/// The same ID on the first frame of a question and when its image
/// arrives. This lets the editor verify the intended canvas is still open.
#[must_use]
pub fn request_id(ctx: &egui::Context) -> Option<u64> {
    landing(ctx).and_then(|event| event.request)
}

/// True only on the frame when a downloaded image is delivered.
#[must_use]
pub fn is_download(ctx: &egui::Context) -> bool {
    landing(ctx).is_some_and(|event| event.downloaded)
}

#[cfg(any(target_os = "windows", target_arch = "wasm32", test))]
pub(crate) fn set_position(
    ctx: &egui::Context,
    viewport: egui::ViewportId,
    at: Option<egui::Pos2>,
    downloaded: Option<u64>,
) {
    ctx.data_mut(|d| match at {
        Some(at) => {
            d.insert_temp(
                key(viewport),
                Landing {
                    at,
                    request: downloaded,
                    downloaded: downloaded.is_some(),
                },
            );
        }
        None => d.remove::<Landing>(key(viewport)),
    });
}

#[derive(Clone)]
struct Question {
    domain: String,
    fetch: Arc<dyn Fn() + Send + Sync>,
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn ask(
    ctx: &egui::Context,
    viewport: egui::ViewportId,
    at: egui::Pos2,
    domain: String,
    fetch: impl Fn(u64) + Send + Sync + 'static,
) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static REQUEST: AtomicU64 = AtomicU64::new(1);
    let id = key(viewport);
    ctx.data_mut(|d| {
        if d.get_temp::<Question>(id).is_none() {
            let request = REQUEST.fetch_add(1, Ordering::Relaxed);
            d.insert_temp(
                id,
                Landing {
                    at,
                    request: Some(request),
                    downloaded: false,
                },
            );
            d.insert_temp(
                id,
                Question {
                    domain,
                    fetch: Arc::new(move || fetch(request)),
                },
            );
        }
    });
}

/// Host awaiting confirmation for a single dropped image.
#[must_use]
pub fn domain(ctx: &egui::Context) -> Option<String> {
    let id = key(ctx.viewport_id());
    ctx.data(|d| d.get_temp::<Question>(id)).map(|q| q.domain)
}

/// Resolve the outstanding question, at most once.
pub fn answer(ctx: &egui::Context, accept: bool) {
    let id = key(ctx.viewport_id());
    let question = ctx.data_mut(|d| {
        let question = d.get_temp::<Question>(id);
        d.remove::<Question>(id);
        question
    });
    if accept && let Some(question) = question {
        (question.fetch)();
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn failed(ctx: &egui::Context, viewport: egui::ViewportId) {
    ctx.data_mut(|d| d.insert_temp(key(viewport), true));
}

/// Report a failed, explicitly requested download once.
#[must_use]
pub fn take_failure(ctx: &egui::Context) -> bool {
    let id = key(ctx.viewport_id());
    ctx.data_mut(|d| d.remove_temp::<bool>(id))
        .unwrap_or_default()
}

#[test]
fn only_confirmation_fetches_and_only_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ctx = egui::Context::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let request = || {
        let calls = Arc::clone(&calls);
        ask(
            &ctx,
            egui::ViewportId::ROOT,
            egui::pos2(15., 16.),
            "example.org".into(),
            move |_| {
                calls.fetch_add(1, Ordering::Relaxed);
            },
        );
    };
    request();
    assert_eq!(domain(&ctx).as_deref(), Some("example.org"));
    answer(&ctx, false);
    assert!(domain(&ctx).is_none());
    request();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    answer(&ctx, true);
    answer(&ctx, true);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn download_identity_and_position_only_appear_on_the_two_matching_frames() {
    let ctx = egui::Context::default();
    let viewport = egui::ViewportId::ROOT;
    let point = egui::pos2(130., 44.);
    let (tx, rx) = std::sync::mpsc::channel();
    ask(
        &ctx,
        viewport,
        point,
        "images.example.org".into(),
        move |id| {
            tx.send(id).unwrap();
        },
    );
    let request = request_id(&ctx).unwrap();
    assert_eq!(position(&ctx), Some(point));
    assert!(!is_download(&ctx));
    set_position(&ctx, viewport, None, None);
    ask(
        &ctx,
        viewport,
        egui::Pos2::ZERO,
        "other.example.org".into(),
        |_| {},
    );
    assert_eq!(request_id(&ctx), None);
    assert_eq!(position(&ctx), None);
    answer(&ctx, true);
    let delivered = rx.try_recv().unwrap();
    assert_eq!(request, delivered);
    set_position(&ctx, viewport, Some(point), Some(delivered));
    assert_eq!(request_id(&ctx), Some(request));
    assert!(is_download(&ctx));
    set_position(&ctx, viewport, Some(point), None);
    assert_eq!(request_id(&ctx), None);
    assert!(!is_download(&ctx));
    ask(&ctx, viewport, point, "images.example.org".into(), |_| {});
    assert_ne!(request_id(&ctx), Some(request));
}
