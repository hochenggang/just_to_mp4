//! 界面与状态机。
//!
//! 状态流转：空闲 → 分析中 → 转码中 → 完成 / 失败。
//! 转码在后台线程执行，UI 线程只消费事件，不阻塞。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ExternalPaths, IntoElement, ParentElement, Render, SharedString, Styled,
    WeakEntity, Window, div, px, rgb,
};
use gpui_component::{button::Button, progress::Progress};

use crate::ffmpeg_bin;
use crate::transcode::{self, JobEvent};

const BG: u32 = 0xf6f7f9;
const CARD: u32 = 0xffffff;
const TEXT: u32 = 0x1f2329;
const MUTED: u32 = 0x6b7280;
const BORDER: u32 = 0xd9dce3;
const ACCENT: u32 = 0x2563eb;
const SUCCESS: u32 = 0x16a34a;
const DANGER: u32 = 0xd14343;

#[derive(Clone)]
enum Stage {
    Idle,
    Analyzing {
        file: PathBuf,
    },
    Encoding {
        file: PathBuf,
        out: PathBuf,
        summary: SharedString,
        percent: f32,
        speed: f32,
    },
    Done {
        out: PathBuf,
        size: u64,
        elapsed: f64,
    },
    Failed {
        message: SharedString,
    },
}

impl Stage {
    fn is_terminal(&self) -> bool {
        matches!(
            self,
            Stage::Idle | Stage::Done { .. } | Stage::Failed { .. }
        )
    }

    fn is_busy(&self) -> bool {
        matches!(self, Stage::Analyzing { .. } | Stage::Encoding { .. })
    }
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
}

impl VideoApp {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            stage: Stage::Idle,
            cancel: None,
            busy_hint: false,
            last_src: None,
        }
    }

    fn accept(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        if self.stage.is_busy() {
            self.busy_hint = true;
            cx.notify();
            return;
        }
        self.busy_hint = false;
        let path = paths[0].clone();
        if path.is_dir() {
            self.stage = Stage::Failed {
                message: "这是个文件夹，请拖入视频文件".into(),
            };
            cx.notify();
            return;
        }
        self.start(path, cx);
    }

    fn start(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let ffmpeg = match ffmpeg_bin::resolve() {
            Ok(ffmpeg) => ffmpeg,
            Err(message) => {
                self.stage = Stage::Failed {
                    message: message.into(),
                };
                self.last_src = Some(path);
                cx.notify();
                return;
            }
        };

        let (tx, rx) = async_channel::unbounded();
        self.cancel = Some(transcode::spawn_job(ffmpeg, path.clone(), tx));
        self.last_src = Some(path.clone());
        self.stage = Stage::Analyzing { file: path };
        self.busy_hint = false;
        self.listen_job(rx, cx);
        cx.notify();
    }

    fn listen_job(&self, rx: async_channel::Receiver<JobEvent>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                let terminal = this
                    .update(cx, |view, cx| {
                        view.apply(event, cx);
                        view.stage.is_terminal()
                    })
                    .unwrap_or(true);
                if terminal {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply(&mut self, event: JobEvent, cx: &mut Context<Self>) {
        match event {
            JobEvent::Analyzing => {}
            JobEvent::Started { info, out } => {
                self.stage = Stage::Encoding {
                    file: info.path.clone(),
                    out,
                    summary: info.summary().into(),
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
                self.stage = Stage::Failed {
                    message: message.into(),
                };
                self.cancel = None;
            }
        }
        cx.notify();
    }

    fn request_cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = &self.cancel {
            token.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.stage = Stage::Idle;
        self.busy_hint = false;
        self.cancel = None;
        cx.notify();
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(src) = self.last_src.clone() {
            self.start(src, cx);
        }
    }

    fn border_color(&self) -> u32 {
        if self.stage.is_busy() {
            0xc3c8d2
        } else {
            BORDER
        }
    }
}

impl Render for VideoApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self.card(cx);
        let footer = self.footer_text();

        div()
            .id("app-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .font_family("Microsoft YaHei UI")
            .p(px(18.))
            // 兜底：拖到窗口任何位置（哪怕落在卡片外的边距上）都能接住。
            .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.accept(paths.paths().to_vec(), cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("To MP4"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child("拖入视频，自动转为 H.264 + AAC 的 MP4"),
                    ),
            )
            .child(card)
            .child(
                div()
                    .mt(px(10.))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(footer),
            )
    }
}

impl VideoApp {
    fn footer_text(&self) -> SharedString {
        if self.busy_hint {
            "当前任务进行中，请等待完成或先取消".into()
        } else {
            match &self.stage {
                Stage::Encoding { .. } => "转码中可以继续使用电脑，关闭窗口会中断任务".into(),
                _ => "输出文件保存在源视频所在的文件夹".into(),
            }
        }
    }

    fn card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let handle = cx.entity().downgrade();
        let body: AnyElement = match &self.stage {
            Stage::Idle => self.idle_body(&handle),
            Stage::Analyzing { file } => Self::analyzing_body(file),
            Stage::Encoding {
                file,
                out,
                summary,
                percent,
                speed,
            } => Self::encoding_body(file, out, summary, *percent, *speed, &handle),
            Stage::Done { out, size, elapsed } => Self::done_body(out, *size, *elapsed, &handle),
            Stage::Failed { message } => {
                Self::failed_body(message, &handle, self.last_src.is_some())
            }
        };

        div()
            .id("drop-card")
            .mt(px(14.))
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .p(px(16.))
            .rounded_lg()
            .border_2()
            .border_dashed()
            .border_color(rgb(self.border_color()))
            .bg(rgb(CARD))
            // 系统拖入的文件在 gpui 内部会变成一个 `ExternalPaths` 拖拽，
            // 只有在元素上注册 on_drop 才收得到，窗口级 FileDropEvent 只能拿到 Exited/Ended。
            .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.accept(paths.paths().to_vec(), cx);
            }))
            .drag_over::<ExternalPaths>(|style, _paths, _window, _cx| {
                style.border_color(rgb(ACCENT)).bg(rgb(0xf2f7ff))
            })
            .child(body)
            .into_any_element()
    }

    fn idle_body(&self, handle: &WeakEntity<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(div().text_size(px(28.)).text_color(rgb(ACCENT)).child("↓"))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(TEXT))
                    .child("把视频拖到这里"),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child("支持 mp4 / mov / mkv / avi / webm / flv / ts 等常见格式"),
            )
            .child(
                div()
                    .mt(px(6.))
                    .child(pick_button("pick-video", "选择视频…", handle)),
            )
            .into_any_element()
    }

    fn analyzing_body(file: &Path) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(TEXT))
                    .child("正在分析视频…"),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(file_name(file)),
            )
            .into_any_element()
    }

    fn encoding_body(
        file: &Path,
        out: &Path,
        summary: &SharedString,
        percent: f32,
        speed: f32,
        handle: &gpui::WeakEntity<Self>,
    ) -> AnyElement {
        let percent = percent.clamp(0.0, 100.0);
        let weak = handle.clone();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(TEXT))
                    .child(file_name(file)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(summary.clone()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(format!("→ {}", file_name(out))),
            )
            .child(
                div().w_full().py(px(6.)).child(
                    Progress::new("progress")
                        .value(percent)
                        .color(rgb(ACCENT))
                        .w_full(),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT))
                            .child(format!("{percent:.0}%")),
                    )
                    .when(speed > 0.0, |this| {
                        this.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED))
                                .child(format!("{speed:.2}x")),
                        )
                    }),
            )
            .child(
                Button::new("cancel")
                    .label("取消")
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| this.request_cancel(cx));
                    }),
            )
            .into_any_element()
    }

    fn done_body(
        out: &Path,
        size: u64,
        elapsed: f64,
        handle: &gpui::WeakEntity<Self>,
    ) -> AnyElement {
        let weak_reset = handle.clone();
        let path = out.to_path_buf();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(SUCCESS))
                    .child("完成"),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(TEXT))
                    .child(file_name(out)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(format!("{} · 用时 {elapsed:.1}s", human_size(size))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Button::new("open").label("打开所在文件夹").on_click(
                        move |_, _, _cx| {
                            reveal_in_folder(&path);
                        },
                    ))
                    .child(
                        Button::new("again")
                            .label("再转一个")
                            .on_click(move |_, _, cx| {
                                let _ = weak_reset.update(cx, |this, cx| this.reset(cx));
                            }),
                    ),
            )
            .into_any_element()
    }

    fn failed_body(
        message: &SharedString,
        handle: &gpui::WeakEntity<Self>,
        can_retry: bool,
    ) -> AnyElement {
        let weak_retry = handle.clone();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w_full()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(DANGER))
                    .child("转码失败"),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(11.))
                    .text_color(rgb(TEXT))
                    .child(message.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(can_retry, |this| {
                        this.child(
                            Button::new("retry")
                                .label("重试")
                                .on_click(move |_, _, cx| {
                                    let _ = weak_retry.update(cx, |this, cx| this.retry(cx));
                                }),
                        )
                    })
                    .child(pick_button("pick-video-failed", "选择视频…", handle)),
            )
            .into_any_element()
    }
}

/// 「选择视频」按钮：走系统文件对话框，作为拖入失效时的兜底入口。
fn pick_button(id: &'static str, label: &'static str, handle: &WeakEntity<VideoApp>) -> Button {
    let weak = handle.clone();
    Button::new(id).label(label).on_click(move |_, window, cx| {
        // 对话框在 rfd 自己的线程上 show，UI 线程不阻塞。
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("选择要转换的视频")
            .add_filter("视频文件", VIDEO_EXTS)
            .set_parent(&*window);
        let weak = weak.clone();
        cx.spawn(async move |cx| {
            if let Some(file) = dialog.pick_file().await {
                let path = file.path().to_path_buf();
                let _ = weak.update(cx, |this, cx| this.accept(vec![path], cx));
            }
        })
        .detach();
    })
}

fn file_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
        .into()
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
