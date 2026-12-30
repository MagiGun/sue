//! MP4 with the browser's own encoders (WebCodecs, `movie.js`). They
//! answer between frames of the page, so a movie is made by a future on
//! the page's event loop instead of a worker.

use js_sys::{Array, Float32Array, Reflect, Uint8Array};
use sue_core::RasterTile2D;
use sue_io::{MovieError, MovieFormat, MovieSettings, Mp4Packets, PacketHeads, rgba_to_nv12_into};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web/movie.js")]
extern "C" {
    #[wasm_bindgen(js_name = movieAble)]
    fn able() -> u32;
    #[wasm_bindgen(js_name = openMovie, catch)]
    async fn open(
        width: u32,
        height: u32,
        rate: f64,
        bitrate: f64,
        sound: bool,
    ) -> Result<JsValue, JsValue>;

    type Movie;
    #[wasm_bindgen(method, catch)]
    async fn add(
        this: &Movie,
        picture: Uint8Array,
        time: f64,
        alone: bool,
        sound: Float32Array,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn finish(this: &Movie) -> Result<(), JsValue>;
    #[wasm_bindgen(method)]
    fn take(this: &Movie) -> Array;
    #[wasm_bindgen(method)]
    fn close(this: &Movie);
    #[wasm_bindgen(method, getter)]
    fn avcc(this: &Movie) -> JsValue;
    #[wasm_bindgen(method, getter)]
    fn asc(this: &Movie) -> JsValue;
    #[wasm_bindgen(method, getter)]
    fn lead(this: &Movie) -> u32;
}

/// Whether this browser makes H.264. Tried once after the page has loaded;
/// no until then.
pub(crate) fn video() -> bool {
    able() & 1 != 0
}

/// Whether it makes AAC too.
pub(crate) fn sound() -> bool {
    able() & 2 != 0
}

/// Runs `future` between the page's own work.
pub fn run(future: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        future.await;
        super::page::wake();
    });
}

fn failed(error: JsValue) -> MovieError {
    let code = Reflect::get(&error, &"code".into()).ok();
    match code.and_then(|code| code.as_string()).as_deref() {
        Some("size") => MovieError::BadSize,
        Some("sound") => MovieError::BadSound,
        Some(code) => MovieError::Encoder(code.to_owned()),
        None => MovieError::Encoder(super::page::text(&error)),
    }
}

/// Bytes a codec described itself with: a buffer, or a view of one.
fn bytes(value: &JsValue) -> Vec<u8> {
    match value.dyn_ref::<js_sys::DataView>() {
        Some(view) => Uint8Array::new_with_byte_offset_and_length(
            &view.buffer(),
            view.byte_offset() as u32,
            view.byte_length() as u32,
        )
        .to_vec(),
        None => Uint8Array::new(value).to_vec(),
    }
}

/// An MP4 being made. Dropped before it is done, it stops the encoders.
pub struct Mp4 {
    movie: Movie,
    settings: MovieSettings,
    file: Mp4Packets,
    frames: usize,
    /// The picture being handed over, kept between frames.
    nv12: Vec<u8>,
}

impl Mp4 {
    /// Begins a movie.
    ///
    /// # Errors
    /// Settings [`MovieSettings::check`] refuses, or a size or sound this
    /// browser has no encoder for.
    pub async fn begin(settings: MovieSettings) -> Result<Self, MovieError> {
        settings.check(MovieFormat::Mp4H264)?;
        let (width, height) = settings.encoded_size(MovieFormat::Mp4H264);
        let bitrate = settings.bitrate.map_or_else(
            || {
                let each = match settings.quality {
                    sue_io::MovieQuality::Small => 0.065,
                    sue_io::MovieQuality::Normal => 0.14,
                    sue_io::MovieQuality::High => 0.26,
                };
                (f64::from(width) * f64::from(height) * settings.fps().max(12.0) * each)
                    .clamp(250_000.0, 80_000_000.0)
            },
            f64::from,
        );
        let sound = settings.sound.is_some();
        let movie = open(width, height, settings.fps(), bitrate.round(), sound)
            .await
            .map_err(failed)?
            .unchecked_into::<Movie>();
        Ok(Self {
            movie,
            settings,
            file: Mp4Packets::new(settings),
            frames: 0,
            nv12: Vec::new(),
        })
    }

    /// Adds the next frame with the stereo sound under it, and lets the
    /// page go on for a moment.
    ///
    /// # Errors
    /// A frame of another size or kind, or a failing encoder.
    pub async fn add(&mut self, frame: &RasterTile2D, sound: &[f32]) -> Result<(), MovieError> {
        if (frame.width(), frame.height()) != (self.settings.width, self.settings.height) {
            return Err(MovieError::WrongSize);
        }
        let pixels = frame.bytes().ok_or(MovieError::NoPixels)?;
        let (width, height) = self.settings.encoded_size(MovieFormat::Mp4H264);
        rgba_to_nv12_into(
            pixels,
            frame.width(),
            frame.height(),
            width,
            height,
            &mut self.nv12,
        )?;
        let time = self.time(self.frames as u32);
        // Two seconds apart, so a player can jump.
        let every = (self.settings.fps() * 2.0).round().max(1.0) as usize;
        let alone = self.frames.is_multiple_of(every);
        self.frames += 1;
        self.movie
            .add(
                Uint8Array::from(self.nv12.as_slice()),
                time,
                alone,
                Float32Array::from(sound),
            )
            .await
            .map_err(failed)?;
        self.take()
    }

    /// When frame `index` is shown, in whole microseconds: the encoders
    /// give each packet back with it.
    fn time(&self, index: u32) -> f64 {
        let (over, under) = self.settings.rate;
        (f64::from(index) * f64::from(under) * 1e6 / f64::from(over)).round()
    }

    fn take(&mut self) -> Result<(), MovieError> {
        for packet in self.movie.take() {
            let packet: Array = packet.unchecked_into();
            let data = Uint8Array::new(&packet.get(3)).to_vec();
            if packet.get(0).is_truthy() {
                self.file.push_sound(&data)?;
                continue;
            }
            let time = packet.get(2).as_f64().unwrap_or_default();
            let (over, under) = self.settings.rate;
            let frame = (time * f64::from(over) / (f64::from(under) * 1e6)).round();
            self.file
                .push_picture(&data, frame as u32, packet.get(1).is_truthy())?;
        }
        Ok(())
    }

    /// The whole file.
    ///
    /// # Errors
    /// A failing encoder, or one that left something out.
    pub async fn finish(mut self) -> Result<Vec<u8>, MovieError> {
        self.movie.finish().await.map_err(failed)?;
        self.take()?;
        let heads = PacketHeads {
            picture: bytes(&self.movie.avcc()),
            sound: bytes(&self.movie.asc()),
            lead: self.movie.lead(),
        };
        let file = std::mem::replace(&mut self.file, Mp4Packets::new(self.settings));
        file.finish(&heads)
    }
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        self.movie.close();
    }
}
