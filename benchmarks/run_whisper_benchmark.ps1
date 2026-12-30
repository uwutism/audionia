[CmdletBinding()]
param(
    [int]$Threads = 4,
    [string]$ModelName = "ggml-tiny.bin",
    [string]$ModelUrl = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin",
    [switch]$IncludeBaseModel,
    [switch]$SkipTinyWhenBase,
    [switch]$ForceDownload,
    [switch]$ForceRegenerateAudio
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$CacheDir = Join-Path $ScriptDir "cache"
$WhisperDir = Join-Path $CacheDir "whisper"
$ModelsDir = Join-Path $CacheDir "models"
$AudioDir = Join-Path $ScriptDir "audio_tmp"
$FixturesPath = Join-Path $ScriptDir "fixtures.json"
$ScorerPath = Join-Path $ScriptDir "score_whisper.py"
$ResultsPath = Join-Path $ScriptDir "whisper_results.json"
$BaseResultsPath = Join-Path $ScriptDir "whisper_base_results.json"
$BaseModelName = "ggml-base.bin"
$BaseModelUrl = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin"

New-Item -ItemType Directory -Force -Path $WhisperDir, $ModelsDir, $AudioDir | Out-Null

# Verify dependencies
$FfmpegCmd = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $FfmpegCmd) {
    throw "ffmpeg not found on PATH"
}
$PythonCmd = Get-Command python -ErrorAction SilentlyContinue
if (-not $PythonCmd) {
    throw "python not found on PATH (required for score_whisper.py)"
}

# 1. Download official whisper.cpp Windows x64 CPU binary if missing
$WhisperExe = Get-ChildItem -Path $WhisperDir -Recurse -Filter "whisper-cli.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
$ReleaseTag = $null
$BinaryZipName = $null
$BinaryZipBytes = $null

if ($ForceDownload -or -not $WhisperExe) {
    Write-Host "[1/4] Fetching ggml-org/whisper.cpp releases to locate whisper-bin-x64.zip..."
    $Headers = @{
        "User-Agent" = "Audionia-Benchmark/1.0"
        "Accept"     = "application/vnd.github+json"
    }
    $Releases = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/whisper.cpp/releases?per_page=15" -Headers $Headers
    $Release = $null
    $Asset = $null
    foreach ($Candidate in $Releases) {
        $Found = $Candidate.assets | Where-Object { $_.name -eq "whisper-bin-x64.zip" } | Select-Object -First 1
        if ($Found) {
            $Release = $Candidate
            $Asset = $Found
            break
        }
    }
    if (-not $Asset) {
        $Tags = ($Releases | ForEach-Object { $_.tag_name }) -join ", "
        throw "Asset 'whisper-bin-x64.zip' not found in recent releases ($Tags)."
    }
    $ReleaseTag = $Release.tag_name
    $BinaryZipName = $Asset.name
    $BinaryZipBytes = [int64]$Asset.size
    $ZipPath = Join-Path $WhisperDir $Asset.name

    Write-Host "Downloading $($Asset.name) ($BinaryZipBytes bytes) from $ReleaseTag..."
    Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipPath -Headers @{ "User-Agent" = "Audionia-Benchmark/1.0" }

    Write-Host "Extracting $($Asset.name)..."
    Expand-Archive -Path $ZipPath -DestinationPath $WhisperDir -Force
    $WhisperExe = Get-ChildItem -Path $WhisperDir -Recurse -Filter "whisper-cli.exe" | Select-Object -First 1
    if (-not $WhisperExe) {
        throw "whisper-cli.exe not found after extracting $ZipPath"
    }

    @{
        release_tag = $ReleaseTag
        asset_name  = $BinaryZipName
        asset_bytes = $BinaryZipBytes
        source_url  = $Asset.browser_download_url
    } | ConvertTo-Json | Set-Content -Path (Join-Path $WhisperDir "release_info.json") -Encoding UTF8
} else {
    Write-Host "[1/4] Using cached whisper-cli.exe: $($WhisperExe.FullName)"
    $ReleaseInfoPath = Join-Path $WhisperDir "release_info.json"
    if (Test-Path $ReleaseInfoPath) {
        $ri = Get-Content -Path $ReleaseInfoPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $ReleaseTag = $ri.release_tag
        $BinaryZipName = $ri.asset_name
        $BinaryZipBytes = $ri.asset_bytes
    }
}

