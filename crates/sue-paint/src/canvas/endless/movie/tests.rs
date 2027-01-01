use super::*;
use sue_picture::endless::{Cell, Kind, Knot, Line, store};

const SIZE_SEEN: [u32; 2] = [320, 180];

fn screen() -> egui::Vec2 {
    vec2(320.0, 180.0)
}

fn spot(cell: Cell, at: [f64; 2], zoom: f64, turn: f64) -> Spot {
    Spot {
        name: String::new(),
        cell,
        at,
        zoom,
        turn,
        flip: [false; 2],
    }
}

/// Where a place that both views are near shows on the screen.
fn shown(place: &Place, cell: &Cell, at: [f64; 2]) -> Option<egui::Pos2> {
    let map = cell.map(&place.cell)?;
    let [x, y] = map.at(at).map(|v| v as f32);
    let viewport = Flight::viewport(SIZE_SEEN);
    Some(place.view.to_screen(viewport, SIZE, pos2(x, y)))
}

#[test]
fn a_flight_goes_all_the_way_without_a_jump() {
    let home = Cell::new(0, 0, 0);
    let deep = home.below(30).beside([400_000_001, 700_000_003]);
    let aside = home.beside([40, -9]);
    let first = spot(home.clone(), [200.0, 300.0], 1.0, 0.0);
    for (from, to) in [
        (first.clone(), spot(deep.clone(), [30.0, 470.0], 1.2, 40.0)),
        (spot(deep, [30.0, 470.0], 1.2, 40.0), first.clone()),
        (first.clone(), spot(aside, [100.0, 100.0], 0.9, 0.0)),
        (first.clone(), first),
    ] {
        let flight = Flight::new(&from, &to, SIZE_SEEN, screen(), None);
        assert!((USUAL[0]..=USUAL[1]).contains(&flight.seconds()));
        let viewport = Flight::viewport(SIZE_SEEN);
        let count = flight.frames();
        let places: Vec<Place> = (0..count)
            .map(|index| flight.at(index as f64 / f64::from(RATE)))
            .collect();
        let near = |a: &Place, b: &Place| {
            let middle = b.view.to_picture(viewport, SIZE, viewport.center());
            let at = shown(a, &b.cell, [middle.x, middle.y].map(f64::from));
            (a.depth() - b.depth()).abs() < 1e-3
                && at.is_some_and(|at| at.distance(viewport.center()) < 0.5)
        };
        assert!(near(&places[0], &Place::of(&from, viewport)));
        assert!(near(&places[count - 1], &Place::of(&to, viewport)));
        // From one picture to the next everything goes only a little way.
        for pair in places.windows(2) {
            assert!((pair[1].depth() - pair[0].depth()).abs() < 0.12);
            for corner in [viewport.min, viewport.center(), viewport.max] {
                let at = pair[1].view.to_picture(viewport, SIZE, corner);
                let was = shown(&pair[0], &pair[1].cell, [at.x, at.y].map(f64::from));
                let far = was.unwrap().distance(corner);
                assert!(far < 30.0, "{far} px in one picture");
            }
        }
    }
}

#[test]
fn a_movie_has_every_picture_of_the_way() {
    let (mut edit, picture) =
        store::create("World", sue_core::Color::srgb8(255, 255, 255)).unwrap();
    let mut arena = sue_core::Arena::new();
    sue_core::ReversibleTransaction::apply(&mut edit, &mut arena).unwrap();
    let layer = sue_model::picture::layers(&arena, picture)
        .into_iter()
        .find(|layer| store::takes_lines(&arena, *layer))
        .unwrap();
    let home = Cell::new(0, 0, 0);
    let line = Line {
        kind: Kind::Ink,
        color: [0.0, 0.0, 0.0],
        opacity: 1.0,
        hardness: 1.0,
        brushed: None,
        order: 1,
        part: 0,
        knots: [[100.0, 100.0], [250.0, 200.0], [400.0, 300.0]]
            .map(|at| Knot {
                at,
                radius: 12.0,
                strength: 1.0,
            })
            .to_vec(),
    };
    let mut edit = store::add(crate::doc::Edit::new("A line"), layer, None, &home, &[line]).0;
    sue_core::ReversibleTransaction::apply(&mut edit, &mut arena).unwrap();
    let mut world = World::default();
    world.follow(&arena, picture);
    let from = spot(home.clone(), [256.0, 256.0], 1.0, 0.0);
    let to = spot(home.below(3), [10.0, 10.0], 1.0, 0.0);
    let flight = Flight::new(&from, &to, SIZE_SEEN, screen(), Some(1.0));
    let bytes = flight
        .write(&world, MovieFormat::MjpegAvi, Steps::NOW)
        .unwrap();
    assert_eq!(flight.frames(), 73);
    let frames = bytes.windows(4).filter(|four| *four == b"00dc").count();
    // Each once with its picture and once in the index.
    assert_eq!(frames, 2 * flight.frames());
}
