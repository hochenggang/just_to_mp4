#!/usr/bin/env bash
# 交叉编译精简版 Windows ffmpeg（x86_64-w64-mingw32），产物：assets/bin/ffmpeg.exe
#
# 为什么自己编：BtbN 的通用构建把全部编码器、滤镜、网络、ffprobe 都塞进了一个
# ~170 MB 的 ffmpeg.exe。本工具只做一件事——解码各种来源的视频，再编成 H.264 + AAC
# 的 MP4，所以这里：
#   - 解码端全保留：所有解复用器 / 解码器 / 解析器 / 比特流过滤器（兼容绝大多数格式）
#   - 编码器只留 libx264 + 原生 aac；AV1 软件解码用 libdav1d（ffmpeg 自带的 av1 解码器只支持硬件加速）
#   - 封装只留 mp4
#   - 滤镜只留转码链路必需的那几个（格式协商 + 奇数分辨率补边的 scale）
#   - 关掉网络、硬件加速、avdevice / ffplay / ffprobe / 文档，并用 --enable-small 优化体积
#
# 依赖（ubuntu-latest 需要装一次）：mingw-w64、nasm、pkg-config、meson、ninja-build、curl、xz
# 用法：bash scripts/build-ffmpeg-win.sh
set -euo pipefail

FFMPEG_TAG="${FFMPEG_TAG:-n9.1}"
FFMPEG_URL="${FFMPEG_URL:-https://github.com/FFmpeg/FFmpeg/archive/refs/tags/${FFMPEG_TAG}.tar.gz}"
X264_URL="${X264_URL:-https://github.com/mirror/x264/archive/refs/heads/master.tar.gz}"
DAV1D_VERSION="${DAV1D_VERSION:-1.5.1}"
DAV1D_URL="${DAV1D_URL:-https://github.com/videolan/dav1d/archive/refs/tags/${DAV1D_VERSION}.tar.gz}"

CROSS="${CROSS:-x86_64-w64-mingw32-}"
HOST="${HOST:-x86_64-w64-mingw32}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${FFMPEG_BUILD_DIR:-$ROOT/.ffmpeg-build}"
SRC="$WORK/src"
PREFIX="$WORK/prefix"
DEST="${DEST:-$ROOT/assets/bin/ffmpeg.exe}"
JOBS="${JOBS:-$(nproc)}"

mkdir -p "$SRC" "$PREFIX" "$(dirname "$DEST")"

# 有些环境预设了宿主机的 CC/CXX（比如 CC=gcc），交叉编译时会让 configure 用错编译器。
unset CC CXX AR RANLIB STRIP CFLAGS CXXFLAGS LDFLAGS
# 只用交叉前缀里的 pkg-config 元数据（x264.pc），不混入宿主机的库。
export PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig"

# 1. x264：只要静态库，不要命令行工具。
if [ ! -d "$SRC/x264" ]; then
    mkdir -p "$SRC/x264"
    curl -sSL "$X264_URL" | tar xz -C "$SRC/x264" --strip-components=1
fi
if [ ! -f "$PREFIX/lib/libx264.a" ]; then
    (
        cd "$SRC/x264"
        ./configure \
            --prefix="$PREFIX" \
            --host="$HOST" \
            --cross-prefix="$CROSS" \
            --enable-static \
            --disable-cli \
            --disable-opencl \
            --disable-lavf \
            --disable-swscale \
            --disable-ffms \
            --disable-gpac \
            --extra-cflags="-Os"
        make -j"$JOBS"
        make install
    )
fi

# 2. dav1d：AV1 软件解码库（静态链接进 ffmpeg 的 libdav1d 解码器）。
if [ ! -d "$SRC/dav1d" ]; then
    mkdir -p "$SRC/dav1d"
    curl -sSL "$DAV1D_URL" | tar xz -C "$SRC/dav1d" --strip-components=1
fi
if [ ! -f "$PREFIX/lib/libdav1d.a" ]; then
    cat >"$WORK/dav1d-cross.txt" <<CROSSFILE
[binaries]
c = '${CROSS}gcc'
ar = '${CROSS}ar'
strip = '${CROSS}strip'
windres = '${CROSS}windres'
nasm = 'nasm'

[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
CROSSFILE
    (
        cd "$SRC/dav1d"
        meson setup build \
            --cross-file "$WORK/dav1d-cross.txt" \
            --prefix="$PREFIX" \
            --default-library=static \
            -Denable_tools=false \
            -Denable_tests=false \
            -Dbuildtype=release \
            -Dc_args="-Os"
        ninja -C build -j"$JOBS" install
    )
fi

# 3. ffmpeg：完整解码器 + 极简编码端。
if [ ! -d "$SRC/ffmpeg" ]; then
    mkdir -p "$SRC/ffmpeg"
    curl -sSL "$FFMPEG_URL" | tar xz -C "$SRC/ffmpeg" --strip-components=1
fi
if [ ! -f "$SRC/ffmpeg/ffmpeg.exe" ]; then
    (
        cd "$SRC/ffmpeg"
        ./configure \
            --prefix="$PREFIX" \
            --target-os=mingw32 \
            --arch=x86_64 \
            --cross-prefix="$CROSS" \
            --pkg-config=pkg-config \
            --pkg-config-flags="--static" \
            --extra-cflags="-I$PREFIX/include -Os" \
            --extra-ldflags="-L$PREFIX/lib -static" \
            --enable-gpl \
            --enable-libx264 \
            --enable-libdav1d \
            --enable-static \
            --disable-shared \
            --enable-small \
            --disable-autodetect \
            --disable-network \
            --disable-hwaccels \
            --disable-avdevice \
            --disable-debug \
            --disable-doc \
            --disable-ffplay \
            --disable-ffprobe \
            --disable-encoders \
            --enable-encoder=libx264 \
            --enable-encoder=aac \
            --disable-muxers \
            --enable-muxer=mp4 \
            --disable-filters \
            --enable-filter=buffer \
            --enable-filter=buffersink \
            --enable-filter=abuffer \
            --enable-filter=abuffersink \
            --enable-filter=format \
            --enable-filter=aformat \
            --enable-filter=scale \
            --enable-filter=aresample \
            --enable-filter=null \
            --enable-filter=anull
        make -j"$JOBS"
    )
fi

"${CROSS}strip" "$SRC/ffmpeg/ffmpeg.exe"
cp "$SRC/ffmpeg/ffmpeg.exe" "$DEST"

# 许可证义务：随产物附带 GPLv3（FFmpeg）、GPLv2（x264）与 BSD（dav1d）文本。
LICENSE_DIR="$(dirname "$DEST")"
[ -f "$SRC/ffmpeg/COPYING.GPLv3" ] && cp "$SRC/ffmpeg/COPYING.GPLv3" "$LICENSE_DIR/FFMPEG-LICENSE.txt"
[ -f "$SRC/x264/COPYING" ] && cp "$SRC/x264/COPYING" "$LICENSE_DIR/X264-LICENSE.txt"
[ -f "$SRC/dav1d/COPYING" ] && cp "$SRC/dav1d/COPYING" "$LICENSE_DIR/DAV1D-LICENSE.txt"

ls -l "$DEST"