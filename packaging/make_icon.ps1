param([string]$Root)
# Generates the mdpad icon: a rounded blue square with a white "M" and down
# arrow (the Markdown mark). Writes assets/mdpad.png (256 px),
# crates/mdpad/assets/mdpad.ico (256/48/32/16) and icon-64.rgba (raw RGBA).
Add-Type -AssemblyName System.Drawing

function New-IconBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = [single]$size
    # rounded square with a vertical gradient
    $m = $s * 0.04; $w = $s - 2 * $m; $r = $s * 0.22
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($m, $m, $r, $r, 180, 90)
    $path.AddArc($m + $w - $r, $m, $r, $r, 270, 90)
    $path.AddArc($m + $w - $r, $m + $w - $r, $r, $r, 0, 90)
    $path.AddArc($m, $m + $w - $r, $r, $r, 90, 90)
    $path.CloseFigure()
    $top = [System.Drawing.Color]::FromArgb(255, 0x2F, 0x81, 0xF7)
    $bot = [System.Drawing.Color]::FromArgb(255, 0x09, 0x5A, 0xC4)
    $rect = New-Object System.Drawing.RectangleF $m, $m, $w, $w
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, $top, $bot, 90.0
    $g.FillPath($brush, $path)
    # "M" as a thick polyline, then a down arrow (the Markdown mark)
    $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::White)
    $pen = New-Object System.Drawing.Pen ([System.Drawing.Color]::White), ($s * 0.085)
    $pen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Miter
    $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Square
    $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Square
    $y0 = $s * 0.68; $y1 = $s * 0.32
    $pts = @(
        (New-Object System.Drawing.PointF ($s * 0.18), $y0),
        (New-Object System.Drawing.PointF ($s * 0.18), $y1),
        (New-Object System.Drawing.PointF ($s * 0.33), ($s * 0.48)),
        (New-Object System.Drawing.PointF ($s * 0.48), $y1),
        (New-Object System.Drawing.PointF ($s * 0.48), $y0)
    )
    $g.DrawLines($pen, $pts)
    # arrow shaft and head
    $ax = $s * 0.70
    $g.FillRectangle($white, ($ax - $s * 0.045), $y1, ($s * 0.09), ($s * 0.20))
    $head = @(
        (New-Object System.Drawing.PointF ($ax - $s * 0.15), ($s * 0.50)),
        (New-Object System.Drawing.PointF ($ax + $s * 0.15), ($s * 0.50)),
        (New-Object System.Drawing.PointF $ax, ($s * 0.70))
    )
    $g.FillPolygon($white, $head)
    $g.Dispose()
    return $bmp
}

function Get-PngBytes($bmp) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    return ,$ms.ToArray()
}

$assets = Join-Path $Root "assets"
$padAssets = Join-Path $Root "crates\mdpad\assets"
New-Item -ItemType Directory -Force $padAssets | Out-Null

# 256 px master PNG
$b256 = New-IconBitmap 256
[System.IO.File]::WriteAllBytes((Join-Path $assets "mdpad.png"), (Get-PngBytes $b256))

# ICO with embedded PNG images (Windows Vista+ format)
$sizes = 256, 48, 32, 16
$images = @()
foreach ($sz in $sizes) { $images += ,(Get-PngBytes (New-IconBitmap $sz)) }
$ico = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $ico
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $sz = $sizes[$i]; $len = $images[$i].Length
    $dim = if ($sz -ge 256) { 0 } else { $sz }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([UInt16]1); $bw.Write([UInt16]32); $bw.Write([UInt32]$len); $bw.Write([UInt32]$offset)
    $offset += $len
}
foreach ($img in $images) { $bw.Write($img) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $padAssets "mdpad.ico"), $ico.ToArray())

# raw 64x64 RGBA for the window icon (no PNG decoder needed at run time)
$b64 = New-IconBitmap 64
$raw = New-Object byte[] (64 * 64 * 4)
$k = 0
for ($y = 0; $y -lt 64; $y++) {
    for ($x = 0; $x -lt 64; $x++) {
        $c = $b64.GetPixel($x, $y)
        $raw[$k] = $c.R; $raw[$k + 1] = $c.G; $raw[$k + 2] = $c.B; $raw[$k + 3] = $c.A
        $k += 4
    }
}
[System.IO.File]::WriteAllBytes((Join-Path $padAssets "icon-64.rgba"), $raw)
"done"
