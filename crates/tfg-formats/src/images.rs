//! Image conversions using the pure-Rust `image` crate.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use image::codecs::avif::AvifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use tfg_core::{BoxError, Converter, EdgeSpec, Format, Options, Quality};

/// Formats this backend can decode.
pub const READ: &[&str] = &[
    "png", "jpeg", "webp", "gif", "bmp", "tiff", "ico", "qoi", "tga", "pnm",
];
/// Formats this backend can encode.
pub const WRITE: &[&str] = &[
    "png", "jpeg", "webp", "gif", "bmp", "tiff", "ico", "avif", "qoi", "tga", "pnm",
];

pub struct Images;

fn image_format(id: &str) -> Option<ImageFormat> {
    Some(match id {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "gif" => ImageFormat::Gif,
        "bmp" => ImageFormat::Bmp,
        "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "avif" => ImageFormat::Avif,
        "qoi" => ImageFormat::Qoi,
        "tga" => ImageFormat::Tga,
        "pnm" => ImageFormat::Pnm,
        _ => return None,
    })
}

impl Converter for Images {
    fn name(&self) -> &'static str {
        "images"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let mut v = Vec::new();
        for &from in READ {
            for &to in WRITE {
                if from == to {
                    continue;
                }
                let e = match to {
                    "jpeg" => EdgeSpec::new(from, to, 30)
                        .lossy()
                        .note("JPEG is lossy and has no transparency (flattened onto white)"),
                    "avif" => EdgeSpec::new(from, to, 35)
                        .lossy()
                        .note("AVIF is lossy unless --quality lossless; encoding is slow"),
                    "gif" => EdgeSpec::new(from, to, 25)
                        .lossy()
                        .note("GIF is limited to 256 colours"),
                    "ico" => EdgeSpec::new(from, to, 12)
                        .note("icons larger than 256×256 are scaled down"),
                    "webp" => EdgeSpec::new(from, to, 10).note("WebP is written losslessly"),
                    _ => EdgeSpec::new(from, to, 10),
                };
                let e = if from == "gif" && e.note.is_none() {
                    e.note("animated GIFs keep only the first frame")
                } else {
                    e
                };
                v.push(e);
            }
        }
        v
    }

    fn convert(
        &self,
        _from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        opts: &Options,
    ) -> Result<(), BoxError> {
        let img = load(input)?;
        encode(&img, to.id, output, opts.quality)
    }
}

/// Decode an image upright. Metadata isn't carried into outputs (that's how location
/// data is dropped), so a photo's EXIF rotation is applied to the pixels here instead.
pub fn load(input: &Path) -> Result<DynamicImage, BoxError> {
    use image::ImageDecoder;
    let mut reader = ImageReader::open(input)?.with_guessed_format()?;
    reader.no_limits();
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Encode `img` as `to` at `path`.
pub fn encode(img: &DynamicImage, to: &str, path: &Path, quality: Quality) -> Result<(), BoxError> {
    let mut w = BufWriter::new(File::create(path)?);
    match to {
        "jpeg" => {
            let rgb = flatten_onto_white(img);
            JpegEncoder::new_with_quality(&mut w, quality.percent()).encode_image(&rgb)?;
        }
        "avif" => {
            let speed = quality.pick(10, 8, 6, 4);
            AvifEncoder::new_with_speed_quality(&mut w, speed, quality.percent()).write_image(
                img.to_rgba8().as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )?;
        }
        "webp" => {
            let rgba = img.to_rgba8();
            WebPEncoder::new_lossless(&mut w).encode(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                image::ExtendedColorType::Rgba8,
            )?;
        }
        "ico" => {
            let fitted = if img.width() > 256 || img.height() > 256 {
                img.thumbnail(256, 256)
            } else {
                img.clone()
            };
            DynamicImage::ImageRgba8(fitted.to_rgba8()).write_to(&mut w, ImageFormat::Ico)?;
        }
        // These encoders only take 8-bit RGB(A).
        "gif" | "qoi" | "bmp" | "tga" => {
            let fmt = image_format(to).expect("known");
            let eight = if img.color().has_alpha() {
                DynamicImage::ImageRgba8(img.to_rgba8())
            } else {
                DynamicImage::ImageRgb8(img.to_rgb8())
            };
            eight.write_to(&mut w, fmt)?;
        }
        "pnm" => {
            // Portable pixmap has no alpha channel.
            DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut w, ImageFormat::Pnm)?;
        }
        other => {
            let fmt = image_format(other).ok_or_else(|| format!("can't write {other}"))?;
            img.write_to(&mut w, fmt)?;
        }
    }
    w.flush()?;
    Ok(())
}

fn flatten_onto_white(img: &DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba: RgbaImage = img.to_rgba8();
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, Rgba([r, g, b, a])) in rgba.enumerate_pixels().map(|(x, y, p)| (x, y, *p)) {
        let a = u32::from(a);
        let blend = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
        out.put_pixel(x, y, image::Rgb([blend(r), blend(g), blend(b)]));
    }
    out
}

/// Width, height and colour type, for `tfg info`.
pub fn inspect(path: &Path) -> Option<Vec<(String, String)>> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    let mut v = vec![("dimensions".into(), format!("{w} × {h}"))];
    if let Ok(img) = ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
    {
        v.push(("colour".into(), format!("{:?}", img.color())));
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DynamicImage {
        let mut img = RgbaImage::new(300, 200);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = Rgba([
                (x % 256) as u8,
                (y % 256) as u8,
                128,
                if x < 150 { 255 } else { 0 },
            ]);
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn every_write_format_round_trips_dimensions() {
        let d = tempfile::tempdir().unwrap();
        let img = sample();
        for &to in WRITE {
            let p = d.path().join(format!("out.{to}"));
            encode(&img, to, &p, Quality::Low).unwrap_or_else(|e| panic!("{to}: {e}"));
            assert!(p.metadata().unwrap().len() > 0, "{to} wrote nothing");
            if READ.contains(&to) {
                let back = image::open(&p).unwrap_or_else(|e| panic!("reopen {to}: {e}"));
                if to == "ico" {
                    assert_eq!((back.width(), back.height()), (256, 171));
                } else {
                    assert_eq!((back.width(), back.height()), (300, 200), "{to}");
                }
            }
        }
    }

    #[test]
    fn jpeg_transparency_becomes_white() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("o.jpg");
        encode(&sample(), "jpeg", &p, Quality::High).unwrap();
        let back = image::open(&p).unwrap().to_rgb8();
        let px = back.get_pixel(250, 100);
        assert!(px.0.iter().all(|&c| c > 240), "expected white, got {px:?}");
    }

    #[test]
    fn edges_are_well_formed() {
        let edges = Images.edges();
        assert_eq!(edges.len(), READ.len() * WRITE.len() - READ.len());
        assert!(
            edges
                .iter()
                .any(|e| e.from == "png" && e.to == "jpeg" && e.lossy)
        );
        assert!(edges.iter().all(|e| e.from != e.to));
    }
}

#[cfg(test)]
mod orientation_tests {
    use super::*;

    /// EXIF holding only "orientation 6" (rotate 90° clockwise), big-endian.
    fn exif_rotate_90() -> Vec<u8> {
        let mut v = b"MM\0\x2a\0\0\0\x08".to_vec();
        v.extend_from_slice(&[0, 1]); // one entry
        v.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]); // Orientation = 6
        v.extend_from_slice(&[0, 0, 0, 0]);
        v
    }

    #[test]
    fn phone_photos_come_out_upright() {
        use image::codecs::jpeg::JpegEncoder;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("phone.jpg");
        let img = RgbaImage::from_pixel(40, 20, Rgba([200, 100, 50, 255]));
        let rgb = DynamicImage::ImageRgba8(img).to_rgb8();
        let mut out = std::fs::File::create(&p).unwrap();
        let mut enc = JpegEncoder::new_with_quality(&mut out, 90);
        enc.set_exif_metadata(exif_rotate_90()).unwrap();
        enc.write_image(rgb.as_raw(), 40, 20, image::ExtendedColorType::Rgb8)
            .unwrap();
        drop(out);
        let loaded = load(&p).unwrap();
        assert_eq!(
            (loaded.width(), loaded.height()),
            (20, 40),
            "rotation applied"
        );
    }
}
