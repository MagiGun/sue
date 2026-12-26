//! A separate test executable keeps this irreversible process setting
//! out of the desktop and ordinary headless tests.

use std::io::ErrorKind;
use std::path::Path;

use sue_platform::{self as platform, Picking, camera, screen};

#[test]
fn agent_session_blocks_desktop_access_across_threads() {
    assert!(!platform::is_agent_session());
    platform::isolate_agent_session();
    platform::isolate_agent_session();

    std::thread::spawn(|| {
        assert!(platform::is_agent_session());
        assert!(!camera::available());
        assert_eq!(camera::cameras(), Err(camera::CameraError::Denied));
        assert!(matches!(
            camera::open_source(None, camera::CameraStream::MODEST),
            Err(camera::CameraError::Denied)
        ));
        assert!(!screen::available());
        assert_eq!(
            screen::pixel_at(0, 0),
            Err(screen::ScreenError::Unsupported)
        );
        assert!(matches!(
            screen::ScreenPick::start(false, String::new(), Box::new(|| {})),
            Err(screen::ScreenError::Unsupported)
        ));
        assert!(platform::copy_text("agent").is_err());
        assert!(platform::paste_text().is_none());
        assert!(platform::paste_image().is_none());
    })
    .join()
    .unwrap();

    // Refuse before probing a missing path or trying to open any app.
    let path = Path::new("");
    for result in [
        platform::open_document(path),
        platform::reveal_file(path),
        platform::reveal_folder(path),
        platform::open_url("").map(drop),
    ] {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }
    assert!(platform::file_manager().is_none());
    assert_eq!(platform::pick_open_file("", None, &[]), Picking::Cancelled);
    assert_eq!(
        platform::pick_open_files("", None, &[]),
        Err(Picking::Cancelled)
    );
    assert_eq!(platform::pick_folder("", None), Picking::Cancelled);
    assert_eq!(
        platform::pick_save_file("", None, "", &[]),
        Picking::Cancelled
    );
}
