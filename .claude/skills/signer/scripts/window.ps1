# Open a window of its own for the step that asks for a passphrase, wait for it
# and print how it ended. The passphrase is typed there and stays there.
# "sign" opens nothing to type in when remember.ps1 stored the release key's passphrase.
#   window.ps1 sign -Version 1.2.3 -List <LIST of check.ps1> [-Key <spare key>]
#   window.ps1 keys -SpareFolder E:\
#   window.ps1 remember [-EnvFile .env]
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('sign', 'keys', 'remember')][string]$Step,
    [string]$Version, [string]$List, [string]$Key, [string]$SpareFolder, [string]$EnvFile,
    [string]$Project = '.',
    [double]$Minutes = 9,
    [switch]$Minimized,
    # Set by this script for the window itself.
    [string]$Result, [switch]$Stored
)
. (Join-Path $PSScriptRoot 'common.ps1')

if ($Result) {
    $Host.UI.RawUI.WindowTitle = "Signer: $Step"
    try {
        if ($Step -eq 'sign') { $said = & (Join-Path $PSScriptRoot 'sign.ps1') -Version $Version -List $List -Project $Project -Key $Key -Stored:$Stored }
        elseif ($Step -eq 'remember') { $said = & (Join-Path $PSScriptRoot 'remember.ps1') -Project $Project -EnvFile $EnvFile }
        else { $said = & (Join-Path $PSScriptRoot 'keys.ps1') -Project $Project -SpareFolder $SpareFolder }
        Set-Content $Result "OK    $(@($said)[-1])"
        Write-Host "`n$(@($said)[-1])" -ForegroundColor Green
        if (-not $Stored -and -not $EnvFile) { Start-Sleep 4 }
    }
    catch {
        Set-Content $Result "FAIL  $($_.Exception.Message)"
        Write-Host "`n$($_.Exception.Message)" -ForegroundColor Red
        if (-not $Stored -and -not $EnvFile) { Start-Sleep 15 }
    }
    exit
}

$Version = $Version -replace '^v', ''
$Project = (Resolve-Path $Project).Path
if ($Step -eq 'sign') {
    Test-Version $Version
    if ($List -notmatch '^[0-9A-Fa-f]{64}$') { throw '-List is the LIST value that check.ps1 printed' }
    $rest = @('-Version', $Version, '-List', $List)
    if ($Key) { $rest += '-Key', (Resolve-Path $Key).Path }
    elseif (Test-Path (Get-PassphraseFile (Read-SignerConfig $Project))) { $Stored = $true }
}
elseif ($Step -eq 'remember') {
    $rest = @(if ($EnvFile) { '-EnvFile', (Resolve-Path $EnvFile).Path })
}
else {
    if (-not $SpareFolder) { throw '-SpareFolder is missing' }
    $rest = @('-SpareFolder', (Resolve-Path $SpareFolder).Path)
}
if (-not $IsWindows) {
    throw "no window on this system yet: the owner runs $Step.ps1 in their own terminal"
}
$dir = New-WorkFolder
$file = Join-Path $dir 'result'
try {
    # Quoted for the command line; a trailing backslash would escape the quote.
    $line = @('-NoProfile', '-File', $PSCommandPath, $Step, '-Project', $Project, '-Result', $file) + $rest |
        ForEach-Object { '"' + ($_ -replace '(\\+)$', '$1$1') + '"' }
    if ($Stored) { $line += '-Stored' }
    $style = if ($Stored -or $EnvFile) { 'Hidden' } elseif ($Minimized) { 'Minimized' } else { 'Normal' }
    $env:SIGNER_WORK = $dir
    $p = Start-Process (Get-Process -Id $PID).Path -ArgumentList $line -WindowStyle $style -PassThru
    Write-Host "WINDOW $($p.Id)"
    if (-not $p.WaitForExit($Minutes * 60000)) {
        # Nobody typed: close it, so that a late passphrase does not publish anything.
        $p.Kill($true)
        $p.WaitForExit()
        if (-not (Test-Path $file)) { Write-Host "FAIL  no passphrase within $Minutes minutes; the window was closed"; exit 1 }
    }
    $said = if (Test-Path $file) { Get-Content $file } else { 'FAIL  the window was closed before it finished' }
    Write-Host $said
    if ($said -notlike 'OK*') { exit 1 }
}
finally { Remove-Item -Recurse -Force $dir }
