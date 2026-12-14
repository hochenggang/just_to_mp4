# 视频转 MP4

把视频拖进窗口，自动转成 **H.264 + AAC 的 MP4**。分辨率不变，码率贴近源视频，输出放在源文件旁边。

- 双击即用，不需要安装 FFmpeg（发布版把 ffmpeg 打进了 exe）
- 拖入即开始，没有参数面板
- 输出命名 `{原文件名}_acc_h264.mp4`，重名自动追加 `_1`、`_2`，不覆盖原文件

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
pwsh -File scripts/fetch-ffmpeg.ps1                 # 下载静态 ffmpeg 到 assets/bin
cargo build --release --features embed-ffmpeg       # 把 ffmpeg 嵌进 exe
```

### 目录

```
src/main.rs        入口与窗口
src/app.rs         状态机与界面（Idle / 分析中 / 转码中 / 完成 / 失败）
src/probe.rs       解析源视频参数
src/transcode.rs   编码参数、ffmpeg 子进程、进度与取消
src/output.rs      输出命名与防覆盖
src/ffmpeg_bin.rs  定位 ffmpeg（环境变量 / 同目录 / 内嵌 / PATH）
build.rs           把 icon.ico 以资源 ID 1 编进 exe（窗口/任务栏图标也取自这里）
app.rc             资源脚本：`1 ICON "icon.ico"`
scripts/make-icon.ps1  由 icon.png 重新生成多尺寸 icon.ico
tests/smoke.rs     真实转码冒烟测试（CI 用 lavfi 合成样片）
.github/workflows   ci.yml（fmt / clippy / check + test）、release.yml（tag → 三平台产物）
```

### 拖入是怎么接的

gpui 会把系统拖入的文件在内部转成一次「拖拽」：`FileDropEvent::Entered` 被改写成一个 `ExternalPaths` 拖拽 + `MouseMove`，只有 `Exited`/`Ended` 才原样派发。所以窗口级 `window.on_mouse_event::<FileDropEvent>` 永远收不到 `Entered`/`Submit`，必须用元素级 API：

```rust
div().id("drop-card")
    .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, _, cx| { /* paths.paths() */ }))
    .drag_over::<ExternalPaths>(|style, _, _, _| style.border_color(rgb(ACCENT)))
```

### CI

- `push` 到 `main` / `develop`、任何 PR：`fmt` → `clippy -D warnings` → `check` + 单元测试 + 冒烟测试。
- 打 tag `v0.1.0` 这样的标签：额外构建 release 版 exe（内嵌 ffmpeg）并创建 GitHub Release。

`lint` / `check` 跑在 `windows-latest` 而不是 `ubuntu-latest`：gpui 在 Linux 上需要一堆 X11/Wayland/Vulkan 开发包，Windows runner 零额外依赖，结果是确定的。

### 自包含怎么做

`--features embed-ffmpeg` 时，`src/ffmpeg_bin.rs` 用 `include_bytes!` 把 `assets/bin/ffmpeg.exe` 编进 exe，运行时释放到用户缓存目录。代价是 exe 约 90–120MB。不开这个 feature 时按「环境变量 → 同目录 sidecar → PATH」查找。

### 许可证

产物内嵌的 ffmpeg 是 GPL 构建（含 libx264），分发时必须附带许可证与源码获取方式，见 `THIRD_PARTY_NOTICES.md`。
