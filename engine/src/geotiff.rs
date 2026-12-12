//! Where a georeferenced image sits on the ground.
//!
//! A GeoTIFF says so in its header: how many pixels it is, how large a pixel
//! is on the ground, and which point of the ground one of its pixels falls
//! on. Only the header is read here — never the picture.

/// An image's place in a drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Pixels across and down.
    pub pixels: [u32; 2],
    /// The ground under the lower-left corner of the image.
    pub lower_left: [f64; 2],
    /// The ground one pixel covers, across and up, in metres.
    pub pixel: [f64; 2],
}

impl Placement {
    /// The ground the whole image covers, across and up.
    pub fn size(&self) -> [f64; 2] {
        [self.pixels[0] as f64 * self.pixel[0], self.pixels[1] as f64 * self.pixel[1]]
    }
}

/// Why an image could not be placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoError {
    /// Not a TIFF, or cut short.
    NotTiff,
    /// A TIFF of the large kind, which is not read here.
    TooLarge,
    /// A TIFF that does not say where it is.
    NoPlace,
    /// A TIFF that sits turned on the ground; an image is placed here only
    /// with north straight up.
    Turned,
}

impl std::fmt::Display for GeoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GeoError::NotTiff => "το αρχείο δεν είναι εικόνα TIFF ή δεν κατέβηκε ολόκληρο",
            GeoError::TooLarge => "το αρχείο είναι BigTIFF, μορφή που δεν διαβάζεται εδώ",
            GeoError::NoPlace => "η εικόνα δεν έχει γεωαναφορά",
            GeoError::Turned => "η εικόνα είναι γεωαναφερμένη με στροφή και δεν τοποθετείται αυτόματα",
        })
    }
}

const WIDTH: u16 = 256;
const HEIGHT: u16 = 257;
const BITS: u16 = 258;
const COMPRESSION: u16 = 259;
const SAMPLES: u16 = 277;
const TILE_WIDTH: u16 = 322;
const TILE_HEIGHT: u16 = 323;
const TILE_OFFSETS: u16 = 324;
const TILE_SIZES: u16 = 325;
const JPEG_TABLES: u16 = 347;
const PIXEL_SCALE: u16 = 33550;
const TIEPOINT: u16 = 33922;
const TRANSFORMATION: u16 = 34264;

/// Read the placement out of a TIFF's bytes.
pub fn read(bytes: &[u8]) -> Result<Placement, GeoError> {
    let little = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(GeoError::NotTiff),
    };
    let reader = Reader { bytes, little };
    match reader.u16(2)? {
        42 => {}
        43 => return Err(GeoError::TooLarge),
        _ => return Err(GeoError::NotTiff),
    }

    let directory = reader.u32(4)? as usize;
    let entries = reader.u16(directory)? as usize;
    let (mut width, mut height) = (None, None);
    let (mut scale, mut tie, mut matrix) = (None, None, None);
    for i in 0..entries {
        let at = directory + 2 + i * 12;
        let (tag, kind, count) = (reader.u16(at)?, reader.u16(at + 2)?, reader.u32(at + 4)? as usize);
        match tag {
            WIDTH => width = Some(reader.whole(at + 8, kind)?),
            HEIGHT => height = Some(reader.whole(at + 8, kind)?),
            PIXEL_SCALE => scale = Some(reader.doubles(at + 8, kind, count)?),
            TIEPOINT => tie = Some(reader.doubles(at + 8, kind, count)?),
            TRANSFORMATION => matrix = Some(reader.doubles(at + 8, kind, count)?),
            _ => {}
        }
    }
    let (Some(width), Some(height)) = (width, height) else {
        return Err(GeoError::NotTiff);
    };
    if width == 0 || height == 0 {
        return Err(GeoError::NotTiff);
    }

    // The ground under the upper-left corner of the image, and the size of
    // a pixel. Images count their rows downwards; the ground counts north.
    let (corner, pixel) = match (scale.as_deref(), tie.as_deref(), matrix.as_deref()) {
        (Some([sx, sy, ..]), Some([i, j, _, x, y, ..]), _) => ([x - i * sx, y + j * sy], [*sx, *sy]),
        (_, _, Some(m)) if m.len() >= 8 => {
            if m[1] != 0.0 || m[4] != 0.0 {
                return Err(GeoError::Turned);
            }
            ([m[3], m[7]], [m[0], -m[5]])
        }
        _ => return Err(GeoError::NoPlace),
    };
    if !(pixel[0] > 0.0 && pixel[1] > 0.0 && pixel.iter().chain(&corner).all(|v| v.is_finite())) {
        return Err(GeoError::NoPlace);
    }
    Ok(Placement {
        pixels: [width, height],
        lower_left: [corner[0], corner[1] - height as f64 * pixel[1]],
        pixel,
    })
}

/// A colour image kept as a grid of JPEG tiles — how the diagrams of the
/// planning decisions are served. Not every program reads the kind, so it is
/// taken apart here for whoever wants to write it out as something plainer.
#[derive(Debug, Clone, PartialEq)]
pub struct Tiles {
    /// Pixels across and down the whole image.
    pub pixels: [u32; 2],
    /// Pixels across and down one tile. The last tiles of a row and of a
    /// column run past the edge of the image.
    pub tile: [u32; 2],
    /// Where each tile's bytes are in the file, row by row, and how many.
    spans: Vec<(usize, usize)>,
    /// What every tile's JPEG stream leaves out and shares with the rest.
    tables: Vec<u8>,
}

impl Tiles {
    /// Tiles across.
    pub fn columns(&self) -> u32 {
        self.pixels[0].div_ceil(self.tile[0])
    }

    /// How many tiles there are.
    pub fn count(&self) -> usize {
        self.spans.len()
    }

    /// A tile as a JPEG any decoder reads. `None` for a tile whose bytes are
    /// not in the file.
    pub fn jpeg(&self, bytes: &[u8], index: usize) -> Option<Vec<u8>> {
        let (at, len) = *self.spans.get(index)?;
        let tile = bytes.get(at..at.checked_add(len)?)?;
        if self.tables.is_empty() {
            return Some(tile.to_vec());
        }
        // The shared part opens a stream and the tile opens one too: the
        // two become one by dropping the tile's opening.
        let body = tile.strip_prefix(&[0xFF, 0xD8])?;
        let mut jpeg = Vec::with_capacity(self.tables.len() + body.len());
        jpeg.extend_from_slice(&self.tables);
        jpeg.extend_from_slice(body);
        Some(jpeg)
    }
}

/// Take a TIFF apart into its JPEG tiles. `None` when it is not a TIFF of
/// that kind: eight-bit colour, tiled, JPEG-compressed.
pub fn tiles(bytes: &[u8]) -> Option<Tiles> {
    let little = match bytes.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let reader = Reader { bytes, little };
    if reader.u16(2).ok()? != 42 {
        return None;
    }
    let directory = reader.u32(4).ok()? as usize;
    let entries = reader.u16(directory).ok()? as usize;
    let (mut width, mut height, mut tile_width, mut tile_height) = (None, None, None, None);
    let (mut compression, mut samples, mut bits) = (1, 1, Vec::new());
    let (mut offsets, mut sizes, mut tables) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..entries {
        let at = directory + 2 + i * 12;
        let (tag, kind, count) = (reader.u16(at).ok()?, reader.u16(at + 2).ok()?, reader.u32(at + 4).ok()? as usize);
        match tag {
            WIDTH => width = reader.whole(at + 8, kind).ok(),
            HEIGHT => height = reader.whole(at + 8, kind).ok(),
            TILE_WIDTH => tile_width = reader.whole(at + 8, kind).ok(),
            TILE_HEIGHT => tile_height = reader.whole(at + 8, kind).ok(),
            COMPRESSION => compression = reader.whole(at + 8, kind).ok()?,
            SAMPLES => samples = reader.whole(at + 8, kind).ok()?,
            BITS => bits = reader.wholes(at + 8, kind, count)?,
            TILE_OFFSETS => offsets = reader.wholes(at + 8, kind, count)?,
            TILE_SIZES => sizes = reader.wholes(at + 8, kind, count)?,
            JPEG_TABLES => {
                let start = if count <= 4 { at + 8 } else { reader.u32(at + 8).ok()? as usize };
                tables = first_stream(bytes.get(start..start.checked_add(count)?)?)?;
            }
            _ => {}
        }
    }
    let pixels = [width?, height?];
    let tile = [tile_width?, tile_height?];
    const JPEG: u32 = 7;
    if compression != JPEG || samples != 3 || bits.iter().any(|b| *b != 8) || pixels.contains(&0) || tile.contains(&0) {
        return None;
    }
    let expected = pixels[0].div_ceil(tile[0]) as usize * pixels[1].div_ceil(tile[1]) as usize;
    if offsets.len() != expected || sizes.len() != expected {
        return None;
    }
    Some(Tiles {
        pixels,
        tile,
        spans: offsets.into_iter().zip(sizes).map(|(at, len)| (at as usize, len as usize)).collect(),
        tables,
    })
}

/// The shared tables as the opening of a JPEG stream: everything up to, and
/// not including, the mark that ends it. Some writers store the same tables
/// several times over, one stream after another; the first is the one.
fn first_stream(tables: &[u8]) -> Option<Vec<u8>> {
    if !tables.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        match tables.get(at..at + 2)? {
            [0xFF, 0xD9] => return Some(tables[..at].to_vec()),
            [0xFF, _] => {
                let length = u16::from_be_bytes([*tables.get(at + 2)?, *tables.get(at + 3)?]) as usize;
                at += 2 + length;
            }
            _ => return None,
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl Reader<'_> {
    fn slice<const N: usize>(&self, at: usize) -> Result<[u8; N], GeoError> {
        self.bytes
            .get(at..at.checked_add(N).ok_or(GeoError::NotTiff)?)
            .and_then(|s| s.try_into().ok())
            .ok_or(GeoError::NotTiff)
    }

    fn u16(&self, at: usize) -> Result<u16, GeoError> {
        let b = self.slice::<2>(at)?;
        Ok(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Result<u32, GeoError> {
        let b = self.slice::<4>(at)?;
        Ok(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    fn f64(&self, at: usize) -> Result<f64, GeoError> {
        let b = self.slice::<8>(at)?;
        Ok(if self.little { f64::from_le_bytes(b) } else { f64::from_be_bytes(b) })
    }

    /// A count kept in the entry itself, as a short or a long.
    fn whole(&self, at: usize, kind: u16) -> Result<u32, GeoError> {
        match kind {
            3 => self.u16(at).map(u32::from),
            4 => self.u32(at),
            _ => Err(GeoError::NotTiff),
        }
    }

    /// Counts — shorts or longs — kept in the entry when they fit there and
    /// elsewhere in the file when they do not.
    fn wholes(&self, at: usize, kind: u16, count: usize) -> Option<Vec<u32>> {
        let size = match kind {
            3 => 2,
            4 => 4,
            _ => return None,
        };
        // A header cannot name more values than the file has bytes for.
        if count.checked_mul(size)? > self.bytes.len() {
            return None;
        }
        let start = if count * size <= 4 { at } else { self.u32(at).ok()? as usize };
        (0..count)
            .map(|i| match kind {
                3 => self.u16(start + i * 2).map(u32::from).ok(),
                _ => self.u32(start + i * 4).ok(),
            })
            .collect()
    }

    /// Doubles kept elsewhere in the file, where the entry points.
    fn doubles(&self, at: usize, kind: u16, count: usize) -> Result<Vec<f64>, GeoError> {
        if kind != 12 || count > 64 {
            return Err(GeoError::NoPlace);
        }
        let start = self.u32(at)? as usize;
        (0..count).map(|i| self.f64(start + i * 8)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TIFF header with these entries and nothing else. Doubles go after
    /// the directory.
    fn tiff(little: bool, entries: &[(u16, u16, Vec<f64>)]) -> Vec<u8> {
        let s = |v: u16| if little { v.to_le_bytes() } else { v.to_be_bytes() };
        let l = |v: u32| if little { v.to_le_bytes() } else { v.to_be_bytes() };
        let d = |v: f64| if little { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut out = Vec::new();
        out.extend(if little { *b"II" } else { *b"MM" });
        out.extend(s(42));
        out.extend(l(8));
        out.extend(s(entries.len() as u16));
        let mut data_at = 8 + 2 + entries.len() * 12 + 4;
        let mut data = Vec::new();
        for (tag, kind, values) in entries {
            out.extend(s(*tag));
            out.extend(s(*kind));
            out.extend(l(values.len() as u32));
            match kind {
                3 => {
                    out.extend(s(values[0] as u16));
                    out.extend([0, 0]);
                }
                4 => out.extend(l(values[0] as u32)),
                _ => {
                    out.extend(l(data_at as u32));
                    for v in values {
                        data.extend(d(*v));
                    }
                    data_at += values.len() * 8;
                }
            }
        }
        out.extend(l(0));
        out.extend(data);
        out
    }

    #[test]
    fn a_diagram_is_placed_by_its_scale_and_tie_point() {
        // The header of a diagram of Pyrgos, as the Technical Chamber
        // serves it.
        let bytes = tiff(
            true,
            &[
                (WIDTH, 4, vec![5755.0]),
                (HEIGHT, 4, vec![8007.0]),
                (PIXEL_SCALE, 12, vec![0.25372160233883195, 0.25372160233883195, 0.0]),
                (TIEPOINT, 12, vec![0.0, 0.0, 0.0, 274008.0609316373, 4173247.1328332145, 0.0]),
            ],
        );
        let placed = read(&bytes).unwrap();
        assert_eq!(placed.pixels, [5755, 8007]);
        assert!((placed.lower_left[0] - 274008.0609).abs() < 1e-3);
        // The tie point is the top of the image; the bottom is 8007 rows south.
        assert!((placed.lower_left[1] - (4173247.1328 - 8007.0 * 0.2537216)).abs() < 1e-2);
        let [across, up] = placed.size();
        assert!((across - 1460.17).abs() < 0.01 && (up - 2031.55).abs() < 0.01, "{across} {up}");
    }

    #[test]
    fn the_other_byte_order_and_a_tie_point_off_the_corner_read_the_same() {
        let bytes = tiff(
            false,
            &[
                (WIDTH, 3, vec![100.0]),
                (HEIGHT, 3, vec![50.0]),
                (PIXEL_SCALE, 12, vec![2.0, 2.0, 0.0]),
                (TIEPOINT, 12, vec![10.0, 5.0, 0.0, 1020.0, 2090.0, 0.0]),
            ],
        );
        let placed = read(&bytes).unwrap();
        assert_eq!(placed.lower_left, [1000.0, 2000.0]);
        assert_eq!(placed.size(), [200.0, 100.0]);
    }

    #[test]
    fn a_matrix_places_an_image_only_when_it_does_not_turn_it() {
        let straight = vec![0.5, 0.0, 0.0, 1000.0, 0.0, -0.5, 0.0, 2100.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let size = [(WIDTH, 3, vec![200.0]), (HEIGHT, 3, vec![200.0])];
        let with = |m: Vec<f64>| {
            let mut entries = size.to_vec();
            entries.push((TRANSFORMATION, 12, m));
            read(&tiff(true, &entries))
        };
        assert_eq!(with(straight.clone()).unwrap().lower_left, [1000.0, 2000.0]);
        let mut turned = straight;
        turned[1] = 0.1;
        assert_eq!(with(turned), Err(GeoError::Turned));
    }

    #[test]
    fn what_is_not_a_placed_tiff_is_refused_for_what_it_is() {
        assert_eq!(read(b"<html>not found</html>"), Err(GeoError::NotTiff));
        assert_eq!(read(b"II"), Err(GeoError::NotTiff));
        assert_eq!(read(b"II\x2b\x00\x08\x00\x00\x00"), Err(GeoError::TooLarge));
        let plain = tiff(true, &[(WIDTH, 3, vec![10.0]), (HEIGHT, 3, vec![10.0])]);
        assert_eq!(read(&plain), Err(GeoError::NoPlace));
        // A header that points past the end of the file.
        let mut cut = tiff(true, &[(WIDTH, 3, vec![10.0]), (HEIGHT, 3, vec![10.0]), (PIXEL_SCALE, 12, vec![1.0, 1.0, 0.0])]);
        cut.truncate(cut.len() - 8);
        assert_eq!(read(&cut), Err(GeoError::NotTiff));
    }

    /// Four tiles cut from a diagram of Pyrgos as the Technical Chamber
    /// serves it, with the header such a file has.
    const SAMPLE: &[u8] = include_bytes!("../tests/fixtures/diagram_2x2_tiles.tif");

    #[test]
    fn a_tiled_diagram_comes_apart_into_whole_jpegs() {
        let tiles = tiles(SAMPLE).expect("a TIFF of JPEG tiles");
        assert_eq!(tiles.pixels, [256, 256]);
        assert_eq!(tiles.tile, [128, 128]);
        assert_eq!((tiles.columns(), tiles.count()), (2, 4));
        for index in 0..4 {
            let jpeg = tiles.jpeg(SAMPLE, index).unwrap();
            assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF, 0xDB]), "tables first");
            assert!(jpeg.ends_with(&[0xFF, 0xD9]));
            // One stream: opened once, closed once, with its tables, its
            // frame and its scan.
            let count = |marker: u8| jpeg.windows(2).filter(|w| w == &[0xFF, marker]).count();
            assert_eq!(count(0xD8), 1);
            assert!(count(0xC0) >= 1 && count(0xDA) >= 1);
        }
        assert_eq!(tiles.jpeg(SAMPLE, 4), None);
        // And it says where it sits, like any other.
        assert_eq!(read(SAMPLE).unwrap().lower_left, [1000.0, 2000.0 - 64.0]);
    }

    #[test]
    fn only_a_tiff_of_jpeg_tiles_is_taken_apart() {
        assert_eq!(tiles(b"not a tiff"), None);
        let untiled = tiff(true, &[(WIDTH, 3, vec![10.0]), (HEIGHT, 3, vec![10.0])]);
        assert_eq!(tiles(&untiled), None);
        // A header that promises more tiles than the file holds.
        let mut cut = SAMPLE.to_vec();
        cut.truncate(200);
        assert_eq!(tiles(&cut), None);
    }
}
