<#
.SYNOPSIS
    Installs or upgrades Audionia for the current Windows user.
.DESCRIPTION
    Copies audionia-desktop.exe, audionia.ico, LICENSE, README.md, and
    Uninstall-Audionia.ps1 into -InstallDir, registers the HKCU Uninstall entry,
    and optionally creates Start Menu and Desktop shortcuts.

    NEVER touches %LOCALAPPDATA%\Audionia, AUDIONIA_DATA_DIR, or user media.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\Audionia"),
    [switch]$CreateStartMenuShortcut = $true,
    [switch]$CreateDesktopShortcut,
    [switch]$Silent
)

$ErrorActionPreference = "Stop"

$AppName = "Audionia"
$AppVersion = "0.1.0"
$AppPublisher = "Audionia Contributors"
$ExeName = "audionia-desktop.exe"
$IconName = "audionia.ico"
$UninstallKeyPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Audionia"

$SourceDir = $PSScriptRoot
$ResolvedInstallDir = [System.IO.Path]::GetFullPath($InstallDir)

# Protect user data directory from ever being used as an install target
$ProtectedDirs = @()
if ($env:LOCALAPPDATA) {
    $ProtectedDirs += [System.IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA "Audionia"))
}
if ($env:AUDIONIA_DATA_DIR) {
    $ProtectedDirs += [System.IO.Path]::GetFullPath($env:AUDIONIA_DATA_DIR)
}
foreach ($protected in $ProtectedDirs) {
    if ($ResolvedInstallDir.TrimEnd('\') -ieq $protected.TrimEnd('\')) {
        throw "Refusing to install into protected user data directory: $ResolvedInstallDir"
    }
}

$RequiredFiles = @($ExeName, $IconName, "LICENSE", "README.md")
foreach ($file in $RequiredFiles) {
    $src = Join-Path $SourceDir $file
    if (-not (Test-Path -LiteralPath $src -PathType Leaf)) {
        throw "Required package file not found: $src"
    }
}

if (-not $Silent) {
    Write-Host "Installing $AppName $AppVersion to $ResolvedInstallDir ..."
}

if (-not (Test-Path -LiteralPath $ResolvedInstallDir -PathType Container)) {
    New-Item -ItemType Directory -Path $ResolvedInstallDir -Force | Out-Null
}

# Copy core payload files (overwrites binaries cleanly on upgrade)
foreach ($file in $RequiredFiles) {
    Copy-Item -LiteralPath (Join-Path $SourceDir $file) -Destination (Join-Path $ResolvedInstallDir $file) -Force
}

# Copy uninstaller alongside app so Programs & Features can invoke it
$UninstallerSrc = Join-Path $SourceDir "Uninstall-Audionia.ps1"
$UninstallerDst = Join-Path $ResolvedInstallDir "Uninstall-Audionia.ps1"
if (Test-Path -LiteralPath $UninstallerSrc -PathType Leaf) {
    if ([System.IO.Path]::GetFullPath($UninstallerSrc) -ine [System.IO.Path]::GetFullPath($UninstallerDst)) {
        Copy-Item -LiteralPath $UninstallerSrc -Destination $UninstallerDst -Force
    }
}

# Calculate installed size in KB for Add/Remove Programs
$InstalledBytes = (Get-ChildItem -LiteralPath $ResolvedInstallDir -File | Measure-Object -Property Length -Sum).Sum
$EstimatedSizeKB = [int][Math]::Ceiling($InstalledBytes / 1024.0)

$ExePath = Join-Path $ResolvedInstallDir $ExeName
$IconPath = Join-Path $ResolvedInstallDir $IconName

# Register HKCU Uninstall entry (no administrator privileges required)
if (-not (Test-Path -LiteralPath $UninstallKeyPath)) {
    New-Item -Path $UninstallKeyPath -Force | Out-Null
}

$UninstallCmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$UninstallerDst`" -InstallDir `"$ResolvedInstallDir`""
$QuietUninstallCmd = "$UninstallCmd -Silent"

Set-ItemProperty -Path $UninstallKeyPath -Name "DisplayName" -Value $AppName
Set-ItemProperty -Path $UninstallKeyPath -Name "DisplayVersion" -Value $AppVersion
Set-ItemProperty -Path $UninstallKeyPath -Name "Publisher" -Value $AppPublisher
Set-ItemProperty -Path $UninstallKeyPath -Name "InstallLocation" -Value $ResolvedInstallDir
Set-ItemProperty -Path $UninstallKeyPath -Name "InstallDate" -Value (Get-Date -Format "yyyyMMdd")
Set-ItemProperty -Path $UninstallKeyPath -Name "DisplayIcon" -Value $IconPath
Set-ItemProperty -Path $UninstallKeyPath -Name "UninstallString" -Value $UninstallCmd
Set-ItemProperty -Path $UninstallKeyPath -Name "QuietUninstallString" -Value $QuietUninstallCmd
Set-ItemProperty -Path $UninstallKeyPath -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKeyPath -Name "NoRepair" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKeyPath -Name "EstimatedSize" -Value $EstimatedSizeKB -Type DWord

# Shortcut helper
function New-AudioniaShortcut {
    param(
        [Parameter(Mandatory = $true)][string]$ShortcutPath,
        [Parameter(Mandatory = $true)][string]$TargetPath,
        [Parameter(Mandatory = $true)][string]$IconLocation,
        [Parameter(Mandatory = $true)][string]$WorkingDirectory
    )
    $WshShell = New-Object -ComObject WScript.Shell
    $Shortcut = $WshShell.CreateShortcut($ShortcutPath)
    $Shortcut.TargetPath = $TargetPath
    $Shortcut.WorkingDirectory = $WorkingDirectory
    $Shortcut.IconLocation = $IconLocation
    $Shortcut.Description = "Audionia synced audiobook and e-book reader"
    $Shortcut.Save()
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($Shortcut) | Out-Null
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($WshShell) | Out-Null
}

if ($CreateStartMenuShortcut) {
    $StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
    if (-not (Test-Path -LiteralPath $StartMenuDir -PathType Container)) {
        New-Item -ItemType Directory -Path $StartMenuDir -Force | Out-Null
    }
    $StartMenuLink = Join-Path $StartMenuDir "$AppName.lnk"
    New-AudioniaShortcut -ShortcutPath $StartMenuLink -TargetPath $ExePath -IconLocation $IconPath -WorkingDirectory $ResolvedInstallDir
    if (-not $Silent) {
        Write-Host "Created Start Menu shortcut: $StartMenuLink"
    }
}

if ($CreateDesktopShortcut) {
    $DesktopDir = [Environment]::GetFolderPath("Desktop")
    $DesktopLink = Join-Path $DesktopDir "$AppName.lnk"
    New-AudioniaShortcut -ShortcutPath $DesktopLink -TargetPath $ExePath -IconLocation $IconPath -WorkingDirectory $ResolvedInstallDir
    if (-not $Silent) {
        Write-Host "Created Desktop shortcut: $DesktopLink"
    }
}

if (-not $Silent) {
    Write-Host "$AppName $AppVersion installed successfully."
    Write-Host "User database (%LOCALAPPDATA%\Audionia / AUDIONIA_DATA_DIR) and media files were not modified."
}
