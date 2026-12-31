//! Sue Paint's Story commands, each run through the registry as the
//! menus, the keys and Auto Actions run it: every one runs, grays out
//! where it cannot work, and every one that changes the work undoes to
//! exactly the state before it and redoes to exactly the state after.

use std::collections::BTreeMap;

use super::*;

/// The whole arena as data: every entity's bytes by id, and every
/// relation. Two states are equal when entities, ids, components,
/// properties and relations all are.
#[derive(Debug, PartialEq)]
struct State {
    entities: BTreeMap<sue_core::EntityId, Vec<u8>>,
    relations: sue_core::RelationStore,
}

fn state(driver: &PaintDriver) -> State {
    let arena = &driver.runtime.engine.world.arena;
    State {
        entities: arena
            .iter()
            .map(|(_, entity)| {
                let mut out = sue_core::codec::Writer::new();
                entity.encode(&mut out);
                (entity.id(), out.into_bytes())
            })
            .collect(),
        relations: arena.relations().clone(),
    }
}

/// What differs between two states, for a failing test's message.
fn differences(driver: &PaintDriver, wanted: &State, found: &State) -> String {
    let arena = &driver.runtime.engine.world.arena;
    let name = |id: &sue_core::EntityId| {
        arena.get_by_id(*id).map_or_else(
            |_| format!("{id} (gone)"),
            |entity| format!("{id} {} {:?}", entity.class(), entity.name()),
        )
    };
    let mut out = Vec::new();
    for (id, bytes) in &wanted.entities {
        match found.entities.get(id) {
            None => out.push(format!("missing {}", name(id))),
            Some(other) if other != bytes => out.push(format!("changed {}", name(id))),
            Some(_) => {}
        }
    }
    for id in found.entities.keys() {
        if !wanted.entities.contains_key(id) {
            out.push(format!("extra {}", name(id)));
        }
    }
    if wanted.relations != found.relations {
        out.push("relations differ".to_owned());
    }
    out.join("; ")
}

fn paint() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

/// The picture shown.
fn current(driver: &PaintDriver) -> sue_core::EntityId {
    driver
        .runtime
        .applets
        .get(&paint())
        .and_then(|applet| applet.focus())
        .expect("a picture is open")
}

/// The pages of the shown picture's story (none outside a story).
fn pages(driver: &PaintDriver) -> Vec<sue_core::EntityId> {
    let arena = &driver.runtime.engine.world.arena;
    sue_paint::story::story_of(arena, current(driver))
        .map(|story| sue_paint::story::pages(arena, story))
        .unwrap_or_default()
}

/// Exercise the desktop dialog at laptop size without creating a native
/// window. Keep the clip too, so a button outside its column fails.
fn check_story_editor_fit(driver: &mut PaintDriver) {
    check_story_controls_fit(
        driver,
        [
            "Find exact text",
            "Replace with",
            "Replace here",
            "Replace all",
            "Text layers",
            "Original page with draft outline",
            "Original",
            "Draft",
            "Revert layer",
            "Language drafts",
            "Lettering Styles",
            "OK",
            "Cancel",
        ],
    );
}

fn check_story_controls_fit<const N: usize>(driver: &mut PaintDriver, wanted: [&str; N]) {
    let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1366.0, 768.0));
    let mut shown = Vec::new();
    for _ in 0..12 {
        shown.clear();
        let mut raw = next_frame_input(&driver.ctx, Vec::new());
        raw.screen_rect = Some(screen);
        driver.now += Duration::from_millis(16);
        let output = driver
            .ctx
            .run_ui(raw, |ui| driver.runtime.ui(ui, &mut NoTextures, driver.now));
        for clipped in &output.shapes {
            let mut visible = |shape: &egui::Shape| {
                if let egui::Shape::Text(text) = shape {
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    if screen
                        .intersect(clipped.clip_rect)
                        .expand(1.0)
                        .contains_rect(rect)
                    {
                        shown.push(text.galley.text().to_owned());
                    }
                }
            };
            match &clipped.shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(&mut visible),
                shape => visible(shape),
            }
        }
        output.drop_without_applying_deltas();
    }
    for label in wanted {
        assert!(
            shown.iter().any(|name| name == label),
            "{label} should fit on the laptop screen: {shown:?}"
        );
    }
}

