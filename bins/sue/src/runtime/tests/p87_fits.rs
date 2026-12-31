//! Every tool's settings and every dialog: which words do not fit. By
//! hand: `cargo test -p sue --lib what_does_not_fit -- --ignored
//! --nocapture`.

use std::collections::BTreeMap;

use super::*;
use egui::{Event, Key, Modifiers};

/// The words a frame cut short, each with where they stand.
fn cut(paint: &mut PaintDriver, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
    let raw = next_frame_input(&paint.ctx, events);
    paint.now += Duration::from_millis(16);
    let (runtime, now) = (&mut paint.runtime, paint.now);
    let output = paint
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    let mut found = Vec::new();
    for clipped in &output.shapes {
        let mut look = |shape: &egui::Shape| {
            if let egui::Shape::Text(text) = shape
                && text.galley.elided
            {
                let at = egui::Rect::from_min_size(text.pos, text.galley.size());
                found.push((text.galley.text().to_owned(), at));
            }
        };
        match &clipped.shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(&mut look),
            shape => look(shape),
        }
    }
    output.drop_without_applying_deltas();
    found
}

#[test]
#[ignore = "a list to read, by hand"]
fn what_does_not_fit() {
    let part = std::env::var("SUE_PART").unwrap_or_else(|_| "0/1".to_owned());
    let (part, parts) = part.split_once('/').expect("part/parts");
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let mut said: BTreeMap<String, String> = BTreeMap::new();
    let escape = || Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let names: Vec<&'static str> = sue_paint::registry()
        .iter()
        .filter(|command| !command.is_family())
        .map(|command| command.name)
        .filter(|name| {
            ![
                "file.print",
                "figure.hand",
                "window.companion",
                "window.new",
                "help.",
                "file.quit",
            ]
            .iter()
            .any(|out| name.starts_with(out))
        })
        .collect();
    for command in names.into_iter().skip(part).step_by(parts) {
        let mut paint = PaintDriver::new(&format!("fits-{command}"));
        paint.settle(2);
        paint.command("window.tool_property");
        paint.settle(2);
        let known: Vec<String> = cut(&mut paint, Vec::new())
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        paint.command(command);
        paint.settle(6);
        let times = if command.starts_with("tool.") { 14 } else { 1 };
        for round in 0..times {
            for (text, at) in cut(&mut paint, Vec::new()) {
                if !known.contains(&text) {
                    said.entry(text)
                        .or_insert_with(|| format!("{command} {round} at {at:?}"));
                }
            }
            if times > 1 {
                paint.command("tool.next_sub");
                paint.settle(3);
            }
        }
        paint.step(vec![escape()]);
    }
    for (text, at) in said {
        println!("CUT {text:?}: {at}");
    }
}
