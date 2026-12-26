# Draws the app icon and writes icon.png and icon.ico next to this script. Shapes use a 64-unit grid, as in logo.svg.
# At 24 pixels and below the letters "PDF" can't be read, so those sizes get a simpler page with a large Q.
Add-Type -AssemblyName System.Drawing
$dark = [Drawing.ColorTranslator]::FromHtml('#A81C1C')
$page = [Drawing.ColorTranslator]::FromHtml('#E2483F')
$fold = [Drawing.ColorTranslator]::FromHtml('#F9BDB4')
function Get-RoundPen($colour, [single]$width) {
    $p = New-Object Drawing.Pen $colour, $width
    $p.StartCap = 'Round'; $p.EndCap = 'Round'; $p.LineJoin = 'Round'
    return $p
}
function Add-Page($g, [single]$bottom) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $p.AddLine(15, 1, 43, 1); $p.AddLine(43, 1, 55, 13)
    $p.AddArc(43, $bottom - 12, 12, 12, 0, 90); $p.AddArc(9, $bottom - 12, 12, 12, 90, 90); $p.AddArc(9, 1, 12, 12, 180, 90)
    $p.CloseFigure()
    $g.FillPath((New-Object Drawing.SolidBrush $page), $p)
    $f = New-Object Drawing.Drawing2D.GraphicsPath
    $f.AddLine(43, 1, 55, 13); $f.AddLine(55, 13, 47, 13); $f.AddArc(43, 5, 8, 8, 90, 90); $f.CloseFigure()
    $g.FillPath((New-Object Drawing.SolidBrush $fold), $f)
}
function Add-Q($g, [single]$x, [single]$y, [single]$r, [single]$w) {
    $p = Get-RoundPen ([Drawing.Color]::White) $w
    $g.DrawEllipse($p, $x - $r, $y - $r, 2 * $r, 2 * $r)
    $g.DrawLine($p, [single]($x + $r * 0.38), [single]($y + $r * 0.38), [single]($x + $r * 1.1), [single]($y + $r * 1.1))
}
function Add-Banner($g) {
    $b = New-Object Drawing.Drawing2D.GraphicsPath
    $b.AddArc(1, 37, 10, 10, 180, 90); $b.AddArc(53, 37, 10, 10, 270, 90); $b.AddArc(53, 53, 10, 10, 0, 90); $b.AddArc(1, 53, 10, 10, 90, 90); $b.CloseFigure()
    $g.FillPath((New-Object Drawing.SolidBrush $dark), $b)
    $l = New-Object Drawing.Drawing2D.GraphicsPath
    $l.AddLine(10, 58, 10, 42); $l.AddLine(10, 42, 16, 42); $l.AddArc(11.3, 42, 9.4, 9.4, 270, 180); $l.AddLine(16, 51.4, 10, 51.4)
    $l.StartFigure(); $l.AddLine(27, 42, 31, 42); $l.AddArc(23, 42, 16, 16, 270, 180); $l.AddLine(31, 58, 27, 58); $l.CloseFigure()
    $l.StartFigure(); $l.AddLine(46, 58, 46, 42); $l.AddLine(46, 42, 54.5, 42)
    $l.StartFigure(); $l.AddLine(46, 50, 53, 50)
    $g.DrawPath((Get-RoundPen ([Drawing.Color]::White) 4.6), $l)
}
function New-Icon([int]$n) {
    $b = New-Object Drawing.Bitmap $n, $n
    $g = [Drawing.Graphics]::FromImage($b)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($n / 64, $n / 64)
    if ($n -le 24) { Add-Page $g 63; Add-Q $g 31 35 13 8 } else { Add-Page $g 57; Add-Q $g 30 20 10.5 5.6; Add-Banner $g }
    $g.Dispose()
    return $b
}
$png = [Drawing.Imaging.ImageFormat]::Png
(New-Icon 256).Save("$PSScriptRoot\icon.png", $png)
$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$images = New-Object System.Collections.ArrayList
foreach ($n in $sizes) { $m = New-Object IO.MemoryStream; (New-Icon $n).Save($m, $png); [void]$images.Add($m.ToArray()) }
$ms = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $ms
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$at = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $v = [byte]($sizes[$i] % 256)
    $w.Write($v); $w.Write($v); $w.Write([byte]0); $w.Write([byte]0); $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$i].Length); $w.Write([uint32]$at)
    $at += $images[$i].Length
}
foreach ($d in $images) { $w.Write([byte[]]$d) }
$w.Flush()
[IO.File]::WriteAllBytes("$PSScriptRoot\icon.ico", $ms.ToArray())
