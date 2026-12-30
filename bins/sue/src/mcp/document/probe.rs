//! Text evidence for agents without image input. Work in source coordinates
//! even when the compositor only renders a subrectangle.
use super::*;
use sue_core::{Arena, PixelFormat, PixelStorage, RasterTile2D};

pub(super) const MAX_SAMPLES: usize = 64;
pub(super) const MAX_GRID: u32 = 96;
const MAX_PIXELS: u64 = 16_777_216;

#[cfg(test)]
mod sparse;

/// A single point can require a full projection or a full effect pass.
/// Both layer picking and sparse canvas inspection use the same limits.
pub(in super::super) fn surface_budget(
    arena: &Arena,
    picture: EntityId,
    [w, h]: [u32; 2],
    view: Option<&composite::FrameView>,
) -> Result<(), String> {
    let pixels = u64::from(w) * u64::from(h);
    let effects = view.map_or(0, |v| v.fx.len() as u64);
    if w.max(h) > doc::MAX_SIDE || (effects != 0 && pixels > MAX_PIXELS) {
        return Err("The picture exceeds the local effect or canvas size limit.".into());
    }
    let mut total = pixels.saturating_mul(effects);
    for id in picture::layers(arena, picture) {
        let Ok(layer) = arena.get_by_id(id) else {
            continue;
        };
        if layer.class() == three::CLASS
            && picture::LayerStyle::of(layer).visible
            && !view.is_some_and(|v| v.hidden.contains(&id))
            && (three::world::is_camera(layer)
                || view.is_some_and(|v| v.view_3d(id).is_some() || v.figure(id).is_some()))
            && let Some(tile) = doc::raster(arena, id)
        {
            let area = u64::from(tile.width()) * u64::from(tile.height());
            if area > MAX_PIXELS {
                return Err("A live camera exceeds the local pixel limit.".into());
            }
            total = total.saturating_add(area);
        }
    }
    if total > 2 * MAX_PIXELS {
        return Err("This frame exceeds the combined camera and effect pixel limit.".into());
    }
    Ok(())
}

impl Session {
    pub(super) fn inspect(&mut self, args: &Json) -> Answer {
        let source = args["source"].as_str().unwrap_or("canvas");
        if source != "canvas" && (args.get("frame").is_some() || args.get("paper").is_some()) {
            return Err("Use frame and paper only with source=canvas.".into());
        }
        if source != "layer" && args.get("layer").is_some() {
            return Err("Use source=layer to read a layer.".into());
        }
        let mut result = match source {
            "canvas" => self.inspect_canvas(args)?,
            "layer" => self.inspect_layer(args)?,
            "window" => {
                let [w, h] = self.viewport;
                let probe = Probe::read(args, [w, h])?;
                probe.rgba(&self.screen_rgba()?, [0, 0, w, h])
            }
            _ => return Err("Choose canvas, layer or window.".into()),
        };
        result["source"] = source.into();
        Ok(result)
    }

    fn inspect_canvas(&self, args: &Json) -> Answer {
        let pic = self.picture()?;
        let arena = &self.runtime.engine.world.arena;
        let size =
            picture::size(arena.get_by_id(pic).map_err(err)?).ok_or("Missing picture size.")?;
        let probe = Probe::read(args, size)?;
        let current = self
            .runtime
            .applets
            .get(&self.paint)
            .and_then(|app| app.playhead(arena))
            .map_or(0, |cursor| cursor.frame);
        let frame = picture_frame(arena, pic, args, current)?;
        let options = composite::RenderOptions {
            paper: args["paper"].as_bool().unwrap_or(true),
            drafts: false,
        };
        let view = anim::frame_view(arena, pic, frame, None, Some(true));
        let mut result = if probe.samples_only {
            surface_budget(arena, pic, size, view.as_ref())?;
            let colors = composite::sample_view(arena, pic, &probe.samples, options, view.as_ref())
                .filter(|values| values.len() == probe.samples.len())
                .ok_or("Could not sample every requested picture pixel.")?;
            probe.sample_report(colors)
        } else {
            let pixels = composite::render_view(arena, pic, probe.crop, options, view.as_ref());
            probe.rgba(&pixels, probe.crop)
        };
        result["picture"] = pic.to_string().into();
        result["frame"] = frame.into();
        result["paper"] = options.paper.into();
        Ok(result)
    }

    fn inspect_layer(&self, args: &Json) -> Answer {
        let pic = self.picture()?;
        let arena = &self.runtime.engine.world.arena;
        let key = args["layer"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Supply a layer UUID or exact name.")?;
        let id = layer_id(arena, pic, key)?;
        let tile = doc::raster(arena, id).ok_or("Select a raster or exposed cel.")?;
        let probe = Probe::read(args, [tile.width(), tile.height()])?;
        let mut result = probe.raster(tile);
        let entity = arena.get_by_id(id).map_err(err)?;
        result["picture"] = pic.to_string().into();
        result["layer"] = id.to_string().into();
        result["layer_offset"] = json!(picture::LayerStyle::of(entity).offset);
        result["source_format"] = format!("{:?}", tile.format()).into();
        Ok(result)
    }
}

pub(super) fn layer_id(arena: &Arena, pic: EntityId, key: &str) -> Result<EntityId, String> {
    if let Ok(id) = key.parse::<EntityId>() {
        if picture::picture_of(arena, id) != Some(pic) {
            return Err("Layer is outside the current picture.".into());
        }
        return Ok(id);
    }
    let mut matches = picture::layers(arena, pic)
        .into_iter()
        .filter(|&id| arena.get_by_id(id).is_ok_and(|e| e.name() == key));
    let id = matches
        .next()
        .ok_or("No layer with that name. Check sue_state.")?;
    if matches.next().is_some() {
        return Err("Several layers share that name. Use a UUID from sue_state.".into());
    }
    Ok(id)
}

struct Probe {
    size: [u32; 2],
    crop: [u32; 4],
    samples: Vec<[u32; 2]>,
    samples_only: bool,
    grid: Option<u32>,
}

fn coordinates<const N: usize>(value: &Json) -> Option<[u32; N]> {
    let items = value.as_array().filter(|items| items.len() == N)?;
    let mut result = [0; N];
    for (n, item) in result.iter_mut().zip(items) {
        *n = u32::try_from(item.as_u64()?).ok()?;
    }
    Some(result)
}

impl Probe {
    fn read(args: &Json, [w, h]: [u32; 2]) -> Result<Self, String> {
        let crop = match args.get("crop") {
            Some(v) => coordinates(v).ok_or("Use four nonnegative integers for crop.")?,
            None => [0, 0, w, h],
        };
        let [x0, y0, x1, y1] = crop;
        if x0 >= x1 || y0 >= y1 || x1 > w || y1 > h {
            return Err(format!(
                "Use a nonempty crop inside {w} x {h}. Right and bottom are exclusive."
            ));
        }
        if u64::from(x1 - x0) * u64::from(y1 - y0) > MAX_PIXELS {
            return Err(format!("Limit the crop to {MAX_PIXELS} pixels."));
        }
        let mut samples = Vec::new();
        if let Some(values) = args.get("samples") {
            let values = values
                .as_array()
                .filter(|v| v.len() <= MAX_SAMPLES)
                .ok_or("Supply at most 64 sample points.")?;
            for value in values {
                let [x, y] = coordinates::<2>(value)
                    .ok_or("Use sample points [x,y] in whole source pixels.")?;
                if !(x0..x1).contains(&x) || !(y0..y1).contains(&y) {
                    return Err(format!(
                        "Sample [{x},{y}] is outside the crop. Use absolute source pixels."
                    ));
                }
                samples.push([x, y]);
            }
        }
        let samples_only = args.get("samples_only").map_or(Ok(false), |flag| {
            flag.as_bool().ok_or("Use true or false for samples_only.")
        })?;
        if samples_only && (samples.is_empty() || args.get("grid").is_some()) {
            return Err("For samples_only supply at least one sample and omit grid.".into());
        }
        let grid = args
            .get("grid")
            .map(|v| {
                v.as_u64()
                    .filter(|n| (1..=u64::from(MAX_GRID)).contains(n))
                    .map(|n| n as u32)
                    .ok_or("Use 1 to 96 cells for the longest grid side.")
            })
            .transpose()?;
        Ok(Self {
            size: [w, h],
            crop,
            samples,
            samples_only,
            grid,
        })
    }

    fn raster(&self, tile: &RasterTile2D) -> Json {
        let rect = [0, 0, tile.width(), tile.height()];
        match tile.pixels() {
            PixelStorage::U8(bytes) if tile.format() == PixelFormat::Gray8 => {
                self.measure(rect, |i| [bytes[i], bytes[i], bytes[i], 255])
            }
            PixelStorage::U8(bytes) => self.rgba(bytes, rect),
            PixelStorage::F32(samples) => {
                // Match sue_preview's conversion to RGBA8 without a PNG round trip.
                let pixels = samples.as_chunks::<4>().0;
                self.measure(rect, |i| {
                    pixels[i].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
                })
            }
        }
    }

    fn rgba(&self, bytes: &[u8], rect: [u32; 4]) -> Json {
        let pixels = bytes.as_chunks::<4>().0;
        self.measure(rect, |i| pixels[i])
    }

    fn sample_report(&self, colors: impl IntoIterator<Item = [u8; 4]>) -> Json {
        let samples = self
            .samples
            .iter()
            .zip(colors)
            .map(|(&[x, y], rgba)| json!({"x":x,"y":y,"rgba":rgba}))
            .collect::<Vec<_>>();
        let mut report = json!({
            "size":self.size,"crop":self.crop,
            "coordinates":"Absolute source pixels from top left (0,0), x right and y down. Layer coordinates are local. Rectangles [x0,y0,x1,y1] exclude right and bottom."
        });
        report["samples"] = Json::Array(samples);
        if self.samples_only {
            report["samples_only"] = true.into();
        }
        report
    }

    fn measure(&self, [left, top, right, _]: [u32; 4], read: impl Fn(usize) -> [u8; 4]) -> Json {
        let pixel = |x: u32, y: u32| {
            read((y - top) as usize * (right - left) as usize + (x - left) as usize)
        };
        let mut report = self.sample_report(self.samples.iter().map(|&[x, y]| pixel(x, y)));
        if self.samples_only {
            return report;
        }
        let [x0, y0, x1, y1] = self.crop;
        let (w, h) = (x1 - x0, y1 - y0);
        let pixels = w * h;
        let mut bounds = [x1, y1, x0, y0];
        let mut nontransparent = 0_u32;
        let mut opaque = 0_u32;
        let mut alpha_sum = 0_u64;
        let mut pinholes = 0_u32;
        let mut examples = Vec::new();
        let mut palette = vec![Bin::default(); 4096];
        let mut grid = self.grid.map(|side| Grid::new(w, h, side));
        for y in y0..y1 {
            let mut left_opaque = false;
            for x in x0..x1 {
                let rgba @ [r, g, b, a] = pixel(x, y);
                if let Some(grid) = &mut grid {
                    grid.add(x - x0, y - y0, rgba);
                }
                if a != 0 {
                    bounds[0] = bounds[0].min(x);
                    bounds[1] = bounds[1].min(y);
                    bounds[2] = bounds[2].max(x + 1);
                    bounds[3] = bounds[3].max(y + 1);
                    nontransparent += 1;
                    opaque += u32::from(a == 255);
                    alpha_sum += u64::from(a);
                    let bin = (usize::from(r >> 4) << 8)
                        | (usize::from(g >> 4) << 4)
                        | usize::from(b >> 4);
                    palette[bin].add([r, g, b]);
                } else if left_opaque
                    && x + 1 < x1
                    && y > y0
                    && y + 1 < y1
                    && pixel(x + 1, y)[3] == 255
                    && pixel(x, y - 1)[3] == 255
                    && pixel(x, y + 1)[3] == 255
                {
                    pinholes += 1;
                    if examples.len() < 8 {
                        examples.push([x, y]);
                    }
                }
                left_opaque = a == 255;
            }
        }
        report["pixels"] = pixels.into();
        report["nontransparent"] = nontransparent.into();
        report["opaque"] = opaque.into();
        report["coverage"] = (f64::from(nontransparent) / f64::from(pixels)).into();
        report["mean_alpha"] = (alpha_sum as f64 / (255. * f64::from(pixels))).into();
        report["content_bounds"] = json!((nontransparent > 0).then_some(bounds));
        report["pinholes"] = json!({"count":pinholes,"examples":examples,"rule":"Clear pixels with four opaque neighbors (up, down, left, right) inside the crop."});
        report["palette"] = Json::Array(top_colors(&palette));
        report["palette_method"] = "Top nontransparent pixel counts grouped by the high 4 bits of each RGB channel. Colors are bin averages.".into();
        if let Some(grid) = grid {
            report["grid"] = grid.report();
        }
        report
    }
}

// A fixed histogram keeps a gradient or noisy photo as cheap as a flat fill.
// The crop limit keeps each sum below u32::MAX, including rounding.
#[derive(Clone, Default)]
struct Bin {
    pixels: u32,
    sum: [u32; 3],
}

impl Bin {
    fn add(&mut self, rgb: [u8; 3]) {
        self.pixels += 1;
        for (sum, channel) in self.sum.iter_mut().zip(rgb) {
            *sum += u32::from(channel);
        }
    }
}

fn top_colors(palette: &[Bin]) -> Vec<Json> {
    let mut used: Vec<_> = palette
        .iter()
        .enumerate()
        .filter(|(_, bin)| bin.pixels > 0)
        .collect();
    used.sort_unstable_by_key(|(index, bin)| (std::cmp::Reverse(bin.pixels), *index));
    used.into_iter()
        .take(8)
        .map(|(_, bin)| {
            let [r, g, b] = bin.sum.map(|n| (n + bin.pixels / 2) / bin.pixels);
            json!({"color":format!("#{r:02X}{g:02X}{b:02X}"), "pixels":bin.pixels})
        })
        .collect()
}

struct Grid {
    width: u32,
    height: u32,
    cols: u32,
    rows: u32,
    cells: Vec<Cell>,
}

#[derive(Clone, Default)]
struct Cell {
    pixels: u64,
    alpha: u64,
    light: u64,
}

impl Grid {
    fn new(width: u32, height: u32, side: u32) -> Self {
        let longest = width.max(height);
        let fit = |length: u32| ((length * side.min(longest) + longest / 2) / longest).max(1);
        let (cols, rows) = (fit(width), fit(height));
        Self {
            width,
            height,
            cols,
            rows,
            cells: vec![Cell::default(); (cols * rows) as usize],
        }
    }

    fn add(&mut self, x: u32, y: u32, [r, g, b, a]: [u8; 4]) {
        let col = x * self.cols / self.width;
        let row = y * self.rows / self.height;
        let cell = &mut self.cells[(row * self.cols + col) as usize];
        cell.pixels += 1;
        cell.alpha += u64::from(a);
        cell.light +=
            u64::from(a) * (2126 * u64::from(r) + 7152 * u64::from(g) + 722 * u64::from(b));
    }

    fn report(&self) -> Json {
        let lines = |symbol: fn(&Cell) -> char| -> Vec<String> {
            self.cells
                .chunks_exact(self.cols as usize)
                .map(|row| row.iter().map(symbol).collect())
                .collect()
        };
        let brightness = lines(|cell| {
            if cell.alpha == 0 {
                return '.';
            }
            let white = cell.alpha * 255 * 10_000;
            char::from(b'0' + ((cell.light * 9 + white / 2) / white) as u8)
        });
        let alpha = lines(|cell| {
            let total = cell.pixels * 255;
            if cell.alpha == 0 {
                '0'
            } else if cell.alpha == total {
                '9'
            } else {
                char::from(b'1' + (8 * cell.alpha / total) as u8)
            }
        });
        json!({
            "size":[self.cols,self.rows],
            "pixels_per_cell":[f64::from(self.width)/f64::from(self.cols), f64::from(self.height)/f64::from(self.rows)],
            "orientation":"Crop top to bottom, each row left to right. Cell indices are floor(crop-relative pixel / pixels_per_cell).",
            "legend":{"brightness":"Alpha-weighted RGB luma, 0 black to 9 white, . empty.","alpha":"Mean alpha, 0 clear, 1 to 8 partial, 9 opaque."},
            "brightness":brightness,"alpha":alpha
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_and_packed_crop_give_identical_absolute_samples_and_bounds() {
        let args = json!({"crop":[2,1,6,3],"samples":[[5,2],[4,1],[5,1]],"grid":96});
        let probe = Probe::read(&args, [7, 4]).unwrap();
        let pixels = [
            [9, 8, 7, 0],
            [255, 0, 0, 255],
            [255, 0, 0, 128],
            [0, 0, 255, 255],
            [0, 0, 0, 0],
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [1, 2, 3, 0],
        ];
        let mut full = [[0, 255, 0, 255]; 28];
        full[9..13].copy_from_slice(&pixels[..4]);
        full[16..20].copy_from_slice(&pixels[4..]);
        let tile = RasterTile2D::from_bytes(7, 4, PixelFormat::Rgba8, full.as_flattened().to_vec())
            .unwrap();
        let report = probe.raster(&tile);
        assert_eq!(report, probe.rgba(pixels.as_flattened(), probe.crop));
        assert_eq!(
            report["samples"],
            json!([
                {"x":5,"y":2,"rgba":[1,2,3,0]},
                {"x":4,"y":1,"rgba":[255,0,0,128]},
                {"x":5,"y":1,"rgba":[0,0,255,255]}
            ])
        );
        assert_eq!(report["content_bounds"], json!([3, 1, 6, 3]));
        assert_eq!(report["coverage"], 0.625);
        assert_eq!(report["mean_alpha"], 1148. / 2040.);
        assert_eq!(report["nontransparent"], 5);
        assert_eq!(report["opaque"], 4);
        assert_eq!(report["grid"]["size"], json!([4, 2]));
        assert_eq!(report["grid"]["brightness"], json!([".221", ".09."]));
        assert_eq!(report["grid"]["alpha"], json!(["0959", "0990"]));
        assert_eq!(
            report["palette"],
            json!([
                {"color":"#FF0000","pixels":2},{"color":"#000000","pixels":1},
                {"color":"#0000FF","pixels":1},{"color":"#FFFFFF","pixels":1}
            ])
        );
    }

    #[test]
    fn gray_and_float_rasters_match_preview_bytes_without_copying_or_writing() {
        let gray = RasterTile2D::from_bytes(2, 1, PixelFormat::Gray8, vec![3, 48]).unwrap();
        let float =
            RasterTile2D::from_f32(2, 1, vec![0., 0., 0., 0., -0.1, 0.5, 1.4, 0.25]).unwrap();
        let revisions = float.tile_revisions().to_vec();
        let copies = sue_core::shared_copies();
        for samples_only in [false, true] {
            let args = json!({"crop":[1,0,2,1],"samples":[[1,0]],"samples_only":samples_only});
            let probe = Probe::read(&args, [2, 1]).unwrap();
            assert_eq!(
                probe.raster(&gray)["samples"][0]["rgba"],
                json!([48, 48, 48, 255])
            );
            assert_eq!(
                probe.raster(&float)["samples"][0]["rgba"],
                json!([0, 128, 255, 64])
            );
        }
        assert_eq!(sue_core::shared_copies(), copies);
        assert_eq!(float.tile_revisions(), revisions);
    }

    #[test]
    fn grid_averages_cells_by_alpha_and_palette_ignores_hidden_rgb() {
        let probe = Probe::read(&json!({"grid":2}), [4, 2]).unwrap();
        let report = probe.measure(probe.crop, |i| match i {
            0 | 1 => [255, 0, 0, 0],
            4 | 5 => [0, 0, 0, 255],
            2 | 3 => [241, 241, 241, 255],
            _ => [255; 4],
        });
        assert_eq!(report["grid"]["size"], json!([2, 1]));
        assert_eq!(report["grid"]["brightness"], json!(["09"]));
        assert_eq!(report["grid"]["alpha"], json!(["59"]));
        assert_eq!(report["palette"][0], json!({"color":"#F8F8F8","pixels":4}));
        let blank = probe.measure(probe.crop, |_| [200, 140, 60, 0]);
        assert!(blank["content_bounds"].is_null());
        assert_eq!(blank["palette"], json!([]));
        assert_eq!(blank["grid"]["brightness"], json!([".."]));
        assert_eq!(blank["grid"]["alpha"], json!(["00"]));
    }

    #[test]
    fn pinholes_exclude_crop_edges_and_partial_neighbors() {
        let probe = Probe::read(&json!({}), [5, 5]).unwrap();
        let mut dots = [[255; 4]; 25];
        dots[12] = [0; 4];
        dots[24] = [0; 4];
        let inspect =
            |probe: &Probe, dots: &[[u8; 4]]| probe.rgba(dots.as_flattened(), [0, 0, 5, 5]);
        let result = inspect(&probe, &dots);
        assert_eq!(result["pinholes"]["count"], 1);
        assert_eq!(result["pinholes"]["examples"], json!([[2, 2]]));
        assert!(result.get("grid").is_none());
        let edge = Probe::read(&json!({"crop":[2,0,5,4]}), [5, 5]).unwrap();
        assert_eq!(inspect(&edge, &dots)["pinholes"]["count"], 0);
        dots[7][3] = 254;
        assert_eq!(inspect(&probe, &dots)["pinholes"]["count"], 0);
    }

    #[test]
    fn bad_coordinates_and_unbounded_requests_fail_before_reading_pixels() {
        for args in [
            json!({"crop":[0,0,0,4]}),
            json!({"crop":[3,2,2,3]}),
            json!({"crop":[0,0,5,5]}),
            json!({"crop":[0,0,1_u64 << 32,2]}),
            json!({"crop":[0,1,2]}),
            json!({"samples":[[1,4]]}),
            json!({"samples":[[-1,0]]}),
            json!({"samples":[[2.5,1]]}),
            json!({"samples":[[1,2,3]]}),
            json!({"crop":[1,1,3,3],"samples":[[0,0]]}),
            json!({"samples":vec![[0,0];MAX_SAMPLES+1]}),
            json!({"grid":0}),
            json!({"grid":MAX_GRID+1}),
        ] {
            assert!(Probe::read(&args, [5, 4]).is_err(), "{args}");
        }
        assert!(Probe::read(&json!({}), [u32::MAX; 2]).is_err());
        assert!(Probe::read(&json!({}), [4096, 4097]).is_err());
        assert!(Probe::read(&json!({"crop":[0,0,4096,4096]}), [4096, 4097]).is_ok());
    }

    #[test]
    fn transparent_preview_respects_paper_size_names_and_stills() {
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        let canvas = s
            .execute(
                "sue_canvas",
                &json!({"action":"new","width":32,"height":16}),
            )
            .unwrap();
        assert!(canvas["layer"].is_string());
        assert_eq!(canvas["layer"], canvas["active_layer"]);
        let preview = |s: &mut Session, args: Json| {
            s.execute("sue_preview", &args)
                .map(|r| r["image_block"]["data"].clone())
        };
        let blank = RasterTile2D::new(16, 8, PixelFormat::Rgba8).unwrap();
        let transparent = sue_io::publish::base64(&sue_io::encode_png(&blank).unwrap());
        assert_eq!(
            preview(&mut s, json!({"side":16,"paper":false})).unwrap(),
            transparent
        );
        assert_ne!(preview(&mut s, json!({"side":16})).unwrap(), transparent);
        let add = json!({"action":"layer","name":"Heart"});
        let layer = s.execute("sue_canvas", &add).unwrap();
        let named = json!({"source":"layer","layer":"Heart"});
        let by_id = json!({"source":"layer","layer":layer["layer"]});
        assert_eq!(
            preview(&mut s, named.clone()).unwrap(),
            preview(&mut s, by_id.clone()).unwrap()
        );
        s.execute("sue_canvas", &add).unwrap();
        assert!(preview(&mut s, named).is_err());
        assert!(preview(&mut s, by_id).is_ok());
        s.execute("sue_canvas", &json!({"action":"timeline","frames":4}))
            .unwrap();
        assert_eq!(
            preview(&mut s, json!({"side":16,"paper":false,"frame":3})).unwrap(),
            transparent
        );
    }

    #[test]
    fn a_canvas_of_16_bits_exports_them_and_previews_in_8() {
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        for bits in [8, 16] {
            let new = json!({"action":"new","width":32,"height":16,"color_depth":bits});
            assert_eq!(s.execute("sue_canvas", &new).unwrap()["color_depth"], bits);
            let name = format!("depth{bits}.png");
            s.execute("sue_preview", &json!({"name":name})).unwrap();
            assert_eq!(
                std::fs::read(workspace.0.join(name)).unwrap()[24],
                bits,
                "the file"
            );
            let shown = s.execute("sue_preview", &json!({})).unwrap();
            let start = shown["image_block"]["data"].as_str().unwrap()[..36].to_owned();
            // The bit depth is byte 24 of a PNG: the 33rd letter on.
            assert!(start[32..].starts_with("CA"), "8 bits to look at: {start}");
        }
    }

    #[test]
    fn canvas_uses_the_playhead_and_layer_probes_leave_the_editor_alone() {
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        let canvas = |s: &mut Session, args: Json| s.execute("sue_canvas", &args).unwrap();
        let inspect = |s: &mut Session, args: Json| s.execute("sue_inspect", &args);
        canvas(&mut s, json!({"action":"new","width":32,"height":16}));
        assert!(inspect(&mut s, json!({"frame":1})).is_err());
        assert!(s.execute("sue_preview", &json!({"frame":1})).is_err());
        let paper = inspect(&mut s, json!({"crop":[2,1,6,3],"samples":[[5,2]]})).unwrap();
        assert_eq!(paper["samples"][0]["rgba"], json!([255, 255, 255, 255]));
        assert_eq!(paper["opaque"], 8);
        let layer = canvas(&mut s, json!({"action":"layer","name":"Flats"}));
        let before = s.state(&json!({})).unwrap();
        let raw = inspect(&mut s, json!({"source":"layer","layer":"Flats"})).unwrap();
        assert_eq!(raw["layer"], layer["layer"]);
        assert_eq!(raw["nontransparent"], 0);
        assert_eq!(raw["changed"], false);
        assert_eq!(s.state(&json!({})).unwrap(), before);
        canvas(&mut s, json!({"action":"layer","name":"Flats"}));
        assert!(inspect(&mut s, json!({"source":"layer","layer":"Flats"})).is_err());
        assert!(inspect(&mut s, json!({"source":"layer","layer":layer["layer"]})).is_ok());
        canvas(&mut s, json!({"action":"timeline","frames":12}));
        canvas(&mut s, json!({"action":"seek","frame":7}));
        let at_head = inspect(&mut s, json!({"paper":false})).unwrap();
        assert_eq!(at_head["frame"], 7);
        assert_eq!(at_head["nontransparent"], 0);
        assert_eq!(inspect(&mut s, json!({"frame":0})).unwrap()["frame"], 0);
        assert_eq!(s.state(&json!({})).unwrap()["timeline"]["frame"], 7);
        assert!(inspect(&mut s, json!({"frame":12})).is_err());
    }
}
