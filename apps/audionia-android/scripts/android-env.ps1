<#
Discovers compatible Android SDK, NDK 26.3.11579264, platform jar, and JDK 17-20
locations without hardcoding machine-specific user paths, exports environment
variables for the current PowerShell session, and optionally runs a command.
#>
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Command
)

$ErrorActionPreference = 'Stop'
$AndroidRoot = Split-Path -Parent $PSScriptRoot
$PreferredNdkVersion = '26.3.11579264'

function Read-LocalProperty {
    param([string]$Key)
    $propsFile = Join-Path $AndroidRoot 'local.properties'
    if (-not (Test-Path $propsFile)) { return $null }
    foreach ($line in Get-Content $propsFile) {
        if ($line -match "^\s*$([regex]::Escape($Key))\s*=\s*(.+)$") {
            $raw = $Matches[1].Trim()
            $unescaped = $raw -replace '\\\\', '\' -replace '\\:', ':' -replace '\\=', '='
            if (Test-Path $unescaped) { return $unescaped }
        }
    }
    return $null
}

function Get-JavaMajorVersion {
    param([string]$HomeDir)
    if ([string]::IsNullOrWhiteSpace($HomeDir)) { return $null }
    $javac = if ($IsWindows -or $env:OS -eq 'Windows_NT') {
        Join-Path $HomeDir 'bin\javac.exe'
    } else {
        Join-Path $HomeDir 'bin/javac'
    }
    if (-not (Test-Path $javac)) { return $null }
    $release = Join-Path $HomeDir 'release'
    if (Test-Path $release) {
        $text = Get-Content $release -Raw
        if ($text -match 'JAVA_VERSION="(\d+)') {
            return [int]$Matches[1]
        }
    }
    $out = & $javac -version 2>&1 | Out-String
    if ($out -match 'javac\s+(\d+)') {
        return [int]$Matches[1]
    }
    return $null
}

function Find-CompatibleJavaHome {
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($env:JAVA_HOME) { $candidates.Add($env:JAVA_HOME) }
    $searchRoots = @(
        (Join-Path $env:USERPROFILE 'tools'),
        (Join-Path $env:USERPROFILE '.jdks'),
        (Join-Path $env:LOCALAPPDATA 'Programs'),
        'C:\Program Files\Eclipse Adoptium',
        'C:\Program Files\Java',
        'C:\Program Files\Android\Android Studio\jbr'
    )
    foreach ($root in $searchRoots) {
        if (-not $root -or -not (Test-Path $root)) { continue }
        $candidates.Add($root)
        Get-ChildItem -Path $root -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { $candidates.Add($_.FullName) }
    }
    foreach ($dir in $candidates) {
        $major = Get-JavaMajorVersion -HomeDir $dir
        if ($major -ge 17 -and $major -le 20) {
            return $dir
        }
    }
    return $null
}

$sdkCandidates = @(
    $env:ANDROID_HOME,
    $env:ANDROID_SDK_ROOT,
    (Read-LocalProperty 'sdk.dir'),
    (Join-Path $env:LOCALAPPDATA 'Android\Sdk'),
    (Join-Path $env:USERPROFILE 'AppData\Local\Android\Sdk')
) | Where-Object { $_ -and (Test-Path $_) }

$sdkDir = $sdkCandidates | Select-Object -First 1
if (-not $sdkDir) {
    throw "Android SDK directory not found. Set ANDROID_HOME or configure apps/audionia-android/local.properties."
}

$ndkDir = @(
    $env:ANDROID_NDK_HOME,
    $env:ANDROID_NDK_ROOT,
    (Read-LocalProperty 'ndk.dir'),
    (Join-Path $sdkDir "ndk\$PreferredNdkVersion")
) | Where-Object { $_ -and (Test-Path (Join-Path $_ 'source.properties')) } | Select-Object -First 1

if (-not $ndkDir) {
    $ndkParent = Join-Path $sdkDir 'ndk'
    if (Test-Path $ndkParent) {
        $ndkDir = Get-ChildItem -Path $ndkParent -Directory |
            Where-Object { Test-Path (Join-Path $_.FullName 'source.properties') } |
            Sort-Object Name -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
}
if (-not $ndkDir) {
    throw "Android NDK not found under $sdkDir\ndk. Install NDK $PreferredNdkVersion or set ANDROID_NDK_HOME."
}

$androidJar = $env:ANDROID_JAR
if (-not $androidJar -or -not (Test-Path $androidJar)) {
    $preferredJar = Join-Path $sdkDir 'platforms\android-34\android.jar'
    if (Test-Path $preferredJar) {
        $androidJar = $preferredJar
    } else {
        $androidJar = Get-ChildItem -Path (Join-Path $sdkDir 'platforms') -Filter 'android.jar' -Recurse -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
}
if (-not $androidJar) {
    throw "android.jar not found under $sdkDir\platforms. Set ANDROID_JAR."
}

$javaHome = Find-CompatibleJavaHome
if (-not $javaHome) {
    throw "JDK 17-20 required by Android Gradle Plugin not found. Install JDK 17 and set JAVA_HOME."
}

$env:ANDROID_HOME = $sdkDir
$env:ANDROID_SDK_ROOT = $sdkDir
$env:ANDROID_NDK_HOME = $ndkDir
$env:ANDROID_JAR = $androidJar
$env:JAVA_HOME = $javaHome

if ($Command -and $Command.Count -gt 0) {
    $exe = $Command[0]
    $rest = if ($Command.Count -gt 1) { $Command[1..($Command.Count - 1)] } else { @() }
    & $exe @rest
    exit $LASTEXITCODE
} else {
    Write-Output "JAVA_HOME=$env:JAVA_HOME"
    Write-Output "ANDROID_HOME=$env:ANDROID_HOME"
    Write-Output "ANDROID_SDK_ROOT=$env:ANDROID_SDK_ROOT"
    Write-Output "ANDROID_NDK_HOME=$env:ANDROID_NDK_HOME"
    Write-Output "ANDROID_JAR=$env:ANDROID_JAR"
}
