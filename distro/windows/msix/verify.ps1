# Use Windows PowerShell for the inbox Appx module on both runner families.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:ARCH -notin 'x86_64','aarch64') {
    throw 'Package deployment tests require a disposable native Windows runner.'
}
$dist = Join-Path $PWD 'target\msix\dist'
$vault = Join-Path $PWD 'target\msix\external workspace'
$expectedArch = if ($env:ARCH -eq 'aarch64') { 'Arm64' } else { 'X64' }
if ($env:RUNNER_ARCH -ne $expectedArch -or (Test-Path $vault)) { throw 'Unexpected host or workspace' }
function Get-Sha256([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
$certificatePath = Join-Path $dist 'mcbtodo-windows-msix.cer'
$proofPath = Join-Path $dist 'provenance-windows-msix.json'
if ((Get-Sha256 $certificatePath) -cne $env:CERT_SHA256 -or (Get-Sha256 $proofPath) -cne $env:PROOF_SHA256) {
    throw 'Artifact differs from the package job'
}
$proof = Get-Content -LiteralPath $proofPath -Raw | ConvertFrom-Json
$arch = $env:ARCH
$source = $proof.inputs.$arch
if ($proof.builder_commit -cne $env:GITHUB_SHA -or $proof.run_id -ne $env:GITHUB_RUN_ID -or
    $proof.signing.certificate_sha256 -cne $env:CERT_SHA256 -or $source.platform -cne "windows-$arch") {
    throw 'Unexpected package inputs'
}
$cert = [Security.Cryptography.X509Certificates.X509Certificate2]::new($certificatePath)
$purposes = @($cert.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.37' } |
    ForEach-Object { $_.EnhancedKeyUsages } | ForEach-Object { $_.Value })
$basic = @($cert.Extensions | Where-Object { $_.Oid.Value -eq '2.5.29.19' })
if ($cert.Subject -cne 'CN=MCB-SMART-BOY' -or $cert.Issuer -cne $cert.Subject -or $cert.HasPrivateKey -or
    $purposes.Count -ne 1 -or $purposes[0] -ne '1.3.6.1.5.5.7.3.3' -or
    $basic.Count -ne 1 -or $basic[0].CertificateAuthority) { throw 'Unexpected certificate purpose' }
$trust = "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)"
$ids = @{desktop='MCBSmartBoy.McbtodoDesktop';cli='MCBSmartBoy.McbtodoCLI'}
if (Test-Path $trust) { throw 'Certificate already installed' }
foreach ($name in $ids.Values) {
    if (Get-AppxPackage -Name $name) { throw "Already installed: $name" }
}
function Install-CheckedPackage([string]$Kind, [string]$Suffix) {
    $file = "mcbtodo-$Kind-windows$Suffix"
    $path = Join-Path $dist $file
    if ((Get-Sha256 $path) -cne $proof.asset_sha256.$file) { throw "Digest mismatch: $file" }
    Add-AppxPackage -Path $path -ErrorAction Stop
    $app = Get-AppxPackage -Name $ids[$Kind]
    if ($null -eq $app -or $app.Publisher -cne $cert.Subject -or $app.Status -ne 'Ok' -or
        [string]$app.Architecture -ne $expectedArch -or [string]$app.Version -ne $source.versions.$Kind) {
        throw "Wrong package identity: $file"
    }
    foreach ($property in $source.files.$Kind.PSObject.Properties) {
        if ($property.Name -eq 'AppxManifest.xml') { continue }
        if ((Get-Sha256 (Join-Path $app.InstallLocation $property.Name)) -cne $property.Value) {
            throw "Installed bytes changed: $($property.Name)"
        }
    }
    Write-Host "DEPLOYED $file $($app.PackageFullName)"
    return $app.InstallLocation
}
function Remove-TestPackage([string]$Kind) {
    $app = Get-AppxPackage -Name $ids[$Kind]
    if ($app -and $app.Publisher -ceq $cert.Subject) {
        Remove-AppxPackage -Package $app.PackageFullName -ErrorAction Stop
    }
    if (Get-AppxPackage -Name $ids[$Kind]) { throw "Failed to remove $Kind" }
}
function Test-Workspace([string]$Exe,[string[]]$Arguments) {
    $json = & $Exe --vault $vault workspace @Arguments | Out-String
    if ($LASTEXITCODE) { throw "Workspace failed: $Arguments" }
    return $json | ConvertFrom-Json
}
function Test-Pair([string]$Gui,[string]$Core) {
    $desk = & $Gui --build-info | Out-String | ConvertFrom-Json
    $engine = & $Core --build-info | Out-String | ConvertFrom-Json
    if ($desk.version -cne $source.desktop.version -or $engine.version -cne $source.core.version -or
        $desk.sdk -cne $source.desktop.sdk -or $desk.workspace_ipc -ne $engine.workspace_ipc -or
        $desk.workspace_contract -cne $engine.workspace_contract) { throw 'Installed build mismatch' }
    Write-Host "PAIRED $($desk.version) $($engine.version) IPC $($engine.workspace_ipc)"
}
Remove-Item Env:MCB_SESSION,Env:MCB_VAULT,Env:MCB_RUNTIME_DIR -ErrorAction SilentlyContinue
try {
    Import-Certificate -FilePath $certificatePath -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
    $desktop = Install-CheckedPackage desktop '.msixbundle'
    $gui = Join-Path $desktop 'mcbtodo-desktop.exe'
    $core = Join-Path $desktop 'mcbtodo.exe'
    Test-Pair $gui $core
    $initial = Test-Workspace $core @('init','MSIX')
    if (!$initial.root) { throw 'Missing workspace id' }
    $cli = Install-CheckedPackage cli '.msixbundle'
    Test-Pair $gui (Join-Path $cli 'mcbtodo.exe')
    $alias = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\mcbtodo.exe'
    $aliasInfo = & $alias --build-info | Out-String | ConvertFrom-Json
    if ($aliasInfo.version -cne $source.core.version) { throw 'Console alias did not start the core' }
    Write-Host "ALIAS mcbtodo.exe $($aliasInfo.version)"
    Remove-TestPackage cli
    Test-Pair $gui $core
    Remove-TestPackage desktop
    $desktop = Install-CheckedPackage desktop "-$arch.msix"
    $cli = Install-CheckedPackage cli "-$arch.msix"
    $gui = Join-Path $desktop 'mcbtodo-desktop.exe'
    Test-Pair $gui (Join-Path $cli 'mcbtodo.exe')
    Remove-TestPackage desktop
    $after = Test-Workspace (Join-Path $cli 'mcbtodo.exe') @('head')
    foreach ($key in 'root','epoch','digest') {
        if (!$after.$key -or $initial.$key -cne $after.$key) { throw "Workspace $key changed" }
    }
    Remove-TestPackage cli
    Write-Host 'PRESERVED external workspace root, epoch and digest after both removal orders'
} finally {
    try {
        foreach ($kind in $ids.Keys) { Remove-TestPackage $kind }
    } finally {
        if (Test-Path $trust) { Remove-Item -LiteralPath $trust -Force }
        if (Test-Path $trust) { throw 'Test certificate was retained' }
        Write-Host 'CLEAN no retained test certificate'
    }
}
