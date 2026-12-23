#requires -Version 5.1
<#
.SYNOPSIS
  Lantern installer for Windows (agent or cloud relay).

.DESCRIPTION
  Detects Windows, CPU architecture and available package managers (winget,
  Chocolatey, Scoop). Installs prerequisites for source builds, downloads the
  release binary or builds from source, installs a Windows service (elevated)
  or a per-user startup shortcut, configures the firewall for network-facing
  binds and verifies that Lantern answers on its health endpoint.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\install.ps1
  powershell -ExecutionPolicy Bypass -File .\install.ps1 -Mode relay -RelayPublicUrl https://relay.example.com -OpenFirewall
  powershell -ExecutionPolicy Bypass -File .\install.ps1 -FromSource
  powershell -ExecutionPolicy Bypass -File .\install.ps1 -DryRun
#>
[CmdletBinding()]
param(
    [ValidateSet('agent', 'relay')]
    [string]$Mode = 'agent',
    [string]$Version = 'latest',
    [string]$Bind = '',
    [int]$Port = 0,
    [string]$InstallDir = '',
    [string]$DataDir = '',
    [string]$PublicUrl = '',
    [string]$RelayPublicUrl = '',
    [string]$ServiceName = '',
    [string]$BinaryPath = '',
    [string]$BinaryUrl = '',
    [string]$Checksum = '',
    [string]$Repo = 'konn-neko/The-Fing-Fucker-9000',
    [switch]$FromSource,
    [switch]$NoService,
    [switch]$TrustProxy,
    [switch]$MapPort,
    [switch]$OpenFirewall,
    [switch]$SkipPackages,
    [switch]$Machine,
    [switch]$DryRun,
    [switch]$Uninstall,
    [switch]$Purge,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}

function Write-Info([string]$Message) { Write-Host "==> $Message" -ForegroundColor Cyan }
function Write-Ok([string]$Message) { Write-Host "  ok $Message" -ForegroundColor Green }
function Write-Warn([string]$Message) { Write-Host "  !! $Message" -ForegroundColor Yellow }
function Fail([string]$Message) { Write-Host "Error: $Message" -ForegroundColor Red; exit 1 }

if ($Help) {
    @"
Lantern installer for Windows

Usage: install.ps1 [options]

  -Mode agent|relay          Install an agent (default) or the cloud relay.
  -Version <tag>             Release version, e.g. 0.1.0 or latest (default).
  -Bind <address>            Listen address (default: 127.0.0.1 agent, 0.0.0.0 relay).
  -Port <port>               Listen port (default: 9000 agent, 9100 relay).
  -PublicUrl <url>           Public HTTPS URL of the agent.
  -RelayPublicUrl <url>      Public HTTPS URL of the relay.
  -TrustProxy                Trust X-Forwarded-* headers from a local reverse proxy.
  -MapPort                   Ask the router (UPnP/NAT-PMP) to map the agent port.
  -OpenFirewall              Add an inbound Windows Firewall rule for the port.
  -InstallDir <dir>          Binary install directory.
  -DataDir <dir>             Data directory (database and settings).
  -ServiceName <name>        Service name (default: LanternAgent or LanternRelay).
  -BinaryPath <file>         Use a local lantern.exe instead of downloading.
  -BinaryUrl <url>           Download lantern.exe from a custom URL (must serve
                             SHA256SUMS next to it, or pass -Checksum).
  -Checksum <sha256>         Expected SHA-256 hash of the downloaded lantern.exe.
                             Default: read from the release's SHA256SUMS asset.
  -FromSource                Build from source (installs Rust, Node.js, Git if needed).
  -NoService                 Do not create a service or startup shortcut.
  -Machine                   Install for all users in Program Files as a service (needs Administrator).
  -SkipPackages              Do not install prerequisites with a package manager.
  -DryRun                    Show what would happen without changing anything.
  -Uninstall                 Remove the service/shortcut, firewall rule and binary.
  -Purge                     With -Uninstall, also delete the data directory.
  -Help                      Show this help.
"@ | Write-Host
    exit 0
}

