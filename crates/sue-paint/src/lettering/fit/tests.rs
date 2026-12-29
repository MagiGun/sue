//! Fit Text to Balloon on balloons made in Sue and on inked ones, without
//! a window.
use super::*;
use crate::lettering::text_layer;
use sue_core::{
    CHILD, Entity, PixelFormat, RasterTile2D, Relation, ReversibleTransaction, UndoStack, Value,
};
use sue_model::{Mark, mark_kind};

const SIZE: [u32; 2] = [800, 600];
/// The Text tool's settings as Sue starts.
const PLAIN: [f32; 2] = [0.5, 16.0];
const LONG: &str = "I never thought the old lighthouse would still be standing after that storm!";

fn page() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut create, id) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    (arena, id)
}

fn put(arena: &mut Arena, picture: EntityId, entity: Entity) -> EntityId {
    let id = entity.id();
    let order = arena.relations().next_order(picture, CHILD);
    arena.insert(entity);
    arena
        .relate(Relation::new(picture, CHILD, id).ordered(order))
        .unwrap();
    id
}

fn with_balloon(shape: manga::Shape) -> (Arena, EntityId) {
    let (mut arena, picture) = page();
    let balloon = Entity::empty("Speech", manga::BALLOON)
        .with_property(manga::SHAPES, Value::from(manga::encode_shapes(&[shape])));
    put(&mut arena, picture, balloon);
    (arena, picture)
}

fn words(content: &str, at: [f32; 2]) -> Lettering {
    let mut words = Lettering::new(at, [0; 3]);
    words.content = content.to_owned();
    words.size = 48.0;
    words
}

/// `words` on `picture`, fitted.
fn fit(arena: &mut Arena, picture: EntityId, words: &Lettering) -> Result<Lettering, Unfit> {
    let layer = put(arena, picture, text_layer(words, SIZE[0], SIZE[1]).unwrap());
    fit_layer(arena, picture, SIZE, layer, None, PLAIN)
}

/// Every drawn pixel of `words` is inside `shape`.
fn inside(words: &Lettering, shape: &manga::Shape) -> bool {
    let (pixels, _) = words.draw(SIZE[0], SIZE[1]);
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, px)| px[3] > 0)
        .all(|(index, _)| {
            let at = [index as u32 % SIZE[0], index as u32 / SIZE[0]];
            shape.contains(at.map(|v| v as f32 + 0.5))
        })
}

fn ink(words: &Lettering) -> [f32; 4] {
    measure_runs(&words.spec(), &words.runs()).bounds.unwrap()
}

#[test]
fn words_wrap_to_a_round_balloon_and_sit_in_its_middle() {
    let shape = manga::Shape::Ellipse([200.0, 100.0, 600.0, 400.0]);
    let (mut arena, picture) = with_balloon(shape.clone());
    let fitted = fit(&mut arena, picture, &words(LONG, [260.0, 240.0])).unwrap();
    assert!(inside(&fitted, &shape), "{fitted:?}");
    let [x0, y0, x1, y1] = ink(&fitted);
    assert!(((x0 + x1) / 2.0 - 400.0).abs() < 6.0, "{x0} {x1}");
    assert!(((y0 + y1) / 2.0 - 250.0).abs() < 8.0, "{y0} {y1}");
    assert!(
        fitted.size >= 30.0 && fitted.size <= 48.0,
        "{}",
        fitted.size
    );
    assert!(fitted.content.lines().count() >= 3, "{}", fitted.content);
    assert_eq!(fitted.content.replace('\n', " "), LONG, "no letter changes");
    // The line through the middle is longer than the first.
    let long = |line: &str| line.chars().count();
    let lines: Vec<&str> = fitted.content.lines().collect();
    let widest = lines.iter().map(|line| long(line)).max().unwrap();
    assert!(long(lines[0]) < widest, "{lines:?}");
    // Few words keep their size and one line.
    let short = fit(&mut arena, picture, &words("No way.", [300.0, 250.0])).unwrap();
    assert_eq!((short.size, short.content.as_str()), (48.0, "No way."));
}

#[test]
fn a_larger_word_stays_inside_the_balloon() {
    let shape = manga::Shape::Ellipse([250.0, 190.0, 550.0, 410.0]);
    for vertical in [false, true] {
        let (mut arena, picture) = with_balloon(shape.clone());
        let mut words = words("I said NO to the storm and it left", [400.0, 300.0]);
        words.vertical = vertical;
        words.marks.add(Mark::new(7..9, mark_kind::SCALE, 2.0));
        let fitted = fit(&mut arena, picture, &words).unwrap();
        assert!(inside(&fitted, &shape), "vertical {vertical}: {fitted:?}");
        // It is still twice as large as the words around it.
        let scale = fitted
            .marks
            .value_at(fitted.content.find("NO").unwrap(), mark_kind::SCALE);
        assert_eq!(scale.and_then(Value::as_f64), Some(2.0));
    }
}

