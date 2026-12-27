use super::*;
use anim::cels::{drawing, wrap_cel};
use sue_core::txn::Rename;
use sue_core::{ReversibleTransaction, UndoStack};

struct Scene {
    arena: Arena,
    picture: EntityId,
    from: usize,
    to: usize,
    source: EntityId,
    target: EntityId,
    a: EntityId,
    b: EntityId,
    old: EntityId,
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut writer = sue_core::codec::Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

impl Scene {
    fn new() -> Self {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 8,
            height: 8,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        setup::create_timeline(&arena, picture, 12, 18, &setup::Settings::named("Main"))
            .apply(&mut arena)
            .unwrap();
        let (mut make, source, from) = anim::add_folder(&arena, picture, None);
        make.apply(&mut arena).unwrap();
        let (mut make, target, to) = anim::add_folder(&arena, picture, None);
        make.apply(&mut arena).unwrap();
        let (mut make, a) = anim::new_cel(&arena, picture, source, 0).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, b) = anim::new_cel(&arena, picture, source, 4).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, old) = anim::new_cel(&arena, picture, target, 0).unwrap();
        make.apply(&mut arena).unwrap();
        let mut seq = anim::assign(
            timeline(&arena, picture).unwrap(),
            from,
            2,
            None,
            picture,
            18,
        );
        seq = anim::assign(&seq, from, 5, Some(a), picture, 18);
        seq.tracks[from].clips_mut()[1]
            .properties
            .set(WANTED_CEL, "3");
        anim::set(picture, seq, "Holds").apply(&mut arena).unwrap();
        Self {
            arena,
            picture,
            from,
            to,
            source,
            target,
            a,
            b,
            old,
        }
    }

    fn copied(&self) -> Frames {
        copy(
            &self.arena,
            self.picture,
            &Selection::dragged(vec![self.from], 1, 6),
        )
        .unwrap()
    }

    fn shown(&self, index: usize, frame: u32) -> Option<EntityId> {
        let seq = timeline(&self.arena, self.picture).unwrap();
        anim::cel_at(&seq.tracks[index], seq.rate, frame)
    }

    fn paste(&self, frames: &Frames, to: usize, at: u32) -> Result<Option<Edit>, String> {
        change(
            &self.arena,
            self.picture,
            &Selection::dragged(vec![to], 0, 0),
            Operation::PasteCopies(at, frames),
        )
    }

    fn rejects(&self, frames: &Frames, to: usize) {
        let before = bytes(&self.arena);
        assert!(self.paste(frames, to, 8).is_err());
        assert_eq!(before, bytes(&self.arena));
    }

    fn wrap(&mut self) -> EntityId {
        let (wrap, root) = doc::new_folder(&self.arena, self.picture, Some(self.a), true);
        let assign = wrap_cel(&self.arena, self.picture, self.a, root).unwrap();
        wrap.then(assign).apply(&mut self.arena).unwrap();
        root
    }
}

#[test]
fn paste_copies_keeps_holds_blanks_order_and_links_across_repeated_pastes() {
    let mut s = Scene::new();
    for id in [s.a, s.b, s.old] {
        Rename::new(id, "Pose").apply(&mut s.arena).unwrap();
    }
    anim::register(s.a, s.b).apply(&mut s.arena).unwrap();
    let frames = s.copied();
    assert!(frames.has_copied_cels());
    let destination = Selection::dragged(vec![s.to], 8, 8);
    assert!(
        change(
            &s.arena,
            s.picture,
            &destination,
            Operation::Paste(8, &frames)
        )
        .is_err()
    );
    let before = bytes(&s.arena);
    let mut history = UndoStack::new();
    let edit = s.paste(&frames, s.to, 8).unwrap().unwrap();
    history.apply(&mut s.arena, edit).unwrap();
    let a = s.shown(s.to, 8).unwrap();
    let b = s.shown(s.to, 11).unwrap();
    assert_ne!(a, s.a);
    assert_ne!(b, s.b);
    assert_eq!(anim::light_table(&s.arena, a), [b]);
    assert_eq!(anim::cels(&s.arena, s.picture, s.target), [s.old, a, b]);
    assert_eq!(s.shown(s.to, 7), Some(s.old));
    assert_eq!(s.shown(s.to, 9), None);
    assert_eq!(s.shown(s.to, 10), None);
    assert_eq!(s.shown(s.to, 12), Some(a));
    assert_eq!(s.shown(s.to, 13), Some(a));
    assert_eq!(s.shown(s.to, 14), Some(s.old));
    let seq = timeline(&s.arena, s.picture).unwrap();
    assert_eq!(
        wanted_cels(&seq.tracks[s.to], seq.rate),
        [(9, "3".to_owned())]
    );
    let once = bytes(&s.arena);
    let edit = s.paste(&frames, s.to, 15).unwrap().unwrap();
    history.apply(&mut s.arena, edit).unwrap();
    assert_eq!(length(&s.arena, s.picture), 21);
    assert_ne!(s.shown(s.to, 15), Some(a));
    let names: HashSet<_> = anim::cels(&s.arena, s.picture, s.target)
        .into_iter()
        .map(|id| s.arena.get_by_id(id).unwrap().name())
        .collect();
    assert_eq!(names.len(), 5);
    let twice = bytes(&s.arena);
    history.undo(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), once);
    history.undo(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), before);
    history.redo(&mut s.arena).unwrap();
    history.redo(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), twice);
}

