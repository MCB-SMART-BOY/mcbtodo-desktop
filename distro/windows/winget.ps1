# Generate one local singleton manifest per verified, standalone core MSI.
# This only writes release files. It never registers a package or changes WinGet settings.
param([Parameter(Mandatory)][string]$Dist)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$files = @(Get-ChildItem -LiteralPath $Dist -File -Filter 'mcbtodo-cli-windows-*.msi')
if (!$files.Count) { throw 'Missing standalone core MSI' }
foreach ($file in $files) {
    $name = $file.Name
    if ($name -cnotmatch '^mcbtodo-cli-windows-(x86_64|aarch64)\.msi$') { throw "Unexpected $name" }
    $arch = $Matches[1]
    $cpu = if ($arch -eq 'x86_64') { 'x64' } else { 'arm64' }
    $record = Get-Content (Join-Path $Dist "provenance-msi-windows-$arch.json") -Raw | ConvertFrom-Json
    $version = $record.core.version
    $sha = (Get-FileHash $file.FullName -Algorithm SHA256).Hash
    if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$' -or $record.core.program -cne 'mcbtodo' -or
        $record.platform -cne "windows-$arch" -or $record.asset_sha256.$name -ne $sha) {
        throw "Core MSI identity or checksum mismatch for $name"
    }
    $manifest = "mcbtodo-cli-windows-$arch.winget.yaml"
    $output = Join-Path $Dist $manifest
    @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.singleton.1.6.0.schema.json
PackageIdentifier: MCB-SMART-BOY.mcbtodo
PackageVersion: "$version"
PackageLocale: en-US
Publisher: MCB-SMART-BOY
PackageName: mcbtodo
License: Apache-2.0
ShortDescription: Standalone mcbtodo CLI and SQLite workspace core.
InstallerType: msi
Scope: machine
UpgradeBehavior: install
Installers:
  - Architecture: $cpu
    InstallerUrl: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v$version/$name
    InstallerSha256: $sha
    AppsAndFeaturesEntries:
      - DisplayName: mcbtodo
        Publisher: MCB-SMART-BOY
        UpgradeCode: '{57099B76-6021-4B44-A35F-36E993361943}'
ManifestType: singleton
ManifestVersion: 1.6.0
"@ | Set-Content -LiteralPath $output -Encoding utf8
    $digest = (Get-FileHash $output -Algorithm SHA256).Hash.ToLowerInvariant()
    "$digest  $manifest" | Set-Content -LiteralPath "$output.sha256" -Encoding ascii
    Write-Host "winget install --manifest .\$manifest"
}