# 2. Build model list (backwards-compatible default is ggml-tiny.bin only)
$ModelsToRun = @()
if (-not ($IncludeBaseModel -and $SkipTinyWhenBase)) {
    $ModelsToRun += [ordered]@{
        name         = $ModelName
        url          = $ModelUrl
        output_path  = $ResultsPath
        prefix       = "out_"
        quantization = if ($ModelName -match "base") { "f16 (ggml standard unquantized base)" } elseif ($ModelName -match "tiny") { "f16 (ggml standard unquantized tiny)" } else { "f16 (ggml standard unquantized)" }
    }
}
if ($IncludeBaseModel -and $ModelName -ne $BaseModelName) {
    $ModelsToRun += [ordered]@{
        name         = $BaseModelName
        url          = $BaseModelUrl
        output_path  = $BaseResultsPath
        prefix       = "out_base_"
        quantization = "f16 (ggml standard unquantized base)"
    }
}

foreach ($ModelCfg in $ModelsToRun) {
    $ModelPath = Join-Path $ModelsDir $ModelCfg.name
    if ($ForceDownload -or -not (Test-Path $ModelPath)) {
        Write-Host "[2/4] Downloading $($ModelCfg.name) from $($ModelCfg.url)..."
        Invoke-WebRequest -Uri $ModelCfg.url -OutFile $ModelPath -Headers @{ "User-Agent" = "Audionia-Benchmark/1.0" }
    } else {
        Write-Host "[2/4] Using cached model: $ModelPath"
    }
    $ModelCfg.path = $ModelPath
    $ModelCfg.size_bytes = (Get-Item $ModelPath).Length
}

# 3. Generate real spoken 16 kHz mono PCM WAV files via Windows SAPI + ffmpeg
Write-Host "[3/4] Generating spoken English and Russian WAV fixtures..."
$FixturesJson = [System.IO.File]::ReadAllText($FixturesPath, [System.Text.Encoding]::UTF8)
$Fixtures = $FixturesJson | ConvertFrom-Json

Add-Type -AssemblyName System.Speech
$Synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$InstalledVoices = @($Synth.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name })

$FixtureNames = @("en_short", "en_long", "ru_short", "ru_long")
$AudioMeta = @{}

foreach ($Name in $FixtureNames) {
    $Entry = $Fixtures.$Name
    $RawWav = Join-Path $AudioDir "$Name.raw.wav"
    $OutWav = Join-Path $AudioDir "$Name.wav"
    $RefTxt = Join-Path $AudioDir "$Name.txt"

    [System.IO.File]::WriteAllText($RefTxt, [string]$Entry.text, (New-Object System.Text.UTF8Encoding($false)))

    if ($ForceRegenerateAudio -or -not (Test-Path $OutWav)) {
        if ($InstalledVoices -notcontains $Entry.voice) {
            throw "Required SAPI voice not installed: $($Entry.voice)"
        }
        $Synth.SelectVoice($Entry.voice)
        $Synth.SetOutputToWaveFile($RawWav)
        $Synth.Speak([string]$Entry.text)
        $Synth.SetOutputToNull()

        & $FfmpegCmd.Source -y -loglevel error -i $RawWav -ar 16000 -ac 1 -c:a pcm_s16le $OutWav
        if ($LASTEXITCODE -ne 0) {
            throw "ffmpeg failed converting $RawWav to $OutWav (exit $LASTEXITCODE)"
        }
    }

    $AudioMeta[$Name] = @{
        wav_path = $OutWav
        ref_path = $RefTxt
        voice    = [string]$Entry.voice
        language = [string]$Entry.language
    }
}
$Synth.Dispose()

# 4. Run whisper-cli.exe benchmark matrix
Write-Host "[4/4] Running whisper-cli.exe benchmark matrix ($Threads CPU threads)..."
$RunsSpec = @(
    @{ id = "en_short_en";   fixture = "en_short"; lang_arg = "en"   },
    @{ id = "en_long_en";    fixture = "en_long";  lang_arg = "en"   },
    @{ id = "ru_short_ru";   fixture = "ru_short"; lang_arg = "ru"   },
    @{ id = "ru_long_ru";    fixture = "ru_long";  lang_arg = "ru"   },
    @{ id = "en_short_auto"; fixture = "en_short"; lang_arg = "auto" },
    @{ id = "ru_short_auto"; fixture = "ru_short"; lang_arg = "auto" }
)