# ---------------------------------------------------------------------------
# Detection
# ---------------------------------------------------------------------------
if ([System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT) {
    Fail "This script is for Windows. On Linux or Termux use install.sh."
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($identity)
$isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

$rawArch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $rawArch = $env:PROCESSOR_ARCHITEW6432 }
switch ($rawArch) {
    'AMD64' { $arch = 'x86_64' }
    'ARM64' { $arch = 'aarch64' }
    default { Fail "Unsupported CPU architecture: $rawArch. Lantern supports 64-bit x64 and ARM64 Windows." }
}

function Get-PackageManager {
    foreach ($pm in @('winget', 'choco', 'scoop')) {
        if (Get-Command $pm -ErrorAction SilentlyContinue) { return $pm }
    }
    return 'none'
}
$packageManager = Get-PackageManager

Write-Info "Lantern installer for Windows"
Write-Info "System: Windows $([System.Environment]::OSVersion.Version) ($arch) · package manager: $packageManager · admin: $isAdmin"

if ($Port -eq 0) { if ($Mode -eq 'agent') { $Port = 9000 } else { $Port = 9100 } }
if ($Port -lt 1 -or $Port -gt 65535) { Fail "-Port must be between 1 and 65535." }
if (-not $Bind) { if ($Mode -eq 'agent') { $Bind = '127.0.0.1' } else { $Bind = '0.0.0.0' } }
if (-not $ServiceName) {
    if ($Mode -eq 'agent') { $ServiceName = 'LanternAgent' } else { $ServiceName = 'LanternRelay' }
}
if ($ServiceName -notmatch '^[A-Za-z0-9_.-]+$') { Fail "-ServiceName may only contain letters, digits, dot, underscore and dash." }
if ($BinaryPath -and $FromSource) { Fail "Use either -BinaryPath or -FromSource, not both." }

$useMachine = $isAdmin -or $Machine
if ($Machine -and -not $isAdmin) { Fail "-Machine needs an elevated PowerShell (Run as Administrator)." }

if (-not $InstallDir) {
    if ($useMachine) { $InstallDir = Join-Path $env:ProgramFiles 'Lantern' }
    else { $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\Lantern' }
}
if (-not $DataDir) {
    if ($useMachine) { $DataDir = Join-Path $env:ProgramData 'Lantern' }
    else { $DataDir = Join-Path $env:LOCALAPPDATA 'Lantern' }
}
$binary = Join-Path $InstallDir 'lantern.exe'

# The CLI names the self-hosted agent subcommand `serve`; the installer mode is `agent`.
$subcommand = if ($Mode -eq 'relay') { 'relay' } else { 'serve' }
$appFlags = @($subcommand, '--bind', $Bind, '--port', "$Port")
if ($Mode -eq 'agent') {
    if ($TrustProxy) { $appFlags += '--trust-proxy' }
    if ($PublicUrl) { $appFlags += @('--public-url', $PublicUrl) }
    if ($MapPort) { $appFlags += '--map-port' }
} else {
    # Accept -PublicUrl as an alias for -RelayPublicUrl in relay mode.
    if (-not $RelayPublicUrl -and $PublicUrl) { $RelayPublicUrl = $PublicUrl }
    if ($TrustProxy) { $appFlags += '--trust-proxy' }
    if ($RelayPublicUrl) { $appFlags += @('--public-url', $RelayPublicUrl) }
}
# Host to probe for health checks and print for local access.
$probeHost = $Bind
if ($Bind -eq '0.0.0.0') { $probeHost = '127.0.0.1' }
elseif ($Bind -eq '::' -or $Bind -eq '::0') { $probeHost = '[::1]' }
elseif ($Bind -match ':') { $probeHost = "[$Bind]" }
$flagString = ($appFlags | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
$runArgs = "--data-dir `"$DataDir`" $flagString"

function Invoke-External {
    param([string]$FilePath, [string[]]$Arguments)
    if ($DryRun) {
        Write-Host "  [dry-run] $FilePath $($Arguments -join ' ')" -ForegroundColor DarkGray
        return 0
    }
    & $FilePath @Arguments
    return $LASTEXITCODE
}

function Refresh-Path {
    $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:Path = "$machinePath;$userPath"
}

# ---------------------------------------------------------------------------
# Uninstall
# ---------------------------------------------------------------------------
function Remove-LanternService {
    $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
    if ($svc) {
        Write-Info "Stopping and removing service $ServiceName"
        if (-not $DryRun) {
            if ($svc.Status -ne 'Stopped') {
                Stop-Service -Name $ServiceName -Force -ErrorAction SilentlyContinue
                Start-Sleep -Seconds 2
            }
            & sc.exe delete $ServiceName | Out-Null
            Start-Sleep -Seconds 1
        }
    }
}

function Get-StartupShortcutPath {
    return (Join-Path ([Environment]::GetFolderPath('Startup')) "Lantern $Mode.lnk")
}

if ($Uninstall) {
    Write-Info "Uninstalling Lantern $Mode"
    Remove-LanternService
    $lnk = Get-StartupShortcutPath
    if (Test-Path $lnk) {
        if (-not $DryRun) { Remove-Item -Force $lnk }
        Write-Ok "Removed startup shortcut"
    }
    # Stop a manually started process from this install folder.
    if (-not $DryRun) {
        Get-Process -Name 'lantern' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $binary } | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    $ruleName = "Lantern $Mode (TCP $Port)"
    if ($isAdmin) {
        if (-not $DryRun) { Remove-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue }
        Write-Ok "Removed firewall rule (if it existed)"
    }
    if (Test-Path $binary) {
        if (-not $DryRun) { Remove-Item -Force $binary }
        Write-Ok "Removed $binary"
    }
    $cmdLauncher = Join-Path $InstallDir "lantern-$Mode.cmd"
    if (Test-Path $cmdLauncher) { if (-not $DryRun) { Remove-Item -Force $cmdLauncher } }
    if ($Purge -and (Test-Path $DataDir)) {
        if (-not $DryRun) { Remove-Item -Recurse -Force $DataDir }
        Write-Ok "Removed data directory $DataDir"
    } else {
        Write-Info "Data kept in $DataDir (add -Purge to delete it)"
    }
    Write-Ok "Uninstall complete"
    exit 0
}

if ($DryRun) { Write-Info "Dry run — no changes will be made" }

# ---------------------------------------------------------------------------
# Package manager helpers (for source builds and prerequisites)
# ---------------------------------------------------------------------------
function Install-Prerequisite {
    param([string]$Name, [string]$WingetId, [string]$ChocoId, [string]$ScoopId)
    if ($SkipPackages) { Write-Warn "Skipping $Name (-SkipPackages)"; return }
    if ($DryRun) { Write-Host "  [dry-run] install $Name with $packageManager" -ForegroundColor DarkGray; return }
    switch ($packageManager) {
        'winget' {
            Write-Info "Installing $Name with winget ($WingetId)"
            & winget install --id $WingetId -e --accept-source-agreements --accept-package-agreements --silent
        }
        'choco' {
            Write-Info "Installing $Name with Chocolatey ($ChocoId)"
            & choco install $ChocoId -y --no-progress
        }
        'scoop' {
            if (-not $ScoopId) { Write-Warn "Scoop has no package for $Name. Install it manually."; return }
            Write-Info "Installing $Name with Scoop ($ScoopId)"
            & scoop install $ScoopId
        }
        default {
            Write-Warn "No package manager found. Install $Name manually."
        }
    }
    Refresh-Path
}

function Ensure-SourcePrereqs {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Install-Prerequisite -Name 'Git' -WingetId 'Git.Git' -ChocoId 'git' -ScoopId 'git'
    }
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        Install-Prerequisite -Name 'Rust (rustup)' -WingetId 'Rustlang.Rustup' -ChocoId 'rustup.install' -ScoopId 'rustup'
        $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
        if (Test-Path $cargoBin) { $env:Path = "$cargoBin;$env:Path" }
    }
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        Install-Prerequisite -Name 'Node.js LTS' -WingetId 'OpenJS.NodeJS.LTS' -ChocoId 'nodejs-lts' -ScoopId 'nodejs-lts'
    }
    if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue) -and -not (Get-Command link.exe -ErrorAction SilentlyContinue)) {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        $hasMsvc = $false
        if (Test-Path $vswhere) {
            $found = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
            if ($found) { $hasMsvc = $true }
        }
        if (-not $hasMsvc) {
            Write-Warn "Visual Studio C++ Build Tools were not found. Rust needs the MSVC linker."
            if ($packageManager -eq 'winget') {
                Write-Info "Installing Visual Studio Build Tools (this can take several minutes)…"
                if (-not $DryRun) {
                    & winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements --silent --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
                }
            } elseif ($packageManager -eq 'choco') {
                Install-Prerequisite -Name 'Visual Studio Build Tools' -WingetId '' -ChocoId 'visualstudio2022-workload-vctools' -ScoopId ''
            } else {
                Write-Warn "Install 'Visual Studio Build Tools 2022' with the 'Desktop development with C++' workload, then rerun this script."
            }
        }
    }
}

# ---------------------------------------------------------------------------
# Acquire the binary
# ---------------------------------------------------------------------------
$tempDownload = ''

function Remove-FailedDownload {
    param([string]$Path, [string]$Message)
    Remove-Item -Force $Path -ErrorAction SilentlyContinue
    Fail $Message
}

function Get-ReleaseBinary {
    param([string]$Destination)
    $url = ''
    $releaseBase = ''
    $asset = "lantern-windows-$arch.exe"
    if ($BinaryUrl) {
        $url = $BinaryUrl
    } else {
        if ($Version -eq 'latest') {
            $releaseBase = "https://github.com/$Repo/releases/latest/download"
        } else {
            $tag = $Version
            if (-not $tag.StartsWith('v')) { $tag = "v$tag" }
            $releaseBase = "https://github.com/$Repo/releases/download/$tag"
        }
        $url = "$releaseBase/$asset"
    }
    $urlPath = ($url -split '\?')[0]
    $providedChecksum = $Checksum.Trim()
    $entryName = $asset
    $checksumUrl = ''
    if (-not $releaseBase) {
        $entryName = [System.IO.Path]::GetFileName($urlPath)
        if (-not $providedChecksum) {
            $schemeEnd = $urlPath.IndexOf('://')
            if ($schemeEnd -ge 0) { $schemeEnd += 3 } else { $schemeEnd = 0 }
            $lastSlash = $urlPath.LastIndexOf('/')
            if ($lastSlash -lt $schemeEnd -or $lastSlash -eq ($urlPath.Length - 1)) {
                Fail "Cannot find a SHA256SUMS file for $url. Pass -Checksum <sha256>, use -BinaryPath for a local file, or use -FromSource."
            }
            $checksumUrl = $urlPath.Substring(0, $lastSlash + 1) + 'SHA256SUMS'
        }
    } elseif (-not $providedChecksum) {
        $checksumUrl = "$releaseBase/SHA256SUMS"
    }
    Write-Info "Downloading $url"
    if ($DryRun) {
        Write-Host "  [dry-run] download to $Destination" -ForegroundColor DarkGray
        Write-Host "  [dry-run] verify SHA-256 of $entryName before installing" -ForegroundColor DarkGray
        return
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $Destination) | Out-Null
    try {
        Invoke-WebRequest -Uri $url -OutFile $Destination -UseBasicParsing
    } catch {
        Remove-FailedDownload -Path $Destination -Message "Download failed ($($_.Exception.Message)). Check release assets, use -BinaryUrl or -FromSource."
    }
    if (-not (Test-Path $Destination) -or ((Get-Item $Destination).Length -le 0)) {
        Remove-FailedDownload -Path $Destination -Message "Downloaded binary is empty."
    }

    $expected = $providedChecksum
    if (-not $expected) {
        $checksumFile = Join-Path $env:TEMP ("lantern-checksums-" + [Guid]::NewGuid().ToString('N') + ".txt")
        $lines = @()
        $checksumError = ''
        try {
            Invoke-WebRequest -Uri $checksumUrl -OutFile $checksumFile -UseBasicParsing
            $lines = @(Get-Content -Path $checksumFile -ErrorAction Stop)
        } catch {
            $checksumError = $_.Exception.Message
        } finally {
            Remove-Item -Force $checksumFile -ErrorAction SilentlyContinue
        }
        if ($checksumError) {
            Remove-FailedDownload -Path $Destination -Message "Could not download the SHA-256 checksum file ($checksumUrl): $checksumError. Pass -Checksum <sha256>, use -BinaryPath for a local file, or use -FromSource."
        }
        Write-Info "Checking SHA-256 against $checksumUrl"
        foreach ($line in $lines) {
            if ($line -match '^\s*([0-9A-Fa-f]{64})\s+\*?(.+?)\s*$') {
                if ($matches[2].Trim() -ieq $entryName) { $expected = $matches[1]; break }
            }
        }
        if (-not $expected) {
            Remove-FailedDownload -Path $Destination -Message "No SHA-256 entry for '$entryName' in $checksumUrl."
        }
    }
    if ($expected -notmatch '^[0-9A-Fa-f]{64}$') {
        Remove-FailedDownload -Path $Destination -Message "Invalid SHA-256 checksum '$expected'."
    }
    $actual = (Get-FileHash -Path $Destination -Algorithm SHA256).Hash
    if ($actual -ine $expected) {
        Remove-FailedDownload -Path $Destination -Message "SHA-256 checksum mismatch for $entryName. Expected $($expected.ToLower()), got $($actual.ToLower()). The download may be corrupted or tampered with; nothing was installed."
    }
    Write-Ok "SHA-256 verified: $entryName"
}

function Build-FromSource {
    param([string]$OutFile)
    Ensure-SourcePrereqs
    $repoRoot = ''
    if ((Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) -and (Test-Path (Join-Path $PSScriptRoot 'crates'))) {
        $repoRoot = $PSScriptRoot
    } else {
        if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Fail "git is required to clone the source." }
        $tmp = Join-Path $env:TEMP ("lantern-src-" + [Guid]::NewGuid().ToString('N'))
        $repoRoot = Join-Path $tmp 'lantern'
        if ($Version -eq 'latest') {
            Invoke-External git @('clone', '--depth', '1', "https://github.com/$Repo.git", $repoRoot) | Out-Null
        } else {
            $tag = $Version
            if (-not $tag.StartsWith('v')) { $tag = "v$tag" }
            Invoke-External git @('clone', '--depth', '1', '--branch', $tag, "https://github.com/$Repo.git", $repoRoot) | Out-Null
        }
        if (-not $DryRun -and -not (Test-Path (Join-Path $repoRoot 'crates'))) { Fail "Could not clone https://github.com/$Repo.git" }
    }

    $webDir = Join-Path $repoRoot 'web'
    $distIndex = Join-Path $webDir 'dist\index.html'
    if (Test-Path $webDir) {
        if ($env:SKIP_WEB -eq '1' -and (Test-Path $distIndex)) {
            Write-Info "Using existing web\dist (SKIP_WEB=1)"
        } elseif ($DryRun) {
            Write-Host "  [dry-run] cd $webDir; npm ci; npm run build" -ForegroundColor DarkGray
        } else {
            if (-not (Get-Command npm -ErrorAction SilentlyContinue)) { Fail "npm is required to build the web interface. Install Node.js 20+ and retry." }
            Write-Info "Building the web interface"
            Push-Location $webDir
            try {
                & npm ci --no-audit --no-fund
                if ($LASTEXITCODE -ne 0) { Fail "npm ci failed." }
                & npm run build
                if ($LASTEXITCODE -ne 0) { Fail "Web interface build failed." }
            } finally {
                Pop-Location
            }
        }
    }

    Write-Info "Building lantern.exe with cargo (release)"
    Push-Location $repoRoot
    try {
        if ($DryRun) {
            Write-Host "  [dry-run] cargo build --release --locked -p lantern-cli" -ForegroundColor DarkGray
            return
        }
        & cargo build --release --locked -p lantern-cli
        if ($LASTEXITCODE -ne 0) { Fail "Cargo build failed." }
    } finally {
        Pop-Location
    }
    $built = Join-Path $repoRoot 'target\release\lantern.exe'
    if (-not (Test-Path $built)) { Fail "Build finished but $built was not found." }
    New-Item -ItemType Directory -Force -Path (Split-Path $OutFile) | Out-Null
    Copy-Item -Force $built $OutFile
}

# ---------------------------------------------------------------------------
# Install binary
# ---------------------------------------------------------------------------
Write-Info "Install directory: $InstallDir"
Write-Info "Data directory:    $DataDir"

if ($arch -ne 'x86_64' -and -not $BinaryPath -and -not $BinaryUrl -and -not $FromSource) {
    Write-Warn "No prebuilt Windows $arch release is published yet; building from source instead."
    $FromSource = $true
}

if ($BinaryPath) {
    if (-not (Test-Path $BinaryPath)) { Fail "Local binary not found: $BinaryPath" }
    Write-Info "Using local binary $BinaryPath"
    if (-not $DryRun) {
        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        Copy-Item -Force $BinaryPath $binary
    } else { Write-Host "  [dry-run] copy $BinaryPath -> $binary" -ForegroundColor DarkGray }
} elseif ($FromSource) {
    $tempDownload = Join-Path $env:TEMP ("lantern-build-" + [Guid]::NewGuid().ToString('N') + ".exe")
    Build-FromSource -OutFile $tempDownload
    if (-not $DryRun) {
        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        Copy-Item -Force $tempDownload $binary
        Remove-Item -Force $tempDownload -ErrorAction SilentlyContinue
    }
} else {
    $tempDownload = Join-Path $env:TEMP ("lantern-download-" + [Guid]::NewGuid().ToString('N') + ".exe")
    Get-ReleaseBinary -Destination $tempDownload
    if (-not $DryRun) {
        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
        Copy-Item -Force $tempDownload $binary
        Remove-Item -Force $tempDownload -ErrorAction SilentlyContinue
    }
}

# Remove the Zone.Identifier alternate data stream that Mark-of-the-Web adds.
if (-not $DryRun -and (Test-Path $binary)) {
    try { Unblock-File -Path $binary -ErrorAction SilentlyContinue } catch {}
    Write-Ok "Installed $binary"
}
if (-not $DryRun) {
    New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
}

# ---------------------------------------------------------------------------
# Firewall
# ---------------------------------------------------------------------------
$loopback = ($Bind -eq '127.0.0.1' -or $Bind -eq '::1' -or $Bind -eq 'localhost')
if ($OpenFirewall -or (-not $loopback)) {
    $ruleName = "Lantern $Mode (TCP $Port)"
    $needsRule = ($OpenFirewall -or (-not $loopback))
    if ($loopback) {
        Write-Warn "Listening on loopback only; no firewall rule is needed. Use -Bind 0.0.0.0 for LAN access."
    } elseif ($needsRule) {
        if ($isAdmin) {
            Write-Info "Adding Windows Firewall rule '$ruleName' (TCP $Port)"
            if ($DryRun) {
                Write-Host "  [dry-run] New-NetFirewallRule -DisplayName '$ruleName' -Direction Inbound -Protocol TCP -LocalPort $Port -Action Allow" -ForegroundColor DarkGray
            } else {
                Remove-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
                try {
                    New-NetFirewallRule -DisplayName $ruleName -Direction Inbound -Protocol TCP -LocalPort $Port -Action Allow -Profile Any | Out-Null
                    Write-Ok "Firewall rule added"
                } catch {
                    & netsh advfirewall firewall add rule "name=$ruleName" dir=in action=allow protocol=TCP "localport=$Port" | Out-Null
                }
            }
        } else {
            Write-Warn "No firewall rule added (not elevated). Run this in an Administrator PowerShell to allow TCP ${Port}:"
            Write-Warn "  New-NetFirewallRule -DisplayName '$ruleName' -Direction Inbound -Protocol TCP -LocalPort $Port -Action Allow"
        }
    }
}

# ---------------------------------------------------------------------------
# Service or startup shortcut
# ---------------------------------------------------------------------------
function Test-LanternHealth {
    if ($DryRun) { return $true }
    for ($i = 0; $i -lt 20; $i++) {
        try {
            $resp = Invoke-WebRequest -Uri "http://${probeHost}:$Port/api/health" -UseBasicParsing -TimeoutSec 2 -ErrorAction Stop
            if ($resp.StatusCode -eq 200) { return $true }
        } catch {}
        Start-Sleep -Milliseconds 750
    }
    return $false
}

function Install-WindowsService {
    Write-Info "Installing Windows service '$ServiceName'"
    $existing = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
    if ($existing) {
        Remove-LanternService
        Start-Sleep -Seconds 1
    }
    $binPathArg = "`"$binary`" $runArgs"
    if ($DryRun) {
        Write-Host "  [dry-run] New-Service -Name $ServiceName -BinaryPathName `"$binPathArg`" -StartupType Automatic" -ForegroundColor DarkGray
        return $true
    }
    New-Service -Name $ServiceName -BinaryPathName $binPathArg -DisplayName "Lantern $Mode" -StartupType Automatic | Out-Null
    & sc.exe description $ServiceName "Lantern $Mode - network discovery, monitoring and diagnostics web UI" | Out-Null
    # Restart automatically after crashes (5s, then 10s, then 30s).
    & sc.exe failure $ServiceName reset= 86400 actions= restart/5000/restart/10000/restart/30000 | Out-Null
    try {
        Start-Service -Name $ServiceName -ErrorAction Stop
    } catch {
        Write-Warn "The service did not start: $($_.Exception.Message)"
        Write-Warn "Try running it directly to see the error: `"$binary`" $runArgs"
        return $false
    }
    if (-not (Test-LanternHealth)) {
        Write-Warn "Service started but http://${probeHost}:$Port/api/health did not answer. Check the Event Log."
        return $false
    }
    Write-Ok "Service $ServiceName is running"
    return $true
}

function Install-StartupLauncher {
    # Per-user install without admin rights: starts at sign-in.
    $lnkPath = Get-StartupShortcutPath
    $cmdPath = Join-Path $InstallDir "lantern-$Mode.cmd"
    if ($DryRun) {
        Write-Host "  [dry-run] create $cmdPath and startup shortcut $lnkPath" -ForegroundColor DarkGray
        return
    }
    $cmd = "@echo off`r`n`"$binary`" $runArgs`r`n"
    Set-Content -Path $cmdPath -Value $cmd -Encoding ASCII
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($lnkPath)
    $shortcut.TargetPath = $cmdPath
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.WindowStyle = 7
    $shortcut.Description = "Lantern $Mode — starts automatically at sign-in"
    $shortcut.Save()
    Write-Ok "Startup shortcut created: $lnkPath"
    Start-Process -FilePath $cmdPath -WindowStyle Minimized
    if (Test-LanternHealth) { Write-Ok "Lantern $Mode is running" }
    else { Write-Warn "Lantern did not answer yet. Run $cmdPath to see its output." }
}

if ($NoService) {
    $cmdPath = Join-Path $InstallDir "lantern-$Mode.cmd"
    $cmd = "@echo off`r`n`"$binary`" $runArgs`r`n"
    if ($DryRun) {
        Write-Host "  [dry-run] create launcher $cmdPath" -ForegroundColor DarkGray
    } else {
        Set-Content -Path $cmdPath -Value $cmd -Encoding ASCII
        Write-Ok "Launcher created: $cmdPath"
    }
} elseif ($useMachine) {
    $started = Install-WindowsService
    if (-not $started) { exit 1 }
} else {
    Write-Info "Installing for the current user (no Administrator rights)."
    Write-Info "It starts automatically at sign-in. For a background Windows service that runs before sign-in, rerun this script from an Administrator PowerShell."
    Install-StartupLauncher
}

# ---------------------------------------------------------------------------
# Summary
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "  Next steps" -ForegroundColor White
Write-Host "  ----------"
Write-Host "  1. Open http://${probeHost}:$Port in a browser and create the admin account."
if ($Mode -eq 'agent') {
    Write-Host "  2. For HTTPS and remote access, put Caddy or Nginx in front (see deploy\Caddyfile)"
    Write-Host "     and pass -TrustProxy -PublicUrl https://lantern.example.com."
    Write-Host "  3. Connect a cloud relay from Settings -> Relay, or run:"
    Write-Host "       lantern enroll --relay wss://relay.example.com --token lr_... --name 'Home Lab'"
    if ($useMachine -and -not $NoService) { Write-Host "  Logs:  Event Viewer -> Windows Logs -> Application (source '$ServiceName' / Service Control Manager)" }
} else {
    Write-Host "  2. Put Caddy or Nginx with TLS in front for public hosting (see deploy\Caddyfile)."
    Write-Host "     Use -TrustProxy with a local reverse proxy and set -RelayPublicUrl."
    Write-Host "  3. Create an agent in the portal, copy the enroll command, run it on the agent host."
}
Write-Host "  Data:   $DataDir"
Write-Host "  Config: $binary"
if (-not $NoService -and -not $useMachine) {
    Write-Host "  Stop:   Close the 'lantern' process or delete the startup shortcut '$((Get-StartupShortcutPath))'."
}
Write-Host ""
Write-Ok "Lantern $Mode installed."
