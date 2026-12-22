use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage};
use image::{ImageFormat, ImageReader, RgbaImage};

use crate::media::{self, MediaKind};

#[derive(Clone)]
pub struct DecodedImage {
    pub path: PathBuf,
    pub rgba: Arc<RgbaImage>,
    pub width: usize,
    pub height: usize,
    pub file_size: u64,
    pub format_name: String,
    pub decode_time: Duration,
}

impl DecodedImage {
    pub fn to_color_image(&self) -> ColorImage {
        ColorImage::from_rgba_unmultiplied([self.width, self.height], self.rgba.as_raw())
    }
}

pub enum LoadMessage {
    Loaded(DecodedImage),
    Failed { path: PathBuf, error: String },
}

pub struct ImageLoader {
    tx: Sender<LoadMessage>,
    rx: Receiver<LoadMessage>,
    cache: HashMap<PathBuf, DecodedImage>,
    in_flight: HashSet<PathBuf>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
    max_cache_items: usize,
}

impl ImageLoader {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            cache: HashMap::new(),
            in_flight: HashSet::new(),
            ctx: Arc::new(Mutex::new(None)),
            max_cache_items: 8,
        }
    }

    pub fn set_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn get_cached(&self, path: &Path) -> Option<DecodedImage> {
        self.cache.get(path).cloned()
    }

    pub fn remove_from_cache(&mut self, path: &Path) {
        self.cache.remove(path);
    }

    pub fn request_load(&mut self, path: PathBuf, _high_priority: bool) {
        if self.cache.contains_key(&path) || self.in_flight.contains(&path) {
            return;
        }
        self.in_flight.insert(path.clone());
        let tx = self.tx.clone();
        let ctx_arc = self.ctx.clone();
        thread::spawn(move || {
            let result = decode_file(&path);
            let msg = match result {
                Ok(img) => LoadMessage::Loaded(img),
                Err(err) => LoadMessage::Failed {
                    path: path.clone(),
                    error: err,
                },
            };
            let _ = tx.send(msg);
            if let Ok(guard) = ctx_arc.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.request_repaint();
                }
            }
        });
    }

    pub fn poll(&mut self, current_neighbors: &[PathBuf]) -> Vec<LoadMessage> {
        let mut messages = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            match &msg {
                LoadMessage::Loaded(img) => {
                    self.in_flight.remove(&img.path);
                    self.cache.insert(img.path.clone(), img.clone());
                }
                LoadMessage::Failed { path, .. } => {
                    self.in_flight.remove(path);
                }
            }
            messages.push(msg);
        }

        if self.cache.len() > self.max_cache_items {
            let keep: HashSet<&PathBuf> = current_neighbors.iter().collect();
            let to_remove: Vec<PathBuf> = self
                .cache
                .keys()
                .filter(|k| !keep.contains(k))
                .cloned()
                .collect();
            for key in to_remove {
                if self.cache.len() <= self.max_cache_items {
                    break;
                }
                self.cache.remove(&key);
            }
        }

        messages
    }
}

pub fn decode_file(path: &Path) -> Result<DecodedImage, String> {
    let start = Instant::now();
    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let ext = media::ext_lowercase(path).unwrap_or_default();
    let prefer_ffmpeg = media::EXTRA_IMAGE_EXTENSIONS.contains(&ext.as_str());

    if prefer_ffmpeg {
        match decode_with_ffmpeg(path, file_size, start) {
            Ok(decoded) => return Ok(decoded),
            Err(ff_err) => {
                return decode_native(path, file_size, start).map_err(|_| ff_err);
            }
        }
    }

    match decode_native(path, file_size, start) {
        Ok(decoded) => Ok(decoded),
        Err(native_err) => {
            // Fallback to ffmpeg for unusual variants, misnamed files, or codecs not supported natively.
            decode_with_ffmpeg(path, file_size, start).map_err(|_| native_err)
        }
    }
}

fn decode_native(path: &Path, file_size: u64, start: Instant) -> Result<DecodedImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Dosya açılamadı: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Format algılanamadı: {e}"))?;

    let format_name = reader
        .format()
        .map(format_display_name)
        .unwrap_or_else(|| {
            path.extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_else(|| "IMG".to_string())
        });

    let img = reader
        .decode()
        .map_err(|e| format!("Görsel çözümlenemedi: {e}"))?;

    let rgba = img.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    let decode_time = start.elapsed();

    Ok(DecodedImage {
        path: path.to_path_buf(),
        rgba: Arc::new(rgba),
        width,
        height,
        file_size,
        format_name,
        decode_time,
    })
}

