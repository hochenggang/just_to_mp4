//! 界面与状态机（CPUI 立即模式版）。
//!
//! 状态流转：空闲 → 分析中 → 转码中 → 完成 / 失败。
//! 转码在后台线程执行，事件经 `mpsc` 通道送回 UI 线程；后台线程每发一个事件就
//! `Waker::wake()` 一次，CPUI 随即重绘并按最新状态重建界面。
//! 拖入文件由 CPUI 内置的 `Ui::dropped_files()` 上报（`files_hovering()` 用于高亮），
//! 「选择视频…」走 `Ui::show_file_dialog`，都不阻塞 UI 线程。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cpui::{Align, App, Color, FileDialog, Style, Ui, Waker};

use crate::ffmpeg_bin;
use crate::transcode::{self, JobEvent};

/// 主题蓝：窗口强调色与进度条颜色。
pub const ACCENT: u32 = 0x2563eb;
const SUCCESS: u32 = 0x16a34a;
/// 「选择视频」对话框在 CPUI 里的键。
const DIALOG_KEY: &str = "pick-video";

enum Stage {
    Idle,
    Analyzing {
        file: PathBuf,
    },
    Encoding {
        file: PathBuf,
        out: PathBuf,
        summary: String,
        percent: f32,
        speed: f32,
    },
    Done {
        out: PathBuf,
        size: u64,
        elapsed: f64,
    },
    Failed {
        message: String,
    },
}

impl Stage {
    fn is_busy(&self) -> bool {
        matches!(self, Stage::Analyzing { .. } | Stage::Encoding { .. })
    }
}

/// 界面交互产生的动作，等界面构建完、借用结束后再统一执行。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Cancel,
    Reset,
    Retry,
    Pick,
}

/// 「选择视频」对话框里列出的扩展名。
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "mkv", "avi", "webm", "flv", "ts", "m4v", "wmv", "mpg", "mpeg", "3gp", "m2ts",
    "rmvb", "vob",
];

pub struct VideoApp {
    stage: Stage,
    cancel: Option<Arc<AtomicBool>>,
    /// 转码中又拖入了文件时的提示。
    busy_hint: bool,
    /// 最近一次任务的源文件，用于「重试」。
    last_src: Option<PathBuf>,
    /// 当前后台任务的事件接收端；空闲时为 `None`。
    rx: Option<Receiver<JobEvent>>,
}

impl Default for VideoApp {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoApp {
    pub fn new() -> Self {
        Self {
            stage: Stage::Idle,
            cancel: None,
            busy_hint: false,
            last_src: None,
            rx: None,
        }
    }

    /// 把通道里排队的事件全部应用到状态上。
    fn pump(&mut self) {
        let Some(rx) = self.rx.take() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(event) => self.apply(event),
                Err(TryRecvError::Empty) => {
                    self.rx = Some(rx);
                    break;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn accept(&mut self, paths: Vec<PathBuf>, waker: Waker) {
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        if self.stage.is_busy() {
            self.busy_hint = true;
            return;
        }
        self.busy_hint = false;
        if path.is_dir() {
            self.stage = Stage::Failed {
                message: "这是个文件夹，请拖入视频文件".into(),
            };
            return;
        }
        self.start(path, waker);
    }

    fn start(&mut self, path: PathBuf, waker: Waker) {
        let ffmpeg = match ffmpeg_bin::resolve() {
            Ok(ffmpeg) => ffmpeg,
            Err(message) => {
                self.stage = Stage::Failed { message };
                self.last_src = Some(path);
                return;
            }
        };

        let (tx, rx) = channel::<JobEvent>();
        let cancel = transcode::spawn_job(ffmpeg, path.clone(), move |event| {
            if tx.send(event).is_ok() {
                waker.wake();
            }
        });
        self.cancel = Some(cancel);
        self.last_src = Some(path.clone());
        self.stage = Stage::Analyzing { file: path };
        self.rx = Some(rx);
        self.busy_hint = false;
    }

    fn apply(&mut self, event: JobEvent) {
        match event {
            JobEvent::Analyzing => {}
            JobEvent::Started { info, out } => {
                self.stage = Stage::Encoding {
                    file: info.path.clone(),
                    out,
                    summary: info.summary(),
                    percent: 0.0,
                    speed: 0.0,
                };
            }
            JobEvent::Progress { percent, speed } => {
                if let Stage::Encoding {
                    percent: current,
                    speed: current_speed,
                    ..
                } = &mut self.stage
                {
                    *current = percent.max(*current);
                    if speed > 0.0 {
                        *current_speed = speed;
                    }
                }
            }
            JobEvent::Done {
                out,
                size,
                elapsed_secs,
            } => {
                self.stage = Stage::Done {
                    out,
                    size,
                    elapsed: elapsed_secs,
                };
                self.cancel = None;
            }
            JobEvent::Cancelled => {
                self.stage = Stage::Idle;
                self.cancel = None;
            }
            JobEvent::Failed { message } => {
                self.stage = Stage::Failed { message };
                self.cancel = None;
            }
        }
    }

    fn request_cancel(&mut self) {
        if let Some(token) = &self.cancel {
            token.store(true, Ordering::SeqCst);
        }
    }

    fn reset(&mut self) {
        self.stage = Stage::Idle;
        self.busy_hint = false;
        self.cancel = None;
        self.rx = None;
    }

    fn retry(&mut self, waker: Waker) {
        if let Some(src) = self.last_src.clone() {
            self.start(src, waker);
        }
    }

    fn footer_text(&self) -> &'static str {
        if self.busy_hint {
            "当前任务进行中，请等待完成或先取消"
        } else if matches!(self.stage, Stage::Encoding { .. }) {
            "转码中可以继续使用电脑，关闭窗口会中断任务"
        } else {
            "输出文件保存在源视频所在的文件夹"
        }
    }
}

impl App for VideoApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.pump();

