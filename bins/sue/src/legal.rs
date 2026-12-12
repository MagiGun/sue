//! The legal guards: Sue reaches and names nobody else's material site,
//! store or hardware, and its About Sue dialog keeps showing the author's
//! attribution, the copyright and the license (see [`about`]).
//!
//! Sue 0.0.8 removed the start page's browser of another company's
//! material site, with its scraper, its strings and the settings page
//! named after that company's controller. This test fails when any of it
//! comes back: an address of that company, its name, the store's name or
//! the controller's name, in the code, the language files, the packaging
//! or the guides. File format names (a `.clip` file is still called what
//! it is) are ordinary descriptive use and do not match.
//!
//! The patterns are put together from pieces, so this file does not hold
//! what it forbids and passes its own scan.

use std::path::{Path, PathBuf};

/// The folders scanned whole, and the guides scanned beside them, from the
/// repository's root.
const FOLDERS: [&str; 3] = ["crates", "bins", "packaging"];
const GUIDES: [&str; 3] = ["HUMANS.md", "HUMANZ.md", "README.md"];

/// What must not appear, in any mix of capitals, each in pieces.
const FORBIDDEN: [&[&str]; 7] = [
    // The company's sites.
    &["clip", "-studio", ".com"],
    &["clip", "studio", ".net"],
    // The company, and the name its markup and files carry.
    &["cel", "sys"],
    &["cel", "clip", "material"],
    // Its material store, by name.
    &["clip studio", " assets"],
    // Its controller.
    &["tab", "mate"],
    // The removed page's own name, taken from that company's start page.
    &["browse", " assets"],
];

fn patterns() -> Vec<String> {
    FORBIDDEN.iter().map(|pieces| pieces.concat()).collect()
}

/// The patterns `text` holds, without regard to case.
fn found_in(text: &str, patterns: &[String]) -> Vec<String> {
    let lower = text.to_lowercase();
    patterns
        .iter()
        .filter(|pattern| lower.contains(pattern.as_str()))
        .cloned()
        .collect()
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("bins/sue sits two levels below the repository")
        .to_path_buf()
}

/// Every file under `dir`, skipping build output and Git.
fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn the_guard_knows_each_name_in_any_case_and_lets_format_names_be() {
    let patterns = patterns();
    assert_eq!(patterns.len(), FORBIDDEN.len());
    // Each pattern is found alone, in lower case, in capitals and inside
    // other text.
    for pattern in &patterns {
        for text in [
            pattern.clone(),
            pattern.to_uppercase(),
            format!("see https://assets.{pattern}/en-us/ for more"),
            format!("a line\nthen {} here", pattern.to_uppercase()),
        ] {
            assert_eq!(
                found_in(&text, &patterns),
                std::slice::from_ref(pattern),
                "{text}"
            );
        }
    }
    // Descriptive use of a file format's name stays allowed.
    for allowed in [
        "Clip Studio Paint file",
        "Clip Studio Paint (.clip)",
        ".clip (Clip Studio format file)...",
        "application/x-clip-studio-paint",
        "Brushes you downloaded: Clip Studio Paint (.sut), Photoshop (.abr)",
        "Manage Materials",
        "the assets of a release",
        "a table of contents",
    ] {
        assert_eq!(
            found_in(allowed, &patterns),
            Vec::<String>::new(),
            "{allowed}"
        );
    }
}

