//! Zoom Movie: the flight from one kept place to another as a movie,
//! closer (or further out) at the same rate all the way. It is what one
//! shows of a drawing that no single picture holds.

use std::path::Path;

use egui::{Rect, Ui, pos2, vec2};
use sue_io::{MovieError, MovieFormat, MovieQuality, MovieSettings};
use sue_picture::endless::World;
use sue_picture::endless::places::Spot;
use sue_picture::endless::view::Reel;
use sue_wm::ui::{dropdown, form_grid, number_field};
use sue_wm::{AppletContext, FilePick, ShellRequest, Theme};

use super::Place;
use super::export::seen;
use super::place::SIZE;
use crate::dialogs::{Dialog, Outcome, note};
use crate::studio::exports::{Done, Steps, What, write_whole};
use crate::studio::files::{ask_export_destination, canvas_export_name, export_dir, free_path};
use crate::studio::{SuePaint, me_id};

/// The sizes a movie is asked for in: wide, tall and square.
const SIZES: [[u32; 2]; 3] = [[1920, 1080], [1080, 1920], [1080, 1080]];

/// Pictures a second.
const RATE: u32 = 30;

/// How long the first and the last picture stay, in seconds.
const STAYS: f64 = 0.7;

/// How long a flight can take, in seconds.
const LONGEST: f64 = 300.0;

/// How long it takes at first for each doubling, in seconds, and the
/// least and the most that makes in all.
const DOUBLING: f64 = 0.8;
const USUAL: [f64; 2] = [4.0, 60.0];

/// How long it takes to come to its speed and to rest again, in seconds.
const EASED: f64 = 1.0;

/// The questions which flight, how large and how long.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ZoomMovie {
    places: Vec<Spot>,
    from: usize,
    to: usize,
    size: usize,
    seconds: f64,
    /// It was set by hand.
    set: bool,
    /// The size of the canvas on the screen.
    screen: egui::Vec2,
}

/// A flight that is made into a movie.
#[derive(Clone, Debug)]
pub(crate) struct Flight {
    stops: Vec<Place>,
    /// How long each part of the way takes, in seconds.
    parts: Vec<f64>,
    size: [u32; 2],
}

/// How far of the way one is after the part `t` of the time `long` it
/// takes: at the same speed but for the start and the end.
fn eased(t: f64, long: f64) -> f64 {
    let ramp = (EASED / long.max(1e-6)).min(0.4);
    let speed = 1.0 / (1.0 - ramp);
    let t = t.clamp(0.0, 1.0);
    if t < ramp {
        speed * t * t / (2.0 * ramp)
    } else if t > 1.0 - ramp {
        1.0 - speed * (1.0 - t) * (1.0 - t) / (2.0 * ramp)
    } else {
        speed * (t - ramp * 0.5)
    }
}

impl Flight {
    fn viewport(size: [u32; 2]) -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0] as f32, size[1] as f32))
    }

    /// From `from` to `to`, whose shorter sides show what they do on a
    /// `screen` of this size. `seconds` is how long it takes, or as long
    /// as is usual for it.
    fn new(
        from: &Spot,
        to: &Spot,
        size: [u32; 2],
        screen: egui::Vec2,
        seconds: Option<f64>,
    ) -> Self {
        let viewport = Self::viewport(size);
        let times = viewport.size().min_elem() / screen.min_elem().max(1.0);
        let place = |spot: &Spot| {
            let mut place = Place::of(spot, viewport);
            place.view.zoom_at(viewport, SIZE, viewport.center(), times);
            place.settle(viewport);
            place
        };
        let stops = place(from).way(&place(to), viewport);
        // A way to the side takes its time too.
        let far: Vec<f64> = stops
            .windows(2)
            .map(|pair| (pair[1].depth() - pair[0].depth()).abs().max(1.5))
            .collect();
        let all: f64 = far.iter().sum();
        let seconds = seconds.unwrap_or_else(|| (all * DOUBLING).clamp(USUAL[0], USUAL[1]));
        Self {
            stops,
            parts: far.into_iter().map(|part| part / all * seconds).collect(),
            size,
        }
    }

    fn seconds(&self) -> f64 {
        self.parts.iter().sum()
    }

    /// How many pictures the movie has.
    fn frames(&self) -> usize {
        ((self.seconds() + 2.0 * STAYS) * f64::from(RATE)).round() as usize + 1
    }

    /// Where the view is `seconds` after the first picture.
    fn at(&self, seconds: f64) -> Place {
        let mut left = (seconds - STAYS).max(0.0);
        for (pair, long) in self.stops.windows(2).zip(&self.parts) {
            if left < *long {
                let t = eased(left / long, *long);
                return pair[0].towards(&pair[1], t, Self::viewport(self.size));
            }
            left -= long;
        }
        self.stops[self.stops.len() - 1].clone()
    }

    /// Makes the movie of what `world` shows on the way.
    fn write(
        &self,
        world: &World,
        format: MovieFormat,
        steps: Steps<'_>,
    ) -> Result<Vec<u8>, String> {
        let told = |error: MovieError| match error {
            MovieError::Encoder(detail) => detail,
            _ => error.text().to_owned(),
        };
        // All of it moves all the time, and what it is posted to squeezes
        // it once more.
        let settings = MovieSettings {
            quality: MovieQuality::High,
            ..MovieSettings::new(self.size[0], self.size[1], RATE)
        };
        let mut movie = sue_platform::movie::open(format, settings).map_err(told)?;
        let mut reel = Reel::default();
        let count = self.frames();
        let mut last = None;
        for index in 0..count {
            steps.go_on()?;
            steps.part(index, count, 0.95);
            let place = self.at(index as f64 / f64::from(RATE));
            // Where it stays it is painted once.
            let tile = match last.take() {
                Some((was, tile)) if was == place => tile,
                _ => {
                    let frame = seen(&place, Self::viewport(self.size), 1.0);
                    let stop = || steps.go_on().is_err();
                    match reel.paint(&frame, world, &stop) {
                        Some(tile) => tile,
                        None => {
                            steps.go_on()?;
                            return Err(tr!("this-picture-has-no-size"));
                        }
                    }
                }
            };
            movie.push_frame(&tile).map_err(told)?;
            last = Some((place, tile));
        }
        movie.finish().map_err(told)
    }
}

impl ZoomMovie {
    /// Asks for one through `places`, from the first to the last of them.
    /// `None` when there are not two.
    pub(crate) fn new(places: Vec<Spot>, screen: egui::Vec2) -> Option<Self> {
        let to = places.len().checked_sub(1).filter(|last| *last > 0)?;
        let mut out = Self {
            places,
            from: 0,
            to,
            size: 0,
            seconds: 0.0,
            set: false,
            screen,
        };
        out.seconds = out.usual();
        Some(out)
    }

    fn usual(&self) -> f64 {
        self.flight(None).seconds().round()
    }

    fn flight(&self, seconds: Option<f64>) -> Flight {
        Flight::new(
            &self.places[self.from],
            &self.places[self.to],
            SIZES[self.size],
            self.screen,
            seconds,
        )
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let names: Vec<&str> = self.places.iter().map(|spot| spot.name.as_str()).collect();
        let sizes = SIZES.map(|[width, height]| {
            let shape = match width.cmp(&height) {
                std::cmp::Ordering::Greater => tr!("zoom-movie-wide"),
                std::cmp::Ordering::Less => tr!("zoom-movie-tall"),
                std::cmp::Ordering::Equal => tr!("zoom-movie-square"),
            };
            tr!(
                "zoom-movie-size",
                shape = shape,
                width = width.to_string(),
                height = height.to_string()
            )
        });
        let before = (self.from, self.to);
        let mut length = false;
        form_grid(ui, "sue-paint-zoom-movie", theme, |form| {
            form.row(&tr!("zoom-movie-from"), |ui| {
                dropdown("sue-paint-zoom-movie-from", &mut self.from, &names).show(ui, theme);
            });
            form.row(&tr!("zoom-movie-to"), |ui| {
                dropdown("sue-paint-zoom-movie-to", &mut self.to, &names).show(ui, theme);
            });
            form.row(&tr!("size-2"), |ui| {
                dropdown("sue-paint-zoom-movie-size", &mut self.size, &sizes).show(ui, theme);
            });
            form.row(&tr!("zoom-movie-length"), |ui| {
                length = number_field("sue-paint-zoom-movie-length", &mut self.seconds)
                    .range(1.0..=LONGEST)
                    .decimals(0)
                    .suffix(" s")
                    .show(ui, theme)
                    .changed();
            });
        });
        self.set |= length;
        if (self.from, self.to) != before && !self.set {
            self.seconds = self.usual();
        }
        note(ui, &tr!("zoom-movie-note"), theme);
        if self.from == self.to {
            Outcome::Invalid
        } else {
            Outcome::Open
        }
    }
}

/// What the movie is written as: MP4 where Sue can, else what it always
/// can.
fn format() -> Option<MovieFormat> {
    // A browser's own encoder works between its frames and not in a job.
    let late =
        |format: &MovieFormat| cfg!(target_arch = "wasm32") && *format == MovieFormat::Mp4H264;
    let mut formats = sue_platform::movie::formats().into_iter();
    formats.find(|format| !late(format))
}

impl SuePaint {
    /// Asks for a Zoom Movie through the places kept, if there are two.
    pub(crate) fn zoom_movie(&mut self, places: Vec<Spot>) {
        if let Some(movie) = ZoomMovie::new(places, self.viewport.size()) {
            self.dialog = Some(Dialog::ZoomMovie(movie));
        }
    }

    /// Asks where to, or writes it at once where there is nobody to ask.
    pub(crate) fn zoom_movie_ok(&mut self, cx: &mut AppletContext<'_>, movie: &ZoomMovie) {
        let (Some(picture), Some(format)) = (self.picture(), format()) else {
            return;
        };
        let flight = movie.flight(Some(movie.seconds));
        let name = canvas_export_name(&cx.world.arena, picture);
        let file = format!("{name}.{}", format.extension());
        if ask_export_destination(cx) {
            let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
            self.files.zoom_movie = Some(flight);
            cx.request(ShellRequest::PickFile(
                FilePick::save(Some(me_id()), "endless-movie", &tr!("zoom-movie"), &file)
                    .extensions(&[format.extension()])
                    .starting_in(Some(start)),
            ));
        } else {
            let path = free_path(&export_dir(cx).join(&file));
            self.zoom_movie_to(cx, &path, flight);
        }
    }

    /// The file was picked.
    pub(crate) fn zoom_movie_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if let Some(flight) = self.files.zoom_movie.take() {
            self.zoom_movie_to(cx, path, flight);
        }
    }

    fn zoom_movie_to(&mut self, cx: &mut AppletContext<'_>, path: &Path, flight: Flight) {
        let (Some(picture), Some(format)) = (self.picture(), format()) else {
            return;
        };
        let (arena, to) = (cx.world.arena.clone(), path.to_path_buf());
        self.run_export(cx, What::Movie, path, move |steps| {
            let mut world = World::default();
            world.follow(&arena, picture);
            // The document is not held any longer than it takes.
            drop(arena);
            let bytes = flight.write(&world, format, steps)?;
            write_whole(&to, &bytes, steps)?;
            Ok(Done {
                bytes: bytes.len(),
                frames: flight.frames(),
                files: 1,
            })
        });
    }
}

#[cfg(test)]
mod tests;
