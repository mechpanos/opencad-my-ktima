//! A diagram as the host can show it.
//!
//! The diagrams are served as TIFFs made of JPEG tiles in a colour layout
//! the host's image reader refuses. Here the tiles are decoded one by one
//! into a single picture, which is written out as a plain JPEG. A picture
//! larger than a graphics card takes in one piece is halved until it fits;
//! a diagram scanned at four centimetres to the pixel loses nothing a
//! drawing needs.

use ktima_engine::geotiff::{Placement, Tiles};

/// The longest side kept. Larger pictures are shrunk to it.
const LONGEST_SIDE: u32 = 8192;
const QUALITY: u8 = 88;

/// A picture ready to be saved and placed.
pub struct Converted {
    pub jpeg: Vec<u8>,
    /// Where the picture sits, now that its pixels may be larger.
    pub placement: Placement,
}

/// Decode the tiles of a diagram and write them out as one JPEG. The error
/// is a phrase for the user.
pub fn to_jpeg(bytes: &[u8], tiles: &Tiles, placement: &Placement) -> Result<Converted, String> {
    let [width, height] = tiles.pixels;
    let [tile_width, tile_height] = tiles.tile;

    // Shrink by a whole power of two that the tile size divides by, so each
    // pixel written is the mean of a square of pixels of one tile.
    let mut shrink = 1u32;
    while width.max(height).div_ceil(shrink) > LONGEST_SIDE
        && tile_width % (shrink * 2) == 0
        && tile_height % (shrink * 2) == 0
    {
        shrink *= 2;
    }
    let (out_width, out_height) = (width.div_ceil(shrink), height.div_ceil(shrink));
    if out_width > u16::MAX as u32 || out_height > u16::MAX as u32 {
        return Err("η εικόνα είναι πολύ μεγάλη για να μετατραπεί".to_string());
    }

    // Paper white where a tile is missing.
    let mut picture = vec![255u8; out_width as usize * out_height as usize * 3];
    let columns = tiles.columns();
    let mut decoded = 0usize;
    for index in 0..tiles.count() {
        let Some(pixels) = tiles.jpeg(bytes, index).and_then(|jpeg| decode(&jpeg, tile_width, tile_height)) else {
            continue;
        };
        decoded += 1;
        let left = (index as u32 % columns) * tile_width;
        let top = (index as u32 / columns) * tile_height;
        for oy in 0..tile_height / shrink {
            let y = top + oy * shrink;
            if y >= height {
                break;
            }
            for ox in 0..tile_width / shrink {
                let x = left + ox * shrink;
                if x >= width {
                    break;
                }
                // The mean of the square, counting only what lies inside
                // the image: the last tiles run past its edge.
                let mut sum = [0u32; 3];
                let mut count = 0u32;
                for dy in 0..shrink.min(height - y) {
                    for dx in 0..shrink.min(width - x) {
                        let at = (((oy * shrink + dy) * tile_width + ox * shrink + dx) * 3) as usize;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += pixels[at + channel] as u32;
                        }
                        count += 1;
                    }
                }
                let at = ((y / shrink) as usize * out_width as usize + (x / shrink) as usize) * 3;
                for (channel, total) in sum.iter().enumerate() {
                    picture[at + channel] = (total / count) as u8;
                }
            }
        }
    }
    if decoded == 0 {
        return Err("κανένα τμήμα της εικόνας δεν διαβάστηκε".to_string());
    }

    let jpeg = encode(&picture, out_width, out_height)?;

    // The top-left corner stays where it was; the pixels grew, and the last
    // row and column may now reach a little past the old edge.
    let pixel = [placement.pixel[0] * shrink as f64, placement.pixel[1] * shrink as f64];
    let top = placement.lower_left[1] + placement.pixels[1] as f64 * placement.pixel[1];
    Ok(Converted {
        jpeg,
        placement: Placement {
            pixels: [out_width, out_height],
            lower_left: [placement.lower_left[0], top - out_height as f64 * pixel[1]],
            pixel,
        },
    })
}

/// One tile as rows of red, green, blue. `None` for a tile that does not
/// decode, or not to the size the image says its tiles have. A tile in
/// shades of grey — an old photograph — comes back grey in all three.
pub(crate) fn decode(jpeg: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut decoder = jpeg_decoder::Decoder::new(jpeg);
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    if info.width as u32 != width || info.height as u32 != height {
        return None;
    }
    let count = (width * height) as usize;
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 if pixels.len() == count * 3 => Some(pixels),
        jpeg_decoder::PixelFormat::L8 if pixels.len() == count => {
            Some(pixels.iter().flat_map(|grey| [*grey; 3]).collect())
        }
        _ => None,
    }
}

/// A map tile as rows of red, green, blue, whichever of the two kinds the
/// service chose to keep it in. `None` for one that does not decode to the
/// size a tile has.
pub(crate) fn decode_tile(bytes: &[u8], side: u32) -> Option<Vec<u8>> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        decode_png(bytes, side, side)
    } else {
        decode(bytes, side, side)
    }
}

/// A PNG as rows of red, green, blue. What is see-through shows the white
/// of paper behind it.
fn decode_png(bytes: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Palettes spelt out, sixteen bits cut to eight.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).ok()?;
    if frame.width != width || frame.height != height || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let pixels = &buffer[..frame.buffer_size()];
    let over_white = |value: u8, alpha: u8| ((value as u32 * alpha as u32 + 255 * (255 - alpha as u32)) / 255) as u8;
    let rgb: Vec<u8> = match frame.color_type {
        png::ColorType::Rgb => pixels.to_vec(),
        png::ColorType::Rgba => {
            pixels.chunks_exact(4).flat_map(|p| [over_white(p[0], p[3]), over_white(p[1], p[3]), over_white(p[2], p[3])]).collect()
        }
        png::ColorType::Grayscale => pixels.iter().flat_map(|grey| [*grey; 3]).collect(),
        png::ColorType::GrayscaleAlpha => pixels.chunks_exact(2).flat_map(|p| [over_white(p[0], p[1]); 3]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgb.len() == (width * height * 3) as usize).then_some(rgb)
}

/// Rows of red, green, blue as a JPEG. The error is a phrase for the user.
pub(crate) fn encode(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err("η εικόνα είναι πολύ μεγάλη για να γραφτεί".to_string());
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, QUALITY)
        .encode(pixels, width as u16, height as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("η εικόνα δεν γράφτηκε ({e})"))?;
    Ok(jpeg)
}

/// The size of a JPEG, across and down, read from its header.
pub(crate) fn jpeg_size(jpeg: &[u8]) -> Option<[u32; 2]> {
    let mut decoder = jpeg_decoder::Decoder::new(jpeg);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    Some([info.width as u32, info.height as u32])
}

/// The world file that goes with a picture: what other programs read to put
/// it in its place.
pub fn world_file(placement: &Placement) -> String {
    let [px, py] = placement.pixel;
    let top = placement.lower_left[1] + placement.pixels[1] as f64 * py;
    // Pixel size across, two turns that are none, pixel size down, then the
    // middle of the top-left pixel.
    format!(
        "{px:.10}\n0.0\n0.0\n{:.10}\n{:.4}\n{:.4}\n",
        -py,
        placement.lower_left[0] + px / 2.0,
        top - py / 2.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ktima_engine::geotiff;

    /// Four tiles cut from a diagram of Pyrgos; see the engine's fixture.
    const SAMPLE: &[u8] = include_bytes!("../../engine/tests/fixtures/diagram_2x2_tiles.tif");

    fn sample() -> (Tiles, Placement) {
        (geotiff::tiles(SAMPLE).unwrap(), geotiff::read(SAMPLE).unwrap())
    }

    fn decoded(jpeg: &[u8]) -> (u16, u16, Vec<u8>) {
        let mut decoder = jpeg_decoder::Decoder::new(jpeg);
        let pixels = decoder.decode().expect("a JPEG any decoder reads");
        let info = decoder.info().unwrap();
        assert_eq!(info.pixel_format, jpeg_decoder::PixelFormat::RGB24);
        (info.width, info.height, pixels)
    }

    #[test]
    fn the_tiles_become_one_plain_jpeg_of_the_same_picture_in_the_same_place() {
        let (tiles, placement) = sample();
        let converted = to_jpeg(SAMPLE, &tiles, &placement).unwrap();
        assert_eq!(converted.placement, placement, "nothing to shrink, nothing moves");
        let (width, height, pixels) = decoded(&converted.jpeg);
        assert_eq!((width, height), (256, 256));

        // The picture is the tiles side by side: a pixel of the whole is the
        // pixel of the tile it came from, give or take what a second round
        // of JPEG costs.
        let tile = decode(&tiles.jpeg(SAMPLE, 3).unwrap(), 128, 128).unwrap();
        let mut worst = 0i32;
        for (y, x) in [(0usize, 0usize), (17, 90), (64, 64), (127, 127)] {
            for channel in 0..3 {
                let whole = pixels[((128 + y) * 256 + 128 + x) * 3 + channel] as i32;
                worst = worst.max((whole - tile[(y * 128 + x) * 3 + channel] as i32).abs());
            }
        }
        assert!(worst <= 40, "a pixel is off by {worst}");
        // It is a scan of a drawing, not a blank sheet.
        assert!(pixels.iter().any(|v| *v < 128));
    }

    #[test]
    fn a_tile_that_cannot_be_read_leaves_paper_white_and_none_readable_is_an_error() {
        let (tiles, placement) = sample();
        let mut broken = SAMPLE.to_vec();
        // Blot out everything after the header and tables' worth of bytes of
        // the first tile: the other three still decode.
        let first = tiles.jpeg(SAMPLE, 0).unwrap().len();
        let at = SAMPLE.windows(4).position(|w| w == [0xFF, 0xD8, 0xFF, 0xC0]).unwrap();
        for byte in &mut broken[at + 2..at + 60.min(first)] {
            *byte = 0;
        }
        let converted = to_jpeg(&broken, &tiles, &placement).unwrap();
        let (_, _, pixels) = decoded(&converted.jpeg);
        assert!(pixels[..3].iter().all(|v| *v > 240), "the lost tile is white");

        assert!(to_jpeg(&SAMPLE[..600], &tiles, &placement).is_err());
    }

    fn png_of(color: png::ColorType, pixels: &[u8], side: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, side, side);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
        bytes
    }

    #[test]
    fn a_tile_is_read_whether_it_is_a_jpeg_or_a_png() {
        // Grey, as an old photograph is.
        let grey = png_of(png::ColorType::Grayscale, &[100u8; 16], 4);
        assert_eq!(decode_tile(&grey, 4).unwrap(), vec![100u8; 48]);
        // Half see-through black over paper is mid grey; fully see-through is paper.
        let mut rgba = vec![0u8; 64];
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            pixel[3] = if i == 0 { 0 } else { 128 };
        }
        let seen = decode_tile(&png_of(png::ColorType::Rgba, &rgba, 4), 4).unwrap();
        assert_eq!(&seen[..3], [255, 255, 255]);
        assert!((seen[3] as i32 - 127).abs() <= 1);

        let jpeg = encode(&[200u8; 8 * 8 * 3], 8, 8).unwrap();
        assert!(decode_tile(&jpeg, 8).unwrap().iter().all(|v| (*v as i32 - 200).abs() <= 3));
        // Not the size a tile has, or not a picture at all.
        assert!(decode_tile(&grey, 8).is_none());
        assert!(decode_tile(b"<html>", 4).is_none());
    }

    #[test]
    fn the_world_file_names_the_middle_of_the_top_left_pixel() {
        let placement = Placement {
            pixels: [200, 100],
            lower_left: [1000.0, 2000.0],
            pixel: [0.5, 0.5],
        };
        let lines: Vec<f64> = world_file(&placement).lines().map(|l| l.parse().unwrap()).collect();
        assert_eq!(lines, [0.5, 0.0, 0.0, -0.5, 1000.25, 2049.75]);
    }
}
