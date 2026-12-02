# Install the latest neil release (Windows x64).
#
#   irm https://raw.githubusercontent.com/urbanisierung/neil/main/scripts/install.ps1 | iex
#
# Environment:
#   NEIL_INSTALL_DIR   install directory (default: %LOCALAPPDATA%\neil\bin)
#   NEIL_VERSION       release tag to install, e.g. v0.2.0 (default: latest)
#   NEIL_API_URL       "latest release" JSON endpoint (testing; default GitHub API)
#   NEIL_DOWNLOAD_URL  base for <tag>/<asset> downloads (testing; default GitHub releases)
#
# The zip is verified against its published .sha256 before anything is
# installed; a mismatch aborts. Nothing downloaded is ever executed.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Install-Neil {
    $repo = 'urbanisierung/neil'
    $apiUrl = if ($env:NEIL_API_URL) { $env:NEIL_API_URL } else { "https://api.github.com/repos/$repo/releases/latest" }
    $downloadUrl = if ($env:NEIL_DOWNLOAD_URL) { $env:NEIL_DOWNLOAD_URL } else { "https://github.com/$repo/releases/download" }
    $installDir = if ($env:NEIL_INSTALL_DIR) { $env:NEIL_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'neil\bin' }

    $arch = $env:PROCESSOR_ARCHITECTURE
    if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
    if ($arch -ne 'AMD64') {
        # ARM64 Windows runs the x64 build under emulation.
        Write-Warning "neil-install: no native build for $arch; installing the x64 build"
    }
    $target = 'x86_64-pc-windows-msvc'

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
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

        $x = Join-Path $tmp 'x'
        Expand-Archive -Path $zip -DestinationPath $x
        $bin = Get-ChildItem -Path $x -Recurse -File -Filter 'neil.exe' | Select-Object -First 1
        if (-not $bin) { throw 'neil-install: archive does not contain neil.exe' }

        New-Item -ItemType Directory -Force -Path $installDir | Out-Null
        $dest = Join-Path $installDir 'neil.exe'
        if (Test-Path $dest) {
            # A running exe cannot be overwritten but can be renamed.
            Move-Item -Force -Path $dest -Destination "$dest.old"
        }
        Copy-Item -Path $bin.FullName -Destination $dest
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
        Write-Host "neil-install: run 'neil --help' to get started; 'neil update' keeps it current"
    }
    finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
    }
}

Install-Neil
