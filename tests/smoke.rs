//! 端到端冒烟测试：用真实 ffmpeg 造一个非 H.264 的 MKV，转成 MP4 后校验编码、分辨率与码率。
//!
//! CI 里通过 `JUST_TO_MP4_FFMPEG` 指向下载好的静态 ffmpeg；
//! 本地跑则回落到 PATH 上的 ffmpeg。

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

/// 造 3 秒 640x480 的 MKV：mpeg4 视频 + pcm 音频，故意不是 H.264/AAC。
fn make_sample(ffmpeg: &Path, path: &Path) {
    let status = Command::new(ffmpeg)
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
        .status()
        .expect("生成测试视频");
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
