#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::prelude::*;
use gpui::{App, Bounds, Context, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use just_to_mp4::app::VideoApp;

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);

        // 界面是中文的，显式指定一个带中文字形的系统字体，避免回退到缺字的字体。
        #[cfg(target_os = "windows")]
        {
            gpui_component::Theme::global_mut(cx).font_family = "Microsoft YaHei UI".into();
        }

        let bounds = Bounds::centered(None, size(px(460.), px(340.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(420.), px(320.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("视频转 MP4".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_window, cx| cx.new(|cx: &mut Context<VideoApp>| VideoApp::new(cx)),
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
