//! A graph taken from one picture to another, so that every shot of a
//! scene gets the same glow, grade and depth blur without building it
//! again. What it makes in the other picture is its own: neither changes
//! with the other.

use std::collections::BTreeMap;

use super::*;

/// A graph with the keys of its values and the pictures from files its
/// nodes show. It stays when the picture it is of is closed.
#[derive(Clone, Debug)]
pub struct Setup {
    entity: Entity,
    graph: NodeGraph,
    files: BTreeMap<EntityId, Entity>,
}

impl Nodes<'_> {
    /// The graph as it is now. `None` while it is the one every picture
    /// starts with.
    #[must_use]
    pub fn setup(&self) -> Option<Setup> {
        let entity = self.entity?;
        let mut graph = self.graph.clone().into_owned();
        let mut files = BTreeMap::new();
        for (key, node) in self.graph.nodes() {
            // A layer may have another name by now than when it was picked.
            let named = self.layer(key).or(self.camera(key));
            if let Some(now) = named.and_then(|id| self.arena.get_by_id(id).ok()) {
                let mut node = node.clone();
                node.params.set(NAME, now.name().to_owned());
                graph.restore(key, node);
            }
            let file = self.file(key);
            if let Some(file) = file.and_then(|id| self.arena.get_by_id(id).ok()) {
                files.insert(file.id(), file.clone());
            }
        }
        Some(Setup {
            entity: entity.clone(),
            graph,
            files,
        })
    }

    /// The edit that puts `setup` in the place of this graph. Its Layer
    /// nodes show the layers with the same names here, and its World pass
    /// nodes look through the camera of the same name or the only one
    /// there is. A layer that is not here is missing by its name.
    #[must_use]
    pub fn replace(&self, setup: &Setup) -> Edit {
        let layers = doc::layers(self.arena, self.picture);
        let cameras: Vec<_> = (layers.iter())
            .filter(|layer| world::is_world(self.arena, layer.id))
            .collect();
        let only = Some(&cameras[..])
            .filter(|all| all.len() == 1)
            .map(|all| all[0].id);
        // The top one, when several have the name.
        let layer = |name: &str| {
            let found = layers.iter().rev().find(|layer| layer.name == name);
            found.map(|layer| layer.id)
        };
        let camera = |name: &str| {
            let found = cameras.iter().rev().find(|camera| camera.name == name);
            found.map(|camera| camera.id).or(only)
        };

        let label = tr!("node-paste-all");
        let mut edit = Edit::new(label);
        let mut fresh = BTreeMap::new();
        for (old, file) in &setup.files {
            let id = EntityId::new();
            fresh.insert(*old, id);
            edit = edit.then(SpawnEntity::new(file.clone().with_id(id)));
        }
        let mut graph = setup.graph.clone();
        for (key, node) in setup.graph.nodes() {
            let mut node = node.clone();
            let kind = Kind::of(&node);
            let name = node.params.str(NAME).unwrap_or_default().to_owned();
            let (property, new) = match kind {
                Some(Kind::Layer) => (LAYER, layer(&name)),
                Some(Kind::World) => (CAMERA, camera(&name)),
                Some(Kind::Picture) => {
                    let old = node.params.get(FILE).and_then(Value::as_entity);
                    (FILE, old.and_then(|old| fresh.get(&old).copied()))
                }
                _ => continue,
            };
            match new {
                Some(id) => {
                    node.params.set(property, Value::Entity(id));
                }
                None => {
                    node.params.remove(property);
                }
            }
            graph.restore(key, node);
        }

        // What was here goes, with its keys and its pictures from files.
        for id in entities(self.arena, self.picture) {
            edit = edit.then(DespawnEntity::new(id));
        }
        let id = EntityId::new();
        let entity = setup.entity.clone().with_id(id).with_ext(graph);
        edit.then(SpawnEntity::new(entity)).then(SetProperty::new(
            self.picture,
            LINK,
            Value::Entity(id),
        ))
    }
}
