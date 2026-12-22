use super::*;
use crate::bar_items::Slot;
use crate::dock::Palette;

#[test]
fn workspace_transfer_keeps_the_dock_without_shipping_local_buttons_or_actions() {
    let mut sender = SuePaint::default();
    sender.bar.items.push(Slot::command("auto.play.4"));
    sender.quick_access.sets[0].name = r"C:\Documents\Secret".to_owned();
    for preset in &PRESETS {
        sender.use_preset(preset.command);
        sender.menus_hidden = true;
        sender.strip_as_tab = true;
        sender.panels.navigator = false;
        sender.dock.locked = true;
        let expected = sender.dock.to_lines();
        let text = sender.portable_workspace("線画").unwrap();
        assert!(!text.contains("Secret"));
        assert!(!text.contains("auto.play"));
        assert!(!text.contains("menus "));
        assert!(!text.contains("bar command"));
        sender.toggle_hide_all();
        assert_eq!(sender.portable_workspace("線画").unwrap(), text);
        sender.toggle_hide_all();
        let _locale = sue_lang::scope("fr");
        let mut receiver = SuePaint::default();
        let local = (receiver.bar.clone(), receiver.quick_access.clone());
        let preview = receiver
            .preview_workspace(&text.replace('\n', "\r\n"))
            .unwrap();
        assert_eq!(preview.name, "線画");
        receiver.apply_layout(&preview.space.lines);
        assert_eq!(receiver.dock.to_lines(), expected);
        assert_eq!(receiver.panels, sender.panels);
        assert!(receiver.strip_as_tab && !receiver.menus_hidden);
        assert_eq!(receiver.portable_workspace("線画").unwrap(), text);
        assert_eq!((receiver.bar, receiver.quick_access), local);
    }
}

#[test]
fn workspace_transfer_rejects_unsafe_names_private_lines_and_bad_geometry() {
    let mut paint = SuePaint::default();
    paint.dock.float(Palette::Layer, egui::pos2(10.0, 20.0));
    for name in [
        "",
        " ",
        ".hidden",
        "..",
        "[name]",
        "NUL.txt",
        "aux",
        "com1",
        "LPT2",
        "End.",
        "a\n[b]",
        "C:/work",
        r"network\file",
        "name\u{202e}x",
        " * ",
    ] {
        assert!(paint.portable_workspace(name).is_err(), "{name:?}");
    }
    let text = paint.portable_workspace("Ink").unwrap();
    assert!(text.contains("float 10 "));
    for secret in [
        "keys",
        "keys custom Ctrl+A",
        "unit mm",
        "bar",
        "bar command auto.play",
        r"quick file C:\secret",
        "[Other]",
        "menus 0",
        "column left 300 1:layer",
        "float NaN 0 20 50 tool",
        "pin-left unknown",
        "palette-lock",
    ] {
        assert!(
            paint
                .preview_workspace(&format!("{text}{secret}\n"))
                .is_err(),
            "{secret}"
        );
    }
    for bad in [
        text.replace(HEADER, "Sue Workspace 2"),
        text.replace("[Ink]", "[../file]"),
        text.replace("style classic", "style unavailable"),
        text.replace("float 10 ", "float NaN "),
        text.replace("panels ", "panels X"),
        "a".repeat(LIMIT + 1),
    ] {
        assert!(paint.preview_workspace(&bad).is_err());
    }
}

#[test]
fn workspace_transfer_names_avoid_registered_and_builtin_conflicts() {
    let mut paint = SuePaint::default();
    paint.workspaces = vec![paint.workspace_now("ink"), paint.workspace_now("INK (2)")];
    assert_eq!(paint.transfer_name("Ink"), "Ink (3)");
    let long = "絵".repeat(NAME_LIMIT / 3);
    paint.workspaces = vec![paint.workspace_now(&long)];
    let copy = paint.transfer_name(&long);
    assert!(safe_name(&copy) && copy.ends_with(" (2)"));
    let built_in = PRESETS[0].title();
    assert_eq!(paint.transfer_name(&built_in), format!("{built_in} (2)"));
}
