# 第三方组件与许可证

本项目的发布产物内嵌了一个静态编译的 FFmpeg 可执行文件，它在运行时被释放到用户缓存目录，并由本程序作为独立进程调用。

## FFmpeg

- 来源：https://github.com/BtbN/FFmpeg-Builds （`ffmpeg-master-latest-win64-gpl.zip`）
- 许可证：**GPL v3**（该构建启用了 `--enable-gpl`，因为 H.264 编码依赖 x264）
- 源码：https://github.com/FFmpeg/FFmpeg ，构建脚本见 https://github.com/BtbN/FFmpeg-Builds

分发义务：

1. 随产物提供 FFmpeg 的许可证文本（`scripts/fetch-ffmpeg.ps1` 会把 `LICENSE.txt` 复制到 `assets/bin/FFMPEG-LICENSE.txt`，Release 打包时一并放入 zip）。
2. 提供对应源码的获取方式——上面两个链接即可满足；如果修改过 FFmpeg 源码，必须公开修改后的源码。
3. 由于链接了 GPL 组件，整体分发需遵守 GPL v3。若将来需要更宽松的分发条款，可改用不带 `--enable-gpl` 的 LGPL 构建，并把视频编码器换成 `libopenh264`（BSD）或平台硬件编码器。

## x264

- 许可证：GPL v2（通过 FFmpeg 的 `--enable-gpl` 引入）

## Rust 依赖

主要依赖及其许可证：

| crate | 许可证 |
| --- | --- |
| gpui 0.3 | Apache-2.0 |
| gpui-component 1.0 | Apache-2.0 |
| regex | MIT OR Apache-2.0 |
| anyhow | MIT OR Apache-2.0 |
| async-channel | Apache-2.0 OR MIT |

完整的依赖树许可证可用 `cargo license` 或 `cargo deny check licenses` 生成。
