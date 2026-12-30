//! Holes and see-through parts of a material: what shows behind them,
//! what they shade, and which of several lies on top.
use super::*;
use crate::three::{Camera, draw, lines};

const SIZE: [u32; 2] = [128; 2];

fn view() -> View3D {
    View3D {
        yaw: 0.,
        pitch: 0.,
        light: 0.,
        light_height: 0.,
        style: 0,
        shadows: false,
        floor: false,
        ..View3D::default()
    }
}

/// Which way the camera of [`view`] lies.
fn toward() -> f32 {
    let frame = ([0.; 3], 2.);
    Camera::new(&view(), SIZE, frame).eye[2].signum()
}

/// A sheet two wide facing the camera, `near` it from the middle.
fn sheet(surface: &mut Surface, near: f32, color: [f32; 3], skin: u32, finish: Finish) {
    let z = near * toward();
    let first = surface.positions.len() as u32;
    let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
    for [x, y] in corners {
        surface.positions.push([x, y, z]);
        surface.normals.push([0., 0., toward()]);
        surface.colors.push(color);
        surface.uvs.push([(x + 1.) / 2., (1. - y) / 2.]);
    }
    let square = [0, 1, 2, 0, 2, 3].map(|i| first + i);
    surface.indices.extend(square);
    surface.skins.extend([skin; 2]);
    let mut finishes = surface.finishes.to_vec();
    finishes.extend([finish; 2]);
    surface.finishes = finishes.into();
}

/// Eight pixels wide: the left half clear over black, the right green.
fn half_clear() -> Arc<Texture> {
    let row = [[0, 0, 0, 0]; 4]
        .into_iter()
        .chain([[0, 255, 0, 255]; 4])
        .flatten();
    Arc::new(Texture {
        size: [8, 8],
        rgba: row.collect::<Vec<u8>>().repeat(8),
    })
}

fn clear(clear: Clear, opacity: f32) -> Finish {
    Finish {
        clear,
        opacity,
        ..Finish::default()
    }
}

const RED: [f32; 3] = [1., 0., 0.];
const BLUE: [f32; 3] = [0., 0., 1.];
const WHITE: [f32; 3] = [1.; 3];
/// A pixel in the left half of a sheet, one in the right.
const LEFT: usize = 64 * 128 + 50;
const RIGHT: usize = 64 * 128 + 78;

fn render(surface: &Surface, view: &View3D) -> Buffers {
    render_surface(surface, view, SIZE, ([0.; 3], 2.))
}

#[test]
fn holes_show_what_is_behind_and_have_no_dark_rim() {
    let mut surface = Surface {
        textures: vec![half_clear()],
        ..Surface::default()
    };
    sheet(&mut surface, 0., RED, u32::MAX, Finish::default());
    sheet(&mut surface, 0.2, WHITE, 0, clear(Clear::Holes(0.5), 1.));
    for fast in [false, true] {
        let view = View3D { fast, ..view() };
        let drawn = render(&surface, &view);
        assert_eq!(drawn.color[LEFT], RED);
        assert_eq!(drawn.color[RIGHT], [0., 1., 0.]);
        assert!(drawn.depth[LEFT] > drawn.depth[RIGHT] + 0.1);
        // Only the two colors and their mean lie along the edge.
        for x in 40..90 {
            let [r, g, b] = drawn.color[64 * 128 + x];
            assert!((r + g - 1.).abs() < 0.001 && b == 0., "{x}: {r} {g} {b}");
        }
        // Alone, the hole is clear and has an outline.
        let mut alone = Surface {
            textures: surface.textures.clone(),
            ..Surface::default()
        };
        sheet(&mut alone, 0.2, WHITE, 0, clear(Clear::Holes(0.5), 1.));
        let drawn = render(&alone, &view);
        assert!(!drawn.covered(LEFT) && drawn.covered(RIGHT));
        let edge = lines(&drawn, 1., 60.);
        assert!((60..68).any(|x| edge[64 * 128 + x] > 0.));
        let picture = draw(&drawn, &view).unwrap();
        let bytes = picture.bytes().unwrap();
        assert_eq!([bytes[LEFT * 4 + 3], bytes[RIGHT * 4 + 3]], [0, 255]);
    }
}

#[test]
fn half_clear_sheets_mix_from_far_to_near_in_any_order() {
    let half = clear(Clear::Through, 0.5);
    let near = |v: f32, w: f32| (v - w).abs() < 0.004;
    let mut pictures = Vec::new();
    for turned in [false, true] {
        let mut surface = Surface::default();
        let mut sheets = [(0.4, BLUE), (0.2, WHITE)];
        if turned {
            sheets.reverse();
        }
        for (at, color) in sheets {
            sheet(&mut surface, at, color, u32::MAX, half);
        }
        // Alone they let a quarter through.
        let alone = render(&surface, &view());
        assert!(near(alone.cover[LEFT], 0.75));
        sheet(&mut surface, 0., RED, u32::MAX, Finish::default());
        let drawn = render(&surface, &view());
        assert!(near(drawn.cover[LEFT], 1.));
        let [r, g, b] = drawn.color[LEFT];
        assert!(
            near(r, 0.5) && near(g, 0.25) && near(b, 0.75),
            "{r} {g} {b}"
        );
        pictures.push(drawn.color);
    }
    assert_eq!(pictures[0], pictures[1]);
}

#[test]
fn mostly_clear_parts_take_no_outline_and_mostly_solid_ones_do() {
    for (opacity, line) in [(0.3, false), (0.7, true)] {
        let mut surface = Surface::default();
        let finish = clear(Clear::Through, opacity);
        sheet(&mut surface, 0., RED, u32::MAX, finish);
        let drawn = render(&surface, &view());
        assert!(drawn.covered(LEFT));
        assert!((drawn.cover[LEFT] - opacity).abs() < 0.001);
        let edge = lines(&drawn, 1., 60.);
        assert_eq!(edge.iter().any(|e| *e > 0.), line, "{opacity}");
    }
}

#[test]
fn pieces_of_a_drawing_keep_their_order_whichever_is_nearer() {
    for (kind, top) in [(Clear::Pieces, BLUE), (Clear::Through, RED)] {
        let mut surface = Surface::default();
        sheet(&mut surface, 0.2, RED, u32::MAX, clear(kind, 0.999));
        sheet(&mut surface, 0., BLUE, u32::MAX, clear(kind, 0.999));
        let drawn = render(&surface, &view());
        for (seen, want) in drawn.color[LEFT].into_iter().zip(top) {
            assert!((seen - want).abs() < 0.01, "{kind:?}");
        }
    }
}

#[test]
fn light_passes_holes_and_what_is_mostly_clear() {
    let mut surface = Surface {
        textures: vec![half_clear()],
        ..Surface::default()
    };
    sheet(&mut surface, 0., WHITE, 0, clear(Clear::Holes(0.5), 1.));
    let light = [0., 0., toward()];
    let behind = |x: f32| [x, 0., -toward()];
    let shadow = surface.shadow(&surface.positions, light);
    assert_eq!(shadow.lit(behind(-0.5)), 1.);
    assert_eq!(shadow.lit(behind(0.5)), 0.);
    for (opacity, lit) in [(0.3, 1.), (0.7, 0.)] {
        surface.finishes = [clear(Clear::Through, opacity); 2].into();
        surface.skins = vec![u32::MAX; 2];
        let shadow = surface.shadow(&surface.positions, light);
        assert_eq!(shadow.lit(behind(-0.5)), lit);
    }
}

#[test]
fn a_solid_finish_changes_nothing_and_the_preview_limit_fits_six_bits() {
    let mut surface = Surface {
        textures: vec![half_clear()],
        ..Surface::default()
    };
    sheet(&mut surface, 0., WHITE, 0, Finish::default());
    // Clear pixels of a solid material keep their color.
    let drawn = render(&surface, &view());
    assert_eq!(drawn.color[LEFT], [0.; 3]);
    assert!(drawn.faint.is_empty());
    let limit = |kind, opacity| clear(kind, opacity).preview_limit();
    assert_eq!(limit(Clear::Solid, 1.), 0);
    assert_eq!(limit(Clear::Holes(0.), 1.), 1);
    assert_eq!(limit(Clear::Holes(1.), 1.), 61);
    assert_eq!(limit(Clear::Through, 1.), 31);
    assert_eq!(limit(Clear::Through, 0.5), 61);
    assert_eq!(limit(Clear::Through, 0.4), 63);
    assert_eq!(limit(Clear::Holes(0.), 0.), 63);
}

#[test]
fn nothing_shows_through_where_two_triangles_meet() {
    // A pixel left out with drawn ones on all its sides.
    let gaps = |drawn: &Buffers| {
        let [w, h] = drawn.size.map(|n| n as usize);
        (w..w * (h - 1))
            .filter(|&at| (1..w - 1).contains(&(at % w)) && !drawn.covered(at))
            .filter(|&at| {
                [at - 1, at + 1, at - w, at + w]
                    .iter()
                    .all(|&at| drawn.covered(at))
            })
            .count()
    };
    let mut surface = Surface::default();
    sheet(&mut surface, 0., WHITE, u32::MAX, Finish::default());
    let ball = crate::three::shape(1);
    let mesh = ball.to_mesh();
    let (mut sheets, mut balls) = (0, 0);
    for step in 0..60 {
        let turn = step as f32;
        let view = View3D {
            yaw: turn * 1.3 - 39.,
            pitch: 20. - turn * 0.7,
            fast: true,
            ..view()
        };
        sheets += gaps(&render_surface(&surface, &view, [401; 2], ([0.; 3], 2.)));
        balls += gaps(&crate::three::render_buffers(&mesh, &view, [401; 2]));
    }
    assert_eq!((sheets, balls), (0, 0));
}
