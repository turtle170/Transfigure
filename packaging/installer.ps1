# Transfigure installer for Windows.
#
#   irm https://github.com/turtle170/Transfigure/releases/latest/download/transfigure-installer.ps1 | iex
#
# Downloads the prebuilt tfg.exe, checks its SHA-256, puts tfg.exe and transfigure.exe in
# %LOCALAPPDATA%\Programs\Transfigure\bin (or $env:TFG_INSTALL_DIR) and adds that folder to
# your user PATH. No administrator rights needed.
#
# Environment:
#   TFG_INSTALL_DIR   where to put the binaries
#   TFG_VERSION       a release tag such as v0.1.0 (default: the latest release)
#   TFG_DOWNLOAD_URL  base URL to download from (for mirrors and testing)
#   TFG_NO_MODIFY_PATH=1  leave PATH alone

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'turtle170/Transfigure'
$dir = if ($env:TFG_INSTALL_DIR) { $env:TFG_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\Transfigure\bin' }

$arch = $env:PROCESSOR_ARCHITECTURE
if ($arch -ne 'AMD64' -and $arch -ne 'ARM64') {
    throw "unsupported CPU $arch; build from source with: cargo install transfigure"
}
# ARM64 Windows runs the x86_64 build through emulation.
$target = 'x86_64-pc-windows-msvc'
$asset = "transfigure-$target.zip"

$base = if ($env:TFG_DOWNLOAD_URL) { $env:TFG_DOWNLOAD_URL }
        elseif ($env:TFG_VERSION) { "https://github.com/$repo/releases/download/$($env:TFG_VERSION)" }
        else { "https://github.com/$repo/releases/latest/download" }

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("tfg-install-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Downloading Transfigure for $target..."
    if ([Net.ServicePointManager]::SecurityProtocol -notmatch 'Tls12') {
        [Net.ServicePointManager]::SecurityProtocol += [Net.SecurityProtocolType]::Tls12
    }
    $zip = Join-Path $tmp $asset
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile $zip
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset.sha256" -OutFile "$zip.sha256"
    $want = ((Get-Content "$zip.sha256" -Raw).Trim() -split '\s+')[0].ToLower()
    $got = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
    if ($want -ne $got) { throw "checksum mismatch for $asset (expected $want, got $got)" }

    Expand-Archive -Path $zip -DestinationPath (Join-Path $tmp 'x') -Force
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    foreach ($bin in 'tfg.exe', 'transfigure.exe') {
        $src = Get-ChildItem -Path (Join-Path $tmp 'x') -Recurse -Filter $bin | Select-Object -First 1
        if (-not $src) { throw "$bin missing from $asset" }
        $dest = Join-Path $dir $bin
        # A running tfg.exe can't be overwritten, but it can be renamed out of the way.
        if (Test-Path $dest) { Move-Item -Force $dest "$dest.old" -ErrorAction SilentlyContinue }
        Copy-Item $src.FullName $dest -Force
        Remove-Item "$dest.old" -Force -ErrorAction SilentlyContinue
    }

    $version = & (Join-Path $dir 'tfg.exe') --version
    Write-Host "✓ Installed $version to $dir"

    if ($env:TFG_NO_MODIFY_PATH -ne '1') {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $parts = if ($userPath) { $userPath -split ';' } else { @() }
        if ($parts -notcontains $dir) {
            [Environment]::SetEnvironmentVariable('Path', (($parts + $dir) -join ';').Trim(';'), 'User')
            $env:Path = "$env:Path;$dir"
            Write-Host "Added $dir to your PATH. Open a new terminal, then run: tfg --help"
        } else {
            Write-Host "Run 'tfg --help' to get started, or just 'tfg' for the terminal UI."
        }
    }
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
