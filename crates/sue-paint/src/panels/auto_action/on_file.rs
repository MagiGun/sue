//! An Auto Action done to a picture file, for Batch Convert: its steps
//! play on a canvas of their own that nobody sees, with the picture as the
//! one layer, and the canvas they leave is what gets written. The canvases
//! that are open never change, and it runs on a worker.

use sue_core::txn::{Batch, SpawnEntity};
use sue_core::{CHILD, Entity, OrderKey, RasterTile2D, Relation};
use sue_model::{class, picture};
use sue_wm::{AppletContext, Flags, ShellRequest};

use super::Step;
use crate::composite::RenderOptions;
use crate::studio::SuePaint;

/// What the studio's own steps paint with.
#[derive(Clone, Copy, Debug)]
pub(super) struct Paints {
    pub main: [u8; 3],
    pub sub: [u8; 3],
}

/// The steps of an action that do something to a picture file. `None` if
/// one of them needs more than a picture (the clipboard, the timeline,
/// another file, your sub tools), or would ask in every file.
pub(super) fn steps_of(steps: &[Step]) -> Option<Vec<Step>> {
    let commands = crate::commands::registry();
    let mut out = Vec::new();
    for step in steps {
        let name = step.command.as_str();
        // How the canvas is shown is not in the file.
        if name.starts_with("view.") {
            continue;
        }
        let group = name.split('.').next().unwrap_or_default();
        let known = matches!(group, "canvas" | "edit" | "filter" | "layer" | "select");
        let elsewhere = ["edit.cut", "edit.copy", "edit.paste", "edit.screen_color"]
            .iter()
            .any(|start| name.starts_with(start))
            || name.starts_with("layer.link.")
            || name.starts_with("layer.file_object");
        if step.dialog
            || !known
            || elsewhere
            || !commands.flags(name).has(Flags::RECORDABLE)
            || commands.flags(name).has(Flags::LEAVES_CANVAS)
        {
            return None;
        }
        out.push(step.clone());
    }
    (!out.is_empty()).then_some(out)
}

/// `picture` after `steps`.
pub(super) fn play(
    steps: &[Step],
    paints: Paints,
    picture: RasterTile2D,
) -> Result<RasterTile2D, String> {
    let mut rice =
        sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).map_err(|error| error.to_string())?;
    sue_wm::register_rice(&mut rice).map_err(|error| error.to_string())?;
    let theme = sue_wm::Theme::from_rice(&rice);
    let mut world = sue_wm::World {
        arena: sue_core::Arena::new(),
        rice,
    };
    let mut requests = Vec::new();
    let mut cx = AppletContext {
        world: &mut world,
        history: &mut sue_core::UndoStack::new(),
        sue_history: None,
        typing: &mut sue_wm::Typing::default(),
        requests: &mut requests,
        catalog: &sue_wm::Catalog::default(),
        theme: &theme,
        textures: &mut sue_platform::NoTextures,
        audio: None,
        transport: &mut sue_wm::Transport::default(),
        work: &sue_wm::WorkList::default(),
        transfers: &mut sue_wm::Transfers::default(),
        view: sue_wm::ShellView {
            form_factor: sue_platform::FormFactor::Desktop,
            profile: sue_rice::HardwareProfile::Balanced,
            now: sue_core::clock::Instant::now(),
            dt: 0.0,
            page: None,
            reveal: 1.0,
            interactive: false,
        },
    };
    let mut paint = SuePaint::default();
    (paint.main, paint.sub) = (paints.main, paints.sub);
    let canvas = Entity::empty(String::new(), class::IMAGE)
        .with_property(picture::WIDTH, i64::from(picture.width()))
        .with_property(picture::HEIGHT, i64::from(picture.height()));
    let id = canvas.id();
    let layer = Entity::new(String::new(), picture).with_class(class::LAYER);
    let on_canvas = Relation::new(id, CHILD, layer.id()).ordered(OrderKey::default());
    let made = Batch::new(String::new())
        .then(SpawnEntity::new(canvas))
        .then(SpawnEntity::new(layer).with_relation(on_canvas));
    if SuePaint::apply(&mut cx, made) {
        paint.activate(&cx.world.arena, id);
        paint.play_steps(steps.to_vec(), &mut cx);
        // All of them, those worked out on a worker too.
        paint.finish_later(&mut cx);
    }
    let flat = SuePaint::picture_at_frame(
        &cx.world.arena,
        id,
        RenderOptions {
            paper: true,
            drafts: false,
        },
        0,
    );
    // The first thing that went wrong is why.
    let failed = requests.into_iter().find_map(|request| match request {
        ShellRequest::Fail(why) | ShellRequest::FailWith { text: why, .. } => Some(why),
        _ => None,
    });
    match (failed, flat) {
        (Some(why), _) => Err(why),
        (None, Some(flat)) => Ok(flat),
        (None, None) => Err(tr!("batch-action-no-picture")),
    }
}
