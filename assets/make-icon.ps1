# Draws the app icon (an open quire of pages) and writes icon.png and icon.ico next to this script.
Add-Type -AssemblyName System.Drawing
function Get-Colour($hex) { [Drawing.ColorTranslator]::FromHtml($hex) }
function New-Icon([int]$n) {
    $b = New-Object Drawing.Bitmap $n, $n
    $g = [Drawing.Graphics]::FromImage($b)
    $g.SmoothingMode = 'AntiAlias'
    $s = $n / 256.0
    $sheets = @(
        @('#0B6E78', 20, 58, 118, 20, 118, 214, 20, 238),
        @('#4FB7C2', 46, 50, 128, 24, 128, 222, 46, 234),
        @('#0B6E78', 236, 58, 138, 20, 138, 214, 236, 238),
        @('#E3F4F5', 210, 50, 128, 24, 128, 222, 210, 234)
    )
    foreach ($q in $sheets) {
        $pts = New-Object 'Drawing.PointF[]' 4
        for ($i = 0; $i -lt 4; $i++) { $pts[$i] = New-Object Drawing.PointF ([single]($q[1 + 2 * $i] * $s)), ([single]($q[2 + 2 * $i] * $s)) }
        $g.FillPolygon((New-Object Drawing.SolidBrush (Get-Colour $q[0])), $pts)
    }
    $p = New-Object Drawing.Pen (Get-Colour '#0B6E78'), ([single](10 * $s))
    $p.StartCap = 'Round'; $p.EndCap = 'Round'
    foreach ($y in 88, 124, 160) { $g.DrawLine($p, [single](148 * $s), [single](($y - 6) * $s), [single](190 * $s), [single](($y + 7) * $s)) }
    $g.Dispose()
    return $b
}
$png = [Drawing.Imaging.ImageFormat]::Png
(New-Icon 256).Save("$PSScriptRoot\icon.png", $png)
$sizes = 16, 24, 32, 48, 64, 256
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
