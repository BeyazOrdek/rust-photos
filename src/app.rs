use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense,
    Stroke, TextureHandle, TextureOptions, Vec2,
};

use crate::loader::{self, DecodedImage, ImageLoader, LoadMessage};
use crate::media::{self, MediaKind};
use crate::video::VideoPlayer;

const BG_CANVAS: Color32 = Color32::from_rgb(24, 24, 24);
const BG_BAR: Color32 = Color32::from_rgb(32, 32, 32);
const BG_PANEL: Color32 = Color32::from_rgb(38, 38, 38);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(56, 56, 56);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 243, 243);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(176, 176, 176);
const ACCENT: Color32 = Color32::from_rgb(96, 205, 255);
const BTN_HOVER: Color32 = Color32::from_rgb(54, 54, 54);
const DANGER_HOVER: Color32 = Color32::from_rgb(180, 50, 50);

pub struct RustyPhotosApp {
    loader: ImageLoader,
    folder_files: Vec<PathBuf>,
    current_index: Option<usize>,
    current_path: Option<PathBuf>,
    current_kind: Option<MediaKind>,
    current_image: Option<DecodedImage>,
    video_player: Option<VideoPlayer>,
    video_texture: Option<TextureHandle>,
    texture: Option<TextureHandle>,
    rotation_steps: u8, // 0, 1 (90° CW), 2 (180°), 3 (270° CW)
    zoom: f32,
    fit_mode: bool,
    pan: Vec2,
    show_info: bool,
    fullscreen: bool,
    show_checkerboard: bool,
    loading: bool,
    error_message: Option<String>,
    toast: Option<(String, Instant)>,
    last_title: String,
    startup_time: Instant,
    first_frame_ms: Option<u128>,
    egui_ctx: egui::Context,
}

