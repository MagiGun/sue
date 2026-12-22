//! Navigate the visible diagram through genuine commands and pointer events.

use super::PaintDriver;

#[test]
fn sue_paint_history_graph_switches_at_the_split_and_follows_the_last_visited_tip() {
    let mut paint = PaintDriver::fresh("paint-history-graph");
    let run = |paint: &mut PaintDriver, command: &str| {
        paint.command(command);
        paint.settle(4);
    };
    paint.click_text("History");
    run(&mut paint, "layer.new");
    let split = paint.runtime.engine.history.cursor();
    let step = format!("Step {}", paint.runtime.engine.history.depth());
    run(&mut paint, "layer.new");
    let first = paint.runtime.engine.history.cursor();
    run(&mut paint, "edit.undo");
    run(&mut paint, "layer.new.vector");
    let second = paint.runtime.engine.history.cursor();
    run(&mut paint, "edit.undo");
    assert_eq!(paint.runtime.engine.history.cursor(), split);
    let count = paint.runtime.engine.history.len();

    paint.click_text("View branches");
    let current = paint.rect_of("Current").unwrap();
    let redo = paint.rect_of("Redo path").unwrap();
    let other = paint.rect_of("Branch 1").unwrap();
    let junction = paint.rect_of(&step).unwrap();
    assert!((current.center().y - junction.center().y).abs() < 5.);
    assert!(redo.center().y > other.center().y);
    assert!(other.top() > junction.bottom());
    paint.step(vec![egui::Event::PointerMoved(other.center())]);
    paint.settle(4);
    assert_eq!(paint.runtime.engine.history.cursor(), split);
    assert_eq!(
        paint.runtime.engine.history.preferred_child(split),
        Some(second)
    );

    paint.click_text("Redo path");
    assert_eq!(paint.runtime.engine.history.cursor(), second);
    paint.click_text("View branches");
    paint.click_text("Branch 1");
    assert_eq!(paint.runtime.engine.history.cursor(), first);
    paint.click_text("View branches");
    paint.click_text(&step);
    assert_eq!(paint.runtime.engine.history.cursor(), split);
    run(&mut paint, "edit.redo");
    assert_eq!(paint.runtime.engine.history.cursor(), first);
    assert_eq!(paint.runtime.engine.history.len(), count);
    run(&mut paint, "edit.clear_history");
    assert!(paint.rect_of("View branches").is_none());
}
