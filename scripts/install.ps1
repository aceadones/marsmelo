# Marsmelo installer for Windows.
#
#   Invoke-WebRequest https://raw.githubusercontent.com/aceadones/marsmelo/main/scripts/install.ps1 -OutFile install.ps1
#   .\install.ps1
#
# No admin rights. Downloads the latest GitHub release, verifies the Ed25519 signature and SHA-256 against
# SHA256SUMS-windows.txt, runs the installer quietly (it installs for your account only) and puts
# the `marsmelo` command in %LOCALAPPDATA%\Marsmelo\bin (and on your PATH).
#
# Piped through iex you cannot pass switches, so use environment variables first:
#   $env:MARSMELO_VERSION = 'v0.2.0'     install that release instead of the latest
#   $env:MARSMELO_CHANNEL = 'beta'       newest release by version, prereleases included
#   $env:MARSMELO_DRY_RUN = '1'          download and verify, install nothing
#   $env:MARSMELO_NO_PATH = '1'          do not touch PATH
# Saved as a file you can also run:  .\install.ps1 -Version v0.2.0 -Channel beta -DryRun -NoPath
#
# Other variables (for tests): MARSMELO_REPO (default aceadones/marsmelo), MARSMELO_DL_BASE,
# MARSMELO_LATEST_URL, MARSMELO_LIST_URL, MARSMELO_BIN_DIR.
#
# Everything is inside a function that is called on the last line, so a download that is cut
# short never runs half of it.

