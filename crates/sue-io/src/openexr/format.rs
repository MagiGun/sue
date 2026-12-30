//! OpenEXR in the [`FormatRegistry`](sue_core::FormatRegistry).

use sue_core::{
    Arena, Bundle, CHILD, ComponentKind, Entity, EntityId, FormatError, FormatHandler, FormatInfo,
    OrderKey, Properties, Relation,
};
use sue_model::{class, picture};

use super::{Layer, encode, is_exr, read};
use crate::meta;

/// OpenEXR files: read with every layer, written as one flat picture.
/// Sue Paint writes the ones with layers.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenExrFormat;

impl Layer {
    /// The layer to put in a picture.
    #[must_use]
    pub fn into_entity(self) -> Entity {
        let mut entity = Entity::new(&self.name, self.tile)
            .with_class(class::LAYER)
            .with_property(picture::VISIBLE, self.visible);
        for (key, value) in [picture::X, picture::Y].into_iter().zip(self.offset) {
            if value != 0 {
                entity = entity.with_property(key, value);
            }
        }
        entity
    }
}

impl FormatHandler for OpenExrFormat {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "exr",
            name: "OpenEXR image",
            extensions: &["exr"],
            mime: "image/x-exr",
            category: "Image",
        }
    }

    fn sniff(&self, head: &[u8]) -> bool {
        is_exr(head)
    }

    fn can_import(&self) -> bool {
        true
    }

    fn import(
        &self,
        bytes: &[u8],
        name: &str,
        _options: &Properties,
    ) -> Result<Bundle, FormatError> {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let made = read(bytes)
            .map_err(FormatError::new)?
            .picture(stem, 0.0)
            .map_err(FormatError::new)?;
        let [width, height] = made.size;
        let image = Entity::empty(name, class::IMAGE)
            .with_property(picture::WIDTH, i64::from(width))
            .with_property(picture::HEIGHT, i64::from(height))
            .with_meta(meta::FORMAT, self.info().name)
            .with_meta(meta::BYTES, bytes.len().to_string())
            .with_meta(meta::WIDTH, width.to_string())
            .with_meta(meta::HEIGHT, height.to_string());
        let layers: Vec<Entity> = made.layers.into_iter().map(Layer::into_entity).collect();
        let relations = layers
            .iter()
            .zip(OrderKey::sequence(None, layers.len()))
            .map(|(layer, order)| Relation::new(image.id(), CHILD, layer.id()).ordered(order))
            .collect();
        let mut entities = vec![image];
        entities.extend(layers);
        Ok(Bundle {
            entities,
            relations,
        })
    }

    fn can_export(&self, entity: &Entity) -> bool {
        entity.component(ComponentKind::RasterTile2D).is_some()
    }

    fn export(
        &self,
        arena: &Arena,
        ids: &[EntityId],
        _options: &Properties,
    ) -> Result<Vec<u8>, FormatError> {
        let id = ids
            .first()
            .ok_or_else(|| FormatError::new("nothing to export"))?;
        let tile = arena
            .get_by_id(*id)?
            .component(ComponentKind::RasterTile2D)
            .and_then(|component| component.as_raster())
            .ok_or_else(|| FormatError::new("only pictures export to this format"))?;
        encode(tile).map_err(FormatError::new)
    }
}