#[test]
fn a_second_fit_changes_nothing_and_follows_the_balloon() {
    let shape = manga::Shape::Rounded([250.0, 200.0, 500.0, 350.0]);
    let (mut arena, picture) = with_balloon(shape.clone());
    let first = fit(&mut arena, picture, &words(LONG, [300.0, 260.0])).unwrap();
    assert!(first.size < 48.0);
    assert!(inside(&first, &shape));
    assert_eq!(fit(&mut arena, picture, &first).as_ref(), Ok(&first));
    // A larger balloon lets the words grow back, up to the size asked for.
    let larger = manga::Shape::Rounded([60.0, 40.0, 740.0, 560.0]);
    let (mut arena, picture) = with_balloon(larger);
    let grown = fit(&mut arena, picture, &first).unwrap();
    assert_eq!(grown.size, 48.0);
    assert_eq!(grown.content.replace('\n', " "), LONG);
    // A size set by hand after a fit is the new size asked for.
    let mut smaller = first.clone();
    smaller.size = 20.0;
    assert_eq!(fit(&mut arena, picture, &smaller).unwrap().size, 20.0);
}

#[test]
fn typed_breaks_styles_and_readings_stay_with_their_words() {
    let shape = manga::Shape::Ellipse([150.0, 60.0, 650.0, 540.0]);
    let (mut arena, picture) = with_balloon(shape);
    let mut text = words(
        "Wait...\nyou mean the well-known  captain is here",
        [400.0; 2],
    );
    let at = text.content.find("captain").unwrap();
    text.marks.add(Mark::new(at..at + 7, mark_kind::BOLD, true));
    let head = text.content.chars().position(|ch| ch == 'c').unwrap();
    text.set_ruby(head..head + 7, "chief");
    text.size = 90.0;
    let fitted = fit(&mut arena, picture, &text).unwrap();
    assert!(
        fitted.content.starts_with("Wait...\n"),
        "{}",
        fitted.content
    );
    let mark = &fitted.marks.marks()[0];
    assert_eq!(&fitted.content[mark.range.clone()], "captain");
    let ruby = &fitted.ruby[0];
    let read: String = fitted
        .content
        .chars()
        .skip(ruby.range.start)
        .take(ruby.range.len())
        .collect();
    assert_eq!(read, "captain");
    // Both spaces come back when the fit is taken out.
    assert_eq!(fitted.unwrapped().content, text.content);
    assert_eq!(fitted.unwrapped().marks, text.marks);
    assert_eq!(fitted.unwrapped().ruby, text.ruby);
    // Words typed afterwards keep the breaks where they were.
    let mut typed = fitted.clone();
    typed.content.insert_str(0, "Oh! ");
    typed.follow_edit(&fitted.content);
    assert_eq!(typed.unwrapped().content, format!("Oh! {}", text.content));
    // A break taken out by hand is no longer the fit's.
    let mut joined = fitted.clone();
    let (place, _) = joined.fit.as_ref().unwrap().wraps[0].clone();
    let byte = joined.content.char_indices().nth(place).unwrap().0;
    joined.content.replace_range(byte..=byte, " ");
    joined.follow_edit(&fitted.content);
    assert_eq!(
        joined.fit.unwrap().wraps.len() + 1,
        fitted.fit.unwrap().wraps.len()
    );
}

#[test]
fn words_break_at_hyphens_and_never_inside() {
    let content = "half-hearted--well\u{2014}no\u{a0}way";
    let at: Vec<usize> = cuts(&words(content, [0.0; 2]))
        .iter()
        .map(|cut| cut.at)
        .collect();
    let count = content.chars().count();
    assert_eq!(at, [5, 14, 19, count], "after each hyphen and dash only");
    let shape = manga::Shape::Rounded([300.0, 250.0, 420.0, 330.0]);
    let (mut arena, picture) = with_balloon(shape);
    // One long word is made small, never cut, and past that it is refused.
    let word = fit(&mut arena, picture, &words("Lighthouse", [350.0, 290.0])).unwrap();
    assert_eq!(word.content, "Lighthouse");
    assert!(word.size < 48.0);
    assert_eq!(
        fit(&mut arena, picture, &words(LONG, [350.0, 290.0])),
        Err(Unfit::TooSmall)
    );
}

