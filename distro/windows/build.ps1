# Run on a fresh native Windows runner. Tag artifacts are also accepted for rehearsal.
param(
    [Parameter(Mandatory)][ValidateSet('x86_64','aarch64')][string]$Arch,
    [Parameter(Mandatory)][ValidatePattern('^v\d+\.\d+\.\d+$')][string]$DesktopTag,
    [Parameter(Mandatory)][ValidatePattern('^v\d+\.\d+\.\d+$')][string]$CoreTag,
    [ValidatePattern('^(?:[1-9][0-9]*)?$')][string]$DesktopRunId = ''
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$cpu = if ($Arch -eq 'aarch64') { 'arm64' } else { 'x64' }
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne $cpu) {
    throw "Expected a native Windows $cpu host"
}

function Hash($path) { (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Checksum($file) {
    $digest = Hash $file
    "$digest  $([IO.Path]::GetFileName($file))" | Set-Content "$file.sha256" -Encoding ascii
}
function Read-Build($exe) {
    # Piping also captures the Windows GUI subsystem's stdout.
    & $exe --build-info | ConvertFrom-Json
}
function Get-Release($app, $tag, $stem, $dir, $record) {
    $repo = "MCB-SMART-BOY/$app"
    $commit = gh api "repos/$repo/commits/refs/tags/$tag" --jq .sha
    if ($commit -cnotmatch '^[0-9a-f]{40}$') { throw "Invalid commit for $repo $tag" }
    $zip = "$stem.zip"
    $candidate = $dir -eq 'desktop' -and $DesktopRunId
    if ($candidate) {
        $run = gh api "repos/$repo/actions/runs/$DesktopRunId" | ConvertFrom-Json
        if ($run.repository.full_name -cne $repo -or $run.head_repository.full_name -cne $repo -or
            $run.head_sha -cne $commit -or $run.event -cne 'push' -or $run.path -cne '.github/workflows/ci.yml') {
            throw "Run $DesktopRunId does not build the selected Desktop tag commit"
        }
        gh run download $DesktopRunId --repo $repo --name "desktop-windows-$Arch" --dir candidate
    }
    foreach ($name in @($zip, $record)) {
        foreach ($file in @($name, "$name.sha256")) {
            if ($candidate) {
                Copy-Item -LiteralPath "candidate/$file" -Destination $file
            } else {
                Invoke-WebRequest "https://github.com/$repo/releases/download/$tag/$file" -OutFile $file -MaximumRetryCount 3
            }
        }
        if ((Get-Content "$name.sha256" -Raw).TrimEnd() -cne "$(Hash $name)  $name") {
            throw "Checksum mismatch for $name"
        }
    }
    $meta = Get-Content $record -Raw | ConvertFrom-Json
    if ($meta.repository -cne $repo -or $meta.tag -cne $tag -or $meta.commit -cne $commit -or
        $meta.platform -cne "windows-$Arch" -or $meta.profile -cne 'release' -or
        $meta.asset_sha256.$zip -cne (Hash $zip) -or $meta.workspace_ipc -le 0 -or
        [string]::IsNullOrWhiteSpace($meta.workspace_contract)) {
        throw "Invalid $repo $tag provenance"
    }
    # Extract named members only. Reject missing or ambiguous matches.
    New-Item $dir -ItemType Directory | Out-Null
    $members = @("$app.exe", 'LICENSE', 'third-party-notices.md')
    if ($dir -eq 'desktop') { $members += @('requires.json','README.md') }
    $archive = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $zip).Path)
    try {
        foreach ($name in $members) {
            $entry = @($archive.Entries | Where-Object FullName -CEQ "$stem/$name")
            if ($entry.Count -ne 1) { throw "Missing or duplicate $name" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0], (Join-Path $PWD "$dir/$name"))
        }
    } finally { $archive.Dispose() }
    $exe = "$dir/$app.exe"
    $key = if ($dir -eq 'desktop') { $app } else { "$app.exe" }
    if ($meta.binary_sha256.$key -cne (Hash $exe)) { throw "Wrong $exe" }
    $pe = [IO.BinaryReader]::new([IO.File]::OpenRead((Resolve-Path $exe).Path))
    try {
        $pe.BaseStream.Position = 60
        $pe.BaseStream.Position = $pe.ReadUInt32()
        if ($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne @{x64=0x8664;arm64=0xaa64}[$cpu]) {
            throw "Wrong PE architecture for $exe"
        }
    } finally { $pe.Dispose() }
    $build = Read-Build (Resolve-Path $exe).Path
    if ("v$($build.version)" -cne $tag -or $build.workspace_ipc -ne $meta.workspace_ipc -or
        $build.workspace_contract -cne $meta.workspace_contract) {
        throw "Wrong $exe build"
    }
    if ($dir -eq 'desktop') {
        $req = Get-Content desktop/requires.json -Raw | ConvertFrom-Json
        if ($meta.version -ne $build.version -or $meta.sdk -ne $build.sdk -or
            ([version]$build.version).ToString(2) -ne ([version]$build.sdk).ToString(2) -or
            $req.workspace_ipc -ne $build.workspace_ipc -or
            $req.workspace_contract -cne $build.workspace_contract) { throw 'Wrong Desktop contract' }
    } elseif ($build.program -cne 'mcbtodo' -or $meta.versions.mcbtodo -ne $build.version) {
        throw 'Wrong core identity'
    }
    return $build
}

