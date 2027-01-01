$ErrorActionPreference = 'Stop'
$url = 'https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-anime.onnx'
$sha = 'F15622D853E8260172812B657053460E20806F04B9E05147D49AF7BED31A6E99'
$dir = Join-Path $PSScriptRoot 'model'
$out = Join-Path $dir 'isnet-anime.onnx'
if (Test-Path $out) { 'The model is already here.'; return }
New-Item -ItemType Directory -Force $dir | Out-Null
'Downloading 176 MB...'
$ProgressPreference = 'SilentlyContinue'
Invoke-WebRequest $url -OutFile "$out.part" -UseBasicParsing
if ((Get-FileHash "$out.part" -Algorithm SHA256).Hash -ne $sha) { Remove-Item "$out.part"; throw 'The download is damaged. Try again.' }
Move-Item "$out.part" $out
'Done. Noren will use it for the next wallpaper.'
