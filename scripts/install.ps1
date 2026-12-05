# Install the latest neil release (Windows x64).
#
#   irm https://github.com/urbanisierung/neil/releases/latest/download/install.ps1 | iex
#
# Use the copy attached to a release (as above): it carries the release public key and is
# itself signed (install.ps1.minisig). The copy in the repository has no key and refuses.
#
# Options (run the script file, or: & ([scriptblock]::Create((irm <url>))) -InsecureSkipSignature):
#   -InsecureSkipSignature  install without checking the minisign signature (NOT
#                           recommended; only the sha256 from the same release is checked)
#
# Environment:
#   NEIL_INSTALL_DIR   install directory (default: %LOCALAPPDATA%\neil\bin)
#   NEIL_VERSION       release tag to install, e.g. v0.2.0 (default: latest)
#   NEIL_API_URL       "latest release" JSON endpoint (testing; default GitHub API)
#   NEIL_DOWNLOAD_URL  base for <tag>/<asset> downloads (testing; default GitHub releases)
#   NEIL_INSTALL_ALLOW_INSECURE_LOOPBACK=1  also accept http:// to 127.0.0.1/localhost (tests only)
#
# Only https URLs are accepted (no user info in the URL).
# The zip is verified against its published .sha256 and its minisign signature
# (<zip>.minisig, checked with minisign.exe and the key below) before anything is
# installed; any failure aborts. Without minisign on PATH the install is refused unless
# -InsecureSkipSignature is given. Nothing downloaded is ever executed.
param([switch]$InsecureSkipSignature)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Assert-NeilUrl([string]$url) {
    $u = $null
    if (-not [Uri]::TryCreate($url, [UriKind]::Absolute, [ref]$u) -or $u.UserInfo) {
        throw "neil-install: refusing URL $url"
    }
    if ($u.Scheme -eq 'https') { return }
    $loopback = $u.Host -eq '127.0.0.1' -or $u.Host -eq 'localhost'
    if ($u.Scheme -eq 'http' -and $loopback -and $env:NEIL_INSTALL_ALLOW_INSECURE_LOOPBACK -eq '1') { return }
    throw "neil-install: refusing non-https URL $url"
}

# Stamped by release-build.yml from crates/neil-update/release-key.pub.
$NeilReleasePubkey = '@NEIL_RELEASE_PUBKEY@'

function Test-NeilSignature([string]$file, [string]$name, [string]$sigUrl, [hashtable]$headers, [string]$repo, [bool]$skip) {
    if ($skip) {
        Write-Warning '##################################################################'
        Write-Warning "neil-install: -InsecureSkipSignature: NOT verifying the release signature of $name."
        Write-Warning 'Anyone able to change the release assets can run code on this machine.'
        Write-Warning '##################################################################'
        return
    }
    $key = $NeilReleasePubkey
    if ($key.StartsWith('@') -or $key.StartsWith('PLACEHOLDER') -or -not $key) {
        throw "neil-install: this installer has no release signing key. Use the copy attached to the release: https://github.com/$repo/releases/latest/download/install.ps1 (or pass -InsecureSkipSignature, not recommended)"
    }
    $ms = Get-Command minisign -ErrorAction SilentlyContinue
    if (-not $ms) {
        throw "neil-install: 'minisign' is required to verify the release signature (https://jedisct1.github.io/minisign/; e.g. 'scoop install minisign'). To install without the check pass -InsecureSkipSignature (not recommended)."
    }
    Invoke-WebRequest -Uri $sigUrl -OutFile "$file.minisig" -Headers $headers -UseBasicParsing
    & $ms.Source -V -q -P $key -m $file -x "$file.minisig" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "neil-install: signature verification failed for $name" }
    # The trusted comment is covered by the signature: it must name this very file.
    $tc = Get-Content "$file.minisig" | Where-Object { $_.StartsWith('trusted comment:') } | Select-Object -First 1
    if (-not $tc -or -not (($tc.Substring(16).Trim() -split '\s+') -contains "file:$name")) {
        throw "neil-install: signature is for another file than $name"
    }
    Write-Host 'neil-install: signature ok'
}

