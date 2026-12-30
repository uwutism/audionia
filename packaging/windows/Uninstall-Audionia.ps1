<#
.SYNOPSIS
    Uninstalls Audionia binaries, shortcuts, and HKCU Uninstall registry entry.
.DESCRIPTION
    Removes installed application files from -InstallDir, deletes matching
    Start Menu and Desktop shortcuts, and removes the HKCU Uninstall registry key.

    NEVER touches %LOCALAPPDATA%\Audionia, AUDIONIA_DATA_DIR, or user media files.
#>
[CmdletBinding()]
param(
    [string]$InstallDir,
    [switch]$Silent
)

$ErrorActionPreference = "Stop"

$AppName = "Audionia"
$ExeName = "audionia-desktop.exe"
$UninstallKeyPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Audionia"

# Resolve InstallDir from parameter, registry, script location, or default
if (-not $InstallDir) {
    if (Test-Path -LiteralPath $UninstallKeyPath) {
        $regProps = Get-ItemProperty -LiteralPath $UninstallKeyPath -ErrorAction SilentlyContinue
        if ($regProps -and $regProps.InstallLocation) {
            $InstallDir = $regProps.InstallLocation
        }
    }
}
if (-not $InstallDir) {
    if (Test-Path -LiteralPath (Join-Path $PSScriptRoot $ExeName) -PathType Leaf) {
        $InstallDir = $PSScriptRoot
    } else {
        $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Audionia"
    }
}

$ResolvedInstallDir = [System.IO.Path]::GetFullPath($InstallDir)
$ExpectedExePath = [System.IO.Path]::GetFullPath((Join-Path $ResolvedInstallDir $ExeName))

# Safety check: never touch user data directory
$ProtectedDirs = @()
if ($env:LOCALAPPDATA) {
    $ProtectedDirs += [System.IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA "Audionia"))
}
if ($env:AUDIONIA_DATA_DIR) {
    $ProtectedDirs += [System.IO.Path]::GetFullPath($env:AUDIONIA_DATA_DIR)
}
foreach ($protected in $ProtectedDirs) {
    if ($ResolvedInstallDir.TrimEnd('\') -ieq $protected.TrimEnd('\')) {
        throw "Refusing to uninstall from protected user data directory: $ResolvedInstallDir"
    }
}

if (-not $Silent) {
    Write-Host "Uninstalling $AppName from $ResolvedInstallDir ..."
}

# Remove shortcuts that belong to this installation
function Remove-MatchingShortcut {
    param([string]$ShortcutPath, [string]$TargetExe)
    if (-not (Test-Path -LiteralPath $ShortcutPath -PathType Leaf)) {
        return
    }
    $shouldRemove = $false
    try {
        $WshShell = New-Object -ComObject WScript.Shell
        $Shortcut = $WshShell.CreateShortcut($ShortcutPath)
        $target = $Shortcut.TargetPath
        [System.Runtime.InteropServices.Marshal]::ReleaseComObject($Shortcut) | Out-Null
        [System.Runtime.InteropServices.Marshal]::ReleaseComObject($WshShell) | Out-Null
        if (-not $target -or [System.IO.Path]::GetFullPath($target) -ieq $TargetExe) {
            $shouldRemove = $true
        }
    } catch {
        # Leave shortcut alone if it cannot be inspected cleanly
    }
    if ($shouldRemove) {
        Remove-Item -LiteralPath $ShortcutPath -Force
        if (-not $Silent) {
            Write-Host "Removed shortcut: $ShortcutPath"
        }
    }
}

$StartMenuLink = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$AppName.lnk"
$DesktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "$AppName.lnk"
Remove-MatchingShortcut -ShortcutPath $StartMenuLink -TargetExe $ExpectedExePath
Remove-MatchingShortcut -ShortcutPath $DesktopLink -TargetExe $ExpectedExePath

# Remove only known installed files (never blind recursive delete)
$InstalledFiles = @(
    $ExeName,
    "audionia.ico",
    "LICENSE",
    "README.md",
    "Uninstall-Audionia.ps1"
)
foreach ($file in $InstalledFiles) {
    $path = Join-Path $ResolvedInstallDir $file
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        Remove-Item -LiteralPath $path -Force
    }
}

# Remove the install directory only if empty
if (Test-Path -LiteralPath $ResolvedInstallDir -PathType Container) {
    $remaining = Get-ChildItem -LiteralPath $ResolvedInstallDir -Force
    if ($remaining.Count -eq 0) {
        Remove-Item -LiteralPath $ResolvedInstallDir -Force
    } elseif (-not $Silent) {
        Write-Host "Note: $ResolvedInstallDir still contains $($remaining.Count) unrecognized item(s) and was not deleted."
    }
}

# Remove HKCU Uninstall registry key
if (Test-Path -LiteralPath $UninstallKeyPath) {
    Remove-Item -Path $UninstallKeyPath -Recurse -Force
    if (-not $Silent) {
        Write-Host "Removed registry key: $UninstallKeyPath"
    }
}

if (-not $Silent) {
    Write-Host "$AppName uninstalled."
    Write-Host "User database (%LOCALAPPDATA%\Audionia / AUDIONIA_DATA_DIR) and user media files were preserved untouched."
}
