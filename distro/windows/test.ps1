# Destructive install/reinstall checks for a disposable GitHub-hosted runner only.
param([Parameter(Mandatory)][ValidateSet('x86_64','aarch64')][string]$Arch)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Requires a disposable Windows runner' }
$work = (Resolve-Path "$PSScriptRoot/../../target/msi").Path
$app = Join-Path $env:ProgramFiles 'mcbtodo Desktop'
$runtime = Join-Path $env:ProgramFiles 'mcbtodo'
$desktop = "$app\mcbtodo-desktop.exe"
$privateCore = "$app\mcbtodo.exe"
$external = "$runtime\mcbtodo.exe"
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'mcbtodo Desktop.lnk'
$guiMsi = "$work\dist\mcbtodo-desktop-windows-$Arch.msi"
$coreMsi = "$work\dist\mcbtodo-cli-windows-$Arch.msi"
$logIndex = 0

function Msi($action, $file, $features = '') {
    $script:logIndex++
    # Windows Installer rejects even a single forward slash in the package path.
    $file = (Get-Item -LiteralPath $file -ErrorAction Stop).FullName
    $log = Join-Path $work "install-$script:logIndex.log"
    Write-Host "msiexec $action $file $features"
    $result = Start-Process msiexec.exe -ArgumentList "$action `"$file`" /qn /norestart $features /L*v `"$log`"" -PassThru -Wait
    if ($result.ExitCode -ne 0) {
        if (Test-Path $log) { Select-String -Path $log -Pattern 'Return value 3' -Context 16,2 }
        throw "Windows Installer exited $($result.ExitCode)"
    }
}
function Absent($path) {
    if (Test-Path -LiteralPath $path) { throw "Unexpected $path" }
}
function Same($installed, $source) {
    if ((Get-FileHash $installed).Hash -ne (Get-FileHash "$work/$source").Hash) { throw "Wrong $installed" }
}
function Check-Desktop {
    Same $desktop 'desktop/mcbtodo-desktop.exe'
    if (!(Test-Path $shortcut -PathType Leaf)) { throw 'Missing Start menu shortcut' }
    $info = & $desktop --build-info | ConvertFrom-Json
    $original = Get-Content "$work/provenance-desktop-windows-$Arch.json" -Raw | ConvertFrom-Json
    if ($info.version -ne $original.version -or $info.sdk -ne $original.sdk -or
        $info.workspace_ipc -ne $original.workspace_ipc -or
        [string]::IsNullOrWhiteSpace($info.workspace_contract) -or
        $info.workspace_contract -cne $original.workspace_contract) { throw 'Unexpected Desktop build' }
}
function Test-Sdk($dir) {
    $env:MCB_RUNTIME_DIR = $dir
    $env:MCB_TEST_DESKTOP_BINARY = $desktop
    # Run the selected Desktop tag's own SDK integration test against installed files.
    Push-Location "$work/../installed-test"
    try {
        cargo test --locked --test native_workspace -- --ignored --exact desktop_calendar_survives_window_changes_and_restart
    } finally { Pop-Location }
}

Absent $app
Absent $runtime
Absent $shortcut
Msi /i "$work/old-Desktop.msi"
Check-Desktop
Same $privateCore 'core/mcbtodo.exe'
$vault = "$work\日程 Demo"
$before = & $privateCore --vault $vault workspace init MSI | ConvertFrom-Json
if (!$before.root) { throw 'No workspace created' }
Msi /i $guiMsi
Check-Desktop
Remove-Item $privateCore
Msi /fa $guiMsi
Same $privateCore 'core/mcbtodo.exe'
Test-Sdk $app
Msi /i "$work/old-Core.msi"
Msi /i $coreMsi
Same $external 'core/mcbtodo.exe'
Msi /i $guiMsi 'REMOVE=Core'
Absent $privateCore
Check-Desktop
Test-Sdk $runtime
Msi /x $guiMsi
Absent $desktop
Absent $shortcut
Same $external 'core/mcbtodo.exe'
Msi /i $guiMsi 'ADDLOCAL=Desktop'
Check-Desktop
Absent $privateCore
Msi /i $guiMsi 'ADDLOCAL=Core'
Same $privateCore 'core/mcbtodo.exe'
Msi /x $coreMsi
Absent $external
Same $privateCore 'core/mcbtodo.exe'
Msi /x $guiMsi
Absent $desktop
Absent $privateCore
Absent $shortcut
$after = & "$work/core/mcbtodo.exe" --vault $vault workspace head | ConvertFrom-Json
if ($after.root -ne $before.root -or $after.epoch -ne $before.epoch -or $after.digest -ne $before.digest) {
    throw 'Installation changed the workspace'
}
Write-Host "MSI lifecycle verified on Windows $Arch"
