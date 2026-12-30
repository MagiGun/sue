//! Universal ingest: turns any bytes into an arena entity, routed by content.

use std::time::Duration;

use sue_core::{Arena, AssetHandle, ComponentKind, CoreError, Entity, RasterTile2D, StringBuffer};

use crate::{
    DecodedRaster, IngestRoute, JxlImageInfo, JxlPipeline, NativeFormat, PhotoInfo,
    ProgressiveTarget, byte_map_tile, decode_audio, decode_jpeg, decode_png, shannon_entropy,
    sniff_stream,
};

/// Metadata keys set on ingested entities.
pub mod meta {
    /// Original size in bytes.
    pub const BYTES: &str = "bytes";
    /// Human-readable route, e.g. `Tier 1: JPEG XL`.
    pub const ROUTE: &str = "route";
    /// Detected format name.
    pub const FORMAT: &str = "format";
    /// Decode or load time in microseconds.
    pub const MICROS: &str = "micros";
    /// Image width in pixels.
    pub const WIDTH: &str = "width";
    /// Image height in pixels.
    pub const HEIGHT: &str = "height";
    /// Colour model of a decoded image.
    pub const COLOR: &str = "color";
    /// Bits per sample of a decoded image.
    pub const BITS: &str = "bits";
    /// Present if an embedded color profile could not be applied.
    pub const ICC_IGNORED: &str = "source_icc_ignored";
    /// Shannon entropy of raw bytes, in bits per byte.
    pub const ENTROPY: &str = "entropy";
    /// Why the bytes were shown raw.
    pub const NOTE: &str = "note";
    /// Audio codec, e.g. `MP3`.
    pub const CODEC: &str = "codec";
    /// Audio sample rate in Hz.
    pub const SAMPLE_RATE: &str = "sample_rate";
    /// Audio channel count.
    pub const CHANNELS: &str = "channels";
    /// Track title tag.
    pub const TITLE: &str = "title";
    /// Artist tag.
    pub const ARTIST: &str = "artist";
    /// Album tag.
    pub const ALBUM: &str = "album";
    /// The file the entity was read from (set by whoever read it).
    pub const SOURCE: &str = "source";
}

/// A flat picture: decoded pixels with a size, as ingest makes from a
/// picture file, and not the byte map of a file nothing could read (that
/// one carries its entropy). A layered picture is not one: it holds its
/// pixels in its layers. Studios and tools that take such a picture ask
/// here, so they agree on what one is.
#[must_use]
pub fn is_flat_picture(entity: &Entity) -> bool {
    entity.component(ComponentKind::RasterTile2D).is_some()
        && entity.meta(meta::WIDTH).is_some()
        && entity.meta(meta::ENTROPY).is_none()
}

/// Which kind of view suits the ingested entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IngestView {
    /// A decoded image (`RasterTile2D`, `Rgba8`).
    Raster,
    /// UTF-8 text (`StringBuffer`).
    Text,
    /// Decoded audio (`PCMFloat1D`).
    Audio,
    /// Raw bytes as a `Gray8` byte map (`RasterTile2D`), for the hex view.
    Bytes,
}

/// Ingest settings, read from rice by the caller.
#[derive(Clone, Copy, Debug)]
pub struct IngestOptions {
    /// Columns of the byte map.
    pub byte_map_width: u32,
    /// The platform's monotonic clock: the time since any fixed moment.
    /// Ingest times its decoding with it (std's clock is not on every
    /// system Sue runs on).
    pub clock: fn() -> Duration,
}

/// The result of ingesting one stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Ingested {
    /// The new entity.
    pub handle: AssetHandle,
    /// Where the sniffer sent the bytes.
    pub route: IngestRoute,
    /// The view that suits the entity.
    pub view: IngestView,
    /// Facts about a decoded JPEG XL image.
    pub image: Option<JxlImageInfo>,
    /// Why the bytes ended up in a different view than their route suggests.
    pub note: Option<String>,
    /// Time spent decoding or loading, in microseconds.
    pub micros: u64,
}

