//! Sue started on the settings another version left, as after an update.

use super::paint_anim::line_on_canvas;
use super::*;

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let place = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &place);
        } else {
            std::fs::copy(entry.path(), &place).unwrap();
        }
    }
}

/// `SUE_OLD_PROFILE` is a folder with the `config`, `data` and `cache` of
/// another version. Run it before a release with one of the last release.
#[test]
#[ignore = "needs a folder of settings in SUE_OLD_PROFILE"]
fn sue_starts_and_draws_with_the_settings_of_another_version() {
    let old = std::env::var_os("SUE_OLD_PROFILE").expect("SUE_OLD_PROFILE names a folder");
    let (host, root) = temp_host("old-profile");
    copy(std::path::Path::new(&old), &root);
    // The second start reads what the first one kept.
    for start in 0..2 {
        let runtime = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
        let mut paint = PaintDriver::with(runtime.remembering(true), root.clone());
        let shown = paint.texts.iter().map(|(text, _)| text.as_str());
        println!("start {start}: {:?}", shown.collect::<Vec<_>>());
        for text in ["File", "Layer", "Navigator"] {
            assert!(paint.rect_of(text).is_some(), "{text}: {:?}", paint.texts);
        }
        assert!(!paint.runtime.engine.history.can_undo(), "a new canvas");
        line_on_canvas(&mut paint, 0.0);
        paint.settle(10);
        assert!(paint.runtime.engine.history.can_undo(), "a line");
    }
}
