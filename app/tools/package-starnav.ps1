using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates
using namespace System.IO.Compression

# PowerShell 7 on Windows. Use the existing runtime assets and rebuild the product.
param([string]$Repository='Walkersifolia/StarNav', [string]$FromVersion, [string[]]$ChangedFiles=@(), [string]$RuntimeDirectory='StarNav')
$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$project = Split-Path -Parent $app
$runtime = Join-Path $project $RuntimeDirectory
$work = Join-Path $app 'target\scratch'
$env:TEMP = $env:TMP = $env:TMPDIR = $work
$null = [IO.Directory]::CreateDirectory($work)
$dist = [IO.Directory]::CreateDirectory((Join-Path $project 'dist')).FullName
$version = (Select-String -LiteralPath "$app\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value

# Only the public certificate is handed to SignTool and the application.
$keyPath = Join-Path $project 'StarNav-signing.dpapi'
$sha = [HashAlgorithmName]::SHA256
$padding = [RSASignaturePadding]::Pkcs1
$scope = [DataProtectionScope]::CurrentUser
if ([IO.File]::Exists($keyPath)) {
    $pfx = [ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyPath), $null, $scope)
    $cert = [X509Certificate2]::new($pfx, [string]::Empty, [X509KeyStorageFlags]::EphemeralKeySet)
    $rsa = [RSACertificateExtensions]::GetRSAPrivateKey($cert)
} else {
    $rsa = [RSA]::Create(3072)
    $req = [CertificateRequest]::new('CN=StarNav, O=WalkerTian', $rsa, $sha, $padding)
    $uses = [OidCollection]::new()
    $null = $uses.Add([Oid]::new('1.3.6.1.5.5.7.3.3'))
    $req.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($uses, $false))
    $req.CertificateExtensions.Add([X509KeyUsageExtension]::new([X509KeyUsageFlags]::DigitalSignature, $true))
    $now = [DateTimeOffset]::UtcNow
    $cert = $req.CreateSelfSigned($now, $now.AddYears(5))
    $pfx = $cert.Export([X509ContentType]::Pfx, [string]::Empty)
    [IO.File]::WriteAllBytes($keyPath, [ProtectedData]::Protect($pfx, $null, $scope))
}
$public = [Convert]::ToBase64String($cert.RawData)
$pin = $cert.GetCertHashString($sha)
& "$PSScriptRoot\build-starnav.ps1" -ProgramOnly -Runtime $RuntimeDirectory -Repository $Repository -PublisherSha256 $pin -ProjectCertificate $public
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$cer = Join-Path $work 'StarNav.cer'
[IO.File]::WriteAllBytes($cer, $cert.RawData)
function Sign-Product([string]$file) {
    $base = Join-Path $work ([IO.Path]::GetFileName($file))
    & signtool.exe sign /fd SHA256 /f $cer /dg $work $file
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $digest = [Convert]::FromBase64String([IO.File]::ReadAllText("$base.dig"))
    $sig = $rsa.SignHash($digest, $sha, $padding)
    [IO.File]::WriteAllText("$base.dig.signed", [Convert]::ToBase64String($sig), [Text.Encoding]::ASCII)
    & signtool.exe sign /fdws /di $work $file
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Remove-Item -LiteralPath "$base.dig","$base.dig.signed","$base.p7u"
}

$program = @('StarNav.exe', 'capture/PanelReader.exe')
foreach ($path in $program) { Sign-Product (Join-Path $runtime $path) }
$assets = @(
    'msvcp140.dll','msvcp140_1.dll','vcruntime140.dll','vcruntime140_1.dll',
    'ocr/inference.onnx','ocr/inference.yml','ocr/onnxruntime.dll',
    'data/nyx1.json','data/terrain.png','data/wetland.png'
) + @(Get-ChildItem -LiteralPath "$runtime\data" -Filter '*.webp' -File | ForEach-Object { 'data/' + $_.Name })

$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$info = Join-Path $work 'StarNavSetupVersion.cs'
$paths = (($program + $assets) | ForEach-Object { '"' + $_ + '"' }) -join ','
[IO.File]::WriteAllText($info, @"
using System.Reflection;
[assembly: AssemblyProduct("StarNav")]
[assembly: AssemblyCompany("WalkerTian")]
[assembly: AssemblyVersion("$version.0")]
#if UNINSTALL
[assembly: AssemblyTitle("StarNav Uninstall")]
internal static class StarNavFiles { public static readonly string[] Installed = { $paths }; }
#else
[assembly: AssemblyTitle("StarNav Setup")]
#endif
"@)
$uninstall = Join-Path $runtime 'Uninstall.exe'
& $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /utf8output /define:UNINSTALL `
    /reference:System.Drawing.dll /reference:System.Windows.Forms.dll /reference:System.Core.dll `
    "/win32icon:$app\ui\starnav.ico" "/out:$uninstall" "$PSScriptRoot\StarNavUninstall.cs" $info
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Sign-Product $uninstall
$program += 'Uninstall.exe'
function Write-Setup([string]$suffix, [string[]]$files) {
    $setup = Join-Path $dist "StarNav-$version-$suffix.exe"
    $payload = Join-Path $work 'StarNav.payload'
    $z = [ZipArchive]::new([IO.File]::Create($payload), [ZipArchiveMode]::Create)
    $size = 0L
    foreach ($relative in $files) {
        $level = if ($relative -match '\.(webp|png)$') { [CompressionLevel]::NoCompression } else { [CompressionLevel]::Optimal }
        $inputFile = [IO.File]::OpenRead((Join-Path $runtime $relative))
        $size += $inputFile.Length
        $entry = $z.CreateEntry($relative, $level).Open()
        $inputFile.CopyTo($entry)
        $entry.Dispose()
        $inputFile.Dispose()
    }
    $z.Dispose()
    & $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /utf8output `
        /reference:System.Drawing.dll /reference:System.Windows.Forms.dll /reference:System.IO.Compression.dll `
        "/win32icon:$app\ui\starnav.ico" "/resource:$payload,StarNav.payload" "/out:$setup" `
        "$PSScriptRoot\StarNavSetup.cs" $info
    $code = $LASTEXITCODE
    Remove-Item -LiteralPath $payload
    if ($code -ne 0) { exit $code }
    Sign-Product $setup
    Write-Output "$setup : $((Get-Item -LiteralPath $setup).Length) bytes, installed files: $size bytes"
}
Write-Setup 'Setup' ($program + $assets)
if ($FromVersion) {
    Write-Setup "from-$FromVersion" ($program + @($assets | Where-Object { $_ -in $ChangedFiles }))
}
Remove-Item -LiteralPath $info,$cer
$rsa.Dispose()
$cert.Dispose()

# dist contains only the current release, including patches targeting that release.
foreach ($package in Get-ChildItem -LiteralPath $dist -File -Filter 'StarNav-*.exe') {
    if ($package.Name -match '^StarNav-(\d+\.\d+\.\d+)-(?:Setup|from-\d+\.\d+\.\d+)\.exe$' -and
        [version]$Matches[1] -lt [version]$version) {
        Remove-Item -LiteralPath $package.FullName
    }
}
