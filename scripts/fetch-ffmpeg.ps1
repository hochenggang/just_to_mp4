# 下载静态编译的 ffmpeg 并放到 assets/bin，供 CI 的 release 构建嵌入产物。
# 本地也可以用：pwsh -File scripts/fetch-ffmpeg.ps1
param(
    [string]$Dest = "assets/bin/ffmpeg.exe",
    [string]$Url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
)

$ErrorActionPreference = "Stop"

New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Dest) | Out-Null

$zip = Join-Path $env:TEMP "ffmpeg-static.zip"
$extract = Join-Path $env:TEMP "ffmpeg-static"

Write-Host "下载 $Url"
Invoke-WebRequest -Uri $Url -OutFile $zip
if (Test-Path $extract) { Remove-Item -Recurse -Force $extract }
Expand-Archive -Path $zip -DestinationPath $extract -Force

$exe = Get-ChildItem $extract -Recurse -Filter ffmpeg.exe | Select-Object -First 1
if (-not $exe) { throw "压缩包里没找到 ffmpeg.exe" }
Copy-Item $exe.FullName $Dest -Force

# 许可证义务：把随包的许可证文本一起留下来，发布时随产物分发。
$license = Get-ChildItem $extract -Recurse -Include LICENSE.txt, LICENSE, COPYING.GPLv3 |
    Select-Object -First 1
if ($license) {
    Copy-Item $license.FullName "assets/bin/FFMPEG-LICENSE.txt" -Force
}

& $Dest -hide_banner -version | Select-Object -First 1
$encoders = & $Dest -hide_banner -encoders 2>&1
if (-not ($encoders -match "libx264")) { throw "下载的 ffmpeg 不含 libx264，不能用于本工具" }

Write-Host "ffmpeg 已就位：$Dest"