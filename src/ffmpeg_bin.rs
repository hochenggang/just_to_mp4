//! 定位可用的 ffmpeg 可执行文件。
//!
//! 查找顺序：
//! 1. 环境变量 `JUST_TO_MP4_FFMPEG`（开发调试用）
//! 2. 主程序旁边的同目录 `ffmpeg`（随包携带的退化方案）
//! 3. 编译期嵌入的 ffmpeg（`--features embed-ffmpeg`，发布产物走这条路）
//! 4. 系统 `PATH`
//!
//! 嵌入的二进制首次运行会释放到用户缓存目录，之后直接复用。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(target_os = "windows")]
pub const EXE_NAME: &str = "ffmpeg.exe";
#[cfg(not(target_os = "windows"))]
pub const EXE_NAME: &str = "ffmpeg";

#[cfg(all(feature = "embed-ffmpeg", target_os = "windows"))]
static EMBEDDED: &[u8] = include_bytes!("../assets/bin/ffmpeg.exe");
#[cfg(all(feature = "embed-ffmpeg", not(target_os = "windows")))]
static EMBEDDED: &[u8] = include_bytes!("../assets/bin/ffmpeg");

#[cfg(feature = "embed-ffmpeg")]
fn embedded() -> Option<&'static [u8]> {
    Some(EMBEDDED)
}

#[cfg(not(feature = "embed-ffmpeg"))]
fn embedded() -> Option<&'static [u8]> {
    None
}

/// 返回可用的 ffmpeg 路径。进程内只解析一次。
pub fn resolve() -> Result<PathBuf, String> {
    static CACHE: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    CACHE.get_or_init(resolve_inner).clone()
}

fn resolve_inner() -> Result<PathBuf, String> {
    if let Ok(custom) = std::env::var("JUST_TO_MP4_FFMPEG") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Ok(path);
        }
    }

    if let Some(sidecar) = sidecar_path()
        && sidecar.is_file()
    {
        return Ok(sidecar);
    }

    if let Some(bytes) = embedded() {
        return extract(bytes);
    }

    if let Some(found) = find_in_path() {
        return Ok(found);
    }

    Err(
        "找不到 ffmpeg。请把 ffmpeg 放到本程序同目录，或用环境变量 JUST_TO_MP4_FFMPEG 指定路径。"
            .to_string(),
    )
}

fn sidecar_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join(EXE_NAME))
}

fn find_in_path() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(EXE_NAME))
        .find(|candidate| is_executable_file(candidate))
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

/// 把嵌入的 ffmpeg 写到缓存目录并复用。文件名带版本与长度指纹，升级后自动换新。
fn extract(bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = cache_dir();
    let name = format!("ffmpeg-{}-{}", env!("CARGO_PKG_VERSION"), bytes.len());
    let target = dir.join(name);
    if target.is_file() {
        return Ok(target);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建缓存目录：{e}"))?;

    let tmp = target.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("释放 ffmpeg 失败：{e}"))?;
    // Windows 上目标文件被占用时 rename 会失败；此时退化为直接使用已写入的副本。
    if std::fs::rename(&tmp, &target).is_err() {
        if !target.is_file() {
            return Ok(tmp);
        }
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(target)
}

fn cache_dir() -> PathBuf {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(base).join("just_to_mp4").join("bin");
    }
    if let Some(base) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(base).join("just_to_mp4").join("bin");
    }
    std::env::temp_dir().join("just_to_mp4").join("bin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_name_matches_platform() {
        if cfg!(target_os = "windows") {
            assert_eq!(EXE_NAME, "ffmpeg.exe");
        } else {
            assert_eq!(EXE_NAME, "ffmpeg");
        }
    }

    #[test]
    fn sidecar_lives_next_to_exe() {
        let sidecar = sidecar_path().expect("current exe path");
        assert_eq!(sidecar.file_name().unwrap(), EXE_NAME);
    }
}