fn elapsed(clock: fn() -> Duration, started: Duration) -> u64 {
    u64::try_from(clock().saturating_sub(started).as_micros()).unwrap_or(u64::MAX)
}

/// The file extension the audio prober is hinted with.
fn audio_extension(format: NativeFormat) -> Option<&'static str> {
    Some(match format {
        NativeFormat::Mp3 => "mp3",
        NativeFormat::Flac => "flac",
        NativeFormat::Wav => "wav",
        NativeFormat::Ogg => "ogg",
        NativeFormat::M4a => "m4a",
        _ => return None,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "a decoded image carries its own facts"
)]
fn spawn_raster(
    arena: &mut Arena,
    name: &str,
    tile: RasterTile2D,
    photo: PhotoInfo,
    route: IngestRoute,
    format: &str,
    facts: [(&str, String); 2],
    length: usize,
    micros: u64,
) -> Result<Ingested, CoreError> {
    let (width, height) = (tile.width(), tile.height());
    let handle = arena.spawn(name, tile);
    let entity = arena.get_mut(handle)?;
    photo.attach(entity);
    for (key, value) in [
        (meta::BYTES, length.to_string()),
        (meta::ROUTE, route_label(&route)),
        (meta::FORMAT, format.to_owned()),
        (meta::MICROS, micros.to_string()),
        (meta::WIDTH, width.to_string()),
        (meta::HEIGHT, height.to_string()),
    ]
    .into_iter()
    .chain(facts)
    {
        entity.set_meta(key, value);
    }
    Ok(Ingested {
        handle,
        route,
        view: IngestView::Raster,
        image: None,
        note: None,
        micros,
    })
}