#[test]
fn upright_japanese_fits_in_columns() {
    let shape = manga::Shape::Ellipse([300.0, 80.0, 560.0, 480.0]);
    let (mut arena, picture) = with_balloon(shape.clone());
    let content = "\u{5d50}\u{306e}\u{3042}\u{3068}\u{3067}\u{3082}\u{3001}\u{3042}\u{306e}\u{706f}\u{53f0}\u{306f}\u{307e}\u{3060}\u{7acb}\u{3063}\u{3066}\u{3044}\u{305f}\u{3088}\u{3002}";
    let mut text = words(content, [420.0, 200.0]);
    text.vertical = true;
    for justify in [Justify::Start, Justify::Middle] {
        text.justify = justify;
        let fitted = fit(&mut arena, picture, &text).unwrap();
        assert!(fitted.vertical);
        assert_eq!(fitted.justify, justify, "columns keep their side");
        assert_eq!(fitted.content.replace('\n', ""), content);
        assert!(fitted.content.lines().count() > 1, "{}", fitted.content);
        for line in fitted.content.lines() {
            assert!(
                !line.starts_with(['\u{3001}', '\u{3002}', '\u{3063}']),
                "{line}"
            );
        }
        assert!(inside(&fitted, &shape), "{fitted:?}");
        let [x0, _, x1, _] = ink(&fitted);
        assert!(((x0 + x1) / 2.0 - 430.0).abs() < 10.0, "{x0} {x1}");
        assert_eq!(fitted.unwrapped().content, content);
    }
}

#[test]
fn a_drawn_outline_is_a_balloon_when_it_is_closed() {
    let ring = manga::Shape::Ellipse([200.0, 100.0, 600.0, 400.0]);
    let gap = |[x, y]: [f32; 2]| (395.0..405.0).contains(&x) && y < 200.0;
    for open in [false, true] {
        let (mut arena, picture) = page();
        let inner = manga::Shape::Ellipse([206.0, 106.0, 594.0, 394.0]);
        let mut pixels = vec![0_u8; (SIZE[0] * SIZE[1] * 4) as usize];
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let at = [index as u32 % SIZE[0], index as u32 / SIZE[0]].map(|v| v as f32 + 0.5);
            if ring.contains(at) && !inner.contains(at) && !(open && gap(at)) {
                *pixel = [0, 0, 0, 255];
            }
        }
        let raster =
            RasterTile2D::from_bytes(SIZE[0], SIZE[1], PixelFormat::Rgba8, pixels).unwrap();
        let ink = Entity::new("Ink", raster).with_class(sue_model::class::LAYER);
        put(&mut arena, picture, ink);
        let fitted = fit(&mut arena, picture, &words(LONG, [260.0, 240.0]));
        if open {
            assert_eq!(fitted, Err(Unfit::NoBalloon), "the ink has a gap");
        } else {
            let fitted = fitted.unwrap();
            assert!(inside(&fitted, &inner), "{fitted:?}");
            assert!(fitted.size >= 30.0, "{}", fitted.size);
        }
    }
    let (mut arena, picture) = page();
    assert_eq!(
        fit(&mut arena, picture, &words("Alone", [300.0, 300.0])),
        Err(Unfit::NoBalloon)
    );
}

#[test]
fn a_fit_is_one_undo_step_and_reads_back() {
    let shape = manga::Shape::Ellipse([200.0, 100.0, 600.0, 400.0]);
    let (mut arena, picture) = with_balloon(shape);
    let before = words(LONG, [260.0, 240.0]);
    let layer = put(
        &mut arena,
        picture,
        text_layer(&before, SIZE[0], SIZE[1]).unwrap(),
    );
    let fitted = fit_layer(&arena, picture, SIZE, layer, None, PLAIN).unwrap();
    let mut history = UndoStack::new();
    let edit = retext(&arena, layer, &fitted, SIZE[0], SIZE[1]).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let of = |arena: &Arena| Lettering::of(arena.get_by_id(layer).unwrap()).unwrap();
    assert_eq!(of(&arena), fitted);
    assert_eq!(history.depth(), 1);
    // Words that were never fitted write no property and take one away.
    let plain = Lettering {
        fit: None,
        ..fitted.clone()
    };
    let edit = retext(&arena, layer, &plain, SIZE[0], SIZE[1]).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert!(
        arena
            .get_by_id(layer)
            .unwrap()
            .property("text.fit")
            .is_none()
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(of(&arena), fitted);
    history.undo(&mut arena).unwrap();
    assert_eq!(of(&arena), before);
}
