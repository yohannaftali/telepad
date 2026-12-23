# Make the two keys that sign Telepad's releases (#316). Run it once, yourself:
#   pwsh scripts/signing-keys.ps1 -SpareFolder E:\
# The release key stays on this computer, the spare one belongs on a USB stick
# that is kept elsewhere. Each asks for a passphrase, which nobody can recover.
# The private keys never go into the repository or to GitHub.
param(
    [string]$KeyFolder = (Join-Path $HOME '.telepad-signing'),
    [Parameter(Mandatory)][string]$SpareFolder
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$public = Join-Path $root 'crates/telepad-domain/src/keys'

if (-not (Get-Command rsign -ErrorAction SilentlyContinue)) {
    throw 'rsign is missing: cargo install rsign2 --version 0.7.0 --locked'
}
if (-not (Test-Path $SpareFolder)) { throw "$SpareFolder does not exist (is the USB stick plugged in?)" }
New-Item -ItemType Directory -Force $KeyFolder | Out-Null
$KeyFolder = (Resolve-Path $KeyFolder).Path
$SpareFolder = (Resolve-Path $SpareFolder).Path
foreach ($folder in $KeyFolder, $SpareFolder) {
    if ("$folder\".StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase)) {
        throw "$folder is inside the repository: private keys must stay outside"
    }
}
if ($IsWindows) {
    # Only this user may read the folder of the release key.
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    icacls $KeyFolder /inheritance:r /grant:r "*${me}:(OI)(CI)F" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "cannot restrict $KeyFolder to you" }
}

$keys = @(
    @{ Name = 'release'; Secret = Join-Path $KeyFolder 'telepad-release.key'; What = 'RELEASE key (this computer)' }
    @{ Name = 'release-spare'; Secret = Join-Path $SpareFolder 'telepad-release-spare.key'; What = 'SPARE key (USB stick); use another passphrase' }
)
foreach ($k in $keys) {
    if (Test-Path $k.Secret) { throw "$($k.Secret) exists already; nothing was changed" }
}
foreach ($k in $keys) {
    Write-Host "`n$($k.What)" -ForegroundColor Cyan
    Write-Host 'Choose a long passphrase and keep it in your password manager. Do not leave it empty.'
    $new = Join-Path ([IO.Path]::GetTempPath()) "telepad-$($k.Name)-$PID.pub"
    rsign generate -E -p $new -s $k.Secret -c "Telepad $($k.Name) key"
    if ($LASTEXITCODE -ne 0) { throw "the $($k.Name) key was not made" }
    Move-Item -Force $new (Join-Path $public "$($k.Name).pub")
}
Write-Host "`nDone. Private keys:" -ForegroundColor Green
$keys | ForEach-Object { Write-Host "  $($_.Secret)" }
Write-Host "Copy telepad-release.key to a second safe place too, then take the USB stick out."
Write-Host "The public keys are in $public and belong in the repository."
