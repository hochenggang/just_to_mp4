# To MP4

把视频拖进窗口，自动转成 **H.264 + AAC 的 MP4**。分辨率不变，码率贴近源视频，输出放在源文件旁边。

- 双击即用，不需要安装 FFmpeg（发布版把精简版 ffmpeg 打进了 exe）
- 拖入即开始，没有参数面板
- 输出命名 `{原文件名}_acc_h264.mp4`，重名自动追加 `_1`、`_2`，不覆盖原文件
- 界面用 [CPUI](https://github.com/DEEIX-AI/cpui)（纯 CPU 渲染的立即模式 UI）重写，不再依赖 GPU / DirectX

## 给使用者

1. 下载 Release 里的 `just_to_mp4-<版本>-windows-x64.zip`，解压出 `just_to_mp4.exe`。
2. 双击打开窗口。
3. 把视频拖进窗口（或点「选择视频…」挑文件），等进度条走完。
4. 点「打开所在文件夹」查看结果。

支持 mp4 / mov / mkv / avi / webm / flv / ts 等常见容器与编码（只要是 ffmpeg 能解的）。第一次启动会把内置的 ffmpeg 释放到 `%LOCALAPPDATA%\just_to_mp4\bin`，之后直接复用，所以首次启动会多花一两秒。

## 转码参数

| 项 | 取值 |
| --- | --- |
| 视频 | `libx264`，`-preset medium`，`-crf 22` |
| 码率上限 | `-maxrate 1.3 × 源视频码率`，`-bufsize 5 × maxrate` |
| 像素格式 | `yuv420p`（源宽高为奇数时才补 1px） |
| 音频 | `aac`，码率取源音频码率，探测不到用 192k |
| 容器 | MP4，`+faststart` |
| 中间文件 | 先写 `xxx.mp4.part`，成功后改名；取消或失败即删除 |

源视频参数来自 `ffmpeg -i` 的输出解析，不额外内嵌 ffprobe。码率探测不到时按「文件大小 × 8 ÷ 时长」估算。

关于「码率接近」：`maxrate` 只是上限，实际码率由 CRF 22 决定。对本来就压得比较狠的 H.264 源（相机/手机/录屏），输出通常落在源码率的 0.9–1.1 倍；对容易压缩的素材（合成画面、纯色、动画），CRF 22 已经足够好，输出会比源文件小不少——这是预期行为，此时体积更小、观感相当。CI 的冒烟测试用最坏情况（合成噪点样片）验证不超 VBV 上限。

## 体积是怎么瘦下来的

| 组成 | GPUI 版（v0.2.x / `gpui-full` 分支） | CPUI 版（`cpui-decode-only` 分支） |
| --- | --- | --- |
| UI 框架 | gpui + gpui-component + rfd（带 GPU / DirectX 依赖） | cpui（纯 CPU 渲染，自带拖放与文件对话框） |
| 内嵌 ffmpeg.exe | BtbN 通用构建 ~170 MB（全编码器 / 全滤镜 / 网络 / ffprobe） | 自编精简版 **15.3 MB**（15,998,976 字节） |
| 发布 exe | 179.6 MB | **21.4 MB**（22,478,848 字节） |
| 发布 zip | 72.1 MB | **9.5 MB**（9,979,751 字节） |

> 数据来自 `v0.3.0-cpui.1` 预发布产物（GitHub Actions `windows-latest` 构建）。

精简版 ffmpeg 的构建思路（`scripts/build-ffmpeg-win.sh`，在 ubuntu-latest 上交叉编译为 `x86_64-w64-mingw32`）：

- **解码端全保留**：所有内置解复用器 / 解码器 / 解析器 / 比特流过滤器（494 个解码器、360 个解复用器），AV1 软件解码用 `libdav1d`（FFmpeg 自带的 av1 解码器只支持硬件加速），所以格式兼容性不受影响
- **编码器只留 `libx264` + 原生 `aac`**，**封装只留 `mp4`**
- **滤镜只留转码链路必需的**：`buffer` / `buffersink` / `abuffer` / `abuffersink` / `format` / `aformat` / `scale`（奇数分辨率补边）/ `aresample`
- 关掉网络、硬件加速、avdevice、ffplay、ffprobe、文档，用 `--enable-small` 按体积优化，`strip` 后约 15.3 MB（含 libdav1d）
- release 工作流里由 `ffmpeg-min` 任务负责构建，按脚本内容做缓存；构建后先把 ffmpeg.exe 跑一遍自检（含 libx264 / aac / mp4），再跑真实转码冒烟测试，最后才打包

## 给开发者

本地只做格式与类型检查，编译、测试、打包全部交给 GitHub Actions：

```powershell
cargo fmt --all              # 格式化
cargo fmt --all --check      # CI 同款检查
cargo check --all-targets    # 类型检查（不链接、不产出 exe）
```

> 注意：`cargo check` 也要编译并链接依赖的 build script，所以本机仍需一个可用的 C 链接器。Windows 上即 MSVC Build Tools；纯 `rust-analyzer` 不够。

构建产物（本地同样不需要）：

```powershell
pwsh -File scripts/fetch-ffmpeg.ps1                 # 方案 A：下载 BtbN 通用 ffmpeg（~170 MB，仅用于本地/CI 冒烟）
bash scripts/build-ffmpeg-win.sh                    # 方案 B：交叉编译精简 ffmpeg（需要 mingw-w64、nasm、pkg-config）
cargo build --release --features embed-ffmpeg       # 把 assets/bin/ffmpeg.exe 嵌进 exe
```

### 目录

```
src/main.rs        入口：CPUI 窗口选项（460×340，主题蓝 0x2563eb，icon.png 作窗口图标）
src/app.rs         状态机与界面（Idle / 分析中 / 转码中 / 完成 / 失败），CPUI 立即模式
src/probe.rs       解析源视频参数
src/transcode.rs   编码参数、ffmpeg 子进程、进度与取消
src/output.rs      输出命名与防覆盖
src/ffmpeg_bin.rs  定位 ffmpeg（环境变量 / 同目录 / 内嵌 / PATH）
build.rs           把 icon.ico 以资源 ID 1 编进 exe（文件图标）
app.rc             资源脚本：`1 ICON "icon.ico"`
scripts/make-icon.ps1       由 icon.png 重新生成多尺寸 icon.ico
scripts/fetch-ffmpeg.ps1    下载 BtbN 通用 ffmpeg（CI 的 check + test 用）
scripts/build-ffmpeg-win.sh 交叉编译精简版 Windows ffmpeg（release 用）
tests/smoke.rs     真实转码冒烟测试（完整 ffmpeg 造 mpeg4+pcm 样片；精简 ffmpeg 造原始 YUV+PCM 再编成 H.264+AAC 样片）
.github/workflows  ci.yml（fmt / clippy / check + test）、release.yml（精简 ffmpeg → 构建 → 冒烟 → 打包发布）
```

### 界面是怎么写的（CPUI）

CPUI 是立即模式：每次重绘都完整描述一遍界面，控件当场返回结果。

- **拖入**：`ui.dropped_files()` 给出本帧落在窗口上的路径（窗口任意位置都算），`ui.files_hovering()` 用来把卡片高亮成主题蓝。不再需要 gpui 那套元素级 `on_drop` + `ExternalPaths` 的绕法。
- **选择视频**：`ui.show_file_dialog("pick-video", FileDialog::open_file().filter("视频文件", &[...]))` 非阻塞弹系统对话框，之后某帧用 `ui.file_dialog_result("pick-video")` 取结果；gpui 版的 rfd 依赖因此移除。
- **后台任务**：转码线程通过回调发 `JobEvent` → `std::sync::mpsc` → `Waker::wake()`，CPUI 收到唤醒就重画；`ui()` 开头把通道里的事件全部 `try_recv` 进状态。
- **进度条**：`ui.progress(Some(0..1))` 的填充色就是主题强调色，`Theme::light().with_accent(Color::hex(0x2563eb))` 一条设置同时让进度条、主按钮、高亮边框都变成主题蓝。

### CI

- `push` 到任意分支、任何 PR：`fmt` → `clippy -D warnings` → `check` + 单元测试 + 冒烟测试（用 BtbN 通用 ffmpeg）。
- 打 tag `v*`：`ffmpeg-min`（交叉编译精简 ffmpeg，带缓存）→ `build-windows`（下载精简 ffmpeg → 自检 → 构建 → 用精简 ffmpeg 跑完整单元 + 冒烟测试 → 打包）→ `publish`（创建 GitHub Release）。

### 自包含怎么做

`--features embed-ffmpeg` 时，`src/ffmpeg_bin.rs` 用 `include_bytes!` 把 `assets/bin/ffmpeg.exe` 编进 exe，运行时释放到用户缓存目录。不开这个 feature 时按「环境变量 → 同目录 sidecar → PATH」查找。

### 许可证

产物内嵌的 ffmpeg 是 GPL 构建（含 libx264），分发时必须附带许可证与源码获取方式，见 `THIRD_PARTY_NOTICES.md`。