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
    if ($Initialize) {
        & $Core --vault $Vault workspace init MSIX | Out-Null
        if ($LASTEXITCODE) { throw 'Private workspace initialization failed' }
        $receipt = & $Core --vault $Vault workspace add 'MSIX handoff' | Out-String | ConvertFrom-Json
        if ($LASTEXITCODE -or !$receipt.cursor.digest) { throw 'Private workspace write failed' }
    }
    $snapshot = & $Core --vault $Vault workspace show | Out-String | ConvertFrom-Json
    if ($LASTEXITCODE -or !$snapshot.cursor.root -or $snapshot.items.Count -ne 1 -or
        !$snapshot.items[0].id -or $snapshot.items[0].title -cne 'MSIX handoff') {
        throw 'Private workspace read failed'
    }
    if ($Initialize -and $receipt.cursor.digest -cne $snapshot.cursor.digest) {
        throw 'Item does not match the write receipt'
    }
    $reply = @{ engine = $engine; workspace = $snapshot.cursor; item = $snapshot.items[0].id }
} catch {
    $reply = @{ error = $_.Exception.Message }
}
$reply | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$Result.tmp" -Encoding UTF8
Move-Item -LiteralPath "$Result.tmp" -Destination $Result -ErrorAction Stop
