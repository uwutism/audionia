<#
.SYNOPSIS
    Builds the Windows release artifacts for Audionia 0.1.0.
.DESCRIPTION
    1. Builds audionia-desktop in release mode with stable-x86_64-pc-windows-msvc.
    2. Generates packaging/windows/audionia.ico (warm bronze/cream book mark,
       multi-size 16/32/48/256 PNG-in-ICO using System.Drawing).
    3. Stages dist/Audionia-0.1.0-win64/ with binary, icon, installer scripts,
       LICENSE, and README.md.
    4. Archives dist/Audionia-0.1.0-win64-portable.zip.
    5. Compiles Inno Setup .exe if iscc is installed; otherwise logs clearly
       that Inno Setup 6 is unavailable.
    6. Writes dist/SHA256SUMS.txt.
#>
[CmdletBinding()]
param(
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"

$AppVersion = "0.1.0"
$Toolchain = "stable-x86_64-pc-windows-msvc"
$PackagingDir = $PSScriptRoot
$RepoRoot = [System.IO.Path]::GetFullPath((Join-Path $PackagingDir "..\.."))
$DistDir = Join-Path $RepoRoot "dist"
$StageName = "Audionia-$AppVersion-win64"
$StageDir = Join-Path $DistDir $StageName
$ZipPath = Join-Path $DistDir "$StageName-portable.zip"
$IconPath = Join-Path $PackagingDir "audionia.ico"
$IssPath = Join-Path $PackagingDir "audionia.iss"
$ChecksumsPath = Join-Path $DistDir "SHA256SUMS.txt"

Push-Location $RepoRoot
try {
    # 1. Build release binary
    if (-not $SkipCargoBuild) {
        Write-Host "=== Building audionia-desktop (release, $Toolchain) ==="
        & cargo "+$Toolchain" build --release -p audionia-desktop
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    }

    $BinaryPath = Join-Path $RepoRoot "target\release\audionia-desktop.exe"
    if (-not (Test-Path -LiteralPath $BinaryPath -PathType Leaf)) {
        $AltBinary = Join-Path $RepoRoot "target\x86_64-pc-windows-msvc\release\audionia-desktop.exe"
        if (Test-Path -LiteralPath $AltBinary -PathType Leaf) {
            $BinaryPath = $AltBinary
        } else {
            throw "Release binary not found at $BinaryPath"
        }
    }

    # 2. Generate multi-size PNG-in-ICO from assets/audionia_logo.png
    Write-Host "=== Generating packaging/windows/audionia.ico from assets/audionia_logo.png ==="
    Add-Type -AssemblyName System.Drawing
    $LogoPngPath = Join-Path $RepoRoot "assets\audionia_logo.png"
    if (-not (Test-Path -LiteralPath $LogoPngPath -PathType Leaf)) {
        throw "Source logo PNG not found at $LogoPngPath"
    }

    $SourceLogo = [System.Drawing.Image]::FromFile($LogoPngPath)
    $Sizes = @(16, 24, 32, 48, 64, 128, 256)
    $PngBuffers = New-Object System.Collections.Generic.List[byte[]]

    foreach ($sz in $Sizes) {
        $bmp = New-Object System.Drawing.Bitmap($sz, $sz, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.Clear([System.Drawing.Color]::Transparent)
        $g.DrawImage($SourceLogo, 0, 0, $sz, $sz)
        $g.Dispose()

        $ms = New-Object System.IO.MemoryStream
        $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
        $PngBuffers.Add($ms.ToArray())
        $ms.Dispose()
        $bmp.Dispose()
    }
    $SourceLogo.Dispose()

    # Write valid ICO header + directory entries + PNG payloads
    $icoStream = New-Object System.IO.FileStream($IconPath, [System.IO.FileMode]::Create)
    $bw = New-Object System.IO.BinaryWriter($icoStream)
    $bw.Write([uint16]0)                   # Reserved
    $bw.Write([uint16]1)                   # Type: icon
    $bw.Write([uint16]$Sizes.Count)        # Image count

    $offset = 6 + (16 * $Sizes.Count)
    for ($i = 0; $i -lt $Sizes.Count; $i++) {
        $dim = $Sizes[$i]
        $wByte = if ($dim -ge 256) { [byte]0 } else { [byte]$dim }
        $bytesLen = [uint32]$PngBuffers[$i].Length
        $bw.Write($wByte)                  # Width
        $bw.Write($wByte)                  # Height
        $bw.Write([byte]0)                 # Color count
        $bw.Write([byte]0)                 # Reserved
        $bw.Write([uint16]1)               # Planes
        $bw.Write([uint16]32)              # BitCount
        $bw.Write($bytesLen)               # BytesInRes
        $bw.Write([uint32]$offset)         # ImageOffset
        $offset += $PngBuffers[$i].Length
    }
    foreach ($buf in $PngBuffers) {
        $bw.Write($buf)
    }
    $bw.Dispose()
    $icoStream.Dispose()

    # 3. Stage dist/Audionia-0.1.0-win64/
    Write-Host "=== Staging $StageDir ==="
    if (Test-Path -LiteralPath $StageDir) {
        Remove-Item -LiteralPath $StageDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $StageDir -Force | Out-Null

    Copy-Item -LiteralPath $BinaryPath -Destination (Join-Path $StageDir "audionia-desktop.exe") -Force
    Copy-Item -LiteralPath $IconPath -Destination (Join-Path $StageDir "audionia.ico") -Force
    Copy-Item -LiteralPath (Join-Path $PackagingDir "Install-Audionia.ps1") -Destination (Join-Path $StageDir "Install-Audionia.ps1") -Force
    Copy-Item -LiteralPath (Join-Path $PackagingDir "Uninstall-Audionia.ps1") -Destination (Join-Path $StageDir "Uninstall-Audionia.ps1") -Force
    Copy-Item -LiteralPath (Join-Path $RepoRoot "LICENSE") -Destination (Join-Path $StageDir "LICENSE") -Force
    Copy-Item -LiteralPath (Join-Path $RepoRoot "README.md") -Destination (Join-Path $StageDir "README.md") -Force

    # 4. Create portable zip
    Write-Host "=== Creating $ZipPath ==="
    if (Test-Path -LiteralPath $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force
    }
    Compress-Archive -Path $StageDir -DestinationPath $ZipPath -CompressionLevel Optimal -Force

    # 5. Optional Inno Setup compilation
    $IsccCmd = Get-Command iscc -ErrorAction SilentlyContinue
    $IsccExe = $null
    if ($IsccCmd) {
        $IsccExe = $IsccCmd.Source
    } else {
        foreach ($candidate in @(
            "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
            "C:\Program Files\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        )) {
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $IsccExe = $candidate
                break
            }
        }
    }

    $ChecksumTargets = @(
        (Join-Path $StageDir "audionia-desktop.exe"),
        (Join-Path $StageDir "audionia.ico"),
        $ZipPath
    )

    if ($IsccExe) {
        Write-Host "=== Compiling Inno Setup installer with $IsccExe ==="
        & $IsccExe $IssPath
        if ($LASTEXITCODE -ne 0) {
            throw "iscc failed with exit code $LASTEXITCODE"
        }
        $SetupExe = Join-Path $DistDir "Audionia-$AppVersion-win64-setup.exe"
        if (Test-Path -LiteralPath $SetupExe -PathType Leaf) {
            $ChecksumTargets += $SetupExe
        }
    } else {
        Write-Host "=== Inno Setup (iscc) not installed ==="
        Write-Host "Audionia-$AppVersion-win64-setup.exe was NOT built. Install Inno Setup 6 and re-run this script to compile packaging/windows/audionia.iss."
        Write-Host "Staged PowerShell installer (Install-Audionia.ps1 / Uninstall-Audionia.ps1) and portable zip are built."
    }

    # 6. Write SHA256SUMS.txt
    Write-Host "=== Writing $ChecksumsPath ==="
    $Lines = @()
    foreach ($target in $ChecksumTargets) {
        $hash = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant()
        $rel = $target.Substring($DistDir.Length).TrimStart('\').Replace('\', '/')
        $Lines += "$hash  $rel"
    }
    Set-Content -LiteralPath $ChecksumsPath -Value $Lines -Encoding ascii
    Write-Host "=== Release build complete ==="
    $Lines | ForEach-Object { Write-Host $_ }
}
finally {
    Pop-Location
}
