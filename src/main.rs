#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use cpui::{Bitmap, Color, Locale, Options, Theme};
use just_to_mp4::app::{ACCENT, VideoApp};

fn main() -> Result<(), cpui::Error> {
    // 主题蓝：进度条、主按钮、高亮边框都取自主题的强调色。
    let theme = Theme::light().with_accent(Color::hex(ACCENT));
    let mut options = Options::new("To MP4")
        .size(460, 340)
        .min_size(420, 320)
        .centered()
        .theme(theme)
        .locale(Locale::zh_cn());

    // 标题栏与任务栏图标；exe 文件图标仍由 app.rc / icon.ico 提供。
    if let Ok(icon) = Bitmap::from_png(include_bytes!("../icon.png")) {
        options = options.icon(icon);
    }

    cpui::run(options, VideoApp::new())
}
