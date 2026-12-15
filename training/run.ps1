param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^(v[0-9]+\.[0-9]+\.[0-9]+|[0-9a-f]{40})$')]
    [string]$Ref,

    [ValidateSet('both', 'gru', 'ocr')]
    [string]$Stage = 'both',

    [ValidateSet('full', 'smoke')]
    [string]$Profile = 'full',

    [switch]$LowVram,
    [string]$Root = (Join-Path $env:LOCALAPPDATA 'SputnikTraining')
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program zakonczyl prace z kodem $LASTEXITCODE."
    }
}

function Download-Archive {
    param([string]$Url, [string]$Path, [string]$Sha256 = '')
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path
            if ($Sha256 -and (Get-FileHash -Algorithm SHA256 $Path).Hash -ne $Sha256) {
                throw 'Niezgodny SHA-256 pobranego archiwum.'
            }
            return
        } catch {
            if ($attempt -eq 3) { throw }
            Start-Sleep -Seconds $attempt
        }
    }
}

$null = New-Item -ItemType Directory -Force -Path $Root
$Root = (Resolve-Path -LiteralPath $Root).Path
try {
    $lock = [IO.File]::Open((Join-Path $Root 'training.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
} catch {
    throw "Nie mozna zablokowac katalogu $Root. Sprawdz, czy Sputnik Training juz dziala."
}
try {
    $ProgressPreference = 'SilentlyContinue'
    $env:PYTHONUTF8 = '1'
    $env:PYTHONIOENCODING = 'utf-8'
    [Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
    $env:UV_PYTHON_INSTALL_DIR = Join-Path $Root 'python'
    $env:HF_HOME = Join-Path $Root 'hf-cache'
    $env:HF_HUB_DISABLE_XET = '1'
    $env:HF_HUB_DISABLE_TELEMETRY = '1'
    $env:HF_HUB_DISABLE_SYMLINKS_WARNING = '1'
    $env:HF_HUB_DOWNLOAD_TIMEOUT = '120'
    $env:MPLCONFIGDIR = Join-Path $Root 'matplotlib'
    $env:UV_CACHE_DIR = Join-Path $Root 'uv-cache'
    $env:UV_HTTP_TIMEOUT = '120'
    $gpu = Get-Command nvidia-smi.exe -ErrorAction SilentlyContinue
    if ($gpu) {
        Invoke-Checked $gpu.Source @('--query-gpu=name,driver_version,memory.total,memory.free', '--format=csv')
    }
    Write-Host "Sputnik Training | $Stage | $Profile | $Root"

    $uvDir = Join-Path $Root 'uv-0.9.26'
    $uv = Join-Path $uvDir 'uv.exe'
    $source = Join-Path $Root "source-$Ref"
    if (-not (Test-Path -LiteralPath $uv -PathType Leaf) -or -not (Test-Path -LiteralPath (Join-Path $source 'train.py'))) {
        $scratch = Join-Path $Root ('download-' + [guid]::NewGuid().ToString('N'))
        $null = New-Item -ItemType Directory -Path $scratch
        try {
            if (-not (Test-Path -LiteralPath $uv -PathType Leaf)) {
                Write-Host 'Pobieram uv 0.9.26...'
                $zip = Join-Path $scratch 'uv.zip'
                Download-Archive 'https://github.com/astral-sh/uv/releases/download/0.9.26/uv-x86_64-pc-windows-msvc.zip' $zip 'eb02fd95d8e0eed462b4a67ecdd320d865b38c560bffcda9a0b87ec944bdf036'
                $expanded = Join-Path $scratch 'uv'
                Expand-Archive -LiteralPath $zip -DestinationPath $expanded
                $exe = Get-ChildItem -LiteralPath $expanded -Filter uv.exe -File -Recurse | Select-Object -First 1
                if (-not $exe) { throw 'Brak uv.exe w archiwum.' }
                $null = New-Item -ItemType Directory -Path $uvDir -Force
                Move-Item -LiteralPath $exe.FullName -Destination $uv
            }
            if (-not (Test-Path -LiteralPath (Join-Path $source 'train.py'))) {
                Write-Host "Pobieram kod Sputnik Training ($Ref)..."
                $zip = Join-Path $scratch 'source.zip'
                Download-Archive "https://codeload.github.com/sioodmy/sputnik-training/zip/$Ref" $zip
                $expanded = Join-Path $scratch 'source'
                Expand-Archive -LiteralPath $zip -DestinationPath $expanded
                $project = Get-ChildItem -LiteralPath $expanded -Directory | Select-Object -First 1
                if (-not $project -or -not (Test-Path -LiteralPath (Join-Path $project.FullName 'train.py'))) {
                    throw 'Brak train.py w archiwum Sputnik Training.'
                }
                Move-Item -LiteralPath $project.FullName -Destination $source
            }
        } finally {
            Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    $requirements = Join-Path $source 'requirements.txt'
    $requirementsHash = (Get-FileHash -Algorithm SHA256 $requirements).Hash.Substring(0, 12).ToLowerInvariant()
    $venv = Join-Path $Root "venv-py312-cu128-$requirementsHash"
    $python = Join-Path $venv 'Scripts\python.exe'
    if (-not (Test-Path -LiteralPath $python -PathType Leaf)) {
        Invoke-Checked $uv @('venv', '--managed-python', '--python', '3.12.12', $venv)
    }
    $ready = Join-Path $venv 'sputnik-ready'
    if (-not (Test-Path -LiteralPath $ready)) {
        Write-Host 'Instaluje PyTorch CUDA i zaleznosci...'
        Invoke-Checked $uv @('pip', 'install', '--python', $python, '--index-url', 'https://download.pytorch.org/whl/cu128', 'torch==2.9.1+cu128', 'torchvision==0.24.1+cu128')
        Invoke-Checked $uv @('pip', 'install', '--python', $python, '-r', $requirements)
        Invoke-Checked $uv @('pip', 'check', '--python', $python)
        Invoke-Checked $python @('-c', 'from transformers import GlmOcrForConditionalGeneration; import matplotlib, peft, pyarrow, symspellpy')
        $null = New-Item -ItemType File -Path $ready
    }

    $train = Join-Path $source 'train.py'
    $common = @('--root', $Root, '--profile', $Profile)
    if ($Stage -in @('both', 'gru')) {
        Invoke-Checked $python (@('-u', $train, 'gru') + $common)
    }
    if ($Stage -in @('both', 'ocr')) {
        $ocrSize = 'standard'
        $lowOutput = Join-Path $Root "output\$Profile\ocr-math-low-vram"
        $standardMetrics = Join-Path $Root "output\$Profile\ocr-math\metrics.json"
        if ($LowVram -or ((Test-Path -LiteralPath $lowOutput) -and -not (Test-Path -LiteralPath $standardMetrics))) {
            $ocrSize = 'low-vram'
        }
        & $python -u $train ocr @common --ocr-size $ocrSize
        if ($LASTEXITCODE -eq 22 -and $ocrSize -eq 'standard') {
            Write-Host 'Za malo pamieci GPU. Uruchamiam OCR z mniejszymi obrazami.'
            Invoke-Checked $python (@('-u', $train, 'ocr', '--ocr-size', 'low-vram') + $common)
        } elseif ($LASTEXITCODE -ne 0) {
            throw "Trening OCR zakonczyl prace z kodem $LASTEXITCODE."
        }
    }
    Write-Host "Gotowe. Pliki: $(Join-Path $Root "output\$Profile")"
} finally {
    $lock.Dispose()
}
