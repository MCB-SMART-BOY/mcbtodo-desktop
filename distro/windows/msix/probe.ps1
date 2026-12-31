# This runner-only probe executes with the Desktop package identity. It is
# deliberately outside the installed MSIX and never changes Windows ACLs.
param(
    [Parameter(Mandatory)][string]$Core,
    [Parameter(Mandatory)][string]$Vault,
    [Parameter(Mandatory)][string]$Result,
    [switch]$Initialize
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
try {
    Remove-Item Env:MCB_SESSION,Env:MCB_VAULT,Env:MCB_RUNTIME_DIR -ErrorAction SilentlyContinue
    $engine = & $Core --build-info | Out-String | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Private core did not start' }
    [string[]]$operation = if ($Initialize) { 'init','MSIX' } else { 'head' }
    $workspace = & $Core --vault $Vault workspace @operation | Out-String | ConvertFrom-Json
    if ($LASTEXITCODE -or !$workspace.root) { throw 'Private workspace command failed' }
    $reply = @{ engine = $engine; workspace = $workspace }
} catch {
    $reply = @{ error = $_.Exception.Message }
}
$reply | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$Result.tmp" -Encoding UTF8
Move-Item -LiteralPath "$Result.tmp" -Destination $Result -ErrorAction Stop
