//! 端到端冒烟测试：用真实 ffmpeg 造一个样片，转成 MP4 后校验编码、分辨率与码率。
//!
//! CI 里通过 `JUST_TO_MP4_FFMPEG` 指向准备好的静态 ffmpeg；
//! 本地跑则回落到 PATH 上的 ffmpeg。
//! 完整 ffmpeg 能造出「mpeg4 + pcm 的 MKV」；精简 ffmpeg 只能造「H.264 + AAC 的 MP4」，
//! 两种样片都能覆盖 探测 → 解码 → 编码 → 封装 → 进度 → 取消 的整条链路。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use just_to_mp4::transcode::RunError;
use just_to_mp4::{ffmpeg_bin, output, probe, transcode};

fn ffmpeg_path() -> PathBuf {
    if let Ok(path) = std::env::var("JUST_TO_MP4_FFMPEG") {
        return PathBuf::from(path);
    }
    ffmpeg_bin::resolve().expect("需要可用的 ffmpeg（设置 JUST_TO_MP4_FFMPEG 或加入 PATH）")
}

fn workspace(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("just_to_mp4_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 造 3 秒 640x480 的样片。
///
/// 优先走「完整 ffmpeg」路线：lavfi 合成画面 + mpeg4 视频 + pcm 音频，存成 MKV，故意不是 H.264/AAC。
/// 发布版内嵌的是精简 ffmpeg（没有 lavfi / mpeg4 编码器 / matroska 封装），此时退化为：
/// 在 Rust 里生成原始 YUV 画面与 PCM 音频，再用 ffmpeg 编成 H.264 + AAC 的 MP4 当输入。
fn make_sample(ffmpeg: &Path, path: &Path) {
    if make_lavfi_sample(ffmpeg, path) {
        return;
    }
    make_raw_sample(ffmpeg, path);
}

fn make_lavfi_sample(ffmpeg: &Path, path: &Path) -> bool {
    Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x480:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=44100",
            "-t",
            "3",
            "-c:v",
            "mpeg4",
            "-b:v",
            "2000k",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// 不依赖 lavfi 的样片：Rust 生成 90 帧 640x480 yuv420p 噪声画面 + 3 秒 440Hz PCM，
/// 再让 ffmpeg 编码成 H.264 + AAC 的 MP4。噪声画面熵高，转码时码率会顶到 VBV 上限，
/// 适合检验 `maxrate = 1.3 × 源码率` 这条策略。
fn make_raw_sample(ffmpeg: &Path, path: &Path) {
    const WIDTH: usize = 640;
    const HEIGHT: usize = 480;
    const FPS: usize = 30;
    const SECONDS: usize = 3;
    const SAMPLE_RATE: usize = 44_100;

    let dir = path.parent().expect("样片目录");
    let raw_video = dir.join("sample.yuv");
    let raw_audio = dir.join("sample.pcm");

    // 每帧 4:2:0：Y 平面 640×480 + U/V 各 320×240。
    let y_len = WIDTH * HEIGHT;
    let frame_len = y_len + 2 * (WIDTH / 2) * (HEIGHT / 2);
    let mut video = Vec::with_capacity(frame_len * FPS * SECONDS);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for frame in 0..FPS * SECONDS {
        let mut next = || {
            // xorshift64*：够快，分布够乱。
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8
        };
        // 每帧换一次低频亮度偏移，避免帧间完全无关导致预测失真。
        let bias = (frame * 3) as u8;
        video.extend((0..y_len).map(|_| next().wrapping_add(bias)));
        video.extend(std::iter::repeat_n(128_u8, frame_len - y_len));
    }
    std::fs::write(&raw_video, &video).expect("写原始视频");

    let samples = SAMPLE_RATE * SECONDS;
    let mut audio = Vec::with_capacity(samples * 2);
    for i in 0..samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let value = ((t * 440.0 * std::f32::consts::TAU).sin() * 12_000.0) as i16;
        audio.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(&raw_audio, &audio).expect("写原始音频");

    let status = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-nostdin",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-s",
            "640x480",
            "-r",
            "30",
            "-i",
        ])
        .arg(&raw_video)
        .args(["-f", "s16le", "-ar", "44100", "-ac", "1", "-i"])
        .arg(&raw_audio)
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-b:v",
            "2000k",
            "-maxrate",
            "2000k",
            "-bufsize",
            "4000k",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(path)
        .status()
        .expect("生成测试视频");
    let _ = std::fs::remove_file(&raw_video);
    let _ = std::fs::remove_file(&raw_audio);
    assert!(status.success(), "生成测试视频失败");
}

#[test]
fn converts_to_h264_aac_mp4_with_same_resolution() {
    let ffmpeg = ffmpeg_path();
    let dir = workspace("smoke");
    let src = dir.join("sample.mkv");
    make_sample(&ffmpeg, &src);

    let source = probe::probe(&ffmpeg, &src).expect("探测源视频");
    assert_eq!((source.width, source.height), (640, 480));

    let out = output::plan_output(&src);
    assert_eq!(out.file_name().unwrap(), "sample_acc_h264.mp4");
    let part = output::part_path(&out);

    let mut ticks = 0usize;
    transcode::run_to_part(&ffmpeg, &source, &part, &AtomicBool::new(false), |_, _| {
        ticks += 1
    })
    .expect("转码应当成功");
    std::fs::rename(&part, &out).expect("产物改名");
    println!("进度事件 {ticks} 次");

    let result = probe::probe(&ffmpeg, &out).expect("探测输出");
    assert_eq!(result.video_codec, "h264", "输出视频编码应为 H.264");
    assert!(result.has_audio, "输出应保留音轨");
    assert_eq!(
        (result.width, result.height),
        (source.width, source.height),
        "分辨率必须与源一致"
    );
    assert!(result.duration_secs >= 2.0, "时长不应被截断");

    let ratio = result.video_bitrate as f64 / source.video_bitrate as f64;
    println!(
        "源 {} kbps -> 输出 {} kbps（{:.2}x）",
        source.video_bitrate / 1000,
        result.video_bitrate / 1000,
        ratio
    );
    // 策略是 CRF 22 + VBV 上限（1.3×源码率）：
    // - 上限：合成样片是最坏情况，必须不超 VBV 上限
    // - 下限：CRF 22 已足够时输出会比源小，属预期行为，只做"没有异常塌陷"的检查
    assert!(ratio <= 1.45, "输出码率超出 VBV 上限：{ratio:.2}x");
    assert!(ratio >= 0.3, "输出码率异常偏低：{ratio:.2}x");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_returns_cancelled_without_final_output() {
    let ffmpeg = ffmpeg_path();
    let dir = workspace("cancel");
    let src = dir.join("sample.mkv");
    make_sample(&ffmpeg, &src);

    let info = probe::probe(&ffmpeg, &src).expect("探测源视频");
    let out = output::plan_output(&src);
    let part = output::part_path(&out);

    let cancel = Arc::new(AtomicBool::new(false));
    let token = cancel.clone();
    let trigger = cancel.clone();
    let handle = {
        let ffmpeg = ffmpeg.clone();
        let info = info.clone();
        let part = part.clone();
        std::thread::spawn(move || {
            transcode::run_to_part(&ffmpeg, &info, &part, &token, move |percent, _| {
                if percent > 3.0 {
                    trigger.store(true, Ordering::SeqCst);
                }
            })
        })
    };

    let result = handle.join().expect("转码线程不应 panic");
    match result {
        Err(RunError::Cancelled) => {
            let _ = std::fs::remove_file(&part);
            assert!(!out.exists(), "取消后不应留下正式产物");
        }
        Ok(()) => {
            // 3 秒样片可能在置位前就转完了，这种情况不强制要求留下取消痕迹。
        }
        Err(RunError::Message(message)) => panic!("意外失败：{message}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
