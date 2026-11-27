//! Pure, bounded gallery artwork transformations. The account image store owns
//! fetching, disk persistence, decoding jobs and retained image handles.
use image::{ImageEncoder, RgbaImage};
use rune::Color;
use sha2::{Digest, Sha256};
use std::io::Cursor;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub(crate) struct Style {
    pub dither: bool,
    ink: [u8; 3],
    paper: [u8; 3],
}
impl Style {
    pub fn new(dither: bool, ink: Color, paper: Color) -> Self {
        fn rgb(c: Color) -> [u8; 3] {
            [c.r, c.g, c.b].map(|v| (rune::color::srgb_encode(v) * 255.0).round() as u8)
        }
        Self {
            dither,
            ink: if dither { rgb(ink) } else { [0; 3] },
            paper: if dither { rgb(paper) } else { [0; 3] },
        }
    }
}

/// Stable rendition identity, preserving previously persisted derivative keys.
pub(crate) fn cache_key(url: &str, style: Style) -> String {
    let mut hash = Sha256::new();
    hash.update(b"savit-gallery-thumbnail-v1\0");
    hash.update(url.as_bytes());
    hash.update([style.dither as u8]);
    hash.update(style.ink);
    hash.update(style.paper);
    hash.finalize().iter().map(|v| format!("{v:02x}")).collect()
}

/// Derive display artwork without changing the source bytes or doing any I/O.
/// This runs on the shared image store's background workers.
pub(crate) fn render(bytes: &[u8], style: Style) -> Option<Vec<u8>> {
    let mut picture = decode(bytes)?;
    if style.dither {
        dither(&mut picture, style);
    }
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded)
        .write_image(
            &picture,
            picture.width(),
            picture.height(),
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(encoded)
}

/// Small, undithered site identities share the image store's workers and disk cache.
pub(crate) fn render_icon(bytes: &[u8], dark: bool) -> Option<Vec<u8>> {
    let picture = decode(bytes)?;
    let longest = picture.width().max(picture.height()).max(1);
    let w = (picture.width() * 36 / longest).max(1);
    let h = (picture.height() * 36 / longest).max(1);
    let mut picture =
        image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle);
    let mut weight = 0.0;
    let mut chroma = 0.0;
    let mut minimum = 1.0f32;
    let mut maximum = 0.0f32;
    let mut transparent = false;
    for p in picture.pixels() {
        transparent |= p[3] < 240;
        if p[3] < 64 {
            continue;
        }
        let channels = [p[0], p[1], p[2]].map(|v| rune::color::srgb_decode(v as f32 / 255.0));
        let luma = channels[0] * 0.2126 + channels[1] * 0.7152 + channels[2] * 0.0722;
        let alpha = p[3] as f32 / 255.0;
        weight += alpha;
        chroma += (p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) as f32 / 255.0 * alpha;
        // Ignore partially transparent resampling edges when deciding whether
        // the source contains one ink; their RGB can include transparent black.
        if p[3] >= 240 {
            minimum = minimum.min(luma);
            maximum = maximum.max(luma);
        }
    }
    if weight == 0.0 {
        return None;
    }
    let monochrome = transparent && chroma / weight < 0.08 && maximum - minimum < 0.25;
    // Single-ink transparent marks follow the interface foreground. Coloured
    // marks retain their pixels and transparency; no backing tile is added.
    if monochrome {
        let fg = if dark { 238 } else { 34 };
        for p in picture.pixels_mut() {
            p[0] = fg;
            p[1] = fg;
            p[2] = fg;
        }
    }
    let mut canvas = RgbaImage::new(40, 40);
    let x = i64::from((40 - picture.width()) / 2);
    let y = i64::from((40 - picture.height()) / 2);
    image::imageops::overlay(&mut canvas, &picture, x, y);
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded)
        .write_image(&canvas, 40, 40, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(encoded)
}

fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let prefix = String::from_utf8_lossy(bytes.get(..bytes.len().min(2048))?);
    if prefix.contains("<svg") {
        let mut options = resvg::usvg::Options::default();
        // A downloaded SVG must never resolve image hrefs against this Mac.
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let tree = resvg::usvg::Tree::from_data(bytes, &options).ok()?;
        let size = tree.size();
        let scale = WIDTH as f32 / size.width().max(size.height());
        let w = (size.width() * scale).round().clamp(1.0, WIDTH as f32) as u32;
        let h = (size.height() * scale).round().clamp(1.0, WIDTH as f32) as u32;
        let mut canvas = resvg::tiny_skia::Pixmap::new(w, h)?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut canvas.as_mut(),
        );
        let pixels = canvas
            .pixels()
            .iter()
            .flat_map(|p| {
                let p = p.demultiply();
                [p.red(), p.green(), p.blue(), p.alpha()]
            })
            .collect();
        return RgbaImage::from_raw(w, h, pixels);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.thumbnail(WIDTH, HEIGHT).to_rgba8())
}

