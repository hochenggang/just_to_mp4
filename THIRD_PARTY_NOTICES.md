# 第三方组件与许可证

本项目的发布产物内嵌了一个静态编译的 FFmpeg 可执行文件，它在运行时被释放到用户缓存目录，并由本程序作为独立进程调用。

## FFmpeg

- 来源：https://github.com/FFmpeg/FFmpeg （版本 `n9.1` 源码，由本仓库的 `scripts/build-ffmpeg-win.sh` 交叉编译为 Windows x64 可执行文件，而不是下载第三方通用构建）
- 许可证：**GPL v3**（该构建启用了 `--enable-gpl`，因为 H.264 编码依赖 x264）
- 构建方式（精简版）：保留全部内置解复用器 / 解码器 / 解析器 / 比特流过滤器，编码器只启用 `libx264` 与原生 `aac`，AV1 软件解码由 `libdav1d` 提供，封装只启用 `mp4`，滤镜只启用 `buffer`/`buffersink`/`abuffer`/`abuffersink`/`format`/`aformat`/`scale`/`aresample`/`null`/`anull`，关闭网络、硬件加速、avdevice、ffplay、ffprobe 与文档，并启用 `--enable-small`。

分发义务：

1. 随产物提供 FFmpeg 的许可证文本（构建脚本会把源码树里的 `COPYING.GPLv3` 复制到 `assets/bin/FFMPEG-LICENSE.txt`，Release 打包时一并放入 zip）。
2. 提供对应源码的获取方式——上面的仓库链接即可满足；如果修改过 FFmpeg 源码，必须公开修改后的源码。
3. 由于链接了 GPL 组件，整体分发需遵守 GPL v3。若将来需要更宽松的分发条款，可改用不带 `--enable-gpl` 的 LGPL 构建，并把视频编码器换成 `libopenh264`（BSD）或平台硬件编码器。

## x264

- 来源：https://github.com/mirror/x264 （`master` 分支快照，静态库链接进 FFmpeg）
- 许可证：GPL v2（通过 FFmpeg 的 `--enable-gpl` 引入）；许可证文本由构建脚本复制到 `assets/bin/X264-LICENSE.txt`

## dav1d

- 来源：https://github.com/videolan/dav1d （1.5.1 源码，静态库链接进 FFmpeg，用于 AV1 软件解码）
- 许可证：BSD-2-Clause；许可证文本由构建脚本复制到 `assets/bin/DAV1D-LICENSE.txt`

## Rust 依赖

主要依赖及其许可证：

| crate | 许可证 |
| --- | --- |
| cpui 0.4 | Apache-2.0 |
| regex | MIT OR Apache-2.0 |

完整的依赖树许可证可用 `cargo license` 或 `cargo deny check licenses` 生成。