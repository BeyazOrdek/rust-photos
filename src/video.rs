use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage};
use rodio::{buffer::SamplesBuffer, OutputStream, Sink};

use crate::media;

#[derive(Clone, Debug)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub src_width: usize,
    pub src_height: usize,
    pub play_width: usize,
    pub play_height: usize,
    pub duration: f64,
    pub fps: f64,
    pub has_audio: bool,
    pub codec: String,
    pub file_size: u64,
    pub format_name: String,
}

struct SharedState {
    latest_frame: Option<(u64, ColorImage)>,
    frame_seq: u64,
    position: f64,
    finished: bool,
    error: Option<String>,
}

struct StreamHandle {
    stop: Arc<AtomicBool>,
    video_child: Arc<Mutex<Option<Child>>>,
    audio_child: Arc<Mutex<Option<Child>>>,
    sink: Option<Arc<Sink>>,
}

impl StreamHandle {
    fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(sink) = &self.sink {
            sink.stop();
        }
        if let Ok(mut g) = self.video_child.lock() {
            if let Some(mut c) = g.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if let Ok(mut g) = self.audio_child.lock() {
            if let Some(mut c) = g.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

pub struct VideoPlayer {
    pub info: VideoInfo,
    shared: Arc<Mutex<SharedState>>,
    paused: Arc<AtomicBool>,
    stream: Option<StreamHandle>,
    _audio_stream: Option<OutputStream>,
    audio_handle: Option<rodio::OutputStreamHandle>,
    volume: f32,
    muted: bool,
    last_consumed_seq: u64,
    egui_ctx: egui::Context,
    ffmpeg_path: PathBuf,
}

impl VideoPlayer {
    pub fn open(path: &Path, ctx: egui::Context) -> Result<Self, String> {
        let ffmpeg_path = media::find_tool("ffmpeg")
            .ok_or_else(|| "Video oynatmak için ffmpeg bulunamadı.".to_string())?;
        let ffprobe_path = media::find_tool("ffprobe")
            .ok_or_else(|| "Video bilgisi okumak için ffprobe bulunamadı.".to_string())?;

        let info = probe_video(&ffprobe_path, path)?;

        let (_audio_stream, audio_handle) = match OutputStream::try_default() {
            Ok((s, h)) => (Some(s), Some(h)),
            Err(_) => (None, None),
        };

        let shared = Arc::new(Mutex::new(SharedState {
            latest_frame: None,
            frame_seq: 0,
            position: 0.0,
            finished: false,
            error: None,
        }));

        let mut player = Self {
            info,
            shared,
            paused: Arc::new(AtomicBool::new(false)),
            stream: None,
            _audio_stream,
            audio_handle,
            volume: 1.0,
            muted: false,
            last_consumed_seq: 0,
            egui_ctx: ctx,
            ffmpeg_path,
        };

        player.start_stream(0.0);
        Ok(player)
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn position(&self) -> f64 {
        self.shared
            .lock()
            .map(|s| s.position)
            .unwrap_or(0.0)
            .clamp(0.0, self.info.duration.max(0.0))
    }

    pub fn is_finished(&self) -> bool {
        self.shared.lock().map(|s| s.finished).unwrap_or(false)
    }

    pub fn error(&self) -> Option<String> {
        self.shared.lock().ok().and_then(|s| s.error.clone())
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_volume(&mut self, vol: f32) {
        self.volume = vol.clamp(0.0, 1.5);
        self.apply_volume();
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_volume();
    }

    fn apply_volume(&self) {
        if let Some(stream) = &self.stream {
            if let Some(sink) = &stream.sink {
                let effective = if self.muted { 0.0 } else { self.volume };
                sink.set_volume(effective);
            }
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.is_finished() {
            self.seek(0.0);
            self.set_paused(false);
            return;
        }
        let next = !self.is_paused();
        self.set_paused(next);
    }

    pub fn set_paused(&mut self, pause: bool) {
        self.paused.store(pause, Ordering::SeqCst);
        if let Some(stream) = &self.stream {
            if let Some(sink) = &stream.sink {
                if pause {
                    sink.pause();
                } else {
                    sink.play();
                }
            }
        }
        self.egui_ctx.request_repaint();
    }

    pub fn seek(&mut self, secs: f64) {
        let target = secs.clamp(0.0, self.info.duration.max(0.0));
        let was_paused = self.is_paused();
        self.start_stream(target);
        if was_paused {
            self.set_paused(true);
        } else {
            self.set_paused(false);
        }
    }

    pub fn take_new_frame(&mut self) -> Option<ColorImage> {
        let mut guard = self.shared.lock().ok()?;
        if let Some((seq, img)) = guard.latest_frame.take() {
            if seq > self.last_consumed_seq {
                self.last_consumed_seq = seq;
                return Some(img);
            }
        }
        None
    }

    fn start_stream(&mut self, start_secs: f64) {
        if let Some(old) = self.stream.take() {
            old.shutdown();
        }

        if let Ok(mut s) = self.shared.lock() {
            s.position = start_secs;
            s.finished = false;
            s.error = None;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let video_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let audio_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let sink = if self.info.has_audio {
            self.audio_handle.as_ref().and_then(|h| {
                Sink::try_new(h).ok().map(|s| {
                    let eff = if self.muted { 0.0 } else { self.volume };
                    s.set_volume(eff);
                    if self.is_paused() {
                        s.pause();
                    }
                    Arc::new(s)
                })
            })
        } else {
            None
        };

        // Video decoding thread
        {
            let ffmpeg = self.ffmpeg_path.clone();
            let path = self.info.path.clone();
            let w = self.info.play_width;
            let h = self.info.play_height;
            let fps = self.info.fps.max(1.0);
            let shared = self.shared.clone();
            let stop_v = stop.clone();
            let paused_v = self.paused.clone();
            let child_slot = video_child.clone();
            let ctx = self.egui_ctx.clone();

            thread::spawn(move || {
                let mut cmd = media::quiet_command(&ffmpeg);
                cmd.args(["-v", "error", "-ss", &format!("{start_secs:.3}"), "-i"])
                    .arg(&path)
                    .args([
                        "-an",
                        "-vf",
                        &format!("scale={w}:{h}"),
                        "-pix_fmt",
                        "rgba",
                        "-f",
                        "rawvideo",
                        "-",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());

                let mut child = match cmd.spawn() {
                    Ok(c) => c,
                    Err(e) => {
                        if let Ok(mut s) = shared.lock() {
                            s.error = Some(format!("Video başlatılamadı: {e}"));
                        }
                        ctx.request_repaint();
                        return;
                    }
                };

                let Some(mut stdout) = child.stdout.take() else {
                    return;
                };
                if let Ok(mut slot) = child_slot.lock() {
                    *slot = Some(child);
                }

                let frame_bytes = w * h * 4;
                let mut buf = vec![0u8; frame_bytes];
                let frame_dur = Duration::from_secs_f64(1.0 / fps);
                let mut frame_idx: u64 = 0;
                let mut clock_origin = Instant::now();
                let mut paused_accum = Duration::ZERO;
                let mut pause_started: Option<Instant> = None;

                while !stop_v.load(Ordering::Relaxed) {
                    if paused_v.load(Ordering::Relaxed) && frame_idx > 0 {
                        if pause_started.is_none() {
                            pause_started = Some(Instant::now());
                        }
                        thread::sleep(Duration::from_millis(20));
                        continue;
                    } else if let Some(ps) = pause_started.take() {
                        paused_accum += ps.elapsed();
                    }

                    if let Err(_) = stdout.read_exact(&mut buf) {
                        if !stop_v.load(Ordering::Relaxed) {
                            if let Ok(mut s) = shared.lock() {
                                if frame_idx == 0 {
                                    s.error = Some("Video karesi çözümlenemedi.".to_string());
                                }
                                s.finished = true;
                            }
                            ctx.request_repaint();
                        }
                        break;
                    }

                    // Frame pacing against wall clock
                    if frame_idx > 0 {
                        let target = frame_dur.mul_f64(frame_idx as f64);
                        let elapsed = clock_origin.elapsed().saturating_sub(paused_accum);
                        if target > elapsed {
                            let sleep_dur = target - elapsed;
                            if sleep_dur > Duration::from_millis(1) {
                                thread::sleep(sleep_dur.min(Duration::from_millis(40)));
                            }
                        }
                    } else {
                        clock_origin = Instant::now();
                    }

                    let color_image = ColorImage::from_rgba_unmultiplied([w, h], &buf);
                    if let Ok(mut s) = shared.lock() {
                        s.frame_seq += 1;
                        let seq = s.frame_seq;
                        s.latest_frame = Some((seq, color_image));
                        s.position = start_secs + (frame_idx as f64 / fps);
                    }
                    ctx.request_repaint();
                    frame_idx += 1;
                }

                if let Ok(mut slot) = child_slot.lock() {
                    if let Some(mut c) = slot.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
            });
        }

        // Audio decoding thread
        if let Some(sink_arc) = sink.clone() {
            let ffmpeg = self.ffmpeg_path.clone();
            let path = self.info.path.clone();
            let stop_a = stop.clone();
            let child_slot = audio_child.clone();

            thread::spawn(move || {
                let sample_rate = 48_000u32;
                let channels = 2u16;
                let mut cmd = media::quiet_command(&ffmpeg);
                cmd.args(["-v", "error", "-ss", &format!("{start_secs:.3}"), "-i"])
                    .arg(&path)
                    .args([
                        "-vn",
                        "-f",
                        "s16le",
                        "-acodec",
                        "pcm_s16le",
                        "-ar",
                        &sample_rate.to_string(),
                        "-ac",
                        &channels.to_string(),
                        "-",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());

                let mut child = match cmd.spawn() {
                    Ok(c) => c,
                    Err(_) => return,
                };
                let Some(mut stdout) = child.stdout.take() else {
                    return;
                };
                if let Ok(mut slot) = child_slot.lock() {
                    *slot = Some(child);
                }

                // ~100ms chunks of stereo s16le
                let samples_per_chunk = (sample_rate as usize / 10) * channels as usize;
                let mut raw = vec![0u8; samples_per_chunk * 2];

                while !stop_a.load(Ordering::Relaxed) {
                    while sink_arc.len() >= 6 && !stop_a.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(20));
                    }
                    if stop_a.load(Ordering::Relaxed) {
                        break;
                    }

                    let mut filled = 0usize;
                    while filled < raw.len() {
                        match stdout.read(&mut raw[filled..]) {
                            Ok(0) => break,
                            Ok(n) => filled += n,
                            Err(_) => {
                                filled = 0;
                                break;
                            }
                        }
                    }
                    if filled < 4 {
                        break;
                    }
                    let usable = filled - (filled % 4);
                    let mut samples = Vec::with_capacity(usable / 2);
                    for pair in raw[..usable].chunks_exact(2) {
                        samples.push(i16::from_le_bytes([pair[0], pair[1]]));
                    }
                    sink_arc.append(SamplesBuffer::new(channels, sample_rate, samples));
                }

                if let Ok(mut slot) = child_slot.lock() {
                    if let Some(mut c) = slot.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
            });
        }

        self.stream = Some(StreamHandle {
            stop,
            video_child,
            audio_child,
            sink,
        });
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.shutdown();
        }
    }
}

fn probe_video(ffprobe: &Path, path: &Path) -> Result<VideoInfo, String> {
    let output = media::quiet_command(ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffprobe çalıştırılamadı: {e}"))?;

    if !output.status.success() {
        return Err("Video dosyası okunamadı.".to_string());
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Video bilgisi çözümlenemedi: {e}"))?;

    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let vstream = streams
        .iter()
        .find(|s| s["codec_type"].as_str() == Some("video"))
        .ok_or_else(|| "Dosyada video akışı bulunamadı.".to_string())?;
    let has_audio = streams
        .iter()
        .any(|s| s["codec_type"].as_str() == Some("audio"));

    let src_width = vstream["width"].as_u64().unwrap_or(640) as usize;
    let src_height = vstream["height"].as_u64().unwrap_or(360) as usize;

    // Cap inline decode width at 1920 for smooth 60fps software pipe playback.
    let (play_width, play_height) = if src_width > 1920 {
        let scale = 1920.0 / src_width as f64;
        let nw = 1920usize;
        let nh = ((src_height as f64 * scale).round() as usize).max(2) & !1;
        (nw, nh)
    } else {
        (src_width.max(2) & !1, src_height.max(2) & !1)
    };

    let fps_str = vstream["avg_frame_rate"]
        .as_str()
        .or_else(|| vstream["r_frame_rate"].as_str())
        .unwrap_or("30/1");
    let fps = parse_fps(fps_str);

    let duration = json["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            vstream["duration"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
        })
        .unwrap_or(0.0);

    let codec = vstream["codec_name"]
        .as_str()
        .unwrap_or("video")
        .to_ascii_uppercase();

    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let format_name = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "VIDEO".to_string());

    Ok(VideoInfo {
        path: path.to_path_buf(),
        src_width,
        src_height,
        play_width,
        play_height,
        duration,
        fps,
        has_audio,
        codec,
        file_size,
        format_name,
    })
}

fn parse_fps(s: &str) -> f64 {
    if let Some((num, den)) = s.split_once('/') {
        let n = num.parse::<f64>().unwrap_or(30.0);
        let d = den.parse::<f64>().unwrap_or(1.0);
        if d > 0.0 && n > 0.0 {
            return (n / d).clamp(1.0, 120.0);
        }
    }
    30.0
}