$work = New-Item "$PSScriptRoot/../../target/msi" -ItemType Directory
Push-Location $work
try {
    $desktop = Get-Release mcbtodo-desktop $DesktopTag "mcbtodo-desktop-windows-$Arch" desktop "provenance-desktop-windows-$Arch.json"
    $core = Get-Release mcbtodo $CoreTag "mcbtodo-cli-windows-$Arch" core "provenance-windows-$Arch.json"
    if ($core.workspace_ipc -ne $desktop.workspace_ipc -or
        $core.workspace_contract -cne $desktop.workspace_contract) { throw 'Incompatible workspace IPC' }
    $env:DOTNET_ROLL_FORWARD = 'Major'
    dotnet tool install --tool-path tools wix --version 5.0.2
    ./tools/wix.exe extension add WixToolset.UI.wixext/5.0.2
    $license = (Get-Content desktop/LICENSE -Raw).Replace('\','\\').Replace('{','\{').Replace('}','\}')
    ('{\rtf1\ansi ' + ($license -replace '\r?\n', '\par ') + '}') | Set-Content license.rtf -Encoding ascii
    New-Item dist -ItemType Directory | Out-Null
    $hashes = [ordered]@{}
    foreach ($product in @('Desktop','Core')) {
        $version = if ($product -eq 'Desktop') { $desktop.version } else { $core.version }
        $name = if ($product -eq 'Desktop') { 'mcbtodo-desktop' } else { 'mcbtodo-cli' }
        $file = "$name-windows-$Arch.msi"
        # A disposable older MSI exercises major upgrades with the same trusted payload.
        foreach ($v in @('0.0.1', $version)) {
            $out = if ($v -eq $version) { "dist/$file" } else { "old-$product.msi" }
            ./tools/wix.exe build "$PSScriptRoot/package.wxs" -arch $cpu -ext WixToolset.UI.wixext -culture en-US -d "Product=$product" -d "Version=$v" -pdbtype none -o $out
        }
        Checksum "dist/$file"
        $hashes[$file] = Hash "dist/$file"
    }
    $record = "dist/provenance-msi-windows-$Arch.json"
    [ordered]@{
        platform="windows-$Arch"; desktop=$desktop; core=$core; asset_sha256=$hashes
        builder_commit=(git rev-parse HEAD); desktop_run_id=$DesktopRunId
        desktop_provenance_sha256=(Hash "provenance-desktop-windows-$Arch.json")
        core_provenance_sha256=(Hash "provenance-windows-$Arch.json")
    } | ConvertTo-Json -Depth 5 | Set-Content $record -Encoding utf8
    Checksum $record
} finally { Pop-Location }
