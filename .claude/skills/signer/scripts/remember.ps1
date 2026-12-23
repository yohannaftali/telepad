# Store the release key's passphrase for this Windows user, so that a release the
# owner asked for can be signed without typing. Runs inside window.ps1. The
# passphrase is never printed; it is stored only if it opens the key.
param(
    [Parameter(Mandatory)][string]$Project,
    # Read RELEASE_KEY_PASSPHRASE from this file instead of asking; the file is not changed.
    [string]$EnvFile
)
. (Join-Path $PSScriptRoot 'common.ps1')
if (-not $IsWindows) { throw 'the passphrase can be stored only on Windows' }
$c = Read-SignerConfig $Project
if (-not (Test-Path $c.KeyFile)) { throw "$($c.KeyFile) does not exist" }

if ($EnvFile) {
    $line = Get-Content $EnvFile | Where-Object { $_ -match '^\s*RELEASE_KEY_PASSPHRASE\s*=' } | Select-Object -Last 1
    $value = ("$line" -replace '^[^=]*=', '').Trim()
    if ($value -match '^"(.*)"$' -or $value -match "^'(.*)'$") { $value = $Matches[1] }
    if (-not $value) { throw 'the file has no value for RELEASE_KEY_PASSPHRASE' }
    $pass = ConvertTo-SecureString $value -AsPlainText -Force
    $value = $line = $null
}
else {
    Write-Host "$($c.name): the passphrase of the RELEASE key is stored for your Windows account." -ForegroundColor Cyan
    $pass = Read-Host 'Passphrase' -AsSecureString
}

$work = New-WorkFolder
try {
    $probe = Join-Path $work 'probe'
    Set-Content $probe 'x'
    Invoke-RsignWith $pass @('sign', '-s', $c.KeyFile, '-x', "$probe.minisig", $probe) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'this passphrase does not open the release key; nothing was stored' }
}
finally { Remove-Item -Recurse -Force $work }
# In the key's folder, which only the owner may read.
ConvertFrom-SecureString $pass | Set-Content (Get-PassphraseFile $c)
'the passphrase opens the release key and is stored for this Windows account'