function Install-Marsmelo {
    param(
        [string]$Version = '',
        [string]$Channel = 'stable',
        [switch]$DryRun,
        [switch]$NoPath
    )
    $ReleasePublicKey = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKbhtvmHQMehV5eux1K0hapfZdxdQrfGS9xoLB+ad1S+'
    $ReleaseFingerprint = 'SHA256:TFrtZ87Qd9zqXIckrxe2QD8PpKIbaDS2YILsbERzTYw'
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    # Windows PowerShell 5.1 may still default to old TLS; GitHub needs 1.2.
    try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch { }

    $Repo = if ($env:MARSMELO_REPO) { $env:MARSMELO_REPO } else { 'aceadones/marsmelo' }
    $DlBase = if ($env:MARSMELO_DL_BASE) { $env:MARSMELO_DL_BASE } else { "https://github.com/$Repo/releases/download" }
    $LatestUrl = if ($env:MARSMELO_LATEST_URL) { $env:MARSMELO_LATEST_URL } else { "https://github.com/$Repo/releases/latest" }
    $ListUrl = if ($env:MARSMELO_LIST_URL) { $env:MARSMELO_LIST_URL } else { "https://api.github.com/repos/$Repo/releases?per_page=20" }
    $BinDir = if ($env:MARSMELO_BIN_DIR) { $env:MARSMELO_BIN_DIR } else { Join-Path $env:LOCALAPPDATA 'Marsmelo\bin' }

    function Say($m) { Write-Host ""; Write-Host "==> $m" }
    function Note($m) { Write-Host "    $m" }
    function Fail($m) { throw "Marsmelo installer: $m" }

    # 0.3.0-beta.2 < 0.3.0-beta.10 < 0.3.0, as in the app. Returns 1, 0 or -1.
    function Compare-Version([string]$a, [string]$b) {
        $pa = $a.TrimStart('v') -split '-', 2
        $pb = $b.TrimStart('v') -split '-', 2
        $na = $pa[0] -split '\.'
        $nb = $pb[0] -split '\.'
        for ($i = 0; $i -lt 3; $i++) {
            $x = [int]$na[$i]; $y = [int]$nb[$i]
            if ($x -ne $y) { if ($x -gt $y) { return 1 } else { return -1 } }
        }
        $sa = if ($pa.Count -gt 1) { $pa[1] } else { '' }
        $sb = if ($pb.Count -gt 1) { $pb[1] } else { '' }
        if ($sa -eq $sb) { return 0 }
        if ($sa -eq '') { return 1 }
        if ($sb -eq '') { return -1 }
        $ta = $sa -split '\.'; $tb = $sb -split '\.'
        for ($i = 0; $i -lt [Math]::Min($ta.Count, $tb.Count); $i++) {
            if ($ta[$i] -eq $tb[$i]) { continue }
            $ia = $ta[$i] -match '^\d+$'; $ib = $tb[$i] -match '^\d+$'
            if ($ia -and $ib) { if ([int]$ta[$i] -gt [int]$tb[$i]) { return 1 } else { return -1 } }
            if ($ia) { return -1 }
            if ($ib) { return 1 }
            if ([string]::CompareOrdinal($ta[$i], $tb[$i]) -gt 0) { return 1 } else { return -1 }
        }
        if ($ta.Count -gt $tb.Count) { return 1 }
        if ($ta.Count -lt $tb.Count) { return -1 }
        return 0
    }

    function Resolve-Tag {
        if ($Version) {
            if ($Version.StartsWith('v')) { return $Version } else { return "v$Version" }
        }
        if ($Channel -eq 'beta') {
            try { $list = Invoke-RestMethod -Uri $ListUrl -Headers @{ Accept = 'application/vnd.github+json' } -UseBasicParsing }
            catch { Fail "Could not read the release list at $ListUrl (offline, rate limited, or no release published yet)." }
            $best = $null
            foreach ($r in $list) {
                if ($r.draft) { continue }
                if ($r.tag_name -notmatch '^v?\d+\.\d+\.\d+') { continue }
                if ($null -eq $best -or (Compare-Version $r.tag_name $best) -gt 0) { $best = $r.tag_name }
            }
            if (-not $best) { Fail 'No release found for the beta channel.' }
            return $best
        }
        # /releases/latest redirects to /releases/tag/<tag>: no API call, no rate limit.
        try {
            $req = [System.Net.WebRequest]::Create($LatestUrl)
            $req.Method = 'HEAD'
            $resp = $req.GetResponse()
            $final = $resp.ResponseUri.AbsoluteUri
            $resp.Close()
        } catch { Fail "Could not reach $LatestUrl (offline, or no release has been published yet)." }
        $tag = $final.TrimEnd('/').Split('/')[-1]
        if ($tag -notmatch '^v\d') { Fail "Could not tell which version is latest (got: $final)." }
        return $tag
    }

    function Get-Sha([string]$path) { return (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLower() }

    # Check <file> against its line in the checksums file. A missing line is a refusal.
    function Test-Download([string]$path, [string]$name, [string]$sums) {
        $want = $null
        foreach ($line in Get-Content -LiteralPath $sums) {
            if ($line -match '^([0-9a-fA-F]{64})\s+\*?(.+?)\s*$' -and $Matches[2] -eq $name) { $want = $Matches[1].ToLower(); break }
        }
        if (-not $want) { Fail "$([IO.Path]::GetFileName($sums)) has no entry for $name, so I will not install it." }
        $got = Get-Sha $path
        if ($want -ne $got) { Fail "Checksum mismatch for $name (expected $want, got $got). Nothing was installed." }
        Note "SHA-256 ok: $name"
    }

    # The system OpenSSH verifier consumes the original checksum file bytes via redirected stdin.
    # PowerShell text pipelines can change line endings or encoding and must not be used here.
    function Test-ReleaseSignature([string]$sums, [string]$signature) {
        $sshKeygen = Join-Path ([Environment]::GetFolderPath([Environment+SpecialFolder]::System)) 'OpenSSH\ssh-keygen.exe'
        if (-not (Test-Path -LiteralPath $sshKeygen -PathType Leaf)) {
            Fail 'Install the Windows OpenSSH Client (8.1 or newer) to verify releases.'
        }
        $pubPath = Join-Path $Tmp 'release.pub'
        $signers = Join-Path $Tmp 'allowed_signers'
        [IO.File]::WriteAllText($pubPath, "$ReleasePublicKey`n", [Text.Encoding]::ASCII)
        [IO.File]::WriteAllText($signers, ('marsmelo-release namespaces="marsmelo-release" ' + $ReleasePublicKey + "`n"), [Text.Encoding]::ASCII)
        $fingerprintOutput = & $sshKeygen -l -E sha256 -f $pubPath
        if ($LASTEXITCODE -ne 0 -or (($fingerprintOutput -split '\s+')[1] -cne $ReleaseFingerprint)) {
            Fail 'Release key fingerprint mismatch. Nothing was installed.'
        }
        Note "Pinned release key: $ReleaseFingerprint"
        $verifyArgs = @('-Y', 'verify', '-f', ('"' + $signers + '"'), '-I', 'marsmelo-release', '-n', 'marsmelo-release', '-s', ('"' + $signature + '"'))
        $start = New-Object System.Diagnostics.ProcessStartInfo
        $start.FileName = $sshKeygen
        $start.Arguments = $verifyArgs -join ' '
        $start.UseShellExecute = $false
        $start.RedirectStandardInput = $true
        $verified = [System.Diagnostics.Process]::Start($start)
        try {
            $source = [IO.File]::OpenRead($sums)
            try { $source.CopyTo($verified.StandardInput.BaseStream) } finally { $source.Dispose() }
            $verified.StandardInput.BaseStream.Close()
            $verified.WaitForExit()
        } finally { $verified.StandardInput.BaseStream.Close() }
        if ($verified.ExitCode -ne 0) { Fail 'Invalid release signature or unsupported OpenSSH verifier. Nothing was installed.' }
        Note 'Signature ok: SHA256SUMS-windows.txt'
    }

    function Get-File([string]$url, [string]$dest) {
        try { Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing } catch { Fail "Could not download $url" }
    }

    if (-not [Environment]::Is64BitOperatingSystem) { Fail 'Marsmelo for Windows needs 64-bit Windows 10 or 11.' }
    if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { Note 'This is an ARM PC: the x64 build runs under emulation.' }

    $Tag = Resolve-Tag
    if ($Tag -notmatch '^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$') { Fail 'Invalid release tag.' }
    $InstallerAsset = "Marsmelo-$Tag-windows-x64-setup.exe"
    $CliAsset = "marsmelo-cli-$Tag-windows-x64.zip"
    Say "Marsmelo $Tag for Windows (x64)"
    Note "from $DlBase/$Tag"
    Note "command -> $BinDir\marsmelo.exe"

    $Tmp = Join-Path ([IO.Path]::GetTempPath()) ("marsmelo-install-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $Tmp | Out-Null
    try {
        Say 'Downloading'
        $sums = Join-Path $Tmp 'SHA256SUMS-windows.txt'
        $signature = Join-Path $Tmp 'SHA256SUMS-windows.txt.sig'
        Get-File "$DlBase/$Tag/SHA256SUMS-windows.txt" $sums
        Get-File "$DlBase/$Tag/SHA256SUMS-windows.txt.sig" $signature
        Say 'Checking release signature'
        Test-ReleaseSignature $sums $signature
        Get-File "$DlBase/$Tag/$InstallerAsset" (Join-Path $Tmp $InstallerAsset)
        Get-File "$DlBase/$Tag/$CliAsset" (Join-Path $Tmp $CliAsset)

        Say 'Checking SHA-256'
        Test-Download (Join-Path $Tmp $InstallerAsset) $InstallerAsset $sums
        Test-Download (Join-Path $Tmp $CliAsset) $CliAsset $sums

        if ($DryRun) {
            Say 'Dry run: nothing installed'
            Note "would run $InstallerAsset"
            Note "would put the marsmelo command in $BinDir"
            return
        }

        Say 'Installing the app'
        $p = Start-Process -FilePath (Join-Path $Tmp $InstallerAsset) -ArgumentList '/S' -Wait -PassThru
        if ($p.ExitCode -ne 0) { Fail "The installer stopped with code $($p.ExitCode). Nothing else was changed." }

        Say 'Installing the marsmelo command'
        $cliDir = Join-Path $Tmp 'cli'
        Expand-Archive -LiteralPath (Join-Path $Tmp $CliAsset) -DestinationPath $cliDir -Force
        $exe = Get-ChildItem -LiteralPath $cliDir -Recurse -Filter 'marsmelo.exe' | Select-Object -First 1
        if (-not $exe) { Fail "$CliAsset does not contain marsmelo.exe" }
        New-Item -ItemType Directory -Path $BinDir -Force | Out-Null
        Copy-Item -LiteralPath $exe.FullName -Destination (Join-Path $BinDir 'marsmelo.exe') -Force

        $onPath = ($env:Path -split ';') -contains $BinDir
        if (-not $NoPath -and -not $onPath) {
            $user = [Environment]::GetEnvironmentVariable('Path', 'User')
            $parts = if ($user) { $user -split ';' | Where-Object { $_ } } else { @() }
            if ($parts -notcontains $BinDir) {
                [Environment]::SetEnvironmentVariable('Path', (($parts + $BinDir) -join ';'), 'User')
                Note "Added $BinDir to your PATH. Open a new terminal to use it."
            }
        }

        Say "Done: Marsmelo $Tag"
        Write-Host @"

Next steps
1. Open Marsmelo from the Start menu. It lives in the system tray (bottom right, near the clock).
2. Press Ctrl+Alt+Space anywhere to open the command bar.
3. Try it with no key:  marsmelo run "click New Message, then type hello" --practice --demo
Update later with:  marsmelo update      Remove with: Settings > Apps > Installed apps > Marsmelo

Windows may have shown "Windows protected your PC" if you downloaded the installer in a browser.
Click "More info", then "Run anyway". (This installer script does not trigger that screen.)
"@
    }
    finally {
        Remove-Item -LiteralPath $Tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# Read switches when the file is run directly; with `irm | iex` there are none and the
# MARSMELO_* variables are used instead.
$mmVersion = $env:MARSMELO_VERSION
$mmChannel = if ($env:MARSMELO_CHANNEL) { $env:MARSMELO_CHANNEL } else { 'stable' }
$mmDry = $env:MARSMELO_DRY_RUN -eq '1'
$mmNoPath = $env:MARSMELO_NO_PATH -eq '1'
for ($i = 0; $i -lt $args.Count; $i++) {
    switch -regex ($args[$i]) {
        '^-{1,2}[Vv]ersion$' { $i++; $mmVersion = $args[$i] }
        '^-{1,2}[Cc]hannel$' { $i++; $mmChannel = $args[$i] }
        '^-{1,2}[Dd]ry-?[Rr]un$' { $mmDry = $true }
        '^-{1,2}[Nn]o-?[Pp]ath$' { $mmNoPath = $true }
        default { Write-Host "Unknown option: $($args[$i])"; return }
    }
}
if ($mmChannel -notin @('stable', 'beta')) { Write-Host "Unknown channel '$mmChannel' (use stable or beta)"; return }
Install-Marsmelo -Version $mmVersion -Channel $mmChannel -DryRun:$mmDry -NoPath:$mmNoPath
