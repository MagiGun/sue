//! Borrow drag data only inside the OLE call. The source can provide its
//! own release object, so release every medium exactly once through OLE.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, STREAM_SEEK_SET, TYMED_HGLOBAL,
    TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{PCWSTR, w};

use super::Event;

const IMAGE_LIMIT: usize = 128 * 1024 * 1024;
const TEXT_LIMIT: usize = 16 * 1024 * 1024;

struct Medium(STGMEDIUM);

impl Drop for Medium {
    #[allow(unsafe_code, reason = "return the medium to OLE")]
    fn drop(&mut self) {
        // SAFETY: this is the sole owner of the result of GetData.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn format(id: u16, index: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

#[allow(unsafe_code, reason = "standard OLE registered clipboard formats")]
fn registered(name: PCWSTR, index: i32) -> FORMATETC {
    // SAFETY: the only callers pass static, nul-terminated wide literals.
    format(unsafe { RegisterClipboardFormatW(name) } as u16, index)
}

#[allow(unsafe_code, reason = "ask a drag source for one representation")]
fn get(data: &IDataObject, format: &FORMATETC) -> Option<Medium> {
    if format.cfFormat == 0 {
        return None;
    }
    // SAFETY: the data object is borrowed for this call, the format
    // lives through it, and Medium owns the returned storage on success.
    unsafe { data.GetData(format) }.ok().map(Medium)
}

impl Medium {
    #[allow(unsafe_code, reason = "read the active STGMEDIUM variant")]
    fn global(&self) -> Option<HGLOBAL> {
        if self.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        // SAFETY: tymed selects the hGlobal field of the live medium.
        Some(unsafe { self.0.u.hGlobal })
    }

    #[allow(unsafe_code, reason = "read a bounded stream or locked allocation")]
    fn bytes(&self, limit: usize) -> Option<Vec<u8>> {
        if self.0.tymed == TYMED_ISTREAM.0 as u32 {
            // SAFETY: tymed selects pstm. Borrow, as Medium owns the reference.
            let stream = unsafe { self.0.u.pstm.as_ref() }?;
            return read_stream(stream, limit);
        }
        let handle = self.global()?;
        // SAFETY: the handle belongs to this live medium. Copy only
        // the size of its allocation while locked, then unlock it.
        unsafe {
            let size = GlobalSize(handle);
            if size == 0 || size > limit {
                return None;
            }
            let start = GlobalLock(handle).cast::<u8>();
            if start.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(start, size).to_vec();
            let _ = GlobalUnlock(handle);
            Some(bytes)
        }
    }
}

#[allow(unsafe_code, reason = "IStream exposes Seek and Read through COM")]
fn read_stream(stream: &IStream, limit: usize) -> Option<Vec<u8>> {
    // Some virtual file sources leave the cursor at EOF after writing.
    // Forward-only streams can reject Seek but still allow the first Read.
    // SAFETY: the medium holds the stream alive. No output pointer is needed.
    let _ = unsafe { stream.Seek(0, STREAM_SEEK_SET, None) };
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 32 * 1024];
    loop {
        let mut n = 0;
        // SAFETY: both outputs are live for the synchronous call and
        // the buffer length is exactly the writable byte count.
        unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut n)) }
            .ok()
            .ok()?;
        if n == 0 {
            return (!bytes.is_empty()).then_some(bytes);
        }
        if n as usize > limit - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(chunk.get(..n as usize)?);
    }
}

pub(super) fn files(data: &IDataObject) -> Option<Vec<PathBuf>> {
    paths(&get(data, &format(CF_HDROP.0, -1))?)
}