fn dither(picture: &mut RgbaImage, style: Style) {
    const BAYER: [u8; 64] = [
        0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38,
        60, 28, 52, 20, 62, 30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57,
        25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
    ];
    let luma =
        |rgb: [u8; 3]| rgb[0] as f32 * 0.2126 + rgb[1] as f32 * 0.7152 + rgb[2] as f32 * 0.0722;
    let light_ink = luma(style.ink) > luma(style.paper);
    // Three device pixels per dot keeps the texture legible at Retina scale.
    let cells = image::imageops::resize(
        picture,
        picture.width().div_ceil(3),
        picture.height().div_ceil(3),
        image::imageops::FilterType::Triangle,
    );
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let sample = cells.get_pixel(x / 3, y / 3);
        let brightness = luma([sample[0], sample[1], sample[2]]) / 255.0;
        let ink = if light_ink {
            brightness
        } else {
            1.0 - brightness
        } > (BAYER[((y / 3) % 8 * 8 + (x / 3) % 8) as usize] as f32 + 0.5) / 64.0;
        let rgb = if ink { style.ink } else { style.paper };
        *pixel = image::Rgba([rgb[0], rgb[1], rgb[2], sample[3]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = include_bytes!("../assets/savit-icon.png");

    #[test]
    fn thumbnails_are_bounded_and_dither_preserves_transparency_and_theme_colors() {
        let mut picture = decode(PNG).unwrap();
        assert!(picture.width() <= WIDTH && picture.height() <= HEIGHT);
        let style = Style::new(true, rune::color::hex("#81aaff").unwrap(), Color::BLACK);
        let mut clear = RgbaImage::new(9, 9);
        dither(&mut clear, style);
        assert!(clear.pixels().all(|p| p[3] == 0));
        dither(&mut picture, style);
        assert!(
            picture
                .pixels()
                .all(|p| p.0[..3] == style.ink || p.0[..3] == style.paper)
        );
        let svg = decode(br##"<svg xmlns="http://www.w3.org/2000/svg" width="20000" height="10000"><rect width="20000" height="10000" fill="#fff"/></svg>"##).unwrap();
        assert_eq!((svg.width(), svg.height()), (640, 320));
        assert!(render(b"not an image", style).is_none());
    }

    #[test]
    fn rendition_keys_follow_url_and_dither_colors_but_normal_covers_ignore_theme() {
        let url = "https://example.com/a.png";
        let blue = rune::color::hex("#81aaff").unwrap();
        let coral = rune::color::hex("#ff9080").unwrap();
        let normal = Style::new(false, blue, Color::BLACK);
        assert_eq!(
            cache_key(url, normal),
            cache_key(url, Style::new(false, coral, Color::WHITE))
        );
        assert_ne!(
            cache_key(url, normal),
            cache_key("https://example.com/b.png", normal)
        );
        assert_ne!(
            cache_key(url, normal),
            cache_key(url, Style::new(true, blue, Color::BLACK))
        );
        assert_ne!(
            cache_key(url, Style::new(true, blue, Color::BLACK)),
            cache_key(url, Style::new(true, coral, Color::BLACK))
        );
    }

    #[test]
    fn rendering_is_deterministic_and_preserves_original_artwork() {
        let source = PNG.to_vec();
        let normal = render(&source, Style::default()).unwrap();
        let style = Style::new(true, rune::color::hex("#81aaff").unwrap(), Color::BLACK);
        let dithered = render(&source, style).unwrap();
        assert_eq!(source, PNG);
        assert_eq!(render(&source, style).unwrap(), dithered);
        assert_ne!(normal, dithered);
        for bytes in [normal, dithered] {
            let image = image::load_from_memory(&bytes).unwrap();
            assert!(image.width() <= WIDTH && image.height() <= HEIGHT);
        }
    }

    #[test]
    fn downloaded_svg_cannot_include_a_local_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private.png");
        std::fs::write(&path, PNG).unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="64"><image width="64" height="64" xlink:href="{}"/></svg>"#,
            path.display()
        );
        let bytes = render(svg.as_bytes(), Style::default()).unwrap();
        let picture = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert!(picture.pixels().all(|p| p[3] == 0));
    }
    #[test]
    fn transparent_single_ink_icons_get_distinct_legible_theme_variants() {
        for original in [0u8, 255u8] {
            let mut source = RgbaImage::new(32, 32);
            for x in 8..24 {
                for y in 8..24 {
                    source.put_pixel(x, y, image::Rgba([original, original, original, 255]));
                }
            }
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&source, 32, 32, image::ExtendedColorType::Rgba8)
                .unwrap();
            let light = image::load_from_memory(&render_icon(&png, false).unwrap())
                .unwrap()
                .to_rgba8();
            let dark = image::load_from_memory(&render_icon(&png, true).unwrap())
                .unwrap()
                .to_rgba8();
            assert_ne!(light.get_pixel(20, 20), dark.get_pixel(20, 20));
            for (icon, background) in [(&light, 248u8), (&dark, 9u8)] {
                assert_eq!(icon.dimensions(), (40, 40));
                let ink = rune::color::srgb_decode(icon.get_pixel(20, 20)[0] as f32 / 255.0);
                assert_eq!(
                    icon.get_pixel(0, 0)[3],
                    0,
                    "icon padding remains transparent"
                );
                let paper = rune::color::srgb_decode(background as f32 / 255.0);
                assert!((ink.max(paper) + 0.05) / (ink.min(paper) + 0.05) > 4.5);
            }
        }
    }

    #[test]
    fn rectangular_site_images_keep_their_proportions_inside_square_icons() {
        let source = RgbaImage::from_pixel(80, 40, image::Rgba([200, 30, 80, 255]));
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&source, 80, 40, image::ExtendedColorType::Rgba8)
            .unwrap();
        for dark in [false, true] {
            let icon = image::load_from_memory(&render_icon(&png, dark).unwrap())
                .unwrap()
                .to_rgba8();
            let color = [200, 30, 80, 255];
            let pixels: Vec<_> = icon
                .enumerate_pixels()
                .filter(|(_, _, p)| p.0 == color)
                .map(|(x, y, _)| (x, y))
                .collect();
            let w = pixels.iter().map(|p| p.0).max().unwrap()
                - pixels.iter().map(|p| p.0).min().unwrap()
                + 1;
            let h = pixels.iter().map(|p| p.1).max().unwrap()
                - pixels.iter().map(|p| p.1).min().unwrap()
                + 1;
            assert_eq!(
                w,
                2 * h,
                "non-square fallback images must be contained, never stretched"
            );
        }
    }
}
