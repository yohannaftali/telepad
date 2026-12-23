# Shared by the signer scripts: the project's settings and the checks of a release's files.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function Read-SignerConfig([string]$Project) {
    $root = (Resolve-Path $Project).Path
    $file = Join-Path $root '.claude/signer.json'
    if (-not (Test-Path $file)) { throw "$file does not exist: this project has no signer settings yet" }
    $c = Get-Content -Raw $file | ConvertFrom-Json
    foreach ($field in 'name', 'repo', 'branch', 'workflow', 'versionFile', 'versionPattern', 'keyFolder', 'releaseKey',
        'spareKey', 'publicKeyFolder', 'releasePublicKey', 'sparePublicKey', 'files', 'requiredFiles') {
        if (-not $c.$field) { throw "$file has no '$field'" }
    }
    if ($c.repo -notmatch '^[\w.-]+/[\w.-]+$') { throw "'repo' must be owner/name" }
    if ($c.name -notmatch '^[\w .-]+$') { throw "'name' may hold only letters, digits, spaces, dots and dashes" }
    foreach ($field in 'releaseKey', 'spareKey', 'releasePublicKey', 'sparePublicKey') {
        if ($c.$field -notmatch '^[\w.-]+$') { throw "'$field' must be a file name" }
    }
    $folder = [IO.Path]::GetFullPath(($c.keyFolder -replace '^~(?=[/\\]|$)', $HOME.Replace('$', '$$')), $root)
    if (Test-Inside $folder $root) { throw "'keyFolder' is inside the project: private keys must stay outside" }
    $public = Join-Path $root $c.publicKeyFolder
    $c | Add-Member -NotePropertyMembers @{
        Root      = $root
        KeyDir    = $folder
        KeyFile   = Join-Path $folder $c.releaseKey
        PublicDir = $public
        Public    = @((Join-Path $public $c.releasePublicKey), (Join-Path $public $c.sparePublicKey))
    }
    $c
}