#[allow(unsafe_code, reason = "read an Explorer file list through the shell")]
fn paths(medium: &Medium) -> Option<Vec<PathBuf>> {
    let handle = HDROP(medium.global()?.0);
    // SAFETY: the HDROP is borrowed from a live CF_HDROP medium. Ask
    // for each length including space for a final nul before reading.
    // ReleaseStgMedium, not DragFinish, owns an OLE drop.
    unsafe {
        let count = DragQueryFileW(handle, u32::MAX, None);
        let mut paths = Vec::new();
        for i in 0..count {
            let len = DragQueryFileW(handle, i, None);
            if len == 0 || len > 32767 {
                return None;
            }
            let mut wide = vec![0; len as usize + 1];
            if DragQueryFileW(handle, i, Some(&mut wide)) != len {
                return None;
            }
            paths.push(OsString::from_wide(&wide[..len as usize]).into());
        }
        (!paths.is_empty()).then_some(paths)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Image,
    Html,
    Url,
}

fn offers() -> [(FORMATETC, Kind); 6] {
    let contents = registered(w!("FileContents"), 0);
    let mut stream = contents;
    stream.tymed = TYMED_ISTREAM.0 as u32;
    [
        (stream, Kind::Image),
        (contents, Kind::Image),
        (registered(w!("PNG"), -1), Kind::Image),
        (registered(w!("image/png"), -1), Kind::Image),
        (registered(w!("HTML Format"), -1), Kind::Html),
        (registered(w!("UniformResourceLocatorW"), -1), Kind::Url),
    ]
}

#[allow(
    unsafe_code,
    reason = "query drag formats without materializing the virtual file"
)]
pub(super) fn has_image_offer(data: &IDataObject) -> bool {
    offers().iter().any(|(format, _)| {
        // SAFETY: no medium is requested, and both borrows outlive the query.
        format.cfFormat != 0 && unsafe { data.QueryGetData(format) }.is_ok()
    })
}

fn single_shortcut(paths: &[PathBuf]) -> bool {
    matches!(paths, [path] if path.extension().is_some_and(|ext|
        ext.eq_ignore_ascii_case("url") || ext.eq_ignore_ascii_case("webloc")))
}

