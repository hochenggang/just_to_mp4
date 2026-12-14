//! 生成编码参数、驱动 ffmpeg 子进程、上报进度。
//!
//! 策略（对应需求文档第 6 节）：
//! - 视频：libx264，CRF 22 + `maxrate = 1.3 × 源视频码率`，`bufsize = 5 × maxrate`
//! - 音频：aac，码率取源音频码率，探测不到用 192k
//! - 像素格式 yuv420p，不加缩放滤镜（只有源分辨率是奇数时补 1px，因为 yuv420p 要求偶数）
//! - `+faststart`，先写 `.part` 再改名

use crate::output;
use crate::probe::{self, MediaInfo};
use async_channel::Sender;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

/// CRF 质量档位。22 在视觉无损与体积之间比较平衡。
pub const CRF: u32 = 22;
/// maxrate 相对源视频码率的倍数。
pub const MAXRATE_FACTOR: f64 = 1.3;
/// bufsize 相对 maxrate 的倍数。
pub const BUF_FACTOR: u64 = 5;
/// 源音频码率探测失败时的默认值（kbps）。
pub const DEFAULT_AUDIO_KBPS: u64 = 192;
/// 音频码率上限（kbps）。源是无压缩 PCM 时码率能到 700–1500k，按原值编 AAC 没有意义。
pub const MAX_AUDIO_KBPS: u64 = 320;

#[derive(Debug, Clone)]
pub enum JobEvent {
    /// 正在分析源文件。
    Analyzing,
    /// 分析完成，开始转码。
    Started {
        info: MediaInfo,
        out: PathBuf,
    },
    /// 转码进度。`percent` 为 0–100，`speed` 为 ffmpeg 报告的倍速。
    Progress {
        percent: f32,
        speed: f32,
    },
    Done {
        out: PathBuf,
        size: u64,
        elapsed_secs: f64,
    },
    Cancelled,
    Failed {
        message: String,
    },
}

#[derive(Debug)]
pub enum RunError {
    Cancelled,
    Message(String),
}

/// 组装 ffmpeg 参数。抽成纯函数便于单元测试。
pub fn build_args(info: &MediaInfo, part: &Path) -> Vec<String> {
    let src = info.path.to_string_lossy().to_string();
    let dst = part.to_string_lossy().to_string();

    let maxrate_kbps = (((info.video_bitrate as f64) * MAXRATE_FACTOR) as u64 / 1000).max(200);
    let bufsize_kbps = maxrate_kbps * BUF_FACTOR;
    let audio_kbps = info
        .audio_bitrate
        .map(|bps| (bps / 1000).clamp(64, MAX_AUDIO_KBPS))
        .unwrap_or(DEFAULT_AUDIO_KBPS);

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-i".into(),
        src,
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "0:a:0?".into(),
        "-map_metadata".into(),
        "0".into(),
        // 字幕/数据轨在 MP4 里兼容性差，直接丢掉
        "-sn".into(),
        "-dn".into(),
    ];

    // yuv420p 要求宽高为偶数；源视频是奇数时才补 1px，其余情况不缩放。
    if !info.width.is_multiple_of(2) || !info.height.is_multiple_of(2) {
        args.push("-vf".into());
        args.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }

    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "medium".into(),
        "-crf".into(),
        CRF.to_string(),
        "-maxrate".into(),
        format!("{maxrate_kbps}k"),
        "-bufsize".into(),
        format!("{bufsize_kbps}k"),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        format!("{audio_kbps}k"),
        "-movflags".into(),
        "+faststart".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-f".into(),
        "mp4".into(),
        dst,
    ]);

    args
}

/// 同步执行一次转码，产物写入 `part`。`on_progress(percent, speed)` 会被高频调用。
pub fn run_to_part(
    ffmpeg: &Path,
    info: &MediaInfo,
    part: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(f32, f32),
) -> Result<(), RunError> {
    let mut child = Command::new(ffmpeg)
        .args(build_args(info, part))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RunError::Message(format!("无法启动 ffmpeg：{e}")))?;

    // stderr 单独接管，避免管道写满把 ffmpeg 卡死；只保留尾部用于报错。
    let stderr_tail = child.stderr.take().map(|stderr| {
        thread::spawn(move || {
            let mut tail: Vec<String> = Vec::new();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                tail.push(line);
                if tail.len() > 40 {
                    tail.remove(0);
                }
            }
            tail
        })
    });

    let mut percent = 0.0f32;
    if let Some(stdout) = child.stdout.take() {
        let duration = info.duration_secs.max(0.001);
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "out_time_us" | "out_time_ms" => {
                    if let Ok(micros) = value.trim().parse::<f64>() {
                        percent =
                            (((micros / 1_000_000.0) / duration * 100.0) as f32).clamp(0.0, 99.9);
                    }
                }
                "speed" => {
                    let speed = value
                        .trim()
                        .trim_end_matches('x')
                        .parse::<f32>()
                        .unwrap_or(0.0);
                    on_progress(percent, speed);
                }
                _ => {}
            }
        }
    }

    if cancel.load(Ordering::SeqCst) {
        let _ = child.kill();
    }
    let status = child.wait();
    let stderr_tail = stderr_tail
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    if cancel.load(Ordering::SeqCst) {
        return Err(RunError::Cancelled);
    }

    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            let tail = stderr_tail
                .iter()
                .rev()
                .find(|line| {
                    let lower = line.to_lowercase();
                    lower.contains("error") || lower.contains("invalid") || lower.contains("denied")
                })
                .or_else(|| stderr_tail.last())
                .cloned()
                .unwrap_or_default();
            let tail = tail.trim().trim_start_matches("Conversion failed!");
            Err(RunError::Message(if tail.is_empty() {
                format!("ffmpeg 退出码 {}", status.code().unwrap_or(-1))
            } else {
                format!("转码失败：{}", tail.trim())
            }))
        }
        Err(e) => Err(RunError::Message(format!("等待 ffmpeg 结束时出错：{e}"))),
    }
}

