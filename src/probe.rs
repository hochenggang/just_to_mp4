//! 解析源视频信息。
//!
//! 只依赖 `ffmpeg -i` 的 stderr 输出，不额外内嵌 ffprobe：
//! ```text
//! Duration: 00:00:12.35, start: 0.000000, bitrate: 4321 kb/s
//!   Stream #0:0: Video: h264 (High), yuv420p, 1920x1080, 5678 kb/s, 30 fps
//!   Stream #0:1: Audio: aac, 44100 Hz, stereo, fltp, 192 kb/s
//! ```

use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

/// 源视频的转码相关参数。
#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub video_codec: String,
    /// 视频码率（bps）。探测不到时按「文件大小 ÷ 时长」估算。
    pub video_bitrate: u64,
    pub audio_bitrate: Option<u64>,
    pub has_audio: bool,
    /// 视频码率是否为估算值（界面提示用）。
    pub video_bitrate_estimated: bool,
}

impl MediaInfo {
    /// 界面显示的简要参数，例如 `1920×1080 · 12.4s · 5.6 Mbps`。
    pub fn summary(&self) -> String {
        format!(
            "{}×{} · {:.1}s · {}{}",
            self.width,
            self.height,
            self.duration_secs,
            human_bitrate(self.video_bitrate),
            if self.video_bitrate_estimated {
                "（估算）"
            } else {
                ""
            }
        )
    }
}

fn human_bitrate(bps: u64) -> String {
    if bps >= 1_000_000 {
        format!("{:.1} Mbps", bps as f64 / 1_000_000.0)
    } else {
        format!("{} kbps", bps / 1000)
    }
}

fn re_duration() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").unwrap())
}

fn re_resolution() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{2,5})x(\d{2,5})").unwrap())
}

fn re_stream_bitrate() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d+)\s*kb/s").unwrap())
}

fn re_container_bitrate() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"bitrate:\s*(\d+)\s*kb/s").unwrap())
}

/// 探测源视频。失败时返回可直接展示给用户的中文错误。
pub fn probe(ffmpeg: &Path, src: &Path) -> Result<MediaInfo, String> {
    let meta = std::fs::metadata(src).map_err(|_| "文件不存在或无法访问".to_string())?;
    if meta.is_dir() {
        return Err("这是一个文件夹，请拖入视频文件".to_string());
    }
    if meta.len() == 0 {
        return Err("文件是空的，无法转码".to_string());
    }

    let out = crate::proc::command(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(src)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("无法启动 ffmpeg：{e}"))?;

    let text = String::from_utf8_lossy(&out.stderr);
    parse_report(&text, src, meta.len())
}