#[test]
fn story_editor_proofreads_an_imported_script_without_changing_the_art_until_ok() {
    let mut driver = PaintDriver::new("paint-story-editor");
    driver.command("story.add");
    driver.command("story.first");
    driver.settle(3);
    let path = driver.root.join("lines.txt");
    std::fs::create_dir_all(&driver.root).unwrap();
    std::fs::write(&path, "red kite\n\u{c}\nred fox").unwrap();
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "story-text", "Batch Import Text"),
            path,
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(3);
    let words = |driver: &PaintDriver| {
        let arena = &driver.runtime.engine.world.arena;
        pages(driver)
            .iter()
            .flat_map(|page| sue_paint::doc::layers(arena, *page))
            .filter_map(|layer| {
                let text = arena
                    .get_by_id(layer.id)
                    .ok()?
                    .property("text.content")?
                    .as_str()?;
                Some(text.to_owned())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(words(&driver), ["red kite", "red fox"]);
    driver.command("story.editor");
    check_story_editor_fit(&mut driver);
    driver.settle(6);
    let change = |driver: &mut PaintDriver| {
        driver.click_text("Find exact text");
        driver.step(vec![egui::Event::Text("red".to_owned())]);
        driver.click_text("Replace with");
        driver.step(vec![egui::Event::Text("blue".to_owned())]);
        driver.click_text("Replace all");
        assert!(driver.rect_of("blue kite").is_some());
        assert!(driver.rect_of("blue fox").is_some());
        assert_eq!(words(driver), ["red kite", "red fox"]);
    };
    change(&mut driver);
    driver.click_text("Cancel");
    assert_eq!(words(&driver), ["red kite", "red fox"]);
    driver.command("story.editor");
    driver.settle(8);
    change(&mut driver);
    driver.click_text("OK");
    assert_eq!(words(&driver), ["blue kite", "blue fox"]);
    undo(&mut driver);
    assert_eq!(words(&driver), ["red kite", "red fox"]);
    redo(&mut driver);
    assert_eq!(words(&driver), ["blue kite", "blue fox"]);
    let _ = std::fs::remove_dir_all(&driver.root);
}

#[test]
fn lettering_styles_preview_cancel_then_reuse_a_saved_size_in_one_undo() {
    let mut driver = PaintDriver::new("paint-lettering-styles");
    let path = driver.root.join("speech.txt");
    std::fs::create_dir_all(&driver.root).unwrap();
    std::fs::write(&path, "Red fox").unwrap();
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "story-text", "Batch Import Text"),
            path,
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(4);
    let size = |driver: &PaintDriver| {
        let arena = &driver.runtime.engine.world.arena;
        sue_paint::doc::layers(arena, current(driver))
            .into_iter()
            .find_map(|info| {
                let layer = arena.get_by_id(info.id).ok()?;
                (layer.property("text.content")?.as_str()? == "Red fox")
                    .then(|| layer.property("text.size")?.as_f64())
                    .flatten()
            })
            .unwrap()
    };
    let original = size(&driver);
    let requested = if original > 20. { 18. } else { 22. };
    driver.command("story.lettering");
    check_story_controls_fit(
        &mut driver,
        [
            "Back to text",
            "Saved styles",
            "Style name",
            "Save style",
            "Type size",
            "Width",
            "Height",
            "Minimum size",
            "Shrink to fit",
            "Stage lettering",
            "OK",
            "Cancel",
        ],
    );
    driver.settle(7);
    driver.ctx.enable_accesskit();
    let raw = next_frame_input(&driver.ctx, Vec::new());
    driver.now += Duration::from_millis(16);
    let output = driver
        .ctx
        .run_ui(raw, |ui| driver.runtime.ui(ui, &mut NoTextures, driver.now));
    let field = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|u| &u.nodes)
        .filter(|(_, node)| node.label() == Some("Type size"))
        .filter_map(|(_, node)| node.bounds())
        .max_by(|a, b| a.x0.total_cmp(&b.x0))
        .unwrap();
    let at = Pos2::new(
        ((field.x0 + field.x1) / 2.) as f32,
        ((field.y0 + field.y1) / 2.) as f32,
    );
    output.drop_without_applying_deltas();
    driver.step(vec![egui::Event::PointerMoved(at)]);
    driver.step(vec![primary(at, true)]);
    driver.step(vec![primary(at, false)]);
    driver.settle(3);
    driver.step(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
    driver.step(vec![egui::Event::Text(requested.to_string())]);
    driver.click_text("Style name");
    driver.step(vec![egui::Event::Text("Dialogue".into())]);
    driver.click_text("Save style");
    assert!(driver.rect_of("Dialogue").is_some(), "{:?}", driver.texts);
    driver.click_text("Stage lettering");
    assert_eq!(size(&driver), original);
    driver.click_text("Cancel");
    assert_eq!(size(&driver), original);
    driver.command("story.editor");
    driver.settle(6);
    driver.click_text("Lettering Styles");
    driver.click_text("Current lettering");
    driver.click_text("Dialogue");
    driver.click_text("Stage lettering");
    assert_eq!(size(&driver), original);
    driver.click_text("OK");
    assert_eq!(size(&driver), requested);
    undo(&mut driver);
    assert_eq!(size(&driver), original);
    redo(&mut driver);
    assert_eq!(size(&driver), requested);
    let _ = std::fs::remove_dir_all(&driver.root);
}

#[test]
fn script_exchange_reviews_a_table_then_restores_original_after_reopening() {
    let mut driver = PaintDriver::new("paint-script-exchange");
    let path = driver.root.join("script.txt");
    std::fs::create_dir_all(&driver.root).unwrap();
    std::fs::write(&path, "Red fox").unwrap();
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "story-text", "Batch Import Text"),
            path,
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(3);
    let open = |driver: &mut PaintDriver| {
        driver.command("story.editor");
        driver.settle(8);
        driver.click_text("Language drafts");
    };
    open(&mut driver);
    check_story_controls_fit(
        &mut driver,
        [
            "Back to text",
            "Export table",
            "Import table",
            "Stage selected",
            "On page",
            "Proposed text",
        ],
    );
    let path = driver.root.join("Script.tsv");
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(
                Some(paint()),
                "story-script-export",
                "Export table",
                "Script.tsv",
            ),
            path: path.clone(),
        },
        &mut NoTextures,
        driver.now,
    );
    let format = sue_io::DelimitedFormat::tsv();
    let mut rows = format.read_rows(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][5], "draft:translation");
    assert_eq!(rows[1][4], "Red fox");
    let layer = rows[1][3].parse::<sue_core::EntityId>().unwrap();
    let words = |driver: &PaintDriver| {
        driver
            .runtime
            .engine
            .world
            .arena
            .get_by_id(layer)
            .unwrap()
            .property("text.content")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    };
    rows[1][5] = "Renard roux".to_owned();
    std::fs::write(&path, format.write_rows(&rows)).unwrap();
    let import = |driver: &mut PaintDriver| {
        driver.runtime.request(
            ShellRequest::Picked {
                pick: FilePick::open(Some(paint()), "story-script-import", "Import table"),
                path: path.clone(),
            },
            &mut NoTextures,
            driver.now,
        );
        driver.settle(5);
        assert!(driver.rect_of("Renard roux").is_some());
        assert_eq!(words(driver), "Red fox");
        driver.click_text("Stage selected");
        assert_eq!(words(driver), "Red fox");
    };
    import(&mut driver);
    driver.click_text("Cancel");
    assert_eq!(words(&driver), "Red fox");
    open(&mut driver);
    import(&mut driver);
    driver.click_text("OK");
    assert_eq!(words(&driver), "Renard roux");
    undo(&mut driver);
    assert_eq!(words(&driver), "Red fox");
    redo(&mut driver);
    assert_eq!(words(&driver), "Renard roux");
    let project = driver.root.join("draft.sue");
    driver.runtime.save_project_to(&project).unwrap();
    let bytes = std::fs::read(&project).unwrap();
    driver.runtime.open_project(&project, &bytes).unwrap();
    driver.settle(5);
    assert_eq!(words(&driver), "Renard roux");
    open(&mut driver);
    driver.click_text("Stage selected");
    assert_eq!(words(&driver), "Renard roux");
    driver.click_text("OK");
    assert_eq!(words(&driver), "Red fox");
    let _ = std::fs::remove_dir_all(&driver.root);
}