$Cpu = Get-CimInstance Win32_Processor | Select-Object -First 1 Name, NumberOfCores, NumberOfLogicalProcessors
$TotalRamGb = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)

foreach ($ModelCfg in $ModelsToRun) {
    $CurrentModelPath = $ModelCfg.path
    $CurrentModelName = $ModelCfg.name
    $CurrentModelUrl = $ModelCfg.url
    $CurrentModelBytes = $ModelCfg.size_bytes
    $CurrentOutputPath = $ModelCfg.output_path
    $CurrentPrefix = $ModelCfg.prefix
    $CurrentQuantization = $ModelCfg.quantization

    Write-Host ""
    Write-Host "[4/4] Running whisper-cli.exe benchmark matrix for $CurrentModelName ($Threads CPU threads)..."
    $RunResults = @()

    foreach ($Spec in $RunsSpec) {
        $Meta = $AudioMeta[$Spec.fixture]
        $OutPrefix = Join-Path $AudioDir "$CurrentPrefix$($Spec.id)"
        $OutJson = "$OutPrefix.json"
        $StdOutLog = "$OutPrefix.stdout.log"
        $StdErrLog = "$OutPrefix.stderr.log"

        if (Test-Path $OutJson) { Remove-Item $OutJson -Force }
        if (Test-Path $StdOutLog) { Remove-Item $StdOutLog -Force }
        if (Test-Path $StdErrLog) { Remove-Item $StdErrLog -Force }

        $ArgList = @(
            "-m", "`"$CurrentModelPath`"",
            "-f", "`"$($Meta.wav_path)`"",
            "-t", "$Threads",
            "-oj",
            "-of", "`"$OutPrefix`"",
            "-l", "$($Spec.lang_arg)"
        )

        Write-Host "  -> [$CurrentModelName] $($Spec.id) (fixture=$($Spec.fixture), -l $($Spec.lang_arg))..."
        $Stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
        $Proc = Start-Process -FilePath $WhisperExe.FullName `
            -ArgumentList $ArgList `
            -NoNewWindow `
            -PassThru `
            -RedirectStandardOutput $StdOutLog `
            -RedirectStandardError $StdErrLog
        # Retain native handle so .NET populates ExitCode reliably in PowerShell 5.1
        $null = $Proc.Handle

        $PeakWorkingSetBytes = [int64]0
        while (-not $Proc.HasExited) {
            try {
                $Proc.Refresh()
                if ($Proc.PeakWorkingSet64 -gt $PeakWorkingSetBytes) {
                    $PeakWorkingSetBytes = [int64]$Proc.PeakWorkingSet64
                }
            } catch {
                # Process may have exited between check and Refresh()
            }
            Start-Sleep -Milliseconds 40
        }
        try {
            $Proc.Refresh()
            if ($Proc.PeakWorkingSet64 -gt $PeakWorkingSetBytes) {
                $PeakWorkingSetBytes = [int64]$Proc.PeakWorkingSet64
            }
        } catch { }
        $Proc.WaitForExit()
        $Stopwatch.Stop()

        $ExitCode = $Proc.ExitCode
        $WallSeconds = [math]::Round($Stopwatch.Elapsed.TotalSeconds, 4)
        $PeakRamMB = [math]::Round($PeakWorkingSetBytes / 1MB, 2)

        $StdErrText = ""
        if (Test-Path $StdErrLog) {
            $StdErrText = [System.IO.File]::ReadAllText($StdErrLog, [System.Text.Encoding]::UTF8)
        }
        $AutoLangLine = $null
        foreach ($Line in ($StdErrText -split "`r?`n")) {
            if ($Line -match "auto-detected language:") {
                $AutoLangLine = $Line.Trim()
                break
            }
        }

        if ($ExitCode -ne 0 -or -not (Test-Path $OutJson)) {
            Write-Warning "Run $($Spec.id) failed (exit=$ExitCode). Stderr tail: $($StdErrText.Substring([math]::Max(0, $StdErrText.Length - 400)))"
            $RunResults += [ordered]@{
                id                     = $Spec.id
                fixture                = $Spec.fixture
                voice                  = $Meta.voice
                requested_language     = $Spec.lang_arg
                expected_language      = $Meta.language
                exit_code              = $ExitCode
                wall_clock_s           = $WallSeconds
                peak_ram_mb            = $PeakRamMB
                auto_detect_log        = $AutoLangLine
                error                  = "whisper-cli exited with code $ExitCode or did not emit JSON"
            }
            continue
        }

        $ScoreRaw = & $PythonCmd.Source $ScorerPath $OutJson $Meta.wav_path $Meta.ref_path
        if ($LASTEXITCODE -ne 0) {
            throw "score_whisper.py failed on $($Spec.id) (exit $LASTEXITCODE)"
        }
        $Score = ($ScoreRaw -join "`n") | ConvertFrom-Json
        $Rtf = if ($Score.audio_duration_s -gt 0) {
            [math]::Round($WallSeconds / [double]$Score.audio_duration_s, 4)
        } else {
            $null
        }

        $RunResults += [ordered]@{
            id                     = $Spec.id
            fixture                = $Spec.fixture
            voice                  = $Meta.voice
            requested_language     = $Spec.lang_arg
            expected_language      = $Meta.language
            detected_language      = $Score.schema_check.detected_language
            auto_detect_log        = $AutoLangLine
            exit_code              = $ExitCode
            audio_duration_s       = $Score.audio_duration_s
            wall_clock_s           = $WallSeconds
            rtf                    = $Rtf
            peak_ram_mb            = $PeakRamMB
            reference_word_count   = $Score.reference_word_count
            hypothesis_word_count  = $Score.hypothesis_word_count
            jaccard_similarity     = $Score.jaccard_similarity
            wer                    = $Score.wer
            word_accuracy_approx   = $Score.word_accuracy_approx
            levenshtein_edits      = $Score.levenshtein_edits
            yo_folded              = $Score.yo_folded
            hypothesis_text        = $Score.hypothesis_text
            timestamp_granularity  = "asr_segment_only"
            audionia_schema_check  = $Score.schema_check
        }

        Write-Host ("     dur={0}s  wall={1}s  RTF={2}  RAM={3}MB  WER={4}  Jaccard={5}  lang={6}" -f `
            $Score.audio_duration_s, $WallSeconds, $Rtf, $PeakRamMB, $Score.wer, $Score.jaccard_similarity, $Score.schema_check.detected_language)
    }

    $Summary = [ordered]@{
        timestamp_utc     = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
        environment       = [ordered]@{
            os              = [System.Environment]::OSVersion.VersionString
            cpu_name        = $Cpu.Name.Trim()
            cpu_cores       = $Cpu.NumberOfCores
            cpu_threads     = $Cpu.NumberOfLogicalProcessors
            total_ram_gb    = $TotalRamGb
            ffmpeg_path     = $FfmpegCmd.Source
            python_path     = $PythonCmd.Source
        }
        whisper           = [ordered]@{
            release_tag     = $ReleaseTag
            asset_name      = $BinaryZipName
            asset_bytes     = $BinaryZipBytes
            binary_path     = $WhisperExe.FullName
            backend         = "CPU"
            threads         = $Threads
        }
        model             = [ordered]@{
            name            = $CurrentModelName
            quantization    = $CurrentQuantization
            size_bytes      = $CurrentModelBytes
            size_mb         = [math]::Round($CurrentModelBytes / 1MB, 2)
            source_url      = $CurrentModelUrl
            license         = "MIT"
        }
        timestamp_note    = "Timestamps in whisper.cpp -oj output are ASR segment timestamps (offsets.from / offsets.to in ms), NOT word-level forced alignment."
        runs              = $RunResults
    }

    $JsonOut = $Summary | ConvertTo-Json -Depth 10
    [System.IO.File]::WriteAllText($CurrentOutputPath, $JsonOut, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host ""
    Write-Host "Saved benchmark results to $CurrentOutputPath"
}
