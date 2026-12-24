//! 视频转码小工具：把任意常见格式的视频就地转成 H.264 + AAC 的 MP4。
//!
//! 逻辑分几块，互相独立，便于测试：
//! - [`probe`]：调用 `ffmpeg -i` 解析源视频参数
//! - [`transcode`]：生成编码参数、跑子进程、上报进度
//! - [`output`]：输出路径命名与防覆盖
//! - [`ffmpeg_bin`]：定位可用的 ffmpeg（内嵌 / 随包 / PATH）
//! - [`proc`]：启动子进程（Windows 上隐藏控制台窗口）
//! - [`app`]：CPUI 立即模式界面与状态机

pub mod app;
pub mod ffmpeg_bin;
pub mod output;
pub mod probe;
pub mod proc;
pub mod transcode;
