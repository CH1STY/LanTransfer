$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$assetDir = Join-Path $PSScriptRoot '../assets'
New-Item -ItemType Directory -Force $assetDir | Out-Null
$canvas = New-Object System.Drawing.Bitmap 1024,1024
$graphics = [System.Drawing.Graphics]::FromImage($canvas)
$graphics.SmoothingMode = 'AntiAlias'
$graphics.Clear([System.Drawing.Color]::Transparent)
$shape = New-Object System.Drawing.Drawing2D.GraphicsPath
$shape.AddArc(32,32,320,320,180,90)
$shape.AddArc(672,32,320,320,270,90)
$shape.AddArc(672,672,320,320,0,90)
$shape.AddArc(32,672,320,320,90,90)
$shape.CloseFigure()
$background = New-Object System.Drawing.SolidBrush ([System.Drawing.ColorTranslator]::FromHtml('#142B38'))
$graphics.FillPath($background,$shape)
$mint = New-Object System.Drawing.Pen ([System.Drawing.ColorTranslator]::FromHtml('#72E5BF')),80
$mint.StartCap = 'Round'; $mint.EndCap = 'Round'; $mint.LineJoin = 'Round'
$white = New-Object System.Drawing.Pen ([System.Drawing.ColorTranslator]::FromHtml('#F1F7FA')),80
$white.StartCap = 'Round'; $white.EndCap = 'Round'; $white.LineJoin = 'Round'
# Two opposing paths: send and receive, legible even at 16 px.
$graphics.DrawLine($mint,256,360,760,360)
$graphics.DrawLine($mint,760,360,620,220)
$graphics.DrawLine($mint,760,360,620,500)
$graphics.DrawLine($white,768,664,264,664)
$graphics.DrawLine($white,264,664,404,804)
$graphics.DrawLine($white,264,664,404,524)
$frames = @()
foreach ($size in @(16,20,24,32,40,48,64,128,256)) {
    $image = New-Object System.Drawing.Bitmap $size,$size
    $g = [System.Drawing.Graphics]::FromImage($image)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
    $g.DrawImage($canvas,0,0,$size,$size)
    $stream = New-Object System.IO.MemoryStream
    $image.Save($stream,[System.Drawing.Imaging.ImageFormat]::Png)
    $frames += ,@{Size=$size; Bytes=$stream.ToArray()}
    if ($size -eq 256) {
        $image.Save((Join-Path $assetDir 'icon.png'),[System.Drawing.Imaging.ImageFormat]::Png)
        $rgba = New-Object byte[] ($size*$size*4)
        for ($y=0; $y -lt $size; $y++) { for ($x=0; $x -lt $size; $x++) {
            $color = $image.GetPixel($x,$y); $i = ($y*$size+$x)*4
            $rgba[$i]=$color.R; $rgba[$i+1]=$color.G; $rgba[$i+2]=$color.B; $rgba[$i+3]=$color.A
        }}
        [System.IO.File]::WriteAllBytes((Join-Path $assetDir 'icon.rgba'),$rgba)
    }
    $g.Dispose(); $image.Dispose(); $stream.Dispose()
}
$output = [System.IO.File]::Create((Join-Path $assetDir 'LANTransfer.ico'))
$writer = New-Object System.IO.BinaryWriter $output
$writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$frames.Count)
$offset = 6 + 16*$frames.Count
foreach ($frame in $frames) {
    $dimension = $frame.Size % 256
    $writer.Write([byte]$dimension); $writer.Write([byte]$dimension)
    $writer.Write([byte]0); $writer.Write([byte]0)
    $writer.Write([uint16]1); $writer.Write([uint16]32)
    $writer.Write([uint32]$frame.Bytes.Length); $writer.Write([uint32]$offset)
    $offset += $frame.Bytes.Length
}
foreach ($frame in $frames) { $writer.Write([byte[]]$frame.Bytes) }
$writer.Dispose(); $canvas.Dispose(); $graphics.Dispose()
$mint.Dispose(); $white.Dispose(); $background.Dispose(); $shape.Dispose()
Write-Host 'Generated assets/LANTransfer.ico, icon.png and icon.rgba'