/// Sniffs `bytes`, decodes them when Sue has a native decoder, and spawns one
/// entity named `name`: an `Rgba8` raster for JPEG XL, PNG and JPEG, a
/// `PCMFloat1D` for audio, a `StringBuffer` for UTF-8 text, and a `Gray8`
/// byte map for everything else. The byte vector is moved into the arena,
/// not copied.
///
/// # Errors
/// Only if the byte map cannot be built (more than `u32::MAX` rows).
pub fn ingest_bytes(
    arena: &mut Arena,
    name: &str,
    bytes: Vec<u8>,
    pipeline: &dyn JxlPipeline,
    options: IngestOptions,
) -> Result<Ingested, CoreError> {
    let started = (options.clock)();
    let route = sniff_stream(&bytes);
    let length = bytes.len();
    let label = route_label(&route);

    let (bytes, note) = match route {
        IngestRoute::Native(NativeFormat::JpegXl { .. }) => {
            match pipeline.decode(&bytes, ProgressiveTarget::Full) {
                Ok(decoded) => {
                    let info = decoded.info;
                    let mut ingested = spawn_raster(
                        arena,
                        name,
                        decoded.tile,
                        PhotoInfo::default(),
                        route,
                        "JPEG XL",
                        [
                            (meta::COLOR, info.color_model.to_owned()),
                            (meta::BITS, info.bits_per_sample.to_string()),
                        ],
                        length,
                        elapsed(options.clock, started),
                    )?;
                    ingested.image = Some(info);
                    return Ok(ingested);
                }
                Err(error) => (bytes, Some(format!("{error}; showing the raw bytes"))),
            }
        }
        IngestRoute::Native(format @ (NativeFormat::Png | NativeFormat::Jpeg)) => {
            let decoded = if format == NativeFormat::Png {
                decode_png(&bytes)
            } else {
                decode_jpeg(&bytes)
            };
            match decoded {
                Ok(decoded) => {
                    return spawn_raster(
                        arena,
                        name,
                        decoded.tile,
                        decoded.photo,
                        route,
                        format.name(),
                        [
                            (meta::COLOR, decoded.info.color_model.to_owned()),
                            (meta::BITS, decoded.info.bits_per_sample.to_string()),
                        ],
                        length,
                        elapsed(options.clock, started),
                    );
                }
                Err(error) => (
                    bytes,
                    Some(format!(
                        "the {} decoder failed ({error}); showing the raw bytes",
                        format.name()
                    )),
                ),
            }
        }
        // Other pictures the shared picture reader knows open as pictures
        // too, not as raw bytes.
        IngestRoute::Native(
            format @ (NativeFormat::WebP
            | NativeFormat::Gif
            | NativeFormat::Bmp
            | NativeFormat::Tiff
            | NativeFormat::Exr
            | NativeFormat::Ico),
        ) => match DecodedRaster::decode_picture(&bytes, None) {
            Ok(decoded) => {
                return spawn_raster(
                    arena,
                    name,
                    decoded.tile,
                    decoded.photo,
                    route,
                    format.name(),
                    [
                        (meta::COLOR, "RGBA".to_owned()),
                        (meta::BITS, decoded.info.bits_per_sample.to_string()),
                    ],
                    length,
                    elapsed(options.clock, started),
                );
            }
            Err(error) => (
                bytes,
                Some(format!(
                    "the {} decoder failed ({error}); showing the raw bytes",
                    format.name()
                )),
            ),
        },
        IngestRoute::Native(format) if audio_extension(format).is_some() => {
            match decode_audio(bytes, audio_extension(format)) {
                Ok((decoded, _)) => {
                    let micros = elapsed(options.clock, started);
                    let info = decoded.info;
                    let handle = arena.spawn(name, decoded.pcm);
                    let entity = arena.get_mut(handle)?;
                    let tags = [
                        (meta::TITLE, info.title),
                        (meta::ARTIST, info.artist),
                        (meta::ALBUM, info.album),
                    ];
                    for (key, value) in [
                        (meta::BYTES, length.to_string()),
                        (meta::ROUTE, label),
                        (meta::FORMAT, format.name().to_owned()),
                        (meta::MICROS, micros.to_string()),
                        (meta::CODEC, info.codec),
                        (meta::SAMPLE_RATE, info.sample_rate.to_string()),
                        (meta::CHANNELS, info.channels.to_string()),
                    ]
                    .into_iter()
                    .chain(
                        tags.into_iter()
                            .filter_map(|(key, value)| Some((key, value?))),
                    ) {
                        entity.set_meta(key, value);
                    }
                    return Ok(Ingested {
                        handle,
                        route,
                        view: IngestView::Audio,
                        image: None,
                        note: None,
                        micros,
                    });
                }
                Err((error, bytes)) => (
                    bytes,
                    Some(format!(
                        "the {} decoder failed ({error}); showing the raw bytes",
                        format.name()
                    )),
                ),
            }
        }
        IngestRoute::Native(format) => (
            bytes,
            Some(format!(
                "no {} decoder is installed yet; showing the raw bytes",
                format.name()
            )),
        ),
        IngestRoute::Structured(format) => match String::from_utf8(bytes) {
            Ok(text) => {
                let handle = arena.spawn(name, StringBuffer::from(text));
                let micros = elapsed(options.clock, started);
                let entity = arena.get_mut(handle)?;
                entity.set_meta(meta::BYTES, length.to_string());
                entity.set_meta(meta::ROUTE, label);
                entity.set_meta(meta::FORMAT, format.name());
                entity.set_meta(meta::MICROS, micros.to_string());
                return Ok(Ingested {
                    handle,
                    route,
                    view: IngestView::Text,
                    image: None,
                    note: None,
                    micros,
                });
            }
            Err(error) => (
                error.into_bytes(),
                Some("not valid UTF-8; showing the raw bytes".to_owned()),
            ),
        },
        IngestRoute::ByteMap(_) => (bytes, None),
    };

    let entropy = shannon_entropy(&bytes[..bytes.len().min(64 * 1024)]);
    let tile = byte_map_tile(bytes, options.byte_map_width)?;
    let handle = arena.spawn(name, tile);
    let micros = elapsed(options.clock, started);
    let entity = arena.get_mut(handle)?;
    entity.set_meta(meta::BYTES, length.to_string());
    entity.set_meta(meta::ROUTE, label);
    entity.set_meta(meta::ENTROPY, format!("{entropy:.2}"));
    entity.set_meta(meta::MICROS, micros.to_string());
    if let Some(note) = &note {
        entity.set_meta(meta::NOTE, note.clone());
    }
    Ok(Ingested {
        handle,
        route,
        view: IngestView::Bytes,
        image: None,
        note,
        micros,
    })
}