impl RustyPhotosApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let startup_time = Instant::now();
        configure_theme(&cc.egui_ctx);

        let loader = ImageLoader::new();
        loader.set_context(cc.egui_ctx.clone());

        let mut app = Self {
            loader,
            folder_files: Vec::new(),
            current_index: None,
            current_path: None,
            current_kind: None,
            current_image: None,
            video_player: None,
            video_texture: None,
            texture: None,
            rotation_steps: 0,
            zoom: 1.0,
            fit_mode: true,
            pan: Vec2::ZERO,
            show_info: false,
            fullscreen: false,
            show_checkerboard: false,
            loading: false,
            error_message: None,
            toast: None,
            last_title: String::new(),
            startup_time,
            first_frame_ms: None,
            egui_ctx: cc.egui_ctx.clone(),
        };

        if let Some(path) = initial_path {
            app.open_path(path);
        }

        app
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let canonical = media::normalize_path(path);
        if !canonical.exists() {
            self.error_message = Some(format!("Dosya bulunamadı: {}", canonical.display()));
            return;
        }

        if canonical.is_dir() {
            let files = loader::scan_directory(&canonical);
            if let Some(first) = files.first().cloned() {
                self.folder_files = files;
                self.select_file(first, Some(0));
            } else {
                self.error_message =
                    Some("Bu klasörde desteklenen fotoğraf veya video bulunamadı.".to_string());
            }
            return;
        }

        if let Some(parent) = canonical.parent() {
            let files = loader::scan_directory(parent);
            let idx = files.iter().position(|p| media::paths_equal(p, &canonical));
            if let Some(i) = idx {
                let target = files[i].clone();
                self.folder_files = files;
                self.select_file(target, Some(i));
            } else {
                self.folder_files = vec![canonical.clone()];
                self.select_file(canonical, Some(0));
            }
        } else {
            self.folder_files = vec![canonical.clone()];
            self.select_file(canonical, Some(0));
        }
    }

    fn select_file(&mut self, path: PathBuf, index: Option<usize>) {
        // Always stop any previous video playback immediately.
        self.video_player = None;
        self.video_texture = None;

        self.current_path = Some(path.clone());
        self.current_index = index;
        self.error_message = None;
        self.rotation_steps = 0;
        self.fit_mode = true;
        self.pan = Vec2::ZERO;

        let kind = media::media_kind(&path).unwrap_or(MediaKind::Image);
        self.current_kind = Some(kind);

        match kind {
            MediaKind::Video => {
                self.current_image = None;
                self.texture = None;
                self.loading = false;
                match VideoPlayer::open(&path, self.egui_ctx.clone()) {
                    Ok(player) => {
                        self.video_player = Some(player);
                        if self.first_frame_ms.is_none() {
                            self.first_frame_ms = Some(self.startup_time.elapsed().as_millis());
                        }
                    }
                    Err(e) => {
                        self.error_message = Some(e);
                    }
                }
            }
            MediaKind::Image => {
                if let Some(cached) = self.loader.get_cached(&path) {
                    self.current_image = Some(cached);
                    self.texture = None;
                    self.loading = false;
                } else {
                    self.loading = true;
                    self.loader.request_load(path, true);
                }
            }
        }

        self.preload_neighbors();
    }

    fn neighbors(&self) -> Vec<PathBuf> {
        let Some(idx) = self.current_index else {
            return Vec::new();
        };
        if self.folder_files.is_empty() {
            return Vec::new();
        }
        let len = self.folder_files.len();
        let mut out = Vec::new();
        for offset in [0isize, 1, -1, 2, -2] {
            let target = (idx as isize + offset).rem_euclid(len as isize) as usize;
            let p = &self.folder_files[target];
            if media::media_kind(p) == Some(MediaKind::Image) && !out.contains(p) {
                out.push(p.clone());
            }
        }
        out
    }

    fn preload_neighbors(&mut self) {
        let list = self.neighbors();
        for path in list {
            self.loader.request_load(path, false);
        }
    }

    fn navigate(&mut self, delta: isize) {
        if self.folder_files.len() <= 1 {
            return;
        }
        let cur = self.current_index.unwrap_or(0) as isize;
        let len = self.folder_files.len() as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        let path = self.folder_files[next].clone();
        self.select_file(path, Some(next));
    }

    fn open_file_dialog(&mut self) {
        let exts = media::all_extensions();
        let mut dialog = rfd::FileDialog::new()
            .set_title("Fotoğraf veya Video Aç")
            .add_filter("Fotoğraflar ve Videolar", &exts)
            .add_filter("Fotoğraflar", media::NATIVE_IMAGE_EXTENSIONS)
            .add_filter("Videolar", media::VIDEO_EXTENSIONS);
        if let Some(dir) = self.current_path.as_ref().and_then(|p| p.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(file) = dialog.pick_file() {
            self.open_path(file);
        }
    }

    fn rotate(&mut self, cw: bool) {
        if self.current_image.is_none() {
            return;
        }
        if cw {
            self.rotation_steps = (self.rotation_steps + 1) % 4;
        } else {
            self.rotation_steps = (self.rotation_steps + 3) % 4;
        }
        self.texture = None;
        self.pan = Vec2::ZERO;
    }

    fn copy_to_clipboard(&mut self) {
        let Some(img) = &self.current_image else {
            return;
        };
        let rotated = rotate_rgba(&img.rgba, self.rotation_steps);
        let (w, h) = (rotated.width() as usize, rotated.height() as usize);
        match arboard::Clipboard::new() {
            Ok(mut cb) => {
                let data = arboard::ImageData {
                    width: w,
                    height: h,
                    bytes: std::borrow::Cow::Owned(rotated.into_raw()),
                };
                match cb.set_image(data) {
                    Ok(()) => self.show_toast("Panoya kopyalandı"),
                    Err(e) => self.show_toast(&format!("Kopyalanamadı: {e}")),
                }
            }
            Err(e) => self.show_toast(&format!("Pano açılamadı: {e}")),
        }
    }

    fn delete_current(&mut self) {
        let Some(path) = self.current_path.clone() else {
            return;
        };
        // Stop video handles before deleting so Windows releases the file lock.
        self.video_player = None;
        self.video_texture = None;

        match trash::delete(&path) {
            Ok(()) => {
                self.loader.remove_from_cache(&path);
                if let Some(idx) = self.current_index {
                    if idx < self.folder_files.len() {
                        self.folder_files.remove(idx);
                    }
                    if self.folder_files.is_empty() {
                        self.current_index = None;
                        self.current_path = None;
                        self.current_kind = None;
                        self.current_image = None;
                        self.texture = None;
                        self.loading = false;
                    } else {
                        let next = idx.min(self.folder_files.len() - 1);
                        let next_path = self.folder_files[next].clone();
                        self.select_file(next_path, Some(next));
                    }
                }
                self.show_toast("Geri Dönüşüm Kutusu'na taşındı");
            }
            Err(e) => self.show_toast(&format!("Silinemedi: {e}")),
        }
    }

    fn reveal_in_explorer(&self) {
        let Some(path) = &self.current_path else {
            return;
        };
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Some(parent) = path.parent() {
                let _ = Command::new("xdg-open").arg(parent).spawn();
            }
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast = Some((msg.to_string(), Instant::now() + Duration::from_secs(2)));
    }

    fn ensure_image_texture(&mut self, ctx: &egui::Context) {
        if self.texture.is_some() {
            return;
        }
        let Some(img) = &self.current_image else {
            return;
        };
        let color_image = if self.rotation_steps == 0 {
            img.to_color_image()
        } else {
            let rotated = rotate_rgba(&img.rgba, self.rotation_steps);
            let (w, h) = (rotated.width() as usize, rotated.height() as usize);
            egui::ColorImage::from_rgba_unmultiplied([w, h], rotated.as_raw())
        };
        let tex = ctx.load_texture(
            format!("photo_{}_{}", img.path.display(), self.rotation_steps),
            color_image,
            TextureOptions::LINEAR,
        );
        self.texture = Some(tex);
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(self.startup_time.elapsed().as_millis());
        }
    }

    fn update_video_texture(&mut self, ctx: &egui::Context) {
        let Some(player) = &mut self.video_player else {
            return;
        };
        if let Some(frame) = player.take_new_frame() {
            if let Some(tex) = &mut self.video_texture {
                tex.set(frame, TextureOptions::LINEAR);
            } else {
                self.video_texture =
                    Some(ctx.load_texture("video_frame", frame, TextureOptions::LINEAR));
            }
        }
        if let Some(err) = player.error() {
            self.error_message = Some(err);
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match (&self.current_path, self.current_index) {
            (Some(p), Some(i)) if !self.folder_files.is_empty() => {
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Medya");
                format!(
                    "{name} ({}/{}) — Rusty Photos",
                    i + 1,
                    self.folder_files.len()
                )
            }
            (Some(p), _) => {
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Medya");
                format!("{name} — Rusty Photos")
            }
            _ => "Rusty Photos".to_string(),
        };
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.into_iter().find_map(|f| f.path) {
            self.open_path(file);
        }

        let (
            left,
            right,
            shift_left,
            shift_right,
            space,
            key_m,
            plus,
            minus,
            zero,
            one,
            key_r,
            key_i,
            key_f11,
            key_esc,
            del,
            ctrl_o,
            ctrl_c,
        ) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let shift = i.modifiers.shift;
            (
                (!shift && i.key_pressed(egui::Key::ArrowLeft)) || i.key_pressed(egui::Key::A),
                (!shift && i.key_pressed(egui::Key::ArrowRight)) || i.key_pressed(egui::Key::D),
                (shift && i.key_pressed(egui::Key::ArrowLeft)) || i.key_pressed(egui::Key::J),
                (shift && i.key_pressed(egui::Key::ArrowRight)) || i.key_pressed(egui::Key::L),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::I),
                i.key_pressed(egui::Key::F11),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Delete),
                ctrl && i.key_pressed(egui::Key::O),
                ctrl && i.key_pressed(egui::Key::C),
            )
        });

        if self.video_player.is_some() {
            if space {
                if let Some(p) = &mut self.video_player {
                    p.toggle_pause();
                }
            }
            if key_m {
                if let Some(p) = &mut self.video_player {
                    p.toggle_mute();
                }
            }
            if shift_left {
                if let Some(p) = &mut self.video_player {
                    let pos = p.position();
                    p.seek(pos - 5.0);
                }
            }
            if shift_right {
                if let Some(p) = &mut self.video_player {
                    let pos = p.position();
                    p.seek(pos + 5.0);
                }
            }
        }

        if left {
            self.navigate(-1);
        }
        if right {
            self.navigate(1);
        }
        if plus {
            self.zoom_by(1.25);
        }
        if minus {
            self.zoom_by(0.8);
        }
        if zero {
            self.fit_mode = true;
            self.pan = Vec2::ZERO;
        }
        if one {
            self.fit_mode = false;
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        if key_r && self.current_kind == Some(MediaKind::Image) {
            self.rotate(true);
        }
        if key_i {
            self.show_info = !self.show_info;
        }
        if key_f11 {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if key_esc && self.fullscreen {
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        if del && self.current_path.is_some() {
            self.delete_current();
        }
        if ctrl_o {
            self.open_file_dialog();
        }
        if ctrl_c && self.current_image.is_some() {
            self.copy_to_clipboard();
        }
    }

    fn zoom_by(&mut self, factor: f32) {
        self.fit_mode = false;
        self.zoom = (self.zoom * factor).clamp(0.05, 32.0);
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::NONE
            .fill(BG_BAR)
            .inner_margin(egui::Margin::symmetric(12, 6))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

        egui::TopBottomPanel::top("top_bar")
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

                    if icon_btn(ui, "📂 Aç", "Fotoğraf veya video aç (Ctrl+O)", false).clicked() {
                        self.open_file_dialog();
                    }

                    ui.separator();

                    let has_img = self.current_image.is_some();
                    let has_media = has_img || self.video_player.is_some();

                    if icon_btn(ui, "－", "Uzaklaştır (-)", false).clicked() && has_media {
                        self.zoom_by(0.8);
                    }

                    let zoom_label = if self.fit_mode {
                        "Sığdır".to_string()
                    } else {
                        format!("%{}", (self.zoom * 100.0).round() as i32)
                    };
                    if icon_btn(ui, &zoom_label, "Ekrana sığdır / %100 (0 / 1)", false).clicked()
                        && has_media
                    {
                        if self.fit_mode {
                            self.fit_mode = false;
                            self.zoom = 1.0;
                            self.pan = Vec2::ZERO;
                        } else {
                            self.fit_mode = true;
                            self.pan = Vec2::ZERO;
                        }
                    }

                    if icon_btn(ui, "＋", "Yakınlaştır (+)", false).clicked() && has_media {
                        self.zoom_by(1.25);
                    }

                    if has_img {
                        ui.separator();
                        if icon_btn(ui, "↺", "Sola döndür", false).clicked() {
                            self.rotate(false);
                        }
                        if icon_btn(ui, "↻", "Sağa döndür (R)", false).clicked() {
                            self.rotate(true);
                        }
                        ui.separator();
                        if icon_btn(ui, "⧉", "Panoya kopyala (Ctrl+C)", false).clicked() {
                            self.copy_to_clipboard();
                        }
                        if icon_btn(
                            ui,
                            "▦",
                            "Şeffaf zemin dama tahtası",
                            self.show_checkerboard,
                        )
                        .clicked()
                        {
                            self.show_checkerboard = !self.show_checkerboard;
                        }
                    }

                    if has_media {
                        ui.separator();
                        if danger_icon_btn(ui, "🗑", "Geri Dönüşüm Kutusu'na taşı (Del)").clicked()
                        {
                            self.delete_current();
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let fs_label = if self.fullscreen { "⤢" } else { "⛶" };
                        if icon_btn(ui, fs_label, "Tam ekran (F11)", self.fullscreen).clicked() {
                            self.fullscreen = !self.fullscreen;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                self.fullscreen,
                            ));
                        }
                        if icon_btn(ui, "ⓘ", "Dosya bilgisi (I)", self.show_info).clicked() {
                            self.show_info = !self.show_info;
                        }
                    });
                });
            });
    }

    fn render_bottom_bar(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::NONE
            .fill(BG_BAR)
            .inner_margin(egui::Margin::symmetric(14, 6))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(frame)
            .show(ctx, |ui| {
                // Inline video controls bar when playing a video
                if let Some(player) = &mut self.video_player {
                    let duration = player.info.duration.max(0.01);
                    let current = player.position();
                    let paused = player.is_paused();
                    let finished = player.is_finished();

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let play_glyph = if finished {
                            "↻"
                        } else if paused {
                            "▶"
                        } else {
                            "⏸"
                        };
                        if icon_btn(ui, play_glyph, "Oynat / Duraklat (Boşluk)", false).clicked()
                        {
                            player.toggle_pause();
                        }
                        if icon_btn(ui, "⏪", "5 sn geri (Shift+← / J)", false).clicked() {
                            player.seek(current - 5.0);
                        }
                        if icon_btn(ui, "⏩", "5 sn ileri (Shift+→ / L)", false).clicked() {
                            player.seek(current + 5.0);
                        }

                        ui.label(
                            RichText::new(media::format_duration(current))
                                .color(TEXT_PRIMARY)
                                .size(12.0),
                        );

                        let mut seek_val = current as f32;
                        let slider_w = (ui.available_width() - 230.0).max(120.0);
                        let slider_resp = ui.add_sized(
                            [slider_w, 18.0],
                            egui::Slider::new(&mut seek_val, 0.0..=(duration as f32))
                                .show_value(false),
                        );
                        if slider_resp.drag_stopped() || slider_resp.clicked() {
                            player.seek(seek_val as f64);
                        }

                        ui.label(
                            RichText::new(media::format_duration(duration))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );

                        let mute_glyph = if player.is_muted() || player.volume() <= 0.001 {
                            "🔇"
                        } else {
                            "🔊"
                        };
                        if icon_btn(ui, mute_glyph, "Sessiz / Ses (M)", player.is_muted()).clicked()
                        {
                            player.toggle_mute();
                        }
                        let mut vol = player.volume();
                        let vol_resp = ui.add_sized(
                            [72.0, 18.0],
                            egui::Slider::new(&mut vol, 0.0..=1.2).show_value(false),
                        );
                        if vol_resp.changed() {
                            player.set_volume(vol);
                        }
                    });
                    ui.add_space(3.0);
                }

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(14.0, 0.0);

                    if let Some(img) = &self.current_image {
                        let (w, h) = if self.rotation_steps % 2 == 1 {
                            (img.height, img.width)
                        } else {
                            (img.width, img.height)
                        };
                        let name = img
                            .path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("");

                        ui.label(
                            RichText::new(name)
                                .color(TEXT_PRIMARY)
                                .size(12.5)
                                .strong(),
                        );

                        if let Some(idx) = self.current_index {
                            ui.label(
                                RichText::new(format!("{}/{}", idx + 1, self.folder_files.len()))
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                        }

                        ui.label(
                            RichText::new(format!("{w} × {h}"))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(&img.format_name)
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(loader::format_bytes(img.file_size))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(format!("{} ms", img.decode_time.as_millis()))
                                .color(ACCENT)
                                .size(12.0),
                        );
                    } else if let Some(player) = &self.video_player {
                        let info = &player.info;
                        let name = info
                            .path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("");
                        ui.label(
                            RichText::new(name)
                                .color(TEXT_PRIMARY)
                                .size(12.5)
                                .strong(),
                        );
                        if let Some(idx) = self.current_index {
                            ui.label(
                                RichText::new(format!("{}/{}", idx + 1, self.folder_files.len()))
                                    .color(TEXT_SECONDARY)
                                    .size(12.0),
                            );
                        }
                        ui.label(
                            RichText::new(format!("{} × {}", info.src_width, info.src_height))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(format!("{} · {}", info.format_name, info.codec))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(loader::format_bytes(info.file_size))
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(format!("{:.0} fps", info.fps))
                                .color(ACCENT)
                                .size(12.0),
                        );
                    } else {
                        ui.label(
                            RichText::new("Rusty Photos — Hazır")
                                .color(TEXT_SECONDARY)
                                .size(12.0),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let pct = (self.zoom * 100.0).round() as i32;
                        ui.label(
                            RichText::new(format!("%{pct}"))
                                .color(TEXT_PRIMARY)
                                .size(12.0),
                        );
                        let mut z = self.zoom.clamp(0.1, 8.0);
                        let slider = ui.add(
                            egui::Slider::new(&mut z, 0.1..=8.0)
                                .logarithmic(true)
                                .show_value(false),
                        );
                        if slider.changed() {
                            self.fit_mode = false;
                            self.zoom = z;
                        }
                    });
                });
            });
    }

    fn render_info_panel(&mut self, ctx: &egui::Context) {
        if !self.show_info {
            return;
        }
        let frame = egui::Frame::NONE
            .fill(BG_PANEL)
            .inner_margin(egui::Margin::same(16))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE));

        egui::SidePanel::right("info_panel")
            .resizable(false)
            .default_width(275.0)
            .frame(frame)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Dosya Bilgisi")
                        .color(TEXT_PRIMARY)
                        .size(16.0)
                        .strong(),
                );
                ui.add_space(12.0);

                if let Some(img) = &self.current_image {
                    let name = img
                        .path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    info_row(ui, "Dosya adı", name);
                    info_row(ui, "Tür", "Fotoğraf");
                    info_row(ui, "Format", &img.format_name);
                    info_row(ui, "Boyut", &loader::format_bytes(img.file_size));
                    let (w, h) = if self.rotation_steps % 2 == 1 {
                        (img.height, img.width)
                    } else {
                        (img.width, img.height)
                    };
                    info_row(ui, "Çözünürlük", &format!("{w} × {h} px"));
                    if h > 0 {
                        info_row(
                            ui,
                            "En / Boy oranı",
                            &format!("{:.2} : 1", w as f32 / h as f32),
                        );
                    }
                    info_row(
                        ui,
                        "Çözümleme süresi",
                        &format!("{:.1} ms", img.decode_time.as_secs_f64() * 1000.0),
                    );
                    if let Some(ff) = self.first_frame_ms {
                        info_row(ui, "İlk kare (açılış)", &format!("{ff} ms"));
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Konum").color(TEXT_SECONDARY).size(11.5));
                    ui.label(
                        RichText::new(img.path.display().to_string())
                            .color(TEXT_PRIMARY)
                            .size(11.5),
                    );
                    ui.add_space(12.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Klasörde Göster").color(TEXT_PRIMARY),
                            )
                            .fill(Color32::from_rgb(52, 52, 52))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.reveal_in_explorer();
                    }
                } else if let Some(player) = &self.video_player {
                    let info = &player.info;
                    let name = info
                        .path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    info_row(ui, "Dosya adı", name);
                    info_row(ui, "Tür", "Video");
                    info_row(ui, "Format / Codec", &format!("{} / {}", info.format_name, info.codec));
                    info_row(ui, "Boyut", &loader::format_bytes(info.file_size));
                    info_row(
                        ui,
                        "Çözünürlük",
                        &format!("{} × {} px", info.src_width, info.src_height),
                    );
                    info_row(ui, "Süre", &media::format_duration(info.duration));
                    info_row(ui, "Kare hızı", &format!("{:.2} fps", info.fps));
                    info_row(ui, "Ses", if info.has_audio { "Var" } else { "Yok" });
                    ui.add_space(8.0);
                    ui.label(RichText::new("Konum").color(TEXT_SECONDARY).size(11.5));
                    ui.label(
                        RichText::new(info.path.display().to_string())
                            .color(TEXT_PRIMARY)
                            .size(11.5),
                    );
                    ui.add_space(12.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Klasörde Göster").color(TEXT_PRIMARY),
                            )
                            .fill(Color32::from_rgb(52, 52, 52))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        self.reveal_in_explorer();
                    }
                } else {
                    ui.label(
                        RichText::new("Açık medya yok.")
                            .color(TEXT_SECONDARY)
                            .size(12.5),
                    );
                }
            });
    }

    fn render_canvas(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::NONE.fill(BG_CANVAS);
        egui::CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let response = ui.allocate_rect(rect, Sense::click_and_drag());

                let has_image = self.current_image.is_some();
                let has_video = self.video_player.is_some();

                if !has_image && !has_video {
                    if let Some(err) = &self.error_message {
                        self.render_welcome_with_error(ui, rect, err.clone());
                    } else {
                        self.render_welcome(ui, rect);
                    }
                    return;
                }

                // Double click toggles fit vs 100% (images) or fullscreen (videos)
                if response.double_clicked() {
                    if has_video {
                        self.fullscreen = !self.fullscreen;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
                    } else if self.fit_mode {
                        self.fit_mode = false;
                        self.zoom = 1.0;
                        self.pan = Vec2::ZERO;
                    } else {
                        self.fit_mode = true;
                        self.pan = Vec2::ZERO;
                    }
                }

                // Single click on video toggles pause/play
                if has_video && response.clicked() {
                    if let Some(p) = &mut self.video_player {
                        p.toggle_pause();
                    }
                }

                // Drag to pan
                if response.dragged() {
                    self.fit_mode = false;
                    self.pan += response.drag_delta();
                }

                // Wheel zoom toward cursor (proportional & smooth, never spikes on 1 notch)
                let wheel_step: f32 = ui.input(|i| {
                    let mut total = 0.0_f32;
                    for ev in &i.raw.events {
                        if let egui::Event::MouseWheel { unit, delta, .. } = ev {
                            total += match unit {
                                egui::MouseWheelUnit::Line => delta.y * 0.06,
                                egui::MouseWheelUnit::Point => delta.y * 0.0018,
                                egui::MouseWheelUnit::Page => delta.y * 0.20,
                            };
                        }
                    }
                    total
                });
                if wheel_step.abs() > 0.001 && response.hovered() {
                    let old_zoom = self.zoom;
                    let factor = wheel_step.clamp(-0.22, 0.22).exp();
                    self.zoom = (self.zoom * factor).clamp(0.05, 32.0);
                    self.fit_mode = false;

                    if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                        let center = rect.center();
                        let rel = pointer - center - self.pan;
                        let ratio = self.zoom / old_zoom.max(0.001);
                        self.pan -= rel * (ratio - 1.0);
                    }
                }

                let active_tex = if has_video {
                    self.update_video_texture(ctx);
                    self.video_texture.clone()
                } else {
                    self.ensure_image_texture(ctx);
                    self.texture.clone()
                };

                if let Some(tex) = active_tex {
                    let tex_size = tex.size_vec2();
                    if self.fit_mode {
                        let pad = if self.fullscreen {
                            Vec2::ZERO
                        } else {
                            Vec2::new(20.0, 20.0)
                        };
                        let avail = (rect.size() - pad).max(Vec2::splat(1.0));
                        let fit_zoom = if has_video {
                            (avail.x / tex_size.x).min(avail.y / tex_size.y)
                        } else {
                            (avail.x / tex_size.x).min(avail.y / tex_size.y).min(1.0)
                        };
                        self.zoom = fit_zoom;
                        self.pan = Vec2::ZERO;
                    }

                    let draw_size = tex_size * self.zoom;
                    let draw_pos = rect.center() + self.pan - draw_size * 0.5;
                    let draw_rect = Rect::from_min_size(draw_pos, draw_size);

                    if has_image && self.show_checkerboard {
                        draw_checkerboard(ui.painter(), draw_rect.intersect(rect));
                    }

                    ui.painter().image(
                        tex.id(),
                        draw_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Floating Left / Right navigation buttons
                if self.folder_files.len() > 1 {
                    let nav_size = Vec2::new(40.0, 56.0);
                    let left_rect = Rect::from_center_size(
                        Pos2::new(rect.left() + 28.0, rect.center().y),
                        nav_size,
                    );
                    let right_rect = Rect::from_center_size(
                        Pos2::new(rect.right() - 28.0, rect.center().y),
                        nav_size,
                    );

                    if floating_nav_button(ui, left_rect, "❮", "Önceki (←)") {
                        self.navigate(-1);
                    }
                    if floating_nav_button(ui, right_rect, "❯", "Sonraki (→)") {
                        self.navigate(1);
                    }
                }

                // Error overlay
                if let Some(err) = &self.error_message {
                    ui.painter().rect_filled(
                        Rect::from_center_size(rect.center(), Vec2::new(440.0, 64.0)),
                        CornerRadius::same(10),
                        Color32::from_rgba_unmultiplied(120, 30, 30, 220),
                    );
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        err,
                        FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                }

                // Loading badge
                if self.loading {
                    let pill = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.top() + 28.0),
                        Vec2::new(120.0, 30.0),
                    );
                    ui.painter().rect_filled(
                        pill,
                        CornerRadius::same(15),
                        Color32::from_rgba_unmultiplied(32, 32, 32, 220),
                    );
                    ui.painter().text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "Yükleniyor...",
                        FontId::proportional(12.5),
                        TEXT_PRIMARY,
                    );
                }

                // Toast notification
                if let Some((msg, until)) = self.toast.clone() {
                    if Instant::now() < until {
                        let width = (msg.len() as f32 * 8.0 + 36.0).clamp(160.0, 420.0);
                        let pill = Rect::from_center_size(
                            Pos2::new(rect.center().x, rect.bottom() - 36.0),
                            Vec2::new(width, 34.0),
                        );
                        ui.painter().rect_filled(
                            pill,
                            CornerRadius::same(8),
                            Color32::from_rgba_unmultiplied(40, 40, 40, 240),
                        );
                        ui.painter().rect_stroke(
                            pill,
                            CornerRadius::same(8),
                            Stroke::new(1.0_f32, BORDER_SUBTLE),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            pill.center(),
                            Align2::CENTER_CENTER,
                            msg,
                            FontId::proportional(13.0),
                            TEXT_PRIMARY,
                        );
                        ctx.request_repaint_after(Duration::from_millis(120));
                    } else {
                        self.toast = None;
                    }
                }
            });
    }

    fn render_welcome_with_error(&mut self, ui: &mut egui::Ui, rect: Rect, err: String) {
        self.render_welcome(ui, rect);
        ui.painter().rect_filled(
            Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 60.0), Vec2::new(500.0, 44.0)),
            CornerRadius::same(8),
            Color32::from_rgba_unmultiplied(130, 32, 32, 230),
        );
        ui.painter().text(
            Pos2::new(rect.center().x, rect.bottom() - 60.0),
            Align2::CENTER_CENTER,
            err,
            FontId::proportional(13.0),
            Color32::WHITE,
        );
    }

    fn render_welcome(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Center)),
        );
        child_ui.add_space((rect.height() * 0.28).max(40.0));
        child_ui.label(
            RichText::new("Rusty Photos")
                .color(TEXT_PRIMARY)
                .size(32.0)
                .strong(),
        );
        child_ui.add_space(6.0);
        child_ui.label(
            RichText::new("Ultra hızlı Rust fotoğraf ve video görüntüleyici")
                .color(TEXT_SECONDARY)
                .size(14.0),
        );
        child_ui.add_space(22.0);
        let btn = egui::Button::new(
            RichText::new("  Fotoğraf / Video Aç (Ctrl+O)  ")
                .color(Color32::from_rgb(16, 16, 16))
                .size(14.0)
                .strong(),
        )
        .fill(ACCENT)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(240.0, 40.0));

        if child_ui.add(btn).clicked() {
            self.open_file_dialog();
        }

        child_ui.add_space(18.0);
        child_ui.label(
            RichText::new(
                "PNG, JPG, WebP, GIF, BMP, HEIC, AVIF, MP4, MKV, WebM, MOV, AVI ve daha fazlası",
            )
            .color(TEXT_SECONDARY)
            .size(12.5),
        );
        child_ui.add_space(14.0);
        child_ui.label(
            RichText::new(
                "← → Geçiş   •   Boşluk Oynat/Duraklat   •   Tekerlek Zoom   •   I Bilgi   •   F11 Tam Ekran   •   Del Sil",
            )
            .color(Color32::from_rgb(130, 130, 130))
            .size(11.5),
        );
    }
}

impl eframe::App for RustyPhotosApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let neighbors = self.neighbors();
        for msg in self.loader.poll(&neighbors) {
            match msg {
                LoadMessage::Loaded(img) => {
                    if self
                        .current_path
                        .as_ref()
                        .is_some_and(|p| media::paths_equal(p, &img.path))
                        && self.current_kind == Some(MediaKind::Image)
                    {
                        self.current_image = Some(img);
                        self.texture = None;
                        self.loading = false;
                        self.error_message = None;
                    }
                }
                LoadMessage::Failed { path, error } => {
                    if self
                        .current_path
                        .as_ref()
                        .is_some_and(|p| media::paths_equal(p, &path))
                    {
                        self.loading = false;
                        self.current_image = None;
                        self.texture = None;
                        self.error_message = Some(error);
                    }
                }
            }
        }

        self.handle_input(ctx);
        self.update_title(ctx);

        if !self.fullscreen {
            self.render_top_bar(ctx);
            self.render_bottom_bar(ctx);
        }
        self.render_info_panel(ctx);
        self.render_canvas(ctx);
    }
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_BAR;
    visuals.panel_fill = BG_BAR;
    visuals.widgets.noninteractive.bg_fill = BG_BAR;
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(44, 44, 44);
    visuals.widgets.hovered.bg_fill = BTN_HOVER;
    visuals.widgets.active.bg_fill = Color32::from_rgb(68, 68, 68);
    visuals.selection.bg_fill = ACCENT.linear_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);
}

