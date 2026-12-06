# Builds assets/icon.ico (16..256 px, PNG entries) from assets/logo.svg using Edge + GDI+.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path $PSScriptRoot -Parent
$svg = Join-Path $root "assets\logo.svg"
$ico = Join-Path $root "assets\icon.ico"
$tmp = Join-Path ([IO.Path]::GetTempPath()) "klpd-icon"
New-Item -ItemType Directory -Force $tmp | Out-Null

$edge = @("C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
          "C:\Program Files\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw "Edge not found" }

# Transparent 256 px render of the SVG.
$big = Join-Path $tmp "256.png"
$url = "file:///" + $svg.Replace("\", "/")
& $edge --headless --disable-gpu --default-background-color=00000000 --window-size=256,256 "--screenshot=$big" $url | Out-Null
if (-not (Test-Path $big)) { throw "render failed" }

$src = [Drawing.Image]::FromFile($big)
$entries = @()
foreach ($size in 16, 24, 32, 48, 64, 256) {
    $bmp = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.DrawImage($src, 0, 0, $size, $size)
    $g.Dispose()
    $ms = New-Object IO.MemoryStream
    $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    $entries += [pscustomobject]@{ Size = $size; Data = $ms.ToArray() }
}
$src.Dispose()

$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$entries.Count)
$offset = 6 + 16 * $entries.Count
foreach ($e in $entries) {
    $dim = if ($e.Size -ge 256) { 0 } else { $e.Size }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$e.Data.Length); $w.Write([uint32]$offset)
    $offset += $e.Data.Length
}
foreach ($e in $entries) { $w.Write($e.Data) }
$w.Flush()
[IO.File]::WriteAllBytes($ico, $out.ToArray())
"wrote $ico ($((Get-Item $ico).Length) bytes)"
