use super::*;

fn dialog() -> PatternDialog {
    PatternDialog {
        picture: EntityId::new(),
        layer: Some(EntityId::new()),
        original: None,
        draft: Pattern::preset(Motif::Ribbon),
        preview: None,
    }
}

#[test]
fn motif_preserves_palette_and_actions_keep_only_repeat_settings() {
    let mut form = dialog();
    let mut target = dialog();
    let insertion_point = (target.picture, target.layer);
    for motif in Motif::ALL {
        let palette = ([4, 197, 250, 129], [233, 137, 21, 5], false);
        (form.draft.ink, form.draft.paper, form.draft.transparent) = palette;
        form.choose(motif);
        assert_eq!(
            (form.draft.ink, form.draft.paper, form.draft.transparent),
            palette
        );
        assert_eq!(form.draft.motif, motif);
        assert_eq!(form.draft.detail, Pattern::preset(motif).detail);
        form.draft.seed = 9999;
        form.draft.weight = 13;
        form.draft.size = 193;
        let action = form.action();
        let recipe = action.strip_prefix("pattern:").unwrap();
        assert!(target.replay(recipe));
        assert_eq!(target.draft, form.draft);
        assert_eq!((target.picture, target.layer), insertion_point);
    }
}

#[test]
fn malformed_actions_and_open_revisions_keep_their_draft() {
    let mut form = dialog();
    let before = form.draft;
    for bad in [
        "future,192,2,36,74,0,000000ff,ffffffff,1",
        "fans,1000000,2,36,74,0,000000ff,ffffffff,1",
        "fans,192,0,36,74,0,000000ff,ffffffff,1",
        "fans,192,2,36,74,0,rrggbbaa,ffffffff,1",
        "fans,192,2,36,74,0,000000ff,ffffffff,2",
        "fans,192,2,36,74,0,000000ff,ffffffff,1,extra",
        "fans,192,2,36",
    ] {
        assert!(!form.replay(bad));
        assert_eq!(form.draft, before);
    }
    form.original = Some(before);
    assert!(!form.replay("fans,192,2,36,74,0,000000ff,ffffffff,1"));
    assert_eq!(form.draft, before);
}

#[test]
fn preview_is_bounded_and_includes_all_ink_in_small_odd_repeats() {
    let mut pattern = Pattern {
        size: 25,
        transparent: false,
        ink: [0, 0, 0, 255],
        paper: [255; 4],
        ..Pattern::preset(Motif::Ribbon)
    };
    let image = preview(pattern);
    let tile = pattern.pixels();
    assert_eq!(image.len(), WIDTH * HEIGHT * 4);
    for y in 0..25 {
        for x in 0..25 {
            let i = (y * WIDTH + x) * 4;
            let mut sum = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    sum += u32::from(tile[(((y * 2 + dy) % 25) * 25 + (x * 2 + dx) % 25) * 4]);
                }
            }
            assert_eq!(u32::from(image[i]), (sum + 2) / 4);
            assert_eq!(image[i], image[i + 25 * 4]);
        }
    }
    pattern.size = u32::MAX;
    pattern.transparent = true;
    pattern.ink[3] = 0;
    let blank = preview(pattern);
    assert_eq!(blank.len(), WIDTH * HEIGHT * 4);
    assert_eq!(blank[..4], [246, 246, 246, 255]);
    assert_eq!(blank[36..40], [217, 217, 217, 255]);
}
