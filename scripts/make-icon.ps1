# 由 icon.png 生成多尺寸 Windows 图标 icon.ico（BMP/DIB 载荷，兼容性最好）。
# 用法：pwsh -File scripts\make-icon.ps1
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
if (-not $root) { $root = (Get-Location).Path }
$srcPath = Join-Path $root "icon.png"
$outPath = Join-Path $root "icon.ico"

if (-not (Test-Path -LiteralPath $srcPath)) { throw "找不到源图：$srcPath" }

$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)
$source = [System.Drawing.Image]::FromFile($srcPath)

$images = @()
foreach ($s in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.DrawImage($source, (New-Object System.Drawing.Rectangle(0, 0, $s, $s)))
    $g.Dispose()
    $images += , $bmp
}
$source.Dispose()

function Get-DibBytes([System.Drawing.Bitmap]$bmp) {
    $s = $bmp.Width
    $rect = New-Object System.Drawing.Rectangle(0, 0, $s, $s)
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $stride = $data.Stride
    $raw = New-Object byte[] ($stride * $s)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $raw, 0, $raw.Length)
    $bmp.UnlockBits($data)

    $ms = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter($ms)
    # BITMAPINFOHEADER：高度写两倍（XOR + AND）
    $w.Write([int]40)
    $w.Write([int]$s)
    $w.Write([int]($s * 2))
    $w.Write([int16]1)
    $w.Write([int16]32)
    $w.Write([int]0)          # BI_RGB
    $w.Write([int]($s * $s * 4))
    $w.Write([int]0)
    $w.Write([int]0)
    $w.Write([int]0)
    $w.Write([int]0)
    # XOR 位图：自下而上
    for ($y = $s - 1; $y -ge 0; $y--) {
        $w.Write($raw, $y * $stride, $s * 4)
    }
    # AND 掩码：32bpp 时全 0，每行按 4 字节对齐
    $maskRow = [int](([math]::Ceiling($s / 32)) * 4)
    $w.Write((New-Object byte[] ($maskRow * $s)))
    $w.Flush()
    $bytes = $ms.ToArray()
    $w.Dispose(); $ms.Dispose()
    return , $bytes
}

$blobs = @()
foreach ($bmp in $images) { $blobs += , (Get-DibBytes $bmp) }

$stream = [System.IO.File]::Create($outPath)
$bw = New-Object System.IO.BinaryWriter($stream)
$bw.Write([int16]0)                     # reserved
$bw.Write([int16]1)                     # type = icon
$bw.Write([int16]$images.Count)
$offset = 6 + 16 * $images.Count
for ($i = 0; $i -lt $images.Count; $i++) {
    $s = $images[$i].Width
    $bw.Write([byte]$(if ($s -ge 256) { 0 } else { $s }))
    $bw.Write([byte]$(if ($s -ge 256) { 0 } else { $s }))
    $bw.Write([byte]0)                  # 调色板数
    $bw.Write([byte]0)                  # reserved
    $bw.Write([int16]1)                 # planes
    $bw.Write([int16]32)                # bpp
    $bw.Write([int]$blobs[$i].Length)
    $bw.Write([int]$offset)
    $offset += $blobs[$i].Length
}
foreach ($blob in $blobs) { $bw.Write($blob) }
$bw.Flush(); $bw.Dispose(); $stream.Dispose()
foreach ($bmp in $images) { $bmp.Dispose() }

Write-Host ("已生成 {0}（{1} 个尺寸，{2:N1} KB）" -f $outPath, $images.Count, ((Get-Item -LiteralPath $outPath).Length / 1KB))