//! The cadastre's aerial photographs, cut to a parcel.
//!
//! Two pictures of the country are served openly. The recent one comes from
//! a map service that draws any window of the national grid to order. The
//! old one — the flights of 1945, and of 1960 where 1945 has gaps — comes
//! only as the square tiles of a web map, which lie on another projection:
//! those are fetched whole and resampled onto the grid here.
//!
//! Nothing below opens a socket: this module says which window to ask for,
//! under which addresses, and how the tiles become a picture on the grid.

use crate::geom::{self, Point2};
use crate::geotiff::Placement;
use crate::wgs84;

/// Which photograph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Photo {
    /// The cadastre's current orthophoto.
    Recent,
    /// The flights of 1945 and 1960.
    Old,
}

const WMS: &str = "http://gis.ktimanet.gr/wms/wmsopen/wmsserver.aspx";
const OLD_TILES: &str = "https://tiles-eu1.arcgis.com/40tFGWzosjaLJpmn/arcgis/rest/services/OFX_45_v2/MapServer/tile";

/// The longest side of a picture, in pixels. A window too large for it is
/// drawn with larger pixels.
pub const LONGEST_SIDE: u32 = 4096;
/// The finest level the old photographs are tiled at.
const OLD_FINEST_LEVEL: u32 = 17;
/// A tile is this many pixels each way.
pub const TILE: u32 = 256;
/// The equator in pixels at level 0, and the earth's girth it stands for.
const GIRTH: f64 = 2.0 * std::f64::consts::PI * 6_378_137.0;

impl Photo {
    /// Both, in the order they are offered.
    pub const ALL: [Photo; 2] = [Photo::Recent, Photo::Old];

    /// What it is called in a list.
    pub fn title(self) -> &'static str {
        match self {
            Photo::Recent => "Αεροφωτογραφία πρόσφατης λήψης",
            Photo::Old => "Αεροφωτογραφία 1945–1960",
        }
    }

    /// A word for file names and for telling pictures apart.
    pub fn slug(self) -> &'static str {
        match self {
            Photo::Recent => "prosfati",
            Photo::Old => "1945-1960",
        }
    }

    /// The ground shown around a parcel whose longer side is `longest`:
    /// enough to see where it sits. The old photographs are coarse, and a
    /// parcel alone would be a few dozen pixels of grey, so they show more.
    fn margin(self, longest: f64) -> f64 {
        match self {
            Photo::Recent => (longest * 0.25).max(30.0),
            Photo::Old => (longest * 0.5).max(150.0),
        }
    }

    /// The ground one pixel covers at best, in metres. Asking for finer
    /// gets the same picture in more bytes.
    pub fn finest_pixel(self) -> f64 {
        match self {
            Photo::Recent => 0.25,
            Photo::Old => 1.0,
        }
    }
}

/// The window of ground photographed for a parcel: its outline and some of
/// what lies around it, on whole pixels of the grid. `None` for a parcel
/// with no outline.
pub fn frame(rings: &[Vec<Point2>], photo: Photo) -> Option<Placement> {
    let (min, max) = geom::bounds(rings)?;
    let longest = (max[0] - min[0]).max(max[1] - min[1]);
    let margin = photo.margin(longest);
    let (min, max) = ([min[0] - margin, min[1] - margin], [max[0] + margin, max[1] + margin]);

    let mut pixel = photo.finest_pixel();
    while ((max[0] - min[0]).max(max[1] - min[1]) / pixel).ceil() > LONGEST_SIDE as f64 {
        pixel *= 2.0;
    }
    // Corners on whole multiples of the pixel, so two pictures of one place
    // fall on the same pixels.
    let left = (min[0] / pixel).floor() * pixel;
    let bottom = (min[1] / pixel).floor() * pixel;
    let across = ((max[0] - left) / pixel).ceil().max(1.0) as u32;
    let up = ((max[1] - bottom) / pixel).ceil().max(1.0) as u32;
    Some(Placement {
        pixels: [across.min(LONGEST_SIDE), up.min(LONGEST_SIDE)],
        lower_left: [left, bottom],
        pixel: [pixel, pixel],
    })
}