#[test]
fn paste_copies_validates_all_rows_and_includes_motion_in_the_same_edit() {
    let mut s = Scene::new();
    let time = |frame| Time::from_frames(frame, Rate::new(12, 1));
    motion::key(
        &s.arena,
        s.source,
        time(1),
        &[(motion::POSITION_X, 6.0)],
        motion::Ease::Hold,
    )
    .apply(&mut s.arena)
    .unwrap();
    anim::register(s.a, s.old).apply(&mut s.arena).unwrap();
    let selection = Selection::dragged(vec![s.from, s.to], 1, 6);
    let frames = copy(&s.arena, s.picture, &selection).unwrap();
    let reversed = Selection::dragged(vec![s.to, s.from], 8, 8);
    let paste = Operation::PasteCopies(8, &frames);
    let mut lock = doc::set(s.old, picture::LOCKED, true);
    lock.apply(&mut s.arena).unwrap();
    let before = bytes(&s.arena);
    assert!(change(&s.arena, s.picture, &selection, paste).is_err());
    assert_eq!(bytes(&s.arena), before);
    lock.revert(&mut s.arena).unwrap();
    let before = bytes(&s.arena);
    let mut edit = change(&s.arena, s.picture, &reversed, paste)
        .unwrap()
        .unwrap();
    edit.apply(&mut s.arena).unwrap();
    let a = s.shown(s.to, 8).unwrap();
    let old = s.shown(s.from, 8).unwrap();
    assert_eq!(anim::light_table(&s.arena, a), [old]);
    assert_ne!(old, s.old);
    assert_eq!(motion::key_times(&s.arena, s.target), [time(8)]);
    edit.revert(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), before);
}

#[test]
fn paste_copies_detaches_folder_pixels_mask_and_drawing_role() {
    let mut s = Scene::new();
    let root = s.wrap();
    let (mut attach, mask) =
        doc::new_mask(&s.arena, root, |x, _| if x < 4 { 1.0 } else { 0.0 }).unwrap();
    attach.apply(&mut s.arena).unwrap();
    drawing::mark(&s.arena, s.picture, s.from, 0, Some(drawing::Role::Key))
        .unwrap()
        .apply(&mut s.arena)
        .unwrap();
    anim::register(root, s.a).apply(&mut s.arena).unwrap();
    let frames = s.copied();
    let mut lock = doc::set(s.a, picture::LOCKED, true);
    lock.apply(&mut s.arena).unwrap();
    s.rejects(&frames, s.to);
    lock.revert(&mut s.arena).unwrap();
    let before = bytes(&s.arena);
    let mut edit = s.paste(&frames, s.from, 8).unwrap().unwrap();
    edit.apply(&mut s.arena).unwrap();
    let copy = s.shown(s.from, 8).unwrap();
    assert_ne!(copy, root);
    assert_eq!(
        drawing::Role::of(s.arena.get_by_id(copy).unwrap()),
        Some(drawing::Role::Key)
    );
    let copied_mask = doc::mask_of(&s.arena, copy).unwrap();
    assert_ne!(copied_mask, mask);
    let pixels = |arena: &Arena, id| doc::raster(arena, id).unwrap().bytes().unwrap().to_vec();
    assert_eq!(pixels(&s.arena, copied_mask), pixels(&s.arena, mask));
    let members = doc::members(&s.arena, s.picture, copy);
    assert_eq!(members.len(), 1);
    let layer = members[0];
    assert_ne!(layer, s.a);
    assert_eq!(anim::light_table(&s.arena, copy), [layer]);
    let mut paint = doc::rewrite(&s.arena, layer, "Ink", |bytes, _, _| bytes[..4].fill(255))
        .unwrap()
        .unwrap();
    paint.apply(&mut s.arena).unwrap();
    assert_ne!(pixels(&s.arena, layer), pixels(&s.arena, s.a));
    paint.revert(&mut s.arena).unwrap();
    edit.revert(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), before);
}