/// The words of the only text layer, its fitting breaks shown.
fn only_words(driver: &PaintDriver) -> (String, f64) {
    let arena = &driver.runtime.engine.world.arena;
    let found: Vec<_> = sue_paint::doc::layers(arena, current(driver))
        .into_iter()
        .filter_map(|info| arena.get_by_id(info.id).ok())
        .filter(|entity| entity.class() == "sue.paint.text")
        .map(|entity| {
            let words = entity.property("text.content").and_then(|v| v.as_str());
            let size = entity.property("text.size").and_then(|v| v.as_f64());
            (words.unwrap_or_default().to_owned(), size.unwrap_or(0.0))
        })
        .collect();
    assert_eq!(found.len(), 1, "one text layer");
    found.into_iter().next().unwrap()
}

#[test]
fn text_typed_on_a_balloon_fits_it_and_fits_again_after_an_edit() {
    let mut driver = PaintDriver::new("paint-fit-text");
    let plain = egui::Modifiers::NONE;
    let click = |driver: &mut PaintDriver, at: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: plain,
        };
        driver.step(vec![egui::Event::PointerMoved(at), press(true)]);
        driver.step(vec![press(false)]);
        driver.settle(2);
    };
    // Words on no balloon: nothing changes and a line says why.
    let middle = paint_middle(&driver.runtime);
    driver.command("tool.text");
    driver.settle(2);
    click(&mut driver, middle);
    driver.step(vec![egui::Event::Text("Alone".to_owned())]);
    driver.step(vec![key(egui::Key::Escape, plain)]);
    driver.settle(2);
    let before = state(&driver);
    driver.command("story.fit_text");
    driver.settle(2);
    let undone = state(&driver);
    assert!(
        before == undone,
        "{}",
        differences(&driver, &before, &undone)
    );
    let message = driver
        .runtime
        .shell
        .message()
        .map(|(text, _)| text.to_owned());
    assert!(
        message
            .as_deref()
            .is_some_and(|text| text.contains("on a balloon")),
        "{message:?}"
    );
    undo(&mut driver);
    // A balloon in the middle, then words typed in it. The command goes
    // from the Text tool to the Balloon tool and back, as T does.
    driver.command("tool.text");
    driver.settle(2);
    driver.drag(
        middle - vec2(130.0, 80.0),
        middle + vec2(130.0, 80.0),
        egui::PointerButton::Primary,
    );
    driver.command("tool.text");
    driver.settle(2);
    click(&mut driver, middle + vec2(20.0, 10.0));
    let words = "Nobody told me the harbor closes at night, so we wait until dawn.";
    driver.step(vec![egui::Event::Text(words.to_owned())]);
    driver.settle(2);
    // Fit Text to Balloon while the words are typed.
    driver.command("story.fit_text");
    driver.settle(2);
    let (fitted, size) = only_words(&driver);
    assert!(fitted.lines().count() > 1, "{fitted:?}");
    assert_eq!(fitted.replace('\n', " "), words);
    // One step for the fit, one for the typing.
    undo(&mut driver);
    assert_eq!(only_words(&driver).0, words);
    redo(&mut driver);
    assert_eq!(only_words(&driver), (fitted.clone(), size));
    // A second fit has nothing to do.
    let depth = driver.runtime.engine.history.depth();
    driver.command("story.fit_text");
    driver.settle(2);
    assert_eq!(driver.runtime.engine.history.depth(), depth);
    // More words, then fitted again: smaller, and still one text.
    click(&mut driver, middle);
    for _ in 0..fitted.lines().count() {
        driver.step(vec![key(egui::Key::ArrowDown, plain)]);
    }
    driver.step(vec![key(egui::Key::End, plain)]);
    let more = " And bring the lantern, it will be dark on the stairs down there.";
    driver.step(vec![egui::Event::Text(more.to_owned())]);
    driver.settle(2);
    driver.command("story.fit_text");
    driver.settle(2);
    let (again, smaller) = only_words(&driver);
    assert_eq!(again.replace('\n', " "), format!("{words}{more}"));
    assert!(smaller < size, "{smaller} {size}");
}