        // 「选择视频…」对话框关闭的那一帧返回一次结果。
        if let Some(pick) = ui
            .file_dialog_result(DIALOG_KEY)
            .and_then(|p| p.first().cloned())
        {
            let waker = ui.waker();
            self.accept(vec![pick], waker);
        }
        // 拖到窗口任意位置的文件都从这里拿到。
        let dropped: Vec<PathBuf> = ui.dropped_files().to_vec();
        if !dropped.is_empty() {
            let waker = ui.waker();
            self.accept(dropped, waker);
        }
        let hovering = ui.files_hovering();

        let theme = ui.theme();
        let success = Color::hex(SUCCESS);
        let busy = self.stage.is_busy();
        let mut action = Action::None;
        let footer = self.footer_text();

        ui.column().fill().p(18).gap(10).children(|ui| {
            ui.column().gap(2).children(|ui| {
                ui.text("To MP4").text_size(17).font_semibold();
                ui.text("拖入视频，自动转为 H.264 + AAC 的 MP4")
                    .text_sm()
                    .muted();
            });

            let card_bg = if hovering {
                theme.background.mix(theme.accent, 0.08)
            } else {
                theme.surface
            };
            let card_border = if hovering {
                theme.accent
            } else if busy {
                theme.border_strong
            } else {
                theme.border
            };
            let card = Style::column()
                .w_fill()
                .h_fill()
                .items_center()
                .justify_center()
                .gap(8)
                .p(16)
                .rounded(theme.radius_lg)
                .bg(card_bg)
                .border(2, card_border)
                .border_dashed();

            ui.container(card).children(|ui| match &mut self.stage {
                Stage::Idle => {
                    ui.text("↓").text_size(30).text_color(theme.accent);
                    ui.text("把视频拖到这里").text_size(14);
                    ui.text("支持 mp4 / mov / mkv / avi / webm / flv / ts 等常见格式")
                        .text_sm()
                        .muted();
                    if ui.button("选择视频…").primary().mt(6).clicked() {
                        action = Action::Pick;
                    }
                }
                Stage::Analyzing { file } => {
                    ui.spinner();
                    ui.text("正在分析视频…").text_size(14);
                    ui.text(file_name(file)).text_sm().muted().truncate();
                }
                Stage::Encoding {
                    file,
                    out,
                    summary,
                    percent,
                    speed,
                } => {
                    let percent = percent.clamp(0.0, 100.0);
                    ui.text(file_name(file)).text_size(13).truncate();
                    ui.text(summary.as_str()).text_sm().muted().truncate();
                    ui.text(format!("→ {}", file_name(out)))
                        .text_sm()
                        .muted()
                        .truncate();
                    ui.column().w_fill().px(8).py(6).children(|ui| {
                        ui.progress(Some(f64::from(percent) / 100.0));
                    });
                    ui.row().items_baseline().gap(10).children(|ui| {
                        ui.text(format!("{percent:.0}%"))
                            .text_size(22)
                            .font_semibold()
                            .text_color(theme.accent);
                        if *speed > 0.0 {
                            ui.text(format!("{speed:.2}x")).text_sm().muted();
                        }
                    });
                    if ui.button("取消").clicked() {
                        action = Action::Cancel;
                    }
                }
                Stage::Done { out, size, elapsed } => {
                    ui.text("完成")
                        .text_size(15)
                        .font_semibold()
                        .text_color(success);
                    ui.text(file_name(out)).text_sm().truncate();
                    ui.text(format!("{} · 用时 {elapsed:.1}s", human_size(*size)))
                        .text_sm()
                        .muted();
                    ui.row().gap(8).children(|ui| {
                        if ui.button("打开所在文件夹").primary().clicked() {
                            reveal_in_folder(out.as_path());
                        }
                        if ui.button("再转一个").clicked() {
                            action = Action::Reset;
                        }
                    });
                }
                Stage::Failed { message } => {
                    ui.text("转码失败")
                        .text_size(15)
                        .font_semibold()
                        .text_color(theme.danger);
                    ui.text(message.as_str())
                        .text_sm()
                        .w_fill()
                        .text_align(Align::Center);
                    ui.row().gap(8).children(|ui| {
                        if self.last_src.is_some() && ui.button("重试").clicked() {
                            action = Action::Retry;
                        }
                        if ui.button("选择视频…").primary().clicked() {
                            action = Action::Pick;
                        }
                    });
                }
            });

            ui.text(footer).text_size(11).muted();
        });

        match action {
            Action::Cancel => self.request_cancel(),
            Action::Reset => self.reset(),
            Action::Retry => self.retry(ui.waker()),
            Action::Pick => {
                ui.show_file_dialog(
                    DIALOG_KEY,
                    FileDialog::open_file()
                        .title("选择要转换的视频")
                        .filter("视频文件", VIDEO_EXTS),
                );
            }
            Action::None => {}
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn human_size(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{mb:.1} MB")
    }
}

fn reveal_in_folder(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // explorer 不替我们处理引号：`/select` 后面必须是一整个带引号的路径。
        // 少了引号，含空格的路径会被截断成前半段，explorer 就只打开那个目录（通常是「文档」）。
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    }
}