#[test]
fn nothing_reaches_or_names_another_companys_material_site() {
    let root = repository();
    let mut scanned = Vec::new();
    for folder in FOLDERS {
        let before = scanned.len();
        files(&root.join(folder), &mut scanned);
        assert!(scanned.len() > before, "{folder} was not found to scan");
    }
    for guide in GUIDES {
        let path = root.join(guide);
        assert!(path.is_file(), "{guide} was not found to scan");
        scanned.push(path);
    }
    for reached in [
        "crates/sue-paint/src/hub.rs",
        "crates/sue-lang/locales/ja/paint.ftl",
        "bins/sue/src/legal.rs",
    ] {
        assert!(
            scanned.iter().any(|path| path.ends_with(reached)),
            "the scan must reach {reached}"
        );
    }
    let patterns = patterns();
    let mut offenders = Vec::new();
    for path in &scanned {
        // Bytes that are not text are read as far as they are, so a name
        // inside a binary file is seen too.
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if found_in(&text, &patterns).is_empty() {
            continue;
        }
        for (index, line) in text.lines().enumerate() {
            for pattern in found_in(line, &patterns) {
                offenders.push(format!("{}:{}: {pattern}", path.display(), index + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "Sue must not reach or name another company's material site, store \
         or hardware (see bins/sue/src/legal.rs):\n{}",
        offenders.join("\n")
    );
}

/// The About Sue dialog is Sue's Appropriate Legal Notices: the license's
/// additional term under section 7(b) of the AGPL asks every version of
/// Sue to show the attribution "Sayn was here" on a screen of the
/// interface. These tests drive the real dialog through the runtime,
/// opened from the Sue menu and from Sue Paint's Help menu, and read
/// what it shows through accessibility, as a screen reader would.
mod about {
    use std::time::Duration;

    use egui::{Pos2, Rect, vec2};
    use sue_platform::NoTextures;
    use sue_wm::ShellRequest;

    use crate::runtime::tests::{PaintDriver, key};

    /// The exact lines the dialog must show, written out here and not
    /// read from `sue_wm::about`, so changing them there fails this test.
    const ATTRIBUTION: &str = "Sayn was here";
    const COPYRIGHT: &str = "Copyright (C) 2026 Sayn";

    /// One frame with `events`: every node accessibility reads, by its
    /// name (or, for text, its value), with its rect.
    fn read(driver: &mut PaintDriver, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            events,
            time: Some(driver.ctx.input(|input| input.time) + 0.016),
            ..egui::RawInput::default()
        };
        driver.now += Duration::from_millis(16);
        let runtime = &mut driver.runtime;
        let now = driver.now;
        let output = driver
            .ctx
            .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
        driver.texts = crate::runtime::tests::text_rects(&output);
        let nodes = output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| update.nodes.iter().map(|(_, node)| node))
            .filter_map(|node| {
                // A button reads its name; a line of text, its value.
                let label = node.label().or_else(|| node.value())?;
                let bounds = node.bounds()?;
                let rect = Rect::from_min_max(
                    Pos2::new(bounds.x0 as f32, bounds.y0 as f32),
                    Pos2::new(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((label.to_owned(), rect))
            })
            .collect();
        output.drop_without_applying_deltas();
        nodes
    }

    fn settle(driver: &mut PaintDriver, frames: usize) -> Vec<(String, Rect)> {
        let mut nodes = Vec::new();
        for _ in 0..frames {
            nodes = read(driver, Vec::new());
        }
        nodes
    }

    fn named(nodes: &[(String, Rect)], name: &str) -> Option<Rect> {
        nodes
            .iter()
            .find(|(label, _)| label == name)
            .map(|(_, rect)| *rect)
    }

    /// Clicks the middle of `rect`; what accessibility reads after.
    fn click(driver: &mut PaintDriver, rect: Rect) -> Vec<(String, Rect)> {
        let at = rect.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        read(driver, vec![egui::Event::PointerMoved(at)]);
        read(driver, vec![press(true)]);
        read(driver, vec![press(false)]);
        settle(driver, 4)
    }

    /// The open dialog shows the notices, offers the license, which shows
    /// the built-in NOTICE and LICENSE, and offers the source code.
    fn check_the_dialog(driver: &mut PaintDriver, nodes: &[(String, Rect)]) {
        assert!(driver.runtime.shell.about_open(), "About Sue is open");
        for line in [ATTRIBUTION, COPYRIGHT] {
            assert!(named(nodes, line).is_some(), "{line} in {nodes:?}");
        }
        let version = format!("Version {}", sue_core::SUE_VERSION);
        assert!(named(nodes, &version).is_some(), "{version} in {nodes:?}");
        // License opens the license page, with the texts built in.
        let license = named(nodes, "License").expect("a License button");
        let nodes = click(driver, license);
        assert!(driver.runtime.shell.about_license_open(), "{nodes:?}");
        for text in [sue_wm::about::NOTICE, sue_wm::about::LICENSE] {
            assert!(
                nodes.iter().any(|(label, _)| label.trim() == text.trim()),
                "the license page shows {:?}",
                text.lines().next()
            );
        }
        // Back to the notices, then Source code goes to the browser (a
        // test run is not interactive, so the link shows as a notice).
        let back = named(&nodes, "Back").expect("a Back button");
        let nodes = click(driver, back);
        assert!(driver.runtime.shell.about_open());
        assert!(!driver.runtime.shell.about_license_open());
        let source = named(&nodes, "Source code").expect("a Source code button");
        click(driver, source);
        let (message, _) = driver.runtime.shell.message().expect("the link");
        assert!(
            message.contains("https://github.com/MagiGun/sue"),
            "{message}"
        );
        // Escape closes it.
        read(driver, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        settle(driver, 4);
        assert!(!driver.runtime.shell.about_open());
    }

    #[test]
    fn about_sue_from_the_sue_menu_shows_the_attribution_and_license() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut driver = PaintDriver::new("legal-about-sue-menu");
        driver.ctx.enable_accesskit();
        let now = driver.now;
        driver
            .runtime
            .request(ShellRequest::SueMenu, &mut NoTextures, now);
        let picked = driver
            .runtime
            .with_shell(&mut NoTextures, now, |shell, io, now| {
                shell.sue_menu_pick(&["About Sue"], io, now)
            });
        assert!(picked, "the Sue menu offers About Sue");
        let nodes = settle(&mut driver, 6);
        check_the_dialog(&mut driver, &nodes);
    }

    #[test]
    fn about_sue_from_the_help_menu_shows_the_attribution_and_license() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut driver = PaintDriver::new("legal-about-help");
        driver.ctx.enable_accesskit();
        settle(&mut driver, 2);
        let help = driver.rect_of("Help").expect("the Help menu");
        click(&mut driver, help);
        let about = driver.rect_of("About Sue").expect("Help offers About Sue");
        let nodes = click(&mut driver, about);
        check_the_dialog(&mut driver, &nodes);
    }

    #[test]
    fn about_sue_is_in_the_command_palette() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut driver = PaintDriver::new("legal-about-palette");
        driver.runtime.shell.open_palette();
        driver.runtime.shell.palette_query("About Sue");
        settle(&mut driver, 2);
        read(
            &mut driver,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        settle(&mut driver, 4);
        assert!(driver.runtime.shell.about_open());
    }
}
