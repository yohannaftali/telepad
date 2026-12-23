# Sign a draft release and publish it (#316). Run it yourself after the Release
# workflow has made the draft; it asks for the key's passphrase once:
#   pwsh scripts/sign-release.ps1 0.11.3
# With the spare key: -Key E:\telepad-release-spare.key
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Key = (Join-Path $HOME '.telepad-signing/telepad-release.key'),
    [string]$Repo = 'yohannaftali/telepad'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$public = Join-Path $root 'crates/telepad-domain/src/keys'
$Version = $Version.TrimStart('v')
$tag = "v$Version"

if (-not (Test-Path $Key)) { throw "$Key does not exist (scripts/signing-keys.ps1 makes the keys)" }
$release = gh release view $tag --repo $Repo --json isDraft,assets | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "there is no release $tag" }
if (-not $release.isDraft) { throw "$tag is published already; nothing was changed" }

$work = Join-Path ([IO.Path]::GetTempPath()) "telepad-sign-$Version-$PID"
New-Item -ItemType Directory $work | Out-Null
try {
    gh release download $tag --repo $Repo --dir $work
    if ($LASTEXITCODE -ne 0) { throw 'the files could not be downloaded' }
    $sums = Join-Path $work 'SHA256SUMS'

    # The list must name every file, with the hash of what was downloaded.
    $listed = @{}
    foreach ($line in Get-Content $sums) {
        $hash, $name = $line -split '  ', 2
        $listed[$name] = $hash
    }
    $files = Get-ChildItem $work -File | Where-Object { $_.Name -notlike '*.sha256' -and $_.Name -notlike 'SHA256SUMS*' }
    foreach ($f in $files) {
        if ($f.Name -notlike "telepad-$Version-*") { throw "$($f.Name) does not belong to $Version" }
        if ($listed[$f.Name] -ne (Get-FileHash $f -Algorithm SHA256).Hash) { throw "$($f.Name) does not match SHA256SUMS" }
    }
    if ($listed.Count -ne @($files).Count) { throw 'SHA256SUMS names files the release does not have' }
    foreach ($p in 'windows-x86_64', 'linux-x86_64', 'linux-aarch64', 'macos-aarch64', 'macos-x86_64') {
        if (-not $listed.ContainsKey("telepad-$Version-$p.zip")) { throw "there is no zip for $p" }
    }
    Write-Host "Telepad $Version, $($listed.Count) files:" -ForegroundColor Cyan
    Get-Content $sums | Write-Host

    rsign sign -s $Key -x "$sums.minisig" -t "Telepad $Version" $sums
    if ($LASTEXITCODE -ne 0) { throw 'not signed; the release is still a draft' }
    # Telepad accepts only the keys that are built into it.
    $known = $false
    foreach ($k in 'release.pub', 'release-spare.pub') {
        rsign verify -q -p (Join-Path $public $k) -x "$sums.minisig" $sums 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $known = $true }
    }
    if (-not $known) { throw 'this key is not one of the public keys in the repository; the release is still a draft' }

    gh release upload $tag "$sums.minisig" --repo $Repo --clobber
    if ($LASTEXITCODE -ne 0) { throw 'the signature was not uploaded; the release is still a draft' }
    gh release edit $tag --repo $Repo --draft=false --latest
    if ($LASTEXITCODE -ne 0) { throw 'signed, but the release is still a draft' }
    Write-Host "Telepad $Version is signed and published." -ForegroundColor Green
}
finally {
    Remove-Item -Recurse -Force $work
}