fn icon_btn(ui: &mut egui::Ui, label: &str, tooltip: &str, active: bool) -> egui::Response {
    let fill = if active {
        Color32::from_rgb(56, 86, 102)
    } else {
        Color32::TRANSPARENT
    };
    let text_color = if active { ACCENT } else { TEXT_PRIMARY };
    let btn = egui::Button::new(RichText::new(label).color(text_color).size(13.0))
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(32.0, 28.0));
    ui.add(btn).on_hover_text(tooltip)
}

fn danger_icon_btn(ui: &mut egui::Ui, label: &str, tooltip: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).color(TEXT_PRIMARY).size(13.0))
        .fill(Color32::TRANSPARENT)
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(32.0, 28.0));
    let resp = ui.add(btn).on_hover_text(tooltip);
    if resp.hovered() {
        ui.painter().rect_filled(
            resp.rect,
            CornerRadius::same(6),
            DANGER_HOVER.linear_multiply(0.45),
        );
        ui.painter().text(
            resp.rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.0),
            Color32::WHITE,
        );
    }
    resp
}

fn floating_nav_button(ui: &mut egui::Ui, rect: Rect, glyph: &str, tooltip: &str) -> bool {
    let resp = ui.allocate_rect(rect, Sense::click()).on_hover_text(tooltip);
    let bg = if resp.hovered() {
        Color32::from_rgba_unmultiplied(48, 48, 48, 220)
    } else {
        Color32::from_rgba_unmultiplied(28, 28, 28, 120)
    };
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        Color32::from_rgba_unmultiplied(220, 220, 220, 180)
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(90, 90, 90, if resp.hovered() { 180 } else { 70 }),
        ),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(20.0),
        fg,
    );
    resp.clicked()
}

