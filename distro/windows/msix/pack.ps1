# Windows SDK packaging, after both native hosts checked their binaries.
# No reusable signing key, certificate store export or publisher secret.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:RUNNER_ARCH -ne 'X64') {
    throw 'Run only on a disposable native Windows packaging host.'
}
$kits = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
$kit = Get-ChildItem (Join-Path $kits 'bin') -Directory |
    Where-Object { $_.Name -match '^10\.0\.\d+\.\d+$' -and
        (Test-Path "$($_.FullName)\x64\makeappx.exe") -and (Test-Path "$($_.FullName)\x64\signtool.exe") } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (!$kit) { throw 'Missing Windows SDK' }
$make = "$($kit.FullName)\x64\makeappx.exe"
$sign = "$($kit.FullName)\x64\signtool.exe"
$base = Join-Path $PWD 'target\msix'
$dist = New-Item -ItemType Directory -Path "$base\dist"
$inputs = @{}
function Get-Sha256([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Invoke-Pack([string[]]$Arguments) {
    & $make @Arguments
    if ($LASTEXITCODE) { throw "MakeAppx failed ($LASTEXITCODE)" }
}
$products = @('desktop','cli')
$architectures = @('x86_64','aarch64')
foreach ($arch in $architectures) {
    $stage = Join-Path $base $arch
    $r = Get-Content "$stage\inputs.json" -Raw | ConvertFrom-Json -AsHashtable
    if ($r.platform -cne "windows-$arch" -or $r.builder_commit -cne $env:GITHUB_SHA -or
        "v$($r.desktop.version)" -cne $env:DESKTOP_TAG -or "v$($r.core.version)" -cne $env:CORE_TAG -or
        $r.desktop_run_id -cne [string]$env:DESKTOP_RUN_ID -or
        $r.desktop.workspace_ipc -ne $r.core.workspace_ipc -or
        $r.desktop.workspace_contract -cne $r.core.workspace_contract) { throw "Unexpected inputs for $arch" }
    $inputs[$arch] = $r
    foreach ($kind in $products) {
        $dir = Join-Path $stage $kind
        $list = $r.files[$kind]
        $files = @(Get-ChildItem $dir -Recurse -Force -File)
        if ($files.Count -ne $list.Count) { throw 'Unexpected payload file count' }
        foreach ($file in $files) {
            $entry = [IO.Path]::GetRelativePath($dir,$file.FullName).Replace('\','/')
            if ($file.LinkType -or !$list.Contains($entry) -or (Get-Sha256 $file.FullName) -cne $list[$entry]) {
                throw "Unexpected payload file $entry"
            }
        }
    }
}
foreach ($kind in $products) {
    $folder = New-Item -ItemType Directory -Path "$base\unsigned-$kind"
    $version = $inputs.x86_64.versions[$kind]
    foreach ($arch in $architectures) {
        if ($version -cne $inputs[$arch].versions[$kind]) { throw 'Architecture version mismatch' }
        $name = "mcbtodo-$kind-windows-$arch.msix"
        Invoke-Pack @('pack','/d',"$base\$arch\$kind",'/p',"$folder\$name",'/h','SHA256','/no')
    }
    # Bundle the unsigned inputs first. Only the outer signature is required.
    Invoke-Pack @('bundle','/d',"$folder",'/p',"$dist\mcbtodo-$kind-windows.msixbundle",'/bv',$version,'/no')
    Copy-Item "$folder\*.msix" $dist
}
$certificate = New-SelfSignedCertificate -Type Custom -Subject 'CN=MCB-SMART-BOY' -KeyUsage DigitalSignature `
    -KeyAlgorithm RSA -KeyLength 3072 -HashAlgorithm SHA256 -KeyExportPolicy NonExportable `
    -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddYears(2) `
    -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3','2.5.29.19={critical}{text}')
try {
    $public = "$dist\mcbtodo-windows-msix.cer"
    [IO.File]::WriteAllBytes($public, $certificate.RawData)
    $hash = Get-Sha256 $public
    $payload = @{}
    $packages = @(Get-ChildItem $dist -File | Where-Object Extension -in '.msix','.msixbundle')
    if ($packages.Count -ne 6) { throw 'Expected four packages and two bundles' }
    foreach ($file in $packages) {
        & $sign sign /fd SHA256 /sha1 $certificate.Thumbprint /s My $file.FullName
        if ($LASTEXITCODE) { throw "SignTool failed for $($file.Name)" }
        $payload[$file.Name] = Get-Sha256 $file.FullName
    }
    $proof = [ordered]@{
        builder_commit=$env:GITHUB_SHA
        run_id=$env:GITHUB_RUN_ID
        run_attempt=$env:GITHUB_RUN_ATTEMPT
        windows_sdk=$kit.Name
        inputs=$inputs
        asset_sha256=$payload
        signing=[ordered]@{
            publisher=$certificate.Subject
            certificate_sha256=$hash
            kind='self-signed, single build, code signing only'
            expires=$certificate.NotAfter.ToUniversalTime().ToString('o')
        }
    }
    $proof | ConvertTo-Json -Depth 12 | Set-Content "$dist\provenance-windows-msix.json" -Encoding utf8NoBOM
    $records = Get-ChildItem $dist -File | Sort-Object Name | ForEach-Object {
        "$(Get-Sha256 $_.FullName)  $($_.Name)"
    }
    $records | Write-Output
    $records | Set-Content "$dist\SHA256SUMS-windows-msix" -Encoding ascii
    "cert_sha256=$hash" >> $env:GITHUB_OUTPUT
    "proof_sha256=$(Get-Sha256 "$dist\provenance-windows-msix.json")" >> $env:GITHUB_OUTPUT
} finally {
    Remove-Item -LiteralPath $certificate.PSPath -DeleteKey -Force
}
