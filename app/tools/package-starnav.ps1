using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates
using namespace System.IO.Compression

# PowerShell 7 on Windows. Use the existing runtime assets and rebuild the product.
param([string]$Repository='Walkersifolia/StarNav', [string]$RuntimeDirectory='StarNav',
      [string]$ProgramDirectory=$RuntimeDirectory)
$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$project = Split-Path -Parent $app
$runtime = Join-Path $project $RuntimeDirectory
$programRoot = Join-Path $project $ProgramDirectory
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
$assets = @(
    'msvcp140.dll','msvcp140_1.dll','vcruntime140.dll','vcruntime140_1.dll',
    'ocr/inference.onnx','ocr/inference.yml','ocr/onnxruntime.dll',
    'data/nyx1.json','data/terrain.png','data/wetland.png'
) + @(Get-ChildItem -LiteralPath "$runtime\data" -Filter '*.webp' -File | ForEach-Object { 'data/' + $_.Name })

# Each ZIP member is independently addressable. Its compressed content identifies
# the resource version; the player's installed build already knows these IDs.
$payload = Join-Path $work 'StarNav.payload'
$output = [IO.File]::Create($payload)
$headers = [IO.BinaryReader]::new($output)
$zip = [ZipArchive]::new($output, [ZipArchiveMode]::Create, $true)
$parts = [ordered]@{}
function Add-PayloadEntry([string]$relative, [string]$root) {
    $src = [IO.File]::OpenRead((Join-Path $root $relative))
    $length = $src.Length
    $header = $output.Position
    $level = if ($relative -match '\.(webp|png)$') { [CompressionLevel]::NoCompression } else { [CompressionLevel]::Optimal }
    $entry = $zip.CreateEntry($relative,$level)
    $stream = $entry.Open()
    $src.CopyTo($stream)
    $stream.Dispose()
    $src.Dispose()
    $end = $output.Position
    # Seekable ZIP: local header, file name, extra field, then the packed bytes.
    $output.Position = $header + 8
    $method = $headers.ReadUInt16()
    $output.Position = $header + 26
    $offset = $header + 30 + $headers.ReadUInt16() + $headers.ReadUInt16()
    $output.Position = $offset
    $bytes = $headers.ReadBytes([int]($end - $offset))
    $parts[$relative] = [ordered]@{
        offset=$offset; packed=$bytes.Length; length=$length; method=$method
        id=[Convert]::ToHexString([SHA256]::HashData($bytes)).ToLowerInvariant()
    }
}
foreach ($path in $assets) { Add-PayloadEntry $path $runtime }
$ids = @{}
foreach ($path in $assets) { $ids[$path] = $parts[$path].id }
$env:STARNAV_RESOURCE_IDS = ConvertTo-Json -InputObject $ids -Compress
& "$PSScriptRoot\build-starnav.ps1" -ProgramOnly -Runtime $ProgramDirectory -Repository $Repository -PublisherSha256 $pin -ProjectCertificate $public
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
foreach ($path in $program) { Sign-Product (Join-Path $programRoot $path) }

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
$uninstall = Join-Path $programRoot 'Uninstall.exe'
& $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /utf8output /define:UNINSTALL `
    /reference:System.Drawing.dll /reference:System.Windows.Forms.dll /reference:System.Core.dll `
    "/win32icon:$app\ui\starnav.ico" "/out:$uninstall" "$PSScriptRoot\StarNavUninstall.cs" $info
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Sign-Product $uninstall
$program += 'Uninstall.exe'
foreach ($path in $program) { Add-PayloadEntry $path $programRoot }
$zip.Dispose()
$headers.Dispose()

# The small, signed installer for selected members travels inside the offline EXE.
$agent = Join-Path $work 'StarNavUpdate.exe'
$setup = Join-Path $dist "StarNav-$version-Setup.exe"
$rows = foreach ($path in $parts.Keys) {
    $part = $parts[$path]
    'new Part("{0}",{1},{2},{3},"{4}")' -f $path,$part.packed,$part.length,$part.method,$part.id
}
[IO.File]::AppendAllText($info, @"

#if PARTS
internal static class StarNavFiles {
    internal static readonly Part[] Files = { $($rows -join ",`n") };
}
#endif
"@)
function Write-Setup([string]$target,[string[]]$resources) {
    & $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /utf8output `
        /reference:System.Drawing.dll /reference:System.Windows.Forms.dll /reference:System.IO.Compression.dll `
        "/win32icon:$app\ui\starnav.ico" @resources "/out:$target" `
        "$PSScriptRoot\StarNavSetup.cs" $info
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Sign-Product $target
}
Write-Setup $agent @('/define:PARTS')
Write-Setup $setup @("/resource:$payload,StarNav.payload","/resource:$agent,StarNav.update")

# Resolve the two managed resource offsets in this build, not fixed PE addresses.
$pe = [Reflection.PortableExecutable.PEReader]::new([IO.File]::OpenRead($setup))
$md = [Reflection.Metadata.PEReaderExtensions]::GetMetadataReader($pe)
$start = 0
$null = $pe.PEHeaders.TryGetDirectoryOffset($pe.PEHeaders.CorHeader.ResourcesDirectory,[ref]$start)
$resources = @{}
foreach ($handle in $md.ManifestResources) {
    $item = $md.GetManifestResource($handle)
    $resources[$md.GetString($item.Name)] = $start + $item.Offset + 4
}
$pe.Dispose()
$programBytes = [IO.File]::ReadAllBytes($agent)
$catalogue = [ordered]@{
    version=$version; offset=$resources['StarNav.update']; length=$programBytes.Length
    digest=[Convert]::ToHexString([SHA256]::HashData($programBytes)).ToLowerInvariant()
    payload=$resources['StarNav.payload']; files=@(foreach ($path in $parts.Keys) {
        $p=$parts[$path]
        [ordered]@{name=$path; offset=$p.offset; packed=$p.packed; id=$p.id}
    })
}
$index = Join-Path (Split-Path -Parent $runtime) 'app\update.json'
[IO.File]::WriteAllText($index, (ConvertTo-Json -InputObject $catalogue -Depth 4 -Compress))
Remove-Item -LiteralPath $info,$cer,$agent,$payload
Write-Output "$setup : $((Get-Item -LiteralPath $setup).Length) bytes; program: $($programBytes.Length + ($program | ForEach-Object {$parts[$_].packed} | Measure-Object -Sum).Sum) bytes; catalogue: $index"
$rsa.Dispose()
$cert.Dispose()

# Keep the current offline installer.
foreach ($package in Get-ChildItem -LiteralPath $dist -File -Filter 'StarNav-*.exe') {
    if ($package.Name -match '^StarNav-(\d+\.\d+\.\d+)-(?:Setup|from-\d+\.\d+\.\d+)\.exe$' -and
        [version]$Matches[1] -lt [version]$version) {
        Remove-Item -LiteralPath $package.FullName
    }
}