fn info_row(ui: &mut egui::Ui, key: &str, val: &str) {
    ui.label(RichText::new(key).color(TEXT_SECONDARY).size(11.5));
    ui.label(RichText::new(val).color(TEXT_PRIMARY).size(13.0));
    ui.add_space(8.0);
}

fn draw_checkerboard(painter: &egui::Painter, rect: Rect) {
    let cell = 12.0;
    let c1 = Color32::from_rgb(56, 56, 56);
    let c2 = Color32::from_rgb(76, 76, 76);
    painter.rect_filled(rect, CornerRadius::ZERO, c1);
    let mut y = rect.top();
    let mut row = 0usize;
    while y < rect.bottom() {
        let mut x = rect.left();
        let mut col = row % 2;
        while x < rect.right() {
            if col % 2 == 0 {
                let r = Rect::from_min_max(
                    Pos2::new(x, y),
                    Pos2::new((x + cell).min(rect.right()), (y + cell).min(rect.bottom())),
                );
                painter.rect_filled(r, CornerRadius::ZERO, c2);
            }
            x += cell;
            col += 1;
        }
        y += cell;
        row += 1;
    }
}

fn rotate_rgba(src: &image::RgbaImage, steps: u8) -> image::RgbaImage {
    match steps % 4 {
        0 => src.clone(),
        1 => image::imageops::rotate90(src),
        2 => image::imageops::rotate180(src),
        3 => image::imageops::rotate270(src),
        _ => src.clone(),
    }
}