/// What tells one placed picture from another: the photograph and its
/// window. It is kept on the image in the drawing, where a diagram keeps
/// its address.
pub fn identity(photo: Photo, frame: &Placement) -> String {
    format!(
        "myktima:aerial:{}:{:.2},{:.2},{}x{}@{}",
        photo.slug(),
        frame.lower_left[0],
        frame.lower_left[1],
        frame.pixels[0],
        frame.pixels[1],
        frame.pixel[0]
    )
}

/// The address that draws the recent photograph over a window, as a JPEG.
pub fn recent_url(frame: &Placement) -> String {
    let [across, up] = frame.size();
    let [left, bottom] = frame.lower_left;
    format!(
        "{WMS}?SERVICE=WMS&VERSION=1.1.0&REQUEST=GetMap&LAYERS=BASEMAP&STYLES=&SRS=EPSG:2100\
         &BBOX={left},{bottom},{},{}&WIDTH={}&HEIGHT={}&FORMAT=image/jpeg",
        left + across,
        bottom + up,
        frame.pixels[0],
        frame.pixels[1]
    )
}

/// A block of tiles of one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub level: u32,
    /// The column and row of the top-left tile.
    pub first: [u32; 2],
    /// Tiles across and down.
    pub tiles: [u32; 2],
}

impl Block {
    pub fn count(&self) -> usize {
        (self.tiles[0] * self.tiles[1]) as usize
    }

    /// The column and row of the tile at a place in the block, counted
    /// along the rows.
    pub fn tile(&self, index: usize) -> [u32; 2] {
        let index = index as u32;
        [self.first[0] + index % self.tiles[0], self.first[1] + index / self.tiles[0]]
    }

    /// Pixels across and down, all tiles side by side.
    pub fn pixels(&self) -> [u32; 2] {
        [self.tiles[0] * TILE, self.tiles[1] * TILE]
    }
}

/// Where a point of the grid falls on the web map of a level, in pixels
/// from the map's top-left corner.
pub fn map_pixel(p: Point2, level: u32) -> [f64; 2] {
    let (lat, lon) = wgs84::from_egsa87(p);
    let size = TILE as f64 * (1u64 << level) as f64;
    let x = (lon.to_radians() + std::f64::consts::PI) / (2.0 * std::f64::consts::PI);
    let y = (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0;
    [x * size, y * size]
}

/// The level of the old photographs that suits a window: the finest, unless
/// a coarser one still has a pixel no larger than the picture's.
pub fn old_level(frame: &Placement) -> u32 {
    let centre = [
        frame.lower_left[0] + frame.size()[0] / 2.0,
        frame.lower_left[1] + frame.size()[1] / 2.0,
    ];
    let (lat, _) = wgs84::from_egsa87(centre);
    // The ground under one pixel of a level, at this latitude.
    let ground = |level: u32| GIRTH * lat.to_radians().cos() / (TILE as f64 * (1u64 << level) as f64);
    let mut level = OLD_FINEST_LEVEL;
    while level > 0 && ground(level - 1) <= frame.pixel[0] {
        level -= 1;
    }
    level
}

/// The tiles that cover a window, with a pixel to spare all round for the
/// resampling to lean on.
pub fn block(frame: &Placement, level: u32) -> Block {
    let [across, up] = frame.size();
    let [left, bottom] = frame.lower_left;
    let corners = [[left, bottom], [left + across, bottom], [left, bottom + up], [left + across, bottom + up]]
        .map(|corner| map_pixel(corner, level));
    let low = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::INFINITY, f64::min) - 1.5;
    let high = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::NEG_INFINITY, f64::max) + 1.5;
    let tile = |pixel: f64| (pixel / TILE as f64).floor().max(0.0) as u32;
    let first = [tile(low(0)), tile(low(1))];
    Block {
        level,
        first,
        tiles: [tile(high(0)) - first[0] + 1, tile(high(1)) - first[1] + 1],
    }
}

