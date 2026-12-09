use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use image::{ImageEncoder, Rgba, RgbaImage};

use crate::config::ensure_cache_dir;
use crate::error::Error;

/// Pochette abstraite, stable pour un même identifiant.
pub fn artwork(seed: &str) -> RgbaImage {
    let hash = fnv(seed);
    let mut image = RgbaImage::new(300, 300);
    let base = hsl(hash as f32 % 360.0, 0.45, 0.16);
    let glow = hsl((hash.wrapping_mul(3) % 360) as f32, 0.62, 0.55);
    let accent = hsl(((hash >> 8) % 360) as f32, 0.55, 0.72);
    for y in 0..300 {
        for x in 0..300 {
            let t = y as f32 / 299.0;
            let r = lerp(base.0, base.0 / 2, t);
            let g = lerp(base.1, base.1 / 3, t);
            let b = lerp(base.2, (base.2 as f32 * 0.45) as u8, t);
            image.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    fill_circle(&mut image, 210, 78, 92, glow, 210);
    fill_circle(&mut image, 70, 210, 74, accent, 170);
    fill_circle(&mut image, 150, 150, 36, (255, 255, 255), 40);
    image
}

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|_| Error::message("Impossible de coder la pochette."))?;
    Ok(bytes)
}

pub fn decode_image(bytes: &[u8]) -> Result<RgbaImage, Error> {
    image::load_from_memory(bytes)
        .map(|img| img.into_rgba8())
        .map_err(|_| Error::message("Pochette illisible."))
}

/// Réduit l'image pour que le plus grand côté tienne dans `max_edge`.
pub fn fit_within(image: RgbaImage, max_edge: u32) -> RgbaImage {
    let max_edge = max_edge.max(1);
    let (width, height) = image.dimensions();
    let longest = width.max(height);
    if longest <= max_edge || longest == 0 {
        return image;
    }
    let width = (width as u64 * u64::from(max_edge) / u64::from(longest)).max(1) as u32;
    let height = (height as u64 * u64::from(max_edge) / u64::from(longest)).max(1) as u32;
    image::imageops::resize(
        &image,
        width,
        height,
        image::imageops::FilterType::Triangle,
    )
}

pub fn tint(seed: &str) -> (u8, u8, u8) {
    let hash = fnv(seed);
    hsl((hash % 360) as f32, 0.55, 0.62)
}

pub fn load_cached_or_fetch(
    id: &str,
    fetch: impl FnOnce() -> Result<Vec<u8>, Error>,
) -> Result<RgbaImage, Error> {
    if let Some(bytes) = read_cache(id) {
        if let Ok(image) = decode_image(&bytes) {
            return Ok(image);
        }
    }
    let bytes = fetch()?;
    let image = decode_image(&bytes)?;
    let _ = write_cache(id, &bytes);
    Ok(image)
}

pub fn cached_cover_path(id: &str) -> Option<PathBuf> {
    cache_file(id).ok()
}

fn cache_file(id: &str) -> Result<PathBuf, Error> {
    let root = ensure_cache_dir()?;
    Ok(root.join("covers").join(format!("{}.img", safe_id(id))))
}

fn read_cache(id: &str) -> Option<Vec<u8>> {
    let path = cache_file(id).ok()?;
    fs::read(path).ok()
}

fn write_cache(id: &str, bytes: &[u8]) -> Result<(), Error> {
    let path = cache_file(id)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| Error::message("Impossible d'écrire le cache."))?;
    file.write_all(bytes)
        .map_err(|_| Error::message("Impossible d'écrire le cache."))?;
    Ok(())
}

fn safe_id(id: &str) -> String {
    id.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn fnv(seed: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in seed.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn hsl(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    (
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t) as u8
}

fn fill_circle(
    image: &mut RgbaImage,
    cx: i32,
    cy: i32,
    radius: i32,
    color: (u8, u8, u8),
    alpha: u8,
) {
    let r2 = radius * radius;
    for y in (cy - radius).max(0)..(cy + radius).min(image.height() as i32) {
        for x in (cx - radius).max(0)..(cx + radius).min(image.width() as i32) {
            let dx = x - cx;
            let dy = y - cy;
            if dx * dx + dy * dy > r2 {
                continue;
            }
            let dst = image.get_pixel(x as u32, y as u32).0;
            let a = alpha as f32 / 255.0;
            let mix = |s: u8, d: u8| (s as f32 * a + d as f32 * (1.0 - a)) as u8;
            image.put_pixel(
                x as u32,
                y as u32,
                Rgba([
                    mix(color.0, dst[0]),
                    mix(color.1, dst[1]),
                    mix(color.2, dst[2]),
                    255,
                ]),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_is_deterministic_and_encodes() {
        let image = artwork("al-1");
        assert_eq!(image.dimensions(), (300, 300));
        assert_eq!(artwork("al-1").as_raw(), image.as_raw());
        assert_ne!(artwork("al-2").as_raw(), image.as_raw());
        let png = encode_png(&image).unwrap();
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        let decoded = decode_image(&png).unwrap();
        assert_eq!(decoded.dimensions(), (300, 300));
    }

    #[test]
    fn fit_within_shrinks_the_long_edge() {
        let image = RgbaImage::from_pixel(8, 4, Rgba([1, 2, 3, 255]));
        assert_eq!(fit_within(image, 4).dimensions(), (4, 2));
    }
}
