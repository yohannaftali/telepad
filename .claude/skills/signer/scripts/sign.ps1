# Sign a draft release and publish it. Runs in the window that window.ps1 opens:
# rsign asks there for the passphrase, and nothing else ever sees it.
param(
    [Parameter(Mandatory)][string]$Version,
    # The "LIST" value of check.ps1: exactly this list is signed, nothing newer.
    [Parameter(Mandatory)][string]$List,
    [Parameter(Mandatory)][string]$Project,
    [string]$Key,
    # Use the passphrase that remember.ps1 stored; only for the release key.
    [switch]$Stored
)
. (Join-Path $PSScriptRoot 'common.ps1')
Test-Version $Version
$c = Read-SignerConfig $Project
$tag = "v$Version"
if (-not $Key) { $Key = $c.KeyFile }
if (-not (Test-Path $Key)) { throw "$Key does not exist" }
if (Test-Inside (Resolve-Path $Key).Path $c.Root) { throw 'the private key is inside the project' }

$json = gh release view $tag --repo $c.repo --json isDraft
if ($LASTEXITCODE -ne 0) { throw "there is no release $tag" }
if (-not ($json | ConvertFrom-Json).isDraft) { throw "$tag is published already; nothing was changed" }

$work = New-WorkFolder
try {
    gh release download $tag --repo $c.repo --dir $work
    if ($LASTEXITCODE -ne 0) { throw 'the files could not be downloaded' }
    $sums = Join-Path $work 'SHA256SUMS'
    $bad = @(Get-FileProblems $c $Version $work)
    if ($bad) { throw "not signed: $($bad -join '; ')" }
    if ((Get-FileHash $sums -Algorithm SHA256).Hash -ne $List) { throw 'not signed: the release changed after it was checked' }
    Remove-Item "$sums.minisig" -ErrorAction SilentlyContinue

    Write-Host "$($c.name) $Version" -ForegroundColor Cyan
    Get-Content $sums | Write-Host
    $arguments = 'sign', '-s', $Key, '-x', "$sums.minisig", '-t', "$($c.name) $Version", $sums
    if ($Stored) {
        $pass = Get-Content (Get-PassphraseFile $c) | ConvertTo-SecureString
        Invoke-RsignWith $pass $arguments
    }
    else {
        Write-Host "`nThe passphrase of $Key signs these files and publishes the release."
        Write-Host 'Close this window to stop; the release then stays a draft.' -ForegroundColor Yellow
        rsign @arguments
    }
    if ($LASTEXITCODE -ne 0) { throw 'not signed (wrong passphrase?); the release is still a draft' }
    $bad = @(Get-SignatureProblems $c $Version $work)
    if ($bad) { throw "$($bad -join '; '); the release is still a draft" }

    gh release upload $tag "$sums.minisig" --repo $c.repo --clobber
    if ($LASTEXITCODE -ne 0) { throw 'the signature was not uploaded; the release is still a draft' }
    gh release edit $tag --repo $c.repo --draft=false --latest
    if ($LASTEXITCODE -ne 0) { throw 'signed, but the release is still a draft' }
}
finally { Remove-Item -Recurse -Force $work }
"$($c.name) $Version is signed and published"
