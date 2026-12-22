use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Natively decoded by the `image` crate for maximum speed.
pub const NATIVE_IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "webp", "bmp", "gif", "ico", "tif", "tiff", "tga", "qoi",
    "ppm", "pgm", "pbm", "pnm", "dds", "hdr", "ff",
];

/// Modern/RAW image formats decoded via ffmpeg fallback when present.
pub const EXTRA_IMAGE_EXTENSIONS: &[&str] = &[
    "heic", "heif", "avif", "jxl", "psd", "exr", "svg",
];

/// Video formats played inline using ffmpeg + rodio.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "3g2", "ogv",
    "ts", "m2ts", "mts", "asf", "vob",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

pub fn ext_lowercase(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

pub fn media_kind(path: &Path) -> Option<MediaKind> {
    let ext = ext_lowercase(path)?;
    if NATIVE_IMAGE_EXTENSIONS.contains(&ext.as_str())
        || EXTRA_IMAGE_EXTENSIONS.contains(&ext.as_str())
    {
        Some(MediaKind::Image)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

pub fn is_supported_media(path: &Path) -> bool {
    media_kind(path).is_some()
}

pub fn all_extensions() -> Vec<&'static str> {
    let mut v = Vec::with_capacity(
        NATIVE_IMAGE_EXTENSIONS.len() + EXTRA_IMAGE_EXTENSIONS.len() + VIDEO_EXTENSIONS.len(),
    );
    v.extend_from_slice(NATIVE_IMAGE_EXTENSIONS);
    v.extend_from_slice(EXTRA_IMAGE_EXTENSIONS);
    v.extend_from_slice(VIDEO_EXTENSIONS);
    v
}

pub fn find_tool(name: &str) -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    // Check PATH first.
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(&exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Common Windows fallback locations (works even when launched from Explorer).
    #[cfg(target_os = "windows")]
    {
        let fallbacks = [
            format!(r"C:\msys64\ucrt64\bin\{exe_name}"),
            format!(r"C:\msys64\mingw64\bin\{exe_name}"),
            format!(r"C:\ffmpeg\bin\{exe_name}"),
            format!(r"C:\Program Files\ffmpeg\bin\{exe_name}"),
        ];
        for p in fallbacks {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                return Some(pb);
            }
        }
    }

    None
}

pub fn quiet_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    let total = secs.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Strip Windows verbatim path prefixes (`\\?\` and `\\?\UNC\`) so paths stay
/// compatible with Explorer, ffmpeg/ffprobe, and UI display.
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

/// Normalize a path (canonicalize when possible, without Windows `\\?\` prefix).
pub fn normalize_path(path: PathBuf) -> PathBuf {
    let cleaned = strip_verbatim_prefix(path);
    match cleaned.canonicalize() {
        Ok(canon) => strip_verbatim_prefix(canon),
        Err(_) => cleaned,
    }
}

/// Compare two paths for equality (case-insensitive on Windows).
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(target_os = "windows"))]
    {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_prefix_handles_standard_and_unc() {
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\Test\a b.png")),
                PathBuf::from(r"C:\Users\Test\a b.png")
            );
            assert_eq!(
                strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share\pic.jpg")),
                PathBuf::from(r"\\server\share\pic.jpg")
            );
        }
        assert_eq!(
            strip_verbatim_prefix(PathBuf::from(r"C:\Users\Test\a.png")),
            PathBuf::from(r"C:\Users\Test\a.png")
        );
    }

    #[test]
    fn media_kind_detects_extensions_case_insensitively() {
        assert_eq!(media_kind(Path::new("photo.PNG")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("shot.JpEg")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("iphone.heic")), Some(MediaKind::Image));
        assert_eq!(media_kind(Path::new("clip.MP4")), Some(MediaKind::Video));
        assert_eq!(media_kind(Path::new("notes.txt")), None);
    }

    #[test]
    fn paths_equal_works() {
        #[cfg(target_os = "windows")]
        assert!(paths_equal(
            Path::new(r"C:\Users\PC\Photo 1.png"),
            Path::new(r"c:\users\pc\photo 1.png")
        ));
    }
}