/// 从 `ffmpeg -i` 的输出里抽出参数。抽不出来就返回用户能看懂的错误。
pub fn parse_report(text: &str, src: &Path, file_size: u64) -> Result<MediaInfo, String> {
    let duration_secs = re_duration().captures(text).and_then(|c| {
        let h: f64 = c[1].parse().ok()?;
        let m: f64 = c[2].parse().ok()?;
        let s: f64 = c[3].parse().ok()?;
        Some(h * 3600.0 + m * 60.0 + s)
    });

    let mut video_codec: Option<String> = None;
    let mut resolution: Option<(u32, u32)> = None;
    let mut stream_video_bitrate: Option<u64> = None;
    let mut has_audio = false;
    let mut audio_bitrate: Option<u64> = None;

    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with("Stream #") {
            continue;
        }
        if let Some(idx) = line.find("Video: ") {
            if video_codec.is_none() {
                let rest = &line[idx + "Video: ".len()..];
                let name = rest
                    .split([',', ' ', '('])
                    .find(|s| !s.is_empty())
                    .unwrap_or("unknown");
                video_codec = Some(name.to_string());
                if let Some(c) = re_resolution().captures(line) {
                    let w = c[1].parse::<u32>().unwrap_or(0);
                    let h = c[2].parse::<u32>().unwrap_or(0);
                    if w > 0 && h > 0 {
                        resolution = Some((w, h));
                    }
                }
                stream_video_bitrate = re_stream_bitrate()
                    .captures(line)
                    .and_then(|c| c[1].parse::<u64>().ok())
                    .map(|kbps| kbps * 1000);
            }
        } else if line.contains("Audio: ") && !has_audio {
            has_audio = true;
            audio_bitrate = re_stream_bitrate()
                .captures(line)
                .and_then(|c| c[1].parse::<u64>().ok())
                .map(|kbps| kbps * 1000);
        }
    }

    let (width, height) = resolution.ok_or_else(|| {
        if text.contains("Invalid data found when processing input") {
            "这不是有效的视频文件，或格式不受支持".to_string()
        } else {
            "没有检测到视频画面，可能不是视频文件".to_string()
        }
    })?;

    let duration_secs = duration_secs.unwrap_or(0.0);
    if duration_secs <= 0.0 {
        return Err("无法读取视频时长，文件可能已损坏".to_string());
    }

    let mut estimated = false;
    let video_bitrate = match stream_video_bitrate {
        Some(bps) => bps,
        None => {
            estimated = true;
            let total = (file_size as f64 * 8.0 / duration_secs) as u64;
            let audio_part = audio_bitrate.unwrap_or(0);
            total.saturating_sub(audio_part).max(100_000)
        }
    };

    Ok(MediaInfo {
        path: src.to_path_buf(),
        width,
        height,
        duration_secs,
        video_codec: video_codec.unwrap_or_else(|| "unknown".to_string()),
        video_bitrate,
        audio_bitrate,
        has_audio,
        video_bitrate_estimated: estimated,
    })
}

/// 仅供测试与日志：容器总码率（bps），解析不到时为 None。
pub fn container_bitrate(text: &str) -> Option<u64> {
    re_container_bitrate()
        .captures(text)
        .and_then(|c| c[1].parse::<u64>().ok())
        .map(|kbps| kbps * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const SAMPLE: &str = r#"
Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'C:\videos\demo.mp4':
  Metadata:
    major_brand     : isom
  Duration: 00:00:12.35, start: 0.000000, bitrate: 4321 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p, 1920x1080 [SAR 1:1 DAR 16:9], 5678 kb/s, 30 fps, 30 tbr
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp, 192 kb/s
"#;

    #[test]
    fn parses_normal_report() {
        let info = parse_report(SAMPLE, Path::new("demo.mp4"), 1024).unwrap();
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.duration_secs - 12.35).abs() < 0.001);
        assert_eq!(info.video_codec, "h264");
        assert_eq!(info.video_bitrate, 5_678_000);
        assert_eq!(info.audio_bitrate, Some(192_000));
        assert!(info.has_audio);
        assert!(!info.video_bitrate_estimated);
        assert_eq!(container_bitrate(SAMPLE), Some(4_321_000));
    }

    #[test]
    fn falls_back_to_size_estimate_without_stream_bitrate() {
        let text = r#"
  Duration: 00:00:10.00, start: 0.000000, bitrate: 4000 kb/s
  Stream #0:0: Video: hevc (Main), yuv420p(tv), 1280x720, 30 fps
  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo, fltp, 128 kb/s
"#;
        let info = parse_report(text, Path::new("demo.mkv"), 5_000_000).unwrap();
        assert!(info.video_bitrate_estimated);
        // 5MB * 8 / 10s = 4_000_000，再扣掉 128k 音频
        assert_eq!(info.video_bitrate, 4_000_000 - 128_000);
    }

    #[test]
    fn rejects_non_video() {
        let text = "x.mp4: Invalid data found when processing input";
        let err = parse_report(text, Path::new("x.mp4"), 100).unwrap_err();
        assert!(err.contains("不受支持"));
    }

    #[test]
    fn rejects_missing_duration() {
        let text = "  Stream #0:0: Video: h264, 640x480\n";
        assert!(parse_report(text, Path::new("x.mp4"), 100).is_err());
    }
}
