use super::*;
use sue_core::EntityId;

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sue-frame-files-{}", EntityId::new()));
    std::fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn a_taken_name_stops_the_batch_even_if_it_was_taken_while_rendering() {
    let root = folder();
    let one = root.join("A-0001.png");
    let two = root.join("A-0002.png");
    let temp = root.join(".A-0002.png.sue-part");
    let pictures = Pictures {
        archive: None,
        targets: vec![one.clone(), two.clone()],
    };
    assert_eq!(pictures.first().as_ref(), Some(&one));
    for taken in [&two, &temp] {
        std::fs::write(taken, b"original").unwrap();
        assert!(
            pictures
                .write(Steps::NOW, |send| {
                    send(0, b"first")?;
                    send(1, b"second")
                })
                .is_err()
        );
        assert_eq!(std::fs::read(taken).unwrap(), b"original");
        assert!(!one.exists());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        std::fs::remove_file(taken).unwrap();
    }
    assert!(
        pictures
            .write(Steps::NOW, |send| {
                send(0, b"first")?;
                send(1, b"second")?;
                std::fs::write(&two, b"late writer").unwrap();
                Ok(())
            })
            .is_err()
    );
    assert!(!one.exists());
    assert_eq!(std::fs::read(&two).unwrap(), b"late writer");
    std::fs::remove_file(two).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn an_archive_keeps_folder_names_and_leaves_the_chosen_file_alone_on_error() {
    let root = folder();
    let path = root.join("chosen.zip");
    let pictures = Pictures {
        archive: Some(path.clone()),
        targets: vec![
            Path::new("Color").join("1.png"),
            Path::new("Line").join("1.png"),
        ],
    };
    assert_eq!(pictures.first().as_ref(), Some(&path));
    std::fs::write(&path, b"old").unwrap();
    assert!(
        pictures
            .write(Steps::NOW, |send| {
                send(0, b"color")?;
                Err("interrupted".to_owned())
            })
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    let done = pictures
        .write(Steps::NOW, |send| {
            send(0, b"color")?;
            send(1, b"line")
        })
        .unwrap();
    assert_eq!((done.files, done.frames), (1, 2));
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(done.bytes, bytes.len());
    assert_eq!(
        sue_io::zip::read_zip(&bytes).unwrap(),
        [
            ("Color/1.png".to_owned(), b"color".to_vec()),
            ("Line/1.png".to_owned(), b"line".to_vec())
        ]
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn archive_limit_includes_names_and_directory_and_rejects_parent_paths() {
    let pictures = Pictures {
        archive: Some("Test.zip".into()),
        targets: vec!["x.png".into()],
    };
    let mut out = Vec::new();
    let limit = 22 + 76 + 2 * "x.png".len() + 1;
    assert!(
        pictures
            .write_zip(&mut out, limit - 1, |send| send(0, b"x"))
            .is_err()
    );
    assert!(out.is_empty());
    assert_eq!(
        pictures
            .write_zip(&mut out, limit, |send| send(0, b"x"))
            .unwrap(),
        limit
    );
    assert_eq!(out.len(), limit);
    for invalid in ["../a.png", "/a.png", r"..\a.png", "C:a.png"] {
        assert!(zip_name(Path::new(invalid)).is_err(), "{invalid}");
    }
}