function Install-Neil([bool]$skipSignature) {
    $repo = 'urbanisierung/neil'
    $apiUrl = if ($env:NEIL_API_URL) { $env:NEIL_API_URL } else { "https://api.github.com/repos/$repo/releases/latest" }
    $downloadUrl = if ($env:NEIL_DOWNLOAD_URL) { $env:NEIL_DOWNLOAD_URL } else { "https://github.com/$repo/releases/download" }
    $installDir = if ($env:NEIL_INSTALL_DIR) { $env:NEIL_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'neil\bin' }
    Assert-NeilUrl $apiUrl
    Assert-NeilUrl $downloadUrl

    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    if ($arch -ne 'AMD64') {
        # ARM64 Windows runs the x64 build under emulation.
        Write-Warning "neil-install: no native build for $arch; installing the x64 build"
    }
    $target = 'x86_64-pc-windows-msvc'

    # Windows PowerShell 5.1 may default to TLS 1.0/1.1: allow TLS 1.2 (and 1.3 where the
    # runtime knows it) only. PowerShell 7 already uses the OS defaults (1.2+).
    $tls = [Net.SecurityProtocolType]::Tls12
    if ([Enum]::GetNames([Net.SecurityProtocolType]) -contains 'Tls13') {
        $tls = $tls -bor [Net.SecurityProtocolType]::Tls13
    }
    [Net.ServicePointManager]::SecurityProtocol = $tls
    $headers = @{ 'User-Agent' = 'neil-install'; 'Accept' = 'application/vnd.github+json' }

    $tag = $env:NEIL_VERSION
    if (-not $tag) {
        $tag = (Invoke-RestMethod -Uri $apiUrl -Headers $headers -UseBasicParsing).tag_name
        if (-not $tag) { throw 'neil-install: could not determine the latest release' }
    }
    if (-not $tag.StartsWith('v')) { $tag = "v$tag" }
    if ($tag -notmatch '^v[0-9A-Za-z._-]+$') { throw "neil-install: invalid tag $tag" }
    $version = $tag.Substring(1)
    $asset = "neil-$version-$target.zip"

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("neil-install-" + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host "neil-install: installing neil $version ($target)"
        $zip = Join-Path $tmp $asset
        Invoke-WebRequest -Uri "$downloadUrl/$tag/$asset" -OutFile $zip -Headers $headers -UseBasicParsing
        Invoke-WebRequest -Uri "$downloadUrl/$tag/$asset.sha256" -OutFile "$zip.sha256" -Headers $headers -UseBasicParsing

        $expected = ((Get-Content -Raw "$zip.sha256").Trim() -split '\s+')[0].ToLowerInvariant()
        if ($expected -notmatch '^[0-9a-f]{64}$') { throw 'neil-install: malformed checksum file' }
        $actual = (Get-FileHash -Algorithm SHA256 -Path $zip).Hash.ToLowerInvariant()
        if ($expected -ne $actual) {
            throw "neil-install: checksum mismatch for $asset (expected $expected, got $actual)"
        }
        Write-Host 'neil-install: checksum ok'
        Test-NeilSignature $zip $asset "$downloadUrl/$tag/$asset.minisig" $headers $repo $skipSignature

        # Extract only the neil.exe entry, to a fixed file name: archive entry names never
        # become paths on disk (no zip-slip), and the size is capped.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $binPath = Join-Path $tmp 'neil.exe'
        $archive = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            $entry = $archive.Entries | Where-Object { $_.Name -eq 'neil.exe' } | Select-Object -First 1
            if (-not $entry) { throw 'neil-install: archive does not contain neil.exe' }
            if ($entry.Length -gt 512MB) { throw 'neil-install: neil.exe in the archive is too large' }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $binPath, $true)
        }
        finally {
            $archive.Dispose()
        }

        New-Item -ItemType Directory -Force -Path $installDir | Out-Null
        $dest = Join-Path $installDir 'neil.exe'
        if (Test-Path $dest) {
            # A running exe cannot be overwritten but can be renamed.
            Move-Item -Force -Path $dest -Destination "$dest.old"
        }
        Copy-Item -Path $binPath -Destination $dest
        Remove-Item -Force -ErrorAction SilentlyContinue "$dest.old"
        Write-Host "neil-install: installed $dest"

        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $parts = @()
        if ($userPath) { $parts = $userPath -split ';' }
        if ($parts -notcontains $installDir) {
            [Environment]::SetEnvironmentVariable('Path', (($parts + $installDir) -join ';'), 'User')
            $env:Path = "$env:Path;$installDir"
            Write-Host "neil-install: added $installDir to your user PATH (restart your terminal)"
        }
        Write-Host "neil-install: Run: neil    ('neil update' keeps it current)"
    }
    finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
    }
}

Install-Neil $InsecureSkipSignature.IsPresent