/// The address of one tile of the old photographs.
pub fn old_tile_url(level: u32, tile: [u32; 2]) -> String {
    format!("{OLD_TILES}/{level}/{}/{}", tile[1], tile[0])
}

/// The address of the finest old tile over a point: fetched to learn
/// whether the old photographs cover the place at all.
pub fn old_probe_url(p: Point2) -> String {
    let at = map_pixel(p, OLD_FINEST_LEVEL);
    old_tile_url(OLD_FINEST_LEVEL, [(at[0] / TILE as f64) as u32, (at[1] / TILE as f64) as u32])
}

/// How far apart, in pixels of the picture, the places are whose spot on
/// the web map is worked out in full. Between them it is read off straight
/// lines, which over a few tens of metres are true to a hair.
const KNOT: u32 = 32;

/// The picture of a window, on the grid, from a block of tiles laid side by
/// side as rows of red, green, blue. Each pixel is weighed from the four
/// tile pixels around its place.
pub fn resample(mosaic: &[u8], block: &Block, frame: &Placement) -> Vec<u8> {
    let [across, up] = frame.pixels;
    let [wide, tall] = block.pixels();
    assert_eq!(mosaic.len(), wide as usize * tall as usize * 3, "the mosaic is not the block's size");
    let origin = [(block.first[0] * TILE) as f64, (block.first[1] * TILE) as f64];
    let top = frame.lower_left[1] + up as f64 * frame.pixel[1];

    // The web-map place of every knot: the middles of pixels `KNOT` apart,
    // and one row and column past the far edges.
    let knots = [across.div_ceil(KNOT) + 1, up.div_ceil(KNOT) + 1];
    let mut places = Vec::with_capacity((knots[0] * knots[1]) as usize);
    for row in 0..knots[1] {
        for column in 0..knots[0] {
            let ground = [
                frame.lower_left[0] + ((column * KNOT) as f64 + 0.5) * frame.pixel[0],
                top - ((row * KNOT) as f64 + 0.5) * frame.pixel[1],
            ];
            let at = map_pixel(ground, block.level);
            // Counted from the middle of the mosaic's first pixel.
            places.push([at[0] - origin[0] - 0.5, at[1] - origin[1] - 0.5]);
        }
    }
    let knot = |column: u32, row: u32| places[(row * knots[0] + column) as usize];

    let mut picture = vec![0u8; across as usize * up as usize * 3];
    let sample = |x: usize, y: usize, channel: usize| mosaic[(y * wide as usize + x) * 3 + channel] as f64;
    for y in 0..up {
        let (row, fy) = (y / KNOT, (y % KNOT) as f64 / KNOT as f64);
        for x in 0..across {
            let (column, fx) = (x / KNOT, (x % KNOT) as f64 / KNOT as f64);
            let (a, b) = (knot(column, row), knot(column + 1, row));
            let (c, d) = (knot(column, row + 1), knot(column + 1, row + 1));
            let place = |axis: usize| {
                (a[axis] * (1.0 - fx) + b[axis] * fx) * (1.0 - fy) + (c[axis] * (1.0 - fx) + d[axis] * fx) * fy
            };
            let px = place(0).clamp(0.0, (wide - 1) as f64);
            let py = place(1).clamp(0.0, (tall - 1) as f64);
            let (x0, y0) = (px.floor() as usize, py.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(wide as usize - 1), (y0 + 1).min(tall as usize - 1));
            let (wx, wy) = (px - x0 as f64, py - y0 as f64);
            let at = (y as usize * across as usize + x as usize) * 3;
            for channel in 0..3 {
                let value = (sample(x0, y0, channel) * (1.0 - wx) + sample(x1, y0, channel) * wx) * (1.0 - wy)
                    + (sample(x0, y1, channel) * (1.0 - wx) + sample(x1, y1, channel) * wx) * wy;
                picture[at + channel] = value.round() as u8;
            }
        }
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parcel 060690203004, near enough: a hillside above Kalavryta.
    fn parcel() -> Vec<Vec<Point2>> {
        vec![vec![
            [287_017.82, 4_214_959.51],
            [287_890.86, 4_214_959.51],
            [287_890.86, 4_216_719.90],
            [287_017.82, 4_216_719.90],
        ]]
    }

    fn small() -> Vec<Vec<Point2>> {
        vec![vec![[287_100.1, 4_216_400.2], [287_120.3, 4_216_400.2], [287_120.3, 4_216_440.7], [287_100.1, 4_216_440.7]]]
    }

    #[test]
    fn the_window_holds_the_parcel_and_some_ground_around_it_on_whole_pixels() {
        let frame = frame(&small(), Photo::Recent).unwrap();
        assert_eq!(frame.pixel, [0.25, 0.25]);
        let [left, bottom] = frame.lower_left;
        let [across, up] = frame.size();
        // Thirty metres all round a parcel this small.
        assert!(left <= 287_070.1 && left > 287_069.0, "left {left}");
        assert!(bottom <= 4_216_370.2 && bottom > 4_216_369.0, "bottom {bottom}");
        assert!(left + across >= 287_150.3 && bottom + up >= 4_216_470.7);
        assert_eq!((left / 0.25).fract(), 0.0);
        assert_eq!((bottom / 0.25).fract(), 0.0);
    }

    #[test]
    fn a_large_parcel_gets_larger_pixels_not_a_larger_picture() {
        let recent = frame(&parcel(), Photo::Recent).unwrap();
        assert!(recent.pixels[0].max(recent.pixels[1]) <= LONGEST_SIDE);
        assert_eq!(recent.pixel, [1.0, 1.0], "2640 m of ground in 4096 pixels");
        assert!(recent.size()[1] >= 1760.0 * 1.5);
        let old = frame(&parcel(), Photo::Old).unwrap();
        assert_eq!(old.pixel, [1.0, 1.0]);
        // A small parcel is shown with a good deal more of the old ground.
        let old = frame(&small(), Photo::Old).unwrap();
        assert!(old.size()[0] >= 320.0 && old.size()[0] < 325.0, "{:?}", old.size());
        assert!(frame(&[], Photo::Old).is_none());
    }

    #[test]
    fn the_recent_photograph_is_asked_for_by_its_window_on_the_grid() {
        let frame = Placement { pixels: [400, 200], lower_left: [287_000.0, 4_216_000.0], pixel: [0.5, 0.5] };
        let url = recent_url(&frame);
        assert!(url.starts_with("http://gis.ktimanet.gr/wms/wmsopen/wmsserver.aspx?"));
        assert!(url.contains("SRS=EPSG:2100"));
        assert!(url.contains("BBOX=287000,4216000,287200,4216100"));
        assert!(url.contains("WIDTH=400&HEIGHT=200"));
        assert!(url.ends_with("FORMAT=image/jpeg"));
    }

    #[test]
    fn a_point_falls_on_the_tile_the_service_keeps_for_it() {
        // Worked out apart from this code on 2026-12-15, with a conversion
        // whose pictures were laid over the recent photograph of the same
        // ground and matched it to the pixel.
        let url = old_probe_url([287_500.0, 4_215_800.0]);
        assert!(url.ends_with("/OFX_45_v2/MapServer/tile/17/50526/73392"), "{url}");
    }

    #[test]
    fn the_tiles_cover_the_window_with_room_to_spare() {
        let frame = frame(&small(), Photo::Old).unwrap();
        let level = old_level(&frame);
        assert_eq!(level, 17, "a pixel of a metre wants the finest level");
        let block = block(&frame, level);
        assert!(block.count() >= 1 && block.count() <= 9, "{block:?}");
        let [wide, tall] = block.pixels();
        let [left, bottom] = frame.lower_left;
        let [across, up] = frame.size();
        for corner in [[left, bottom], [left + across, bottom + up]] {
            let at = map_pixel(corner, level);
            let (x, y) = (at[0] - (block.first[0] * TILE) as f64, at[1] - (block.first[1] * TILE) as f64);
            assert!(x >= 1.0 && x <= wide as f64 - 1.0 && y >= 1.0 && y <= tall as f64 - 1.0, "{x} {y}");
        }
        assert_eq!(block.tile(0), block.first);
        assert_eq!(block.tile(block.count() - 1), [block.first[0] + block.tiles[0] - 1, block.first[1] + block.tiles[1] - 1]);
    }

    #[test]
    fn a_window_drawn_coarsely_uses_a_coarser_level() {
        let frame = Placement { pixels: [4096, 4096], lower_left: [280_000.0, 4_210_000.0], pixel: [4.0, 4.0] };
        // Level 17 is about 0.94 m here, 16 about 1.9 m, 15 about 3.8 m.
        assert_eq!(old_level(&frame), 15);
        assert!(block(&frame, 15).count() <= 400);
    }

    #[test]
    fn the_picture_is_the_mosaic_seen_from_the_grid() {
        let frame = frame(&small(), Photo::Old).unwrap();
        let block = block(&frame, old_level(&frame));
        let [wide, tall] = block.pixels();
        // A mosaic that says where each of its pixels is: red climbs to the
        // east, green to the south.
        let mut mosaic = vec![0u8; wide as usize * tall as usize * 3];
        for y in 0..tall as usize {
            for x in 0..wide as usize {
                let at = (y * wide as usize + x) * 3;
                mosaic[at] = (x * 255 / wide as usize) as u8;
                mosaic[at + 1] = (y * 255 / tall as usize) as u8;
                mosaic[at + 2] = 77;
            }
        }
        let picture = resample(&mosaic, &block, &frame);
        let [across, up] = frame.pixels;
        assert_eq!(picture.len(), across as usize * up as usize * 3);
        let pixel = |x: u32, y: u32| {
            let at = (y as usize * across as usize + x as usize) * 3;
            [picture[at], picture[at + 1], picture[at + 2]]
        };
        // East is to the right and north is up, in the picture as on the map.
        assert!(pixel(across - 1, up / 2)[0] > pixel(0, up / 2)[0]);
        assert!(pixel(across / 2, up - 1)[1] > pixel(across / 2, 0)[1]);
        assert_eq!(pixel(across / 2, up / 2)[2], 77);

        // A pixel shows what the mosaic holds at its own place on the map.
        let (x, y) = (across / 3, up / 4);
        let ground = [
            frame.lower_left[0] + (x as f64 + 0.5) * frame.pixel[0],
            frame.lower_left[1] + (up as f64 - y as f64 - 0.5) * frame.pixel[1],
        ];
        let at = map_pixel(ground, block.level);
        let expected = ((at[0] - (block.first[0] * TILE) as f64) * 255.0 / wide as f64) as i32;
        assert!((pixel(x, y)[0] as i32 - expected).abs() <= 1, "{} against {expected}", pixel(x, y)[0]);
    }

    #[test]
    fn two_pictures_are_the_same_only_if_photograph_and_window_are() {
        let a = frame(&small(), Photo::Recent).unwrap();
        assert_eq!(identity(Photo::Recent, &a), identity(Photo::Recent, &a));
        assert_ne!(identity(Photo::Recent, &a), identity(Photo::Old, &a));
        assert_ne!(identity(Photo::Recent, &a), identity(Photo::Recent, &frame(&parcel(), Photo::Recent).unwrap()));
    }
}
