# Check a release before (default) or after (-Published) it is signed. Read-only:
# never signs, uploads or publishes, and never opens a private key.
param(
    [Parameter(Mandatory)][string]$Version,
    [switch]$Published,
    [string]$Project = '.'
)
. (Join-Path $PSScriptRoot 'common.ps1')
$Version = $Version -replace '^v', ''
Test-Version $Version
$c = Read-SignerConfig $Project
$tag = "v$Version"
$main = "origin/$($c.branch)"
$script:failed = 0
$sumsHash = ''

function Check([bool]$Ok, [string]$Good, [string]$Bad) {
    if ($Ok) { Write-Host "PASS  $Good" } else { Write-Host "FAIL  $Bad"; $script:failed++ }
}
function Finish {
    if ($script:failed) { Write-Host "`n$($script:failed) problem(s)."; exit 1 }
    if ($Published) { Write-Host "`n$($c.name) $Version is signed and complete." }
    else { Write-Host "`n$($c.name) $Version is ready to sign.`nLIST  $sumsHash" }
    exit 0
}

$tool = [bool](Get-Command rsign -ErrorAction SilentlyContinue)
Check $tool 'rsign is installed' 'rsign is missing: cargo install rsign2 --version 0.7.0 --locked'
if (-not $tool) { Finish }

Push-Location $c.Root
try {
    gh auth status 2>&1 | Out-Null
    Check ($LASTEXITCODE -eq 0) 'gh is signed in' 'gh is not signed in (gh auth login)'

    $usable = (Test-PublicKey $c.Public[0]) -and (Test-PublicKey $c.Public[1])
    Check $usable 'both public keys are in the project' 'a public key is missing or not a minisign key'
    git diff --quiet $main -- $c.publicKeyFolder
    Check ($LASTEXITCODE -eq 0) "the public keys are the ones on $main" "the public keys differ from $main"

    if (-not $Published) {
        $there = Test-Path $c.KeyFile
        Check $there 'the release key is on this computer' "$($c.KeyFile) does not exist"
        if ($there -and $IsWindows) {
            $me = [Security.Principal.WindowsIdentity]::GetCurrent().User
            $others = @((Get-Acl $c.KeyFile).Access | Where-Object { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]) -ne $me })
            Check ($others.Count -eq 0) 'only you may read the release key' "others may read the release key: $($others.IdentityReference -join ', ')"
        }
        elseif ($there) {
            $mode = [int](Get-Item $c.KeyFile).UnixFileMode
            Check (($mode -band 63) -eq 0) 'only you may read the release key' 'others may read the release key (chmod 600)'
        }
    }

    git rev-parse -q --verify "refs/tags/$tag^{commit}" 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) { Check $false '' "there is no tag $tag (git fetch origin --tags)"; Finish }
    $commit = git rev-parse "$tag^{commit}"
    git merge-base --is-ancestor $commit $main
    Check ($LASTEXITCODE -eq 0) "$tag is commit $($commit.Substring(0, 8)) on $main" "$tag ($($commit.Substring(0, 8))) is not on $main"
    $text = (git show "${tag}:$($c.versionFile)") -join "`n"
    $says = if ($text -match $c.versionPattern) { $Matches[1] } else { 'nothing' }
    Check ($says -eq $Version) "$($c.versionFile) says $says" "$($c.versionFile) in $tag says $says"

    $run = @(gh run list --repo $c.repo --workflow $c.workflow --branch $tag --limit 1 --json 'status,conclusion,headSha' | ConvertFrom-Json)[0]
    Check ($run -and $run.conclusion -eq 'success' -and $run.headSha -eq $commit) 'the release workflow passed for this commit' "the release workflow has not passed for this commit: $(if ($run) { "$($run.status) $($run.conclusion)" } else { 'no run' })"

    $json = gh release view $tag --repo $c.repo --json 'isDraft,assets' 2>$null
    if ($LASTEXITCODE -ne 0) { Check $false '' "there is no release $tag"; Finish }
    $release = $json | ConvertFrom-Json
    if ($Published) {
        Check (-not $release.isDraft) 'the release is published' 'the release is still a draft'
        $latest = gh api "repos/$($c.repo)/releases/latest" --jq .tag_name 2>$null
        Check ($latest -eq $tag) 'it is the latest release' "the latest release is $latest"
    }
    else {
        Check $release.isDraft 'the release is a draft' 'the release is published already'
        if (-not $release.isDraft) { Finish }
    }

    $work = New-WorkFolder
    try {
        gh release download $tag --repo $c.repo --dir $work
        if ($LASTEXITCODE -ne 0) { Check $false '' 'the files could not be downloaded'; Finish }
        $bad = @(Get-FileProblems $c $Version $work)
        foreach ($b in $bad) { Check $false '' $b }
        if (-not $bad) {
            Check $true "every file matches SHA256SUMS, all $($c.requiredFiles.Count) required files are there" ''
            $sumsHash = (Get-FileHash (Join-Path $work 'SHA256SUMS') -Algorithm SHA256).Hash
        }
        if ($Published) {
            $bad = @(Get-SignatureProblems $c $Version $work)
            foreach ($b in $bad) { Check $false '' $b }
            if (-not $bad) { Check $true "the signature is valid and made for $($c.name) $Version" '' }
        }
    }
    finally { Remove-Item -Recurse -Force $work }
}
finally { Pop-Location }
Finish