pub fn initial_file_from_args() -> Option<PathBuf> {
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    resolve_initial_path(&raw_args)
}

fn resolve_initial_path(raw_args: &[std::ffi::OsString]) -> Option<PathBuf> {
    if raw_args.is_empty() {
        return None;
    }

    // 1. Check each argument directly (also stripping accidental surrounding quotes).
    for arg in raw_args {
        let s = arg.to_string_lossy();
        let trimmed = s.trim().trim_matches('"');
        if trimmed.is_empty() {
            continue;
        }
        let p = PathBuf::from(trimmed);
        if p.exists() && (p.is_file() || p.is_dir()) {
            return Some(media::normalize_path(p));
        }
    }

    // 2. Fallback: if a launcher/registry entry forgot quotes around `%1`,
    //    paths with spaces arrive split across multiple arguments.
    if raw_args.len() > 1 {
        let joined = raw_args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        let trimmed = joined.trim().trim_matches('"');
        let p = PathBuf::from(trimmed);
        if p.exists() && (p.is_file() || p.is_dir()) {
            return Some(media::normalize_path(p));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::fs;

    #[test]
    fn resolve_initial_path_handles_spaces_and_split_args() {
        let tmp = std::env::temp_dir().join("rusty_photos_arg_test_klasor");
        let _ = fs::create_dir_all(&tmp);
        let file = tmp.join("Ekran Görüntüsü 2026 şğıöüç.png");
        fs::write(&file, b"test").unwrap();

        // Single quoted-style argument
        let single = vec![file.as_os_str().to_os_string()];
        assert_eq!(resolve_initial_path(&single), Some(media::normalize_path(file.clone())));

        // Split arguments (simulating unquoted %1 in Windows registry)
        let split: Vec<OsString> = file
            .to_string_lossy()
            .split(' ')
            .map(OsString::from)
            .collect();
        assert_eq!(resolve_initial_path(&split), Some(media::normalize_path(file.clone())));

        let _ = fs::remove_file(&file);
        let _ = fs::remove_dir(&tmp);
    }

    #[test]
    fn resolve_initial_path_returns_none_for_missing() {
        let args = vec![OsString::from(r"C:\definitely\does\not\exist_12345.png")];
        assert_eq!(resolve_initial_path(&args), None);
    }
}

#[allow(dead_code)]
fn _unused(_p: &Path) {}
