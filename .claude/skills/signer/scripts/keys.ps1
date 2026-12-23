# Make a project's release key and spare key, once. Runs in the window that
# window.ps1 opens. Never overwrites a key: it stops if any of them is there.
param(
    [Parameter(Mandatory)][string]$Project,
    # Where the spare key goes, best a USB stick that is kept elsewhere.
    [Parameter(Mandatory)][string]$SpareFolder
)
. (Join-Path $PSScriptRoot 'common.ps1')
$c = Read-SignerConfig $Project
if (-not (Get-Command rsign -ErrorAction SilentlyContinue)) { throw 'rsign is missing: cargo install rsign2 --version 0.7.0 --locked' }
if (-not (Test-Path $SpareFolder -PathType Container)) { throw "$SpareFolder does not exist (is the USB stick plugged in?)" }
$SpareFolder = (Resolve-Path $SpareFolder).Path
if (Test-Inside $SpareFolder $c.Root) { throw "$SpareFolder is inside the project: private keys must stay outside" }
if ($SpareFolder.TrimEnd('/', '\') -eq $c.KeyDir.TrimEnd('/', '\')) { throw 'the spare key needs another folder than the release key' }

$keys = @(
    @{ What = 'RELEASE key (this computer)'; Secret = $c.KeyFile; Public = $c.Public[0] }
    @{ What = 'SPARE key (kept offline); use another passphrase'; Secret = Join-Path $SpareFolder $c.spareKey; Public = $c.Public[1] }
)
foreach ($k in $keys) {
    if (Test-Path $k.Secret) { throw "$($k.Secret) exists already; nothing was changed" }
    if (Test-PublicKey $k.Public) { throw "$($k.Public) holds a public key already: this project has its keys; nothing was changed" }
}

if (-not (Test-Path $c.KeyDir)) {
    New-Item -ItemType Directory $c.KeyDir | Out-Null
    if ($IsWindows) {
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        icacls $c.KeyDir /inheritance:r /grant:r "*${me}:(OI)(CI)F" | Out-Null
    }
    else { chmod 700 $c.KeyDir }
    if ($LASTEXITCODE -ne 0) { throw "cannot restrict $($c.KeyDir) to you" }
}

$work = New-WorkFolder
$made = @()
$done = $false
try {
    foreach ($k in $keys) {
        Write-Host "`n$($c.name): $($k.What)" -ForegroundColor Cyan
        Write-Host 'Choose a long passphrase and keep it in your password manager. Nobody can recover it.'
        $k.New = Join-Path $work (Split-Path -Leaf $k.Public)
        $made += $k.Secret
        rsign generate -E -p $k.New -s $k.Secret
        if ($LASTEXITCODE -ne 0 -or -not (Test-PublicKey $k.New)) { throw 'the key was not made' }
        if (-not $IsWindows) { chmod 600 $k.Secret }
        # -W tries an empty passphrase without asking: it must not open the key.
        $probe = Join-Path $work 'probe'
        Set-Content $probe 'x'
        rsign sign -W -s $k.Secret -x "$probe.minisig" $probe 2>&1 | Out-Null
        if ($LASTEXITCODE -eq 0) { throw 'the passphrase was empty' }
    }
    New-Item -ItemType Directory -Force $c.PublicDir | Out-Null
    foreach ($k in $keys) { Copy-Item $k.New $k.Public }
    $done = $true
}
finally {
    # Only what this run made, and only when it did not finish.
    if (-not $done) { $made | Where-Object { Test-Path $_ } | Remove-Item -Force }
    Remove-Item -Recurse -Force $work
}
"made $($keys[0].Secret) and $($keys[1].Secret); public keys in $($c.PublicDir)"