fn decode_with_ffmpeg(path: &Path, file_size: u64, start: Instant) -> Result<DecodedImage, String> {
    let ffmpeg = media::find_tool("ffmpeg")
        .ok_or_else(|| "Bu format için ffmpeg bulunamadı.".to_string())?;

    let output = media::quiet_command(&ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg çalıştırılamadı: {e}"))?;

    if !output.status.success() || output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Görsel çözümlenemedi: {}",
            stderr.lines().next().unwrap_or("bilinmeyen hata")
        ));
    }

    let img = image::load_from_memory_with_format(&output.stdout, ImageFormat::Png)
        .map_err(|e| format!("Çıktı okunamadı: {e}"))?;
    let rgba = img.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    let format_name = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "IMG".to_string());

    Ok(DecodedImage {
        path: path.to_path_buf(),
        rgba: Arc::new(rgba),
        width,
        height,
        file_size,
        format_name,
        decode_time: start.elapsed(),
    })
}

fn format_display_name(fmt: ImageFormat) -> String {
    match fmt {
        ImageFormat::Png => "PNG".to_string(),
        ImageFormat::Jpeg => "JPEG".to_string(),
        ImageFormat::Gif => "GIF".to_string(),
        ImageFormat::WebP => "WEBP".to_string(),
        ImageFormat::Bmp => "BMP".to_string(),
        ImageFormat::Tiff => "TIFF".to_string(),
        ImageFormat::Ico => "ICO".to_string(),
        ImageFormat::Tga => "TGA".to_string(),
        ImageFormat::Qoi => "QOI".to_string(),
        other => format!("{other:?}").to_ascii_uppercase(),
    }
}

pub fn scan_directory(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && media::is_supported_media(p))
        .collect();
    files.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        natural_cmp(an, bn)
    });
    files
}

#[allow(dead_code)]
pub fn is_image_path(path: &Path) -> bool {
    media::media_kind(path) == Some(MediaKind::Image)
}

/// Natural case-insensitive comparison so `img2.png` comes before `img10.png`.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an: u128 = 0;
                let mut alen = 0usize;
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        an = an.saturating_mul(10).saturating_add((c as u8 - b'0') as u128);
                        alen += 1;
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn: u128 = 0;
                let mut blen = 0usize;
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        bn = bn.saturating_mul(10).saturating_add((c as u8 - b'0') as u128);
                        blen += 1;
                        bi.next();
                    } else {
                        break;
                    }
                }
                match an.cmp(&bn) {
                    std::cmp::Ordering::Equal => match alen.cmp(&blen) {
                        std::cmp::Ordering::Equal => continue,
                        ord => return ord,
                    },
                    ord => return ord,
                }
            }
            (Some(_), Some(_)) => {
                let ac = ai.next().unwrap().to_ascii_lowercase();
                let bc = bi.next().unwrap().to_ascii_lowercase();
                match ac.cmp(&bc) {
                    std::cmp::Ordering::Equal => continue,
                    ord => return ord,
                }
            }
        }
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    #[test]
    fn natural_cmp_orders_numbers_properly() {
        assert_eq!(natural_cmp("img2.png", "img10.png"), std::cmp::Ordering::Less);
        assert_eq!(natural_cmp("IMG1.jpg", "img1.jpg"), std::cmp::Ordering::Equal);
    }

    #[test]
    fn decode_file_handles_png_and_misnamed_jpeg() {
        let dir = std::env::temp_dir().join("rusty_photos_loader_test");
        let _ = fs::create_dir_all(&dir);

        let img = RgbImage::from_fn(16, 12, |x, y| {
            image::Rgb([(x * 16) as u8, (y * 20) as u8, 128])
        });

        let png_path = dir.join("ok şğıöüç.png");
        img.save_with_format(&png_path, ImageFormat::Png).unwrap();
        let dec = decode_file(&png_path).expect("PNG should decode");
        assert_eq!((dec.width, dec.height), (16, 12));
        assert_eq!(dec.format_name, "PNG");

        // JPEG bytes saved with a .png extension
        let fake_png = dir.join("actually jpeg.png");
        img.save_with_format(&fake_png, ImageFormat::Jpeg).unwrap();
        let dec2 = decode_file(&fake_png).expect("misnamed JPEG should decode");
        assert_eq!((dec2.width, dec2.height), (16, 12));
        assert_eq!(dec2.format_name, "JPEG");

        // Corrupt file
        let bad = dir.join("corrupt.png");
        fs::write(&bad, b"not an image").unwrap();
        assert!(decode_file(&bad).is_err());

        // Missing file
        assert!(decode_file(&dir.join("missing.png")).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
