//! 输出文件命名与防覆盖。
//!
//! 规则：`{原文件名}_acc_h264.mp4`，同名已存在则追加 `_1`、`_2`……

use std::path::{Path, PathBuf};

/// 为源文件挑选一个不冲突的输出路径。
pub fn plan_output(src: &Path) -> PathBuf {
    let dir = src.parent().unwrap_or_else(|| Path::new("."));
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "video".to_string());

    let base = format!("{stem}_acc_h264");
    let first = dir.join(format!("{base}.mp4"));
    if !first.exists() {
        return first;
    }
    for index in 1..10_000u32 {
        let candidate = dir.join(format!("{base}_{index}.mp4"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base}_{}.mp4", timestamp_suffix()))
}

/// 转码中间文件：写到同目录的 `.part`，成功后改名为正式文件，避免留下半成品。
pub fn part_path(out: &Path) -> PathBuf {
    let name = out
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output.mp4".to_string());
    let dir = out.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!("{name}.part"))
}

fn timestamp_suffix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("just_to_mp4_test_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn appends_suffix_when_output_exists() {
        let dir = temp_dir("suffix");
        let src = dir.join("clip.mov");
        std::fs::write(&src, b"x").unwrap();

        let first = plan_output(&src);
        assert_eq!(first.file_name().unwrap(), "clip_acc_h264.mp4");

        std::fs::write(&first, b"x").unwrap();
        let second = plan_output(&src);
        assert_eq!(second.file_name().unwrap(), "clip_acc_h264_1.mp4");

        std::fs::write(&second, b"x").unwrap();
        let third = plan_output(&src);
        assert_eq!(third.file_name().unwrap(), "clip_acc_h264_2.mp4");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn part_file_sits_next_to_output() {
        let out = Path::new("C:/videos/clip_acc_h264.mp4");
        let part = part_path(out);
        assert_eq!(part.file_name().unwrap(), "clip_acc_h264.mp4.part");
        assert_eq!(part.parent().unwrap(), Path::new("C:/videos"));
    }
}