function Test-Inside([string]$Path, [string]$Folder) {
    $sep = [IO.Path]::DirectorySeparatorChar
    ($Path.TrimEnd('/', '\') + $sep).StartsWith($Folder.TrimEnd('/', '\') + $sep, [StringComparison]::OrdinalIgnoreCase)
}

function Test-Version([string]$Version) {
    if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') { throw "'$Version' is not a version like 1.2.3" }
}

# A minisign public key is two lines, the second one 56 characters of base64.
function Test-PublicKey([string]$File) {
    (Test-Path $File) -and [bool](Get-Content $File | Where-Object { $_ -match '^RW[0-9A-Za-z+/]{54}$' })
}

# What is wrong with the downloaded files of a release; nothing = all good.
function Get-FileProblems($Config, [string]$Version, [string]$Folder) {
    $sums = Join-Path $Folder 'SHA256SUMS'
    if (-not (Test-Path $sums)) { return 'there is no SHA256SUMS' }
    $listed = [Collections.Generic.Dictionary[string, string]]::new()
    foreach ($line in Get-Content $sums) {
        if ($line -cnotmatch '^([0-9a-f]{64})  ([\w.+-]+)$') { "SHA256SUMS has a line that is not '<sha-256>  <file>'"; continue }
        if (-not $listed.TryAdd($Matches[2], $Matches[1])) { "$($Matches[2]) is in SHA256SUMS twice" }
    }
    $pattern = $Config.files.Replace('{version}', $Version)
    $files = @(Get-ChildItem $Folder -File | Where-Object {
            $n = $_.Name
            $n -notin 'SHA256SUMS', 'SHA256SUMS.minisig' -and -not ($Config.unlisted | Where-Object { $n -like $_ })
        })
    foreach ($f in $files) {
        if ($f.Name -notlike $pattern) { "$($f.Name) does not belong to $Version" }
        if (-not $listed.ContainsKey($f.Name)) { "$($f.Name) is not in SHA256SUMS" }
        elseif ($listed[$f.Name] -ne (Get-FileHash $f -Algorithm SHA256).Hash) { "$($f.Name): the hash is different" }
    }
    foreach ($name in $listed.Keys) {
        if ($name -cnotin $files.Name) { "$name is in SHA256SUMS but not in the release" }
    }
    foreach ($r in $Config.requiredFiles) {
        $name = $r.Replace('{version}', $Version)
        if (-not $listed.ContainsKey($name)) { "$name is missing" }
    }
}

# What is wrong with the signature of a release's list; nothing = signed by one of the project's keys.
function Get-SignatureProblems($Config, [string]$Version, [string]$Folder) {
    $sums = Join-Path $Folder 'SHA256SUMS'
    $sig = "$sums.minisig"
    if (-not (Test-Path $sig)) { return 'there is no signature (SHA256SUMS.minisig)' }
    $known = $false
    foreach ($k in $Config.Public) {
        rsign verify -q -p $k -x $sig $sums 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $known = $true }
    }
    if (-not $known) { return "the signature is not by one of the project's two public keys" }
    # The signed comment: a list signed for another version cannot pass as this one.
    $comment = @(Get-Content $sig)[2] -creplace '^trusted comment: ', ''
    if ($comment -cne "$($Config.name) $Version") { "it was signed for '$comment'" }
}

# The release key's passphrase, encrypted by Windows (DPAPI): only this user on this computer can read it.
function Get-PassphraseFile($Config) { "$($Config.KeyFile).passphrase" }

# Runs rsign with the passphrase typed ahead into this process's own console: rsign reads it only from there.
# Only for a window of our own (window.ps1), never in a console somebody else uses.
function Invoke-RsignWith([securestring]$Passphrase, [string[]]$Arguments) {
    if (-not ('SignerConsole' -as [type])) {
        Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SignerConsole {
    [StructLayout(LayoutKind.Explicit, CharSet = CharSet.Unicode)]
    struct Rec {
        [FieldOffset(0)] public ushort Type; [FieldOffset(4)] public int Down; [FieldOffset(8)] public ushort Repeat;
        [FieldOffset(10)] public ushort Key; [FieldOffset(12)] public ushort Scan; [FieldOffset(14)] public char Char;
        [FieldOffset(16)] public uint State;
    }
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFileW(string n, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
    [DllImport("kernel32", SetLastError = true)]
    static extern bool WriteConsoleInputW(IntPtr h, [In] Rec[] r, int n, out int w);
    [DllImport("kernel32")] static extern bool FlushConsoleInputBuffer(IntPtr h);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
    static IntPtr Open() { return CreateFileW("CONIN$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero); }
    public static void Clear() { var h = Open(); FlushConsoleInputBuffer(h); CloseHandle(h); }
    public static bool Type(string line) {
        var h = Open();
        if (h == new IntPtr(-1)) return false;
        try {
            foreach (var c in line + "\r") {
                var r = new Rec[2];
                for (int i = 0; i < 2; i++) r[i] = new Rec { Type = 1, Down = 1 - i, Repeat = 1, Key = (ushort)(c == '\r' ? 13 : 0), Char = c };
                int w;
                if (!WriteConsoleInputW(h, r, 2, out w) || w != 2) return false;
            }
            return true;
        } finally { CloseHandle(h); }
    }
}
'@
    }
    if (-not [SignerConsole]::Type([Net.NetworkCredential]::new('', $Passphrase).Password)) { throw 'the passphrase could not be handed to rsign' }
    try { rsign @Arguments }
    finally { $code = $LASTEXITCODE; [SignerConsole]::Clear(); $global:LASTEXITCODE = $code }
}

function New-WorkFolder {
    # Inside window.ps1's folder, if it set one: that is removed even when the window is closed.
    $base = if ($env:SIGNER_WORK) { $env:SIGNER_WORK } else { [IO.Path]::GetTempPath() }
    $work = Join-Path $base "signer-$PID-$([Guid]::NewGuid().ToString('N'))"
    (New-Item -ItemType Directory $work).FullName
}