#[test]
fn paste_copies_rejects_stale_or_locked_sources_and_targets_before_any_edit() {
    let mut s = Scene::new();
    let frames = s.copied();
    let other = Scene::new();
    other.rejects(&frames, other.to);
    for id in [s.source, s.target, s.a, s.b, s.old] {
        let mut lock = doc::set(id, picture::LOCKED, true);
        lock.apply(&mut s.arena).unwrap();
        s.rejects(&frames, s.to);
        lock.revert(&mut s.arena).unwrap();
    }
    for index in [s.from, s.to] {
        let mut seq = timeline(&s.arena, s.picture).unwrap().clone();
        seq.tracks[index].locked = true;
        let mut lock = anim::set(s.picture, seq, "Lock");
        lock.apply(&mut s.arena).unwrap();
        s.rejects(&frames, s.to);
        lock.revert(&mut s.arena).unwrap();
    }
    s.rejects(&frames, 0);
    s.rejects(&frames, usize::MAX);
    assert!(s.paste(&frames, s.to, 18).is_err());
    let mixed = copy(
        &s.arena,
        s.picture,
        &Selection::dragged(vec![s.from, 0], 0, 6),
    )
    .unwrap();
    assert!(!mixed.has_copied_cels());
    s.rejects(&mixed, s.to);
    let blank = copy(&s.arena, s.picture, &Selection::dragged(vec![s.from], 2, 3)).unwrap();
    s.rejects(&blank, s.to);
    let mut removed = doc::delete_layers(&s.arena, s.picture, &[s.b]).unwrap();
    removed.apply(&mut s.arena).unwrap();
    s.rejects(&frames, s.to);
    removed.revert(&mut s.arena).unwrap();
    let mut moved = doc::set_folder(&s.arena, s.a, Some(s.target)).unwrap();
    moved.apply(&mut s.arena).unwrap();
    s.rejects(&frames, s.to);
    moved.revert(&mut s.arena).unwrap();
    let mut stale = doc::set_folder(&s.arena, s.old, None).unwrap();
    stale.apply(&mut s.arena).unwrap();
    s.rejects(&frames, s.to);
}

#[test]
fn paste_copies_on_a_world_plane_keeps_its_camera_and_accepts_only_rasters() {
    let mut s = Scene::new();
    let (mut make, camera) = world::create(&s.arena, s.picture, None).unwrap();
    make.apply(&mut s.arena).unwrap();
    let (mut make, plane) = world::add_plane(&s.arena, s.picture, camera).unwrap();
    make.apply(&mut s.arena).unwrap();
    let (mut convert, folder, track) =
        world::cels::convert(&s.arena, s.picture, camera, plane).unwrap();
    convert.apply(&mut s.arena).unwrap();
    let frames = s.copied();
    let mut lock = doc::set(camera, picture::LOCKED, true);
    lock.apply(&mut s.arena).unwrap();
    s.rejects(&frames, track);
    lock.revert(&mut s.arena).unwrap();
    let before = bytes(&s.arena);
    let mut edit = s.paste(&frames, track, 8).unwrap().unwrap();
    edit.apply(&mut s.arena).unwrap();
    let held = world::cels::held(&s.arena, s.picture, folder, 8).unwrap();
    assert_ne!(held, s.a);
    assert_eq!(world::owner(&s.arena, held), Some(camera));
    assert_eq!(world::direct_owner(&s.arena, held), None);
    assert_eq!(world::cels::held(&s.arena, s.picture, folder, 9), None);
    edit.revert(&mut s.arena).unwrap();
    assert_eq!(bytes(&s.arena), before);
    let root = s.wrap();
    let wrapped = s.copied();
    s.rejects(&wrapped, track);
    doc::set(root, anim::ANIMATION, true)
        .apply(&mut s.arena)
        .unwrap();
    s.rejects(&wrapped, s.to);
}