fn undo(driver: &mut PaintDriver) {
    driver.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    driver.settle(2);
}

fn redo(driver: &mut PaintDriver) {
    driver.step(vec![key(egui::Key::Y, egui::Modifiers::COMMAND)]);
    driver.settle(2);
}

/// Runs `command`, which must change the work in one undo step; undo
/// gives back the state before, ids included, redo the state after.
fn undo_pair(driver: &mut PaintDriver, command: &str) {
    let before = state(driver);
    driver.command(command);
    driver.settle(2);
    let after = state(driver);
    assert_ne!(before, after, "{command} changed nothing");
    // One Ctrl+Z takes all of it back (the history in use may change
    // with the command, as a picture becomes a story, so its depth says
    // nothing here).
    undo(driver);
    let undone = state(driver);
    assert!(
        undone == before,
        "{command}: undo gives back the work before: {}",
        differences(driver, &before, &undone)
    );
    redo(driver);
    let redone = state(driver);
    assert!(
        redone == after,
        "{command}: redo gives back the work after: {}",
        differences(driver, &after, &redone)
    );
}

/// The Story group as the registry has it.
fn story_commands() -> Vec<&'static sue_wm::Command<sue_paint::SuePaint>> {
    sue_paint::registry()
        .iter()
        .filter(|command| command.group == "story")
        .collect()
}

