//! 启动外部进程的统一入口。
//!
//! 程序本身是 GUI 子系统，但 ffmpeg 是控制台程序：直接 `spawn` 会让 Windows
//! 给子进程新开一个黑色控制台窗口。这里统一加 `CREATE_NO_WINDOW` 把它藏掉。

use std::path::Path;
use std::process::Command;

/// `CREATE_NO_WINDOW`：为控制台程序创建进程时不分配控制台窗口。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 构造一个不会弹出控制台窗口的 `Command`。
#[cfg(windows)]
pub fn command(program: &Path) -> Command {
    use std::os::windows::process::CommandExt;

    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// 非 Windows 平台没有控制台窗口的问题，原样返回。
#[cfg(not(windows))]
pub fn command(program: &Path) -> Command {
    Command::new(program)
}
