# Local Windows x64 development bundle. No download of the game catalogue or the OCR model.
# Run in a new PowerShell process; environment overrides apply to this build only.
param([string]$Repository='Walkersifolia/StarNav', [string]$PublisherSha256, [switch]$ProgramOnly,
      [string]$ProjectCertificate)
$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$project = Split-Path -Parent $app
$env:CARGO_HOME = Join-Path $app '.cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $app 'target'
$env:TEMP = $env:TMP = Join-Path $env:CARGO_TARGET_DIR 'scratch'
$null = [IO.Directory]::CreateDirectory($env:TEMP)
$env:CARGO_TERM_COLOR = 'never'
$env:STARNAV_RELEASE_REPOSITORY = $Repository
$env:STARNAV_PUBLISHER_SHA256 = $PublisherSha256
$env:STARNAV_PROJECT_CERT = $ProjectCertificate
$kits = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
$rc = Get-ChildItem -Path (Join-Path $kits 'bin\10.*\x64\rc.exe') | Sort-Object FullName -Descending | Select-Object -First 1
$env:PATH = $rc.DirectoryName + ';' + [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + $env:PATH
$output = Join-Path $project 'StarNav'
$release = Join-Path $env:CARGO_TARGET_DIR 'release'

& cargo build --release --locked --manifest-path (Join-Path $app 'Cargo.toml') -j 6
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

foreach ($folder in 'data','ocr','capture','licenses') {
    $null = [IO.Directory]::CreateDirectory((Join-Path $output $folder))
}
# Use an explicit list; never include the research screenshots, experimental tools, or player files.
function Put([string]$source, [string]$name) {
    Copy-Item -LiteralPath $source -Destination (Join-Path $output $name) -ErrorAction Stop
}
Put "$release\StarNav.exe" 'StarNav.exe'
Put "$release\capture\PanelReader.exe" 'capture\PanelReader.exe'
Put "$project\LICENSE" 'licenses\StarNav-MIT.txt'
Put "$app\native\components.txt" 'licenses\components.txt'
# The private checkout already contains the runtime maps, OCR models and libraries.
if ($ProgramOnly) { Write-Output (Join-Path $output 'StarNav.exe'); return }
$assets = Join-Path $app 'third_party\pp-ocrv6-medium'
$ort = Join-Path $app 'third_party\onnxruntime-1.23.2'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem -LiteralPath (Join-Path $vs 'VC\Redist\MSVC') -Directory |
    Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'x64\Microsoft.VC143.CRT' } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Container } | Select-Object -First 1
foreach ($file in 'nyx1.json','terrain.png','wetland.png') { Put "$app\data\$file" "data\$file" }
$surfaces = @(
    'hurston','arial','aberdeen','magda','ita','crusader','orison','cellin','daymar','yela','arccorp',
    'lyria','wala','microtech','calliope','clio','euterpe',
    'pyro-i','monox','bloom','pyro-iv','ignis','vatra','adir','fairo','fuego','vuur','terminus'
)
& python.exe -B -X utf8 (Join-Path $PSScriptRoot 'catalog\pack_maps.py') @surfaces
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
foreach ($file in 'inference.onnx','inference.yml') { Put "$assets\$file" "ocr\$file" }
Put "$ort\capi\onnxruntime.dll" 'ocr\onnxruntime.dll'
foreach ($file in 'msvcp140.dll','msvcp140_1.dll','vcruntime140.dll','vcruntime140_1.dll') { Put "$crt\$file" $file }
Put "$ort\LICENSE" 'licenses\ONNX-Runtime.txt'
Put "$ort\ThirdPartyNotices.txt" 'licenses\ONNX-ThirdPartyNotices.txt'
Write-Output (Join-Path $output 'StarNav.exe')
