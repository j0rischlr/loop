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

pub fn soften(image: &RgbaImage) -> RgbaImage {
    let small = image::imageops::resize(image, 48, 48, image::imageops::FilterType::Triangle);
    image::imageops::blur(&small, 3.5)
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

/// Mosaïque 2×2 (ou deux moitiés) à partir des premières pochettes d'une playlist.
pub fn mosaic(tiles: &[RgbaImage]) -> RgbaImage {
    let size = 300u32;
    let mut image = RgbaImage::from_pixel(size, size, Rgba([12, 14, 19, 255]));
    let count = tiles.len().min(4);
    if count == 0 {
        return image;
    }
    if count == 1 {
        blit_cover(&mut image, &tiles[0], 0, 0, size, size);
        return image;
    }
    if count == 2 {
        let half = size / 2;
        blit_cover(&mut image, &tiles[0], 0, 0, half, size);
        blit_cover(&mut image, &tiles[1], half, 0, size - half, size);
        return image;
    }
    let half = size / 2;
    for index in 0..4u32 {
        let tile = &tiles[(index as usize) % count];
        let x = (index % 2) * half;
        let y = (index / 2) * half;
        blit_cover(&mut image, tile, x, y, half, half);
    }
    image
}

fn blit_cover(dst: &mut RgbaImage, src: &RgbaImage, x: u32, y: u32, width: u32, height: u32) {
    let (src_w, src_h) = src.dimensions();
    if src_w == 0 || src_h == 0 || width == 0 || height == 0 {
        return;
    }
    let scale = (width as f32 / src_w as f32).max(height as f32 / src_h as f32);
    let resized_w = ((src_w as f32) * scale).round().max(1.0) as u32;
    let resized_h = ((src_h as f32) * scale).round().max(1.0) as u32;
    let resized = image::imageops::resize(
        src,
        resized_w,
        resized_h,
        image::imageops::FilterType::Triangle,
    );
    let (resized_w, resized_h) = resized.dimensions();
    let origin_x = resized_w.saturating_sub(width) / 2;
    let origin_y = resized_h.saturating_sub(height) / 2;
    for dy in 0..height {
        for dx in 0..width {
            let sx = (origin_x + dx).min(resized_w - 1);
            let sy = (origin_y + dy).min(resized_h - 1);
            dst.put_pixel(x + dx, y + dy, *resized.get_pixel(sx, sy));
        }
    }
}

pub fn tint(seed: &str) -> (u8, u8, u8) {
    let hash = fnv(seed);
    hsl((hash % 360) as f32, 0.55, 0.62)
}

/// Extrait la couleur d'accentuation dominante d'une pochette, ajustée au thème.
/// Retourne `None` pour une image trop monochrome/grise.
pub fn dominant_accent(image: &RgbaImage, light_mode: bool) -> Option<(u8, u8, u8)> {
    let sample = image::imageops::resize(image, 32, 32, image::imageops::FilterType::Triangle);
    let mut bins = [0.0f32; 24];
    let mut hue_sum = [0.0f32; 24];
    let mut sat_sum = [0.0f32; 24];

    for pixel in sample.pixels() {
        let [r, g, b, a] = pixel.0;
        if a < 128 {
            continue;
        }
        let (h, s, l) = rgb_to_hsl(r, g, b);
        if l < 0.14 || l > 0.88 || s < 0.15 {
            continue;
        }
        let l_weight = 1.0 - ((l - 0.5).abs() * 1.4).min(0.8);
        let weight = s * s * l_weight;
        let idx = ((h / 15.0).floor() as usize) % 24;
        bins[idx] += weight;
        hue_sum[idx] += h * weight;
        sat_sum[idx] += s * weight;
    }

    let (best_idx, &best_weight) = bins
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))?;
    if best_weight <= 0.001 {
        return None;
    }

    let hue = hue_sum[best_idx] / best_weight;
    let avg_sat = sat_sum[best_idx] / best_weight;
    let sat = avg_sat.clamp(if light_mode { 0.58 } else { 0.55 }, 0.82);
    let lum = if light_mode { 0.46 } else { 0.66 };
    Some(hsl(hue, sat, lum))
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - rf).abs() < 1e-5 {
        ((gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }) * 60.0
    } else if (max - gf).abs() < 1e-5 {
        ((bf - rf) / d + 2.0) * 60.0
    } else {
        ((rf - gf) / d + 4.0) * 60.0
    };
    (h.rem_euclid(360.0), s, l)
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
    fn mosaic_keeps_each_tile_in_its_quadrant() {
        let tiles = [
            RgbaImage::from_pixel(8, 8, Rgba([10, 0, 0, 255])),
            RgbaImage::from_pixel(8, 8, Rgba([0, 20, 0, 255])),
            RgbaImage::from_pixel(8, 8, Rgba([0, 0, 30, 255])),
            RgbaImage::from_pixel(8, 8, Rgba([40, 0, 0, 255])),
        ];
        let image = mosaic(&tiles);
        assert_eq!(image.dimensions(), (300, 300));
        assert_eq!(image.get_pixel(20, 20).0[0], 10);
        assert_eq!(image.get_pixel(280, 20).0[1], 20);
        assert_eq!(image.get_pixel(20, 280).0[2], 30);
        assert_eq!(image.get_pixel(280, 280).0[0], 40);
    }

    #[test]
    fn fit_within_shrinks_the_long_edge() {
        let image = RgbaImage::from_pixel(8, 4, Rgba([1, 2, 3, 255]));
        assert_eq!(fit_within(image, 4).dimensions(), (4, 2));
    }

    #[test]
    fn dominant_accent_extracts_hue_and_skips_gray() {
        let gray = RgbaImage::from_pixel(16, 16, Rgba([128, 128, 128, 255]));
        assert_eq!(dominant_accent(&gray, false), None);

        let blue = RgbaImage::from_pixel(16, 16, Rgba([30, 90, 220, 255]));
        let dark_rgb = dominant_accent(&blue, false).unwrap();
        let light_rgb = dominant_accent(&blue, true).unwrap();
        assert!(dark_rgb.2 > dark_rgb.0);
        assert!(light_rgb.2 > light_rgb.0);
        assert!(
            rgb_to_hsl(light_rgb.0, light_rgb.1, light_rgb.2).2
                < rgb_to_hsl(dark_rgb.0, dark_rgb.1, dark_rgb.2).2
        );
    }
}