/// 在后台线程跑完整任务：探测 → 转码 → 改名。返回取消令牌。
pub fn spawn_job(ffmpeg: PathBuf, src: PathBuf, tx: Sender<JobEvent>) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let token = cancel.clone();

    thread::spawn(move || {
        let _ = tx.send_blocking(JobEvent::Analyzing);

        let info = match probe::probe(&ffmpeg, &src) {
            Ok(info) => info,
            Err(message) => {
                let _ = tx.send_blocking(JobEvent::Failed { message });
                return;
            }
        };
        if cancel.load(Ordering::SeqCst) {
            let _ = tx.send_blocking(JobEvent::Cancelled);
            return;
        }

        let out = output::plan_output(&src);
        let part = output::part_path(&out);
        let _ = tx.send_blocking(JobEvent::Started {
            info: info.clone(),
            out: out.clone(),
        });

        let started = Instant::now();
        let progress_tx = tx.clone();
        let mut last_sent = -1.0f32;
        let result = run_to_part(&ffmpeg, &info, &part, &cancel, |percent, speed| {
            if percent < 0.0 {
                return;
            }
            if (percent - last_sent).abs() >= 0.5 || percent >= 99.0 {
                last_sent = percent;
                let _ = progress_tx.send_blocking(JobEvent::Progress { percent, speed });
            }
        });

        match result {
            Ok(()) => {
                if cancel.load(Ordering::SeqCst) {
                    let _ = std::fs::remove_file(&part);
                    let _ = tx.send_blocking(JobEvent::Cancelled);
                    return;
                }
                let size = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                if size == 0 {
                    let _ = std::fs::remove_file(&part);
                    let _ = tx.send_blocking(JobEvent::Failed {
                        message: "转码结束但输出文件为空，可能是源文件损坏".to_string(),
                    });
                    return;
                }
                if let Err(e) = std::fs::rename(&part, &out) {
                    let _ = std::fs::remove_file(&part);
                    let _ = tx.send_blocking(JobEvent::Failed {
                        message: format!("无法写入输出文件：{e}"),
                    });
                    return;
                }
                let _ = tx.send_blocking(JobEvent::Done {
                    out,
                    size,
                    elapsed_secs: started.elapsed().as_secs_f64(),
                });
            }
            Err(RunError::Cancelled) => {
                let _ = std::fs::remove_file(&part);
                let _ = tx.send_blocking(JobEvent::Cancelled);
            }
            Err(RunError::Message(message)) => {
                let _ = std::fs::remove_file(&part);
                let _ = tx.send_blocking(JobEvent::Failed { message });
            }
        }
    });

    token
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::MediaInfo;
    use std::path::PathBuf;

    fn info(width: u32, height: u32, video_bitrate: u64, audio: Option<u64>) -> MediaInfo {
        MediaInfo {
            path: PathBuf::from("C:/videos/in.mkv"),
            width,
            height,
            duration_secs: 10.0,
            video_codec: "hevc".into(),
            video_bitrate,
            audio_bitrate: audio,
            has_audio: audio.is_some(),
            video_bitrate_estimated: false,
        }
    }

    fn arg_value<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .map(|s| s.as_str())
    }

    #[test]
    fn keeps_resolution_and_builds_expected_args() {
        let args = build_args(
            &info(1920, 1080, 6_000_000, Some(192_000)),
            Path::new("out.mp4.part"),
        );
        assert_eq!(arg_value(&args, "-c:v"), Some("libx264"));
        assert_eq!(arg_value(&args, "-c:a"), Some("aac"));
        assert_eq!(arg_value(&args, "-pix_fmt"), Some("yuv420p"));
        assert_eq!(arg_value(&args, "-crf"), Some("22"));
        // 1.3 × 6 Mbps = 7.8 Mbps
        assert_eq!(arg_value(&args, "-maxrate"), Some("7800k"));
        assert_eq!(arg_value(&args, "-bufsize"), Some("39000k"));
        assert_eq!(arg_value(&args, "-b:a"), Some("192k"));
        assert_eq!(arg_value(&args, "-movflags"), Some("+faststart"));
        // 偶数分辨率不加缩放滤镜
        assert!(arg_value(&args, "-vf").is_none());
    }

    #[test]
    fn pads_odd_resolution_only() {
        let args = build_args(&info(1281, 721, 1_000_000, None), Path::new("out.mp4.part"));
        assert_eq!(
            arg_value(&args, "-vf"),
            Some("scale=trunc(iw/2)*2:trunc(ih/2)*2")
        );
        // 探测不到音频码率时用默认值
        assert_eq!(arg_value(&args, "-b:a"), Some("192k"));
    }

    #[test]
    fn caps_audio_bitrate_for_uncompressed_sources() {
        // PCM 705k 这种无压缩音轨，按原码率编 AAC 没有意义，压到上限
        let args = build_args(
            &info(1280, 720, 2_000_000, Some(705_000)),
            Path::new("o.part"),
        );
        assert_eq!(arg_value(&args, "-b:a"), Some("320k"));
    }
}