#[test]
fn every_story_command_runs_through_the_registry() {
    let mut driver = PaintDriver::new("paint-cmd-story-all");
    let commands = story_commands();
    assert_eq!(commands.len(), 24, "the Story group");
    // Once on a lone picture, once on the middle page of a story of
    // three: nothing says it is missing, and whatever opened closes.
    for round in 0..2 {
        if round == 1 {
            // The first round left a story behind; at least three
            // pages, the second shown.
            driver.command("story.add");
            driver.command("story.add");
            driver.command("story.first");
            driver.command("story.next");
            driver.settle(2);
            assert!(pages(&driver).len() >= 3, "{}", pages(&driver).len());
            assert_eq!(pages(&driver).get(1), Some(&current(&driver)));
        }
        for command in &commands {
            driver.command(command.name);
            driver.settle(2);
            let message = driver
                .runtime
                .shell
                .message()
                .map(|(text, _)| text.to_owned());
            assert!(
                !message
                    .as_deref()
                    .is_some_and(|text| text.contains("not in Sue Paint yet")),
                "{}: {message:?}",
                command.name
            );
            driver.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
            driver.settle(2);
        }
    }
}

#[test]
fn story_commands_have_their_icons_and_flags() {
    for command in story_commands() {
        assert!(
            sue_wm::icons::Icon::from_name(command.icon).is_some(),
            "{}: no icon {:?}",
            command.name,
            command.icon
        );
        // Clip Studio Paint gives no Story command a key.
        assert_eq!(command.chords, "", "{}", command.name);
        assert!(!command.is_family(), "{}", command.name);
        assert!(
            !command.flags.has(sue_wm::Flags::LEAVES_CANVAS),
            "{} stays on the canvas",
            command.name
        );
    }
    // Auto Actions keep what changes the pages or which page is shown;
    // not the Story Editor, nor what reads or writes files.
    let unrecorded: Vec<&str> = story_commands()
        .into_iter()
        .filter(|command| !command.flags.has(sue_wm::Flags::RECORDABLE))
        .map(|command| command.name)
        .collect();
    assert_eq!(
        unrecorded,
        [
            "story.editor",
            "story.lettering",
            "story.import_text",
            "story.export_page",
            "story.export_pages",
            "story.preview_binding"
        ]
    );
}

#[test]
fn making_a_picture_a_story_undoes_in_one_step() {
    // Add Page and Duplicate Page on a lone picture make it a story and
    // add the page: one Ctrl+Z takes both back, ids and relations too.
    for command in ["story.add", "story.insert", "story.duplicate_page"] {
        let mut driver = PaintDriver::new(&format!("paint-cmd-story-{command}"));
        let picture = current(&driver);
        let before = state(&driver);
        driver.command(command);
        driver.settle(2);
        assert_eq!(pages(&driver).len(), 2, "{command}");
        undo(&mut driver);
        let undone = state(&driver);
        assert!(
            undone == before,
            "{command}: undo gives back the lone picture: {}",
            differences(&driver, &before, &undone)
        );
        // The lone picture is on the canvas again, and redo makes the
        // same story of it.
        assert_eq!(current(&driver), picture, "{command}");
        redo(&mut driver);
        assert_eq!(pages(&driver).len(), 2, "{command}: redone");
        undo(&mut driver);
        assert!(state(&driver) == before, "{command}: undone again");
    }
}