/// `Tier 1: JPEG XL`, `Tier 2: TOML`, `Tier 3: byte map (ZIP)`.
#[must_use]
pub fn route_label(route: &IngestRoute) -> String {
    match route {
        IngestRoute::Native(format) => format!("Tier 1: {}", format.name()),
        IngestRoute::Structured(format) => format!("Tier 2: {}", format.name()),
        IngestRoute::ByteMap(hint) => match hint.signature {
            Some(signature) => format!("Tier 3: byte map ({})", signature.name()),
            None => "Tier 3: byte map".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NativeJxlPipeline, encode_png, encode_wav};
    use sue_core::{PCMFloat1D, PixelFormat};

    const OPTIONS: IngestOptions = IngestOptions {
        byte_map_width: 64,
        clock: || Duration::ZERO,
    };

    #[test]
    fn a_flat_picture_is_decoded_pixels_and_never_a_byte_map_or_text() {
        let mut arena = Arena::new();
        let tile = RasterTile2D::from_bytes(4, 3, PixelFormat::Rgba8, vec![200; 48]).unwrap();
        let png = encode_png(&tile).unwrap();
        let picture = ingest_bytes(&mut arena, "a.png", png, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(picture.view, IngestView::Raster);
        assert!(is_flat_picture(arena.get(picture.handle).unwrap()));
        // The byte map of an unknown file has pixels too, but is no picture.
        let unknown = [0_u8, 1, 2, 3, 255, 254, 0, 7].repeat(64);
        let bytes =
            ingest_bytes(&mut arena, "a.bin", unknown, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(bytes.view, IngestView::Bytes);
        let map = arena.get(bytes.handle).unwrap();
        assert!(map.component(ComponentKind::RasterTile2D).is_some());
        assert!(!is_flat_picture(map));
        let words = b"Some words.".to_vec();
        let text = ingest_bytes(&mut arena, "a.txt", words, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(text.view, IngestView::Text);
        assert!(!is_flat_picture(arena.get(text.handle).unwrap()));
        // Pixels nobody gave a size: a layer of a layered picture.
        assert!(!is_flat_picture(&Entity::new("layer", tile)));
    }

    #[test]
    fn jxl_files_become_decoded_rasters() {
        let pipeline = NativeJxlPipeline;
        let tile = RasterTile2D::from_bytes(4, 3, PixelFormat::Rgba8, vec![200; 48]).unwrap();
        let encoded = pipeline.encode_layers(&[&tile], 1).unwrap();
        let mut arena = Arena::new();
        let ingested = ingest_bytes(&mut arena, "card.jxl", encoded, &pipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Raster);
        let entity = arena.get(ingested.handle).unwrap();
        assert_eq!(entity.base_kind(), Some(ComponentKind::RasterTile2D));
        assert_eq!(entity.meta(meta::WIDTH), Some("4"));
        assert_eq!(entity.meta(meta::FORMAT), Some("JPEG XL"));
        assert_eq!(entity.meta(meta::ROUTE), Some("Tier 1: JPEG XL"));
    }

    #[test]
    fn webp_and_other_pictures_become_decoded_rasters() {
        let tile = RasterTile2D::from_bytes(3, 2, PixelFormat::Rgba8, vec![90; 24]).unwrap();
        for (format, name) in [
            (crate::PictureFormat::WebP, "a.webp"),
            (crate::PictureFormat::Bmp, "a.bmp"),
        ] {
            let bytes = crate::encode_picture(&tile, format).unwrap();
            let mut arena = Arena::new();
            let ingested =
                ingest_bytes(&mut arena, name, bytes, &NativeJxlPipeline, OPTIONS).unwrap();
            assert_eq!(ingested.view, IngestView::Raster, "{name}");
            let entity = arena.get(ingested.handle).unwrap();
            assert_eq!(entity.meta(meta::WIDTH), Some("3"), "{name}");
            assert_eq!(entity.base_kind(), Some(ComponentKind::RasterTile2D));
        }
    }

    #[test]
    fn png_files_become_decoded_rasters() {
        let tile = RasterTile2D::from_bytes(3, 2, PixelFormat::Rgba8, vec![90; 24]).unwrap();
        let png = encode_png(&tile).unwrap();
        let mut arena = Arena::new();
        let ingested = ingest_bytes(&mut arena, "a.png", png, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Raster);
        let entity = arena.get(ingested.handle).unwrap();
        assert_eq!(entity.meta(meta::FORMAT), Some("PNG"));
        assert_eq!(entity.meta(meta::HEIGHT), Some("2"));
        assert_eq!(
            entity
                .component(ComponentKind::RasterTile2D)
                .and_then(|data| data.as_raster())
                .map(|raster| raster.bytes().unwrap().to_vec()),
            Some(vec![90; 24])
        );
    }

    #[test]
    fn audio_files_become_pcm() {
        let pcm = PCMFloat1D::new(8_000, 1, vec![0.25; 800]).unwrap();
        let mut arena = Arena::new();
        let ingested = ingest_bytes(
            &mut arena,
            "tone.wav",
            encode_wav(&pcm),
            &NativeJxlPipeline,
            OPTIONS,
        )
        .unwrap();
        assert_eq!(ingested.view, IngestView::Audio);
        let entity = arena.get(ingested.handle).unwrap();
        assert_eq!(entity.base_kind(), Some(ComponentKind::PCMFloat1D));
        assert_eq!(entity.meta(meta::SAMPLE_RATE), Some("8000"));
        assert_eq!(entity.meta(meta::CODEC), Some("PCM"));
    }

    #[test]
    fn text_becomes_a_string_buffer() {
        let mut arena = Arena::new();
        let bytes = b"[layout]\ngap = 8\n".to_vec();
        let ingested =
            ingest_bytes(&mut arena, "my.suerice", bytes, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Text);
        let entity = arena.get(ingested.handle).unwrap();
        assert_eq!(
            entity.string_buffer().unwrap().as_str(),
            "[layout]\ngap = 8\n"
        );
        assert_eq!(entity.meta(meta::FORMAT), Some("TOML"));
    }

    #[test]
    fn binaries_and_undecodable_media_become_byte_maps() {
        let mut arena = Arena::new();
        let zip = b"PK\x03\x04\x14\0\0\0\x08\0".to_vec();
        let ingested = ingest_bytes(&mut arena, "a.zip", zip, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Bytes);
        let entity = arena.get(ingested.handle).unwrap();
        assert_eq!(entity.meta(meta::BYTES), Some("10"));
        assert_eq!(entity.meta(meta::ROUTE), Some("Tier 3: byte map (ZIP)"));

        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        let ingested = ingest_bytes(&mut arena, "a.png", png, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Bytes);
        assert!(ingested.note.unwrap().contains("PNG decoder failed"));

        let gif = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
        let ingested = ingest_bytes(&mut arena, "a.gif", gif, &NativeJxlPipeline, OPTIONS).unwrap();
        assert!(ingested.note.unwrap().contains("GIF decoder failed"));

        let broken = vec![0xFF, 0x0A, 0x41, 0x00];
        let ingested =
            ingest_bytes(&mut arena, "cut.jxl", broken, &NativeJxlPipeline, OPTIONS).unwrap();
        assert_eq!(ingested.view, IngestView::Bytes);
        assert!(ingested.note.is_some());
    }
}
