use super::*;
use crate::materials::{self, MaterialKinds};
use sue_core::{Chunk, PixelFormat, RasterTile2D, SueFile, codec::Writer};

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("sue-pack-{}", EntityId::new()))
}

fn scan(path: &Path) -> Library {
    Library::scan(&MaterialKinds::builtin(), Some(path))
}

fn entry(library: &Library, kind: &str, name: &str) -> Entry {
    library
        .entries()
        .into_iter()
        .find(|e| e.material.kind == kind && e.material.name == name)
        .unwrap()
}

fn register(folder: &Path, name: &str, red: u8) -> PathBuf {
    let data = [red, 21, 72, 255].repeat(18);
    let tile = RasterTile2D::from_bytes(6, 3, PixelFormat::Rgba8, data).unwrap();
    materials::register(folder, name, &tile).unwrap()
}

#[test]
fn real_registration_survives_transfer_and_restart_without_path_or_use_history() {
    let root = folder();
    let from = root.join("private-profile");
    let to = root.join("other");
    let name = format!("Ink {}", EntityId::new());
    let path = register(&from, &name, 51);
    // A person's original PNG may also include private text fields.
    let mut original = fs::read(&path).unwrap();
    let mut extra = Vec::new();
    let text = b"Comment\0private-profile";
    extra.extend_from_slice(&(text.len() as u32).to_be_bytes());
    extra.extend_from_slice(b"tEXt");
    extra.extend_from_slice(text);
    extra.extend_from_slice(&sue_core::codec::crc32(&extra[4..]).to_be_bytes());
    let at = original.len() - 12;
    original.splice(at..at, extra);
    fs::write(&path, &original).unwrap();
    let mut props = MaterialProps {
        scale: 1.75,
        tile: true,
        paper: true,
        order: Order::Top,
        unknown: vec!["location\tprivate-profile".to_owned()],
    };
    props.write(&path).unwrap();
    materials::add_file(&from, TIP, &path).unwrap();
    let mut source = scan(&from);
    let image = entry(&source, IMAGE, &name);
    source.set_favorite(image.id, true).unwrap();
    source.used(image.id, 12345).unwrap();
    source
        .set_tags(&[(image.id, vec!["Paper".into(), "grain".into()])])
        .unwrap();
    let pattern = entry(&source, PATTERN, "Checker");
    source
        .set_tags(&[(pattern.id, vec!["squares".into()])])
        .unwrap();

    let bytes = export(&[
        entry(&source, IMAGE, &name),
        entry(&source, TIP, &name),
        entry(&source, PATTERN, "Checker"),
    ])
    .unwrap();
    for private in [
        "private-profile",
        "location\t",
        "file:",
        "sue_paint.material.used",
        "sue_paint.material.uses",
    ] {
        assert!(
            !bytes
                .windows(private.len())
                .any(|window| window == private.as_bytes())
        );
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    fs::rename(&from, root.join("moved")).unwrap();
    let exchange = root.join("collection.suepack");
    fs::write(&exchange, &bytes).unwrap();
    let mut target = scan(&to);
    let pack = inspect(&read(&exchange).unwrap(), &target).unwrap();
    assert_eq!(pack.items().len(), 3);
    let [first, tip, checker] = pack.items() else {
        unreachable!()
    };
    assert_eq!(first.decision, Decision::Add);
    assert_eq!(first.size, [6, 3]);
    assert_eq!(first.thumbnail().unwrap().size, [96, 48]);
    assert_eq!(first.scale, 1.75);
    assert!(first.paper && first.tile && first.top && first.favorite);
    assert_eq!(tip.decision, Decision::Add);
    assert_eq!(checker.decision, Decision::Merge);
    assert_eq!(checker.thumbnail().unwrap().size, [96, 96]);
    assert!(Shared::ptr_eq(&first.png, &pack.clone().items()[0].png));
    assert!(!fs::exists(&to));
    assert!(pack.install(&mut target, &[3]).is_err());
    assert!(!fs::exists(&to));

    let result = pack.install(&mut target, &[2, 0, 0]).unwrap();
    assert_eq!((result.added, result.merged, result.skipped), (1, 1, 1));
    assert!(!fs::exists(to.join("tips")));
    let imported = entry(&target, IMAGE, &name);
    assert_ne!(imported.id, image.id);
    assert_eq!(result.ids[0], imported.id);
    assert_eq!((imported.used, imported.uses), (0, 0));
    assert!(imported.favorite);
    assert_eq!(imported.tags, ["Paper", "grain"]);
    assert_eq!(entry(&target, PATTERN, "Checker").tags, ["squares"]);
    let Source::File(png) = &imported.material.source else {
        unreachable!()
    };
    assert!(png.starts_with(&to));
    props.unknown.clear();
    assert_eq!(MaterialProps::read(png), Some(props));
    assert!(
        crate::material_props::papers()
            .iter()
            .any(|(label, _)| label == &name)
    );
    assert!(target.undo(false).unwrap());
    assert!(!entry(&target, IMAGE, &name).favorite);
    assert!(entry(&target, PATTERN, "Checker").tags.is_empty());
    assert!(target.undo(true).unwrap());
    assert_eq!(pack.install(&mut target, &[1]).unwrap().added, 1);
    assert!(
        crate::brush::shapes()
            .iter()
            .any(|(_, label)| label == &name)
    );
    let mut reopened = scan(&to);
    assert_eq!(entry(&reopened, IMAGE, &name), imported);
    assert_eq!(entry(&reopened, PATTERN, "Checker").tags, ["squares"]);
    assert_eq!(entry(&reopened, TIP, &name).material.name, name);
    let again = inspect(&bytes, &reopened).unwrap();
    assert!(
        again
            .items()
            .iter()
            .all(|i| i.decision == Decision::Duplicate && !i.selectable())
    );
    assert_eq!(again.install(&mut reopened, &[0, 1, 2]).unwrap().skipped, 3);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn conflict_preserves_files_and_settings_and_merges_only_missing_metadata() {
    let root = folder();
    let from = root.join("source");
    let to = root.join("destination");
    register(&from, "Cloud", 60);
    register(&from, "Alias", 60);
    let source = scan(&from);
    let mut cloud = entry(&source, IMAGE, "Cloud");
    let mut alias = entry(&source, IMAGE, "Alias");
    cloud.tags = vec!["Fog".into()];
    alias.tags = vec!["fog".into(), "Sky".into()];
    alias.favorite = true;
    let bytes = export(&[cloud, alias]).unwrap();
    let local = register(&to, "Cloud", 70);
    let original = fs::read(&local).unwrap();
    let orphan = local.with_file_name("Cloud (2).suematerial");
    fs::write(&orphan, b"do not replace").unwrap();
    let mut library = scan(&to);
    let review = inspect(&bytes, &library).unwrap();
    assert_eq!(review.items().len(), 1);
    assert_eq!(
        review.items()[0].decision,
        Decision::Rename("Cloud (3)".into())
    );
    review.install(&mut library, &[0]).unwrap();
    assert_eq!(fs::read(&local).unwrap(), original);
    assert_eq!(fs::read(&orphan).unwrap(), b"do not replace");
    let installed = entry(&library, IMAGE, "Cloud (3)");
    assert_eq!(installed.tags, ["Fog", "Sky"]);
    assert!(installed.favorite);

    library
        .set_tags(&[(installed.id, vec!["Mine".into(), "FOG".into()])])
        .unwrap();
    library.used(installed.id, 444).unwrap();
    let reimport = inspect(&bytes, &library).unwrap();
    assert_eq!(reimport.items()[0].decision, Decision::Merge);
    assert_eq!(reimport.items()[0].local_name.as_deref(), Some("Cloud (3)"));
    let result = reimport.install(&mut library, &[0]).unwrap();
    assert_eq!((result.merged, result.added), (1, 0));
    let merged = entry(&scan(&to), IMAGE, "Cloud (3)");
    assert_eq!(merged.tags, ["Mine", "FOG", "Sky"]);
    assert_eq!(merged.id, installed.id);
    assert_eq!(merged.used, 444);
    assert_eq!(
        inspect(&bytes, &library).unwrap().items()[0].decision,
        Decision::Duplicate
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stale_names_and_external_library_writes_leave_no_imported_files_or_brush() {
    let root = folder();
    let from = root.join("source");
    let to = root.join("destination");
    let name = format!("New {}", EntityId::new());
    let path = register(&from, &name, 33);
    materials::add_file(&from, TIP, &path).unwrap();
    let props = MaterialProps {
        tile: true,
        ..Default::default()
    };
    props.write(&path).unwrap();
    let source = scan(&from);
    let bytes = export(&[entry(&source, IMAGE, &name), entry(&source, TIP, &name)]).unwrap();
    let mut target = scan(&to);
    let before = target.entries();
    let pack = inspect(&bytes, &target).unwrap();
    let collision = register(&to, &name, 91);
    let original = fs::read(&collision).unwrap();
    assert!(pack.install(&mut target, &[0, 1]).is_err());
    assert_eq!(fs::read(&collision).unwrap(), original);
    fs::remove_file(&collision).unwrap();
    let metadata = to.join("library.sue");
    fs::write(&metadata, b"external update").unwrap();
    assert!(pack.install(&mut target, &[0, 1]).is_err());
    assert_eq!(fs::read(&metadata).unwrap(), b"external update");
    assert!(!fs::exists(&collision));
    assert!(!fs::exists(MaterialProps::path_for(&collision)));
    assert!(!fs::exists(to.join("tips").join(format!("{name}.png"))));
    assert!(
        crate::brush::shapes()
            .iter()
            .all(|(_, label)| label != &name)
    );
    assert_eq!(target.entries(), before);
    assert!(!target.history.can_undo());
    fs::remove_dir_all(root).unwrap();
}

fn raw(kind: &str, name: &str, scale: f32, png: &[u8], count: usize, version: u32) -> Vec<u8> {
    let mut out = Writer::new();
    out.len(count);
    for _ in 0..count {
        out.str(kind);
        out.str(name);
        out.bool(false);
        out.len(0);
        out.f32(scale);
        out.bool(false);
        out.bool(false);
        out.bool(false);
        out.bytes(png);
    }
    let mut file = SueFile::new();
    file.set(Chunk {
        tag: *b"MATP",
        version,
        payload: out.into_bytes(),
    });
    file.to_bytes()
}

#[test]
fn invalid_frames_paths_settings_and_decode_budgets_are_refused_before_install() {
    let root = folder();
    let mut library = scan(&root);
    let png = sue_io::encode_png_rgba(1, 1, &[0; 4]).unwrap();
    let good = raw(IMAGE, "Ink", 1., &png, 1, 1);
    for len in 0..good.len() {
        assert!(inspect(&good[..len], &library).is_err());
    }
    let mut damaged = good.clone();
    damaged[40] ^= 1;
    assert!(inspect(&damaged, &library).is_err());
    let mut trailing = good;
    trailing.push(0);
    assert!(inspect(&trailing, &library).is_err());
    for name in [
        r"..\secret",
        "/etc",
        "C:folder",
        "a/b",
        "x.",
        ".",
        "..",
        "a\0b",
    ] {
        assert!(inspect(&raw(IMAGE, name, 1., &png, 1, 1), &library).is_err());
    }
    for scale in [f32::NAN, f32::INFINITY, 0., 11.] {
        assert!(inspect(&raw(IMAGE, "x", scale, &png, 1, 1), &library).is_err());
    }
    assert!(inspect(&raw(IMAGE, "x", 1., &png, 1, 2), &library).is_err());
    assert!(inspect(&raw(IMAGE, "x", 1., &png, MAX_ENTRIES + 1, 1), &library).is_err());
    let mut huge = png.clone();
    huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(inspect(&raw(IMAGE, "x", 1., &huge, 1, 1), &library).is_err());
    let mut bad_picture = png.clone();
    bad_picture[29] ^= 1;
    assert!(inspect(&raw(IMAGE, "x", 1., &bad_picture, 1, 1), &library).is_err());
    let thin = sue_io::encode_png_rgba(4096, 1, &vec![0; 4096 * 4]).unwrap();
    assert!(inspect(&raw(TIP, "x", 1., &thin, 2, 1), &library).is_err());
    let device = inspect(&raw(IMAGE, "CON", 1., &png, 1, 1), &library).unwrap();
    assert_eq!(device.items()[0].decision, Decision::Rename("_CON".into()));
    let unsupported = inspect(
        &raw("external.kind", "Other", 1., b"ignore", 1, 1),
        &library,
    )
    .unwrap();
    assert_eq!(unsupported.items()[0].decision, Decision::Unsupported);
    assert!(unsupported.items()[0].thumbnail().is_none());
    assert_eq!(unsupported.install(&mut library, &[0]).unwrap().skipped, 1);
    assert!(!fs::exists(&root));
}

#[test]
fn a_second_window_cannot_replace_a_newer_library_or_forget_the_next_reload() {
    let root = folder();
    register(&root, "Oak", 72);
    let mut first = scan(&root);
    let id = entry(&first, IMAGE, "Oak").id;
    first.set_favorite(id, true).unwrap();
    let kinds = MaterialKinds::builtin();
    let mut second = crate::hub::MaterialsPlace::default();
    let library = second.library(&kinds, Some(root.clone()));
    let old = entry(library, IMAGE, "Oak");
    first.set_tags(&[(id, vec!["Wood".into()])]).unwrap();
    assert!(library.used(id, 381).is_err());
    assert!(library.stale());
    assert_eq!(entry(library, IMAGE, "Oak"), old);
    let refreshed = second.library(&kinds, Some(root.clone()));
    assert_eq!(entry(refreshed, IMAGE, "Oak").tags, ["Wood"]);
    refreshed.used(id, 381).unwrap();
    assert!(first.undo(false).is_err());
    assert_eq!(entry(&first, IMAGE, "Oak").tags, ["Wood"]);
    let saved = entry(&scan(&root), IMAGE, "Oak");
    assert!(saved.favorite);
    assert_eq!(saved.used, 381);
    assert_eq!(saved.tags, ["Wood"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn removal_rechecks_pixels_and_retires_only_the_selected_material_and_its_settings() {
    use crate::materials::removal::Removal;
    let root = folder();
    let png = register(&root, "Wave", 31);
    let props = MaterialProps {
        tile: true,
        ..MaterialProps::default()
    };
    props.write(&png).unwrap();
    fs::create_dir_all(root.join("tips")).unwrap();
    let tip = root.join("tips/Wave.png");
    fs::write(&tip, fs::read(&png).unwrap()).unwrap();
    props.write(&tip).unwrap();
    let mut library = scan(&root);
    let (image, brush) = (entry(&library, IMAGE, "Wave"), entry(&library, TIP, "Wave"));
    library.set_tags(&[(image.id, vec!["Sea".into()])]).unwrap();
    library.set_favorite(image.id, true).unwrap();
    let kinds = MaterialKinds::builtin();
    let selection = vec![entry(&library, IMAGE, "Wave")];
    let both = Removal::review(vec![selection[0].clone(), brush], &kinds).unwrap();
    assert_ne!(both.labels[0], both.labels[1]);
    let pending = Removal::review(selection.clone(), &kinds).unwrap();
    register(&root, "Wave", 21);
    assert!(pending.apply(&mut library).is_err());
    assert!(fs::exists(&png));
    let pending = Removal::review(selection, &kinds).unwrap();
    let mut other = scan(&root);
    other.used(image.id, 482).unwrap();
    assert!(pending.apply(&mut library).is_err());
    assert!(fs::exists(&png));
    assert!(MaterialProps::read(&png).unwrap().tile);
    pending.apply(&mut other).unwrap();
    assert!(!fs::exists(&png));
    assert!(MaterialProps::read(&png).is_none());
    assert!(fs::exists(&tip));
    assert_eq!(MaterialProps::read(&tip), Some(props));
    register(&root, "Wave", 44);
    let newer = entry(&scan(&root), IMAGE, "Wave");
    assert!(newer.tags.is_empty() && !newer.favorite);
    assert_ne!(image.id, newer.id);
    fs::remove_dir_all(root).unwrap();
}