/// Runs `command`, which adds a page and shows it, and checks that one
/// Ctrl+Z gives back the work before it exactly.
fn undo_exactly(driver: &mut PaintDriver, command: &str) {
    let shown = current(driver);
    let before = state(driver);
    driver.command(command);
    driver.settle(2);
    let after = state(driver);
    assert_ne!(before, after, "{command} changed nothing");
    undo(driver);
    let undone = state(driver);
    assert!(
        undone == before,
        "{command}: undo gives back the work before: {}",
        differences(driver, &before, &undone)
    );
    assert_eq!(current(driver), shown, "{command}: the page before shows");
    redo(driver);
    assert!(state(driver) == after, "{command}: redone exactly");
    undo(driver);
}

#[test]
fn adding_a_page_to_a_story_undoes_exactly() {
    // Add, Insert and Duplicate Page show the new page in place of the
    // one shown; undone, that one is back on the canvas.
    for command in ["story.add", "story.insert", "story.duplicate_page"] {
        let mut driver = PaintDriver::new(&format!("paint-cmd-story-more-{command}"));
        driver.command("story.add");
        driver.settle(2);
        assert_eq!(pages(&driver).len(), 2);
        undo_exactly(&mut driver, command);
    }
}

#[test]
fn page_edits_that_keep_a_page_shown_undo_and_redo_exactly() {
    let mut driver = PaintDriver::new("paint-cmd-story-undo");
    for _ in 0..3 {
        driver.command("story.add");
    }
    driver.settle(2);
    assert_eq!(pages(&driver).len(), 4);
    undo_pair(&mut driver, "story.delete");
    assert_eq!(pages(&driver).len(), 3);
    // Left bound and starting alone, page 2 faces page 3.
    driver.command("story.first");
    driver.command("story.next");
    driver.settle(2);
    assert_eq!(pages(&driver).get(1), Some(&current(&driver)));
    undo_pair(&mut driver, "story.combine");
    assert_eq!(pages(&driver).len(), 2, "two pages became one spread");
    undo_pair(&mut driver, "story.separate");
    assert_eq!(pages(&driver).len(), 3);
}

/// The story's Webtoon reading direction as saved: "right", "left" or
/// unset.
fn webtoon_reading(driver: &PaintDriver) -> Option<String> {
    let arena = &driver.runtime.engine.world.arena;
    let story = sue_paint::story::story_of(arena, current(driver))?;
    arena
        .get_by_id(story)
        .ok()?
        .property("story.webtoon_reading")?
        .as_str()
        .map(str::to_owned)
}

#[test]
fn webtoon_reading_direction_undoes_and_is_saved_with_the_work() {
    let mut driver = PaintDriver::new("paint-cmd-story-webtoon");
    driver.command("story.add");
    driver.settle(2);
    assert_eq!(webtoon_reading(&driver), None, "it follows the binding");
    undo_pair(&mut driver, "story.webtoon.right_to_left");
    assert_eq!(webtoon_reading(&driver).as_deref(), Some("right"));
    // Choosing what is already chosen is no step.
    let depth = driver.runtime.engine.history.depth();
    driver.command("story.webtoon.right_to_left");
    driver.settle(2);
    assert_eq!(driver.runtime.engine.history.depth(), depth);
    undo_pair(&mut driver, "story.webtoon.left_to_right");
    driver.command("story.webtoon.right_to_left");
    driver.settle(2);
    // It stays with the work through saving and opening it again.
    std::fs::create_dir_all(&driver.root).unwrap();
    let project = driver.root.join("webtoon.sue");
    driver.runtime.save_project_to(&project).unwrap();
    let bytes = std::fs::read(&project).unwrap();
    driver.runtime.open_project(&project, &bytes).unwrap();
    driver.settle(4);
    let arena = &driver.runtime.engine.world.arena;
    let readings: Vec<Option<&str>> = arena
        .iter()
        .filter(|(_, entity)| entity.class() == sue_paint::story::STORY)
        .map(|(_, entity)| {
            entity
                .property("story.webtoon_reading")
                .and_then(sue_core::Value::as_str)
        })
        .collect();
    assert!(!readings.is_empty(), "the story came back");
    assert!(readings.iter().all(|reading| *reading == Some("right")));
}