pub(super) fn deliver(data: &IDataObject, mut send: impl FnMut(Event) -> bool) -> bool {
    // A browser can include a shortcut alongside the image. Keep Explorer
    // batches intact, including a shortcut selected alongside other files.
    let shortcut = match files(data) {
        Some(paths) if !single_shortcut(&paths) => return send(Event::Files(paths)),
        other => other,
    };
    for (format, kind) in offers() {
        let limit = match kind {
            Kind::Image => IMAGE_LIMIT,
            _ => TEXT_LIMIT,
        };
        let Some(bytes) = get(data, &format).and_then(|m| m.bytes(limit)) else {
            continue;
        };
        let event = match kind {
            Kind::Image => Event::Bytes(bytes),
            Kind::Html => Event::Html(bytes),
            Kind::Url => {
                let words: Vec<_> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .take_while(|v| *v != 0)
                    .collect();
                let Ok(url) = String::from_utf16(&words) else {
                    continue;
                };
                Event::Url(url)
            }
        };
        if send(event) {
            return true;
        }
    }
    shortcut.is_some_and(|paths| send(Event::Files(paths)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{STGMEDIUM_0, STREAM_SEEK_END};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc};
    use windows::Win32::UI::Shell::SHCreateMemStream;

    #[allow(unsafe_code, reason = "make an OLE allocation for the fixture")]
    fn global(bytes: &[u8]) -> Medium {
        // SAFETY: allocate at least the input length, write exactly that
        // many bytes, and transfer ownership of the unlocked block to Medium.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()).unwrap();
            let destination = GlobalLock(handle).cast::<u8>();
            assert!(!destination.is_null());
            destination.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(handle);
            Medium(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: handle },
                ..Default::default()
            })
        }
    }

    #[test]
    fn explorer_keeps_unicode_long_names_and_order() {
        let names = [
            r"C:\絵\flower.png".to_owned(),
            format!(r"C:\{}\drawing.tif", "folder\\".repeat(55)),
        ];
        // DROPFILES, then a double-nul terminated list of UTF-16 paths.
        let mut bytes = vec![0; 20];
        bytes[0] = 20;
        bytes[16] = 1;
        for name in &names {
            bytes.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        bytes.extend([0, 0]);
        assert_eq!(paths(&global(&bytes)).unwrap(), names.map(PathBuf::from));
    }

    #[test]
    #[allow(
        unsafe_code,
        reason = "exercise a real in-memory Windows OLE object with multiple formats"
    )]
    fn browser_object_prefers_selected_image_and_only_delivers_once() {
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
        use windows::Win32::UI::Shell::SHCreateDataObject;
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // SAFETY: balance the successful initialization on this thread.
                unsafe { OleUninitialize() };
            }
        }
        // SAFETY: no reserved argument. All objects drop before the guard.
        unsafe { OleInitialize(None) }.unwrap();
        let _guard = Apartment;
        // SAFETY: the shell creates a new empty object. No real files or clipboard.
        let object: IDataObject =
            unsafe { SHCreateDataObject(None, None, None::<&IDataObject>) }.unwrap();
        let offer = |format: FORMATETC, bytes: &[u8]| {
            let memory = global(bytes);
            // SAFETY: the format describes the live HGLOBAL. Shell data
            // objects require ownership. Transfer only after success.
            unsafe { object.SetData(&format, &memory.0, true) }.unwrap();
            std::mem::forget(memory);
        };
        let mut shortcut = vec![0; 20];
        shortcut[0] = 20;
        shortcut[16] = 1;
        shortcut.extend(
            r"C:\watch.url"
                .encode_utf16()
                .chain([0, 0])
                .flat_map(u16::to_le_bytes),
        );
        offer(format(CF_HDROP.0, -1), &shortcut);
        let markup =
            br#"<a href="https://example.org/watch"><img src="https://example.org/icon"></a>"#;
        offer(registered(w!("HTML Format"), -1), markup);
        let png = b"\x89PNG\r\n\x1a\n";
        offer(registered(w!("PNG"), -1), png);
        assert!(has_image_offer(&object));
        let mut events = Vec::new();
        assert!(deliver(&object, |event| {
            events.push(event);
            true
        }));
        assert!(matches!(events.as_slice(),[Event::Bytes(bytes)] if bytes.starts_with(png)));
        assert!(deliver(
            &object,
            |event| matches!(event,Event::Html(bytes) if bytes.starts_with(markup))
        ));
    }

    #[test]
    fn only_a_single_browser_shortcut_defers_to_image_data() {
        assert!(single_shortcut(&["photo.URL".into()]));
        assert!(single_shortcut(&["image.WeBloc".into()]));
        assert!(!single_shortcut(&["photo.png".into()]));
        assert!(!single_shortcut(&["photo.url".into(), "photo.jpg".into()]));
    }

    #[test]
    #[allow(unsafe_code, reason = "use an in-memory COM stream as a fixture")]
    fn streams_and_global_memory_are_bounded() {
        let bytes = vec![123; 32 * 1024 + 5];
        let memory = global(&bytes);
        assert!(memory.bytes(100).is_none());
        assert!(memory.bytes(IMAGE_LIMIT).unwrap().starts_with(&bytes));
        let mut position = 0;
        // SAFETY: SHCreateMemStream copies the valid slice during the call.
        // Seek writes to our local while the owned stream remains live.
        let stream = unsafe {
            let stream = SHCreateMemStream(Some(&bytes)).unwrap();
            stream
                .Seek(0, STREAM_SEEK_END, Some(&mut position))
                .unwrap();
            stream
        };
        assert_eq!(position, bytes.len() as u64);
        assert_eq!(read_stream(&stream, bytes.len()).unwrap(), bytes);
        assert!(read_stream(&stream, bytes.len() - 1).is_none());
    }
}
