<#
.SYNOPSIS
    Builds RajaLauncher.exe and assembles a portable Windows release folder with bundled `runtime/` (Java 21 Full + Headless Everything).
.EXAMPLE
    .\scripts\build-portable.ps1 -RuntimeSource "C:\path\to\liberica-jre-21-full" -EverythingSource "C:\Program Files\Everything\Everything.exe"
.EXAMPLE
    $env:RAJA_RUNTIME_DIR = "C:\Tools\liberica-jdk-21-full"
    .\scripts\build-portable.ps1 -UseJlink -DownloadEverything
#>
param(
    [string]$RuntimeSource = "",
    [string]$EverythingSource = "",
    [string]$ExeName = "RajaLauncher.exe",
    [switch]$DownloadEverything,
    [switch]$UseJlink,
    [switch]$PortableFlag,
    [switch]$SkipRuntime,
    [switch]$SkipEverything
)

$ErrorActionPreference = "Stop"
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$OutDir = Join-Path $ProjectRoot "release-dist\RajaLauncher"
$RuntimeDest = Join-Path $OutDir "runtime"

Write-Host "=== [1/4] Building Frontend & Tauri Release Binary ===" -ForegroundColor Cyan
Push-Location $ProjectRoot
try {
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "npm run build failed with exit code $LASTEXITCODE" }
    npx tauri build --no-bundle
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$ExeSrc = Join-Path $ProjectRoot "src-tauri\target\release\raja-launcher.exe"
if (-not (Test-Path $ExeSrc)) {
    throw "Release binary not found at $ExeSrc"
}

if (-not $RuntimeSource -and $env:RAJA_RUNTIME_DIR) {
    $RuntimeSource = $env:RAJA_RUNTIME_DIR
    Write-Host "Using Java runtime from RAJA_RUNTIME_DIR: $RuntimeSource" -ForegroundColor Yellow
}

$ReuseExistingRuntime = $false
if (-not $RuntimeSource -and (Test-Path (Join-Path $RuntimeDest "bin\java.exe"))) {
    $ReuseExistingRuntime = $true
    Write-Host "Reusing existing bundled runtime at $RuntimeDest" -ForegroundColor Yellow
}

Write-Host "=== [2/4] Assembling Release Folder: $OutDir ===" -ForegroundColor Cyan
if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir | Out-Null
}
if (-not $ReuseExistingRuntime -and (Test-Path $RuntimeDest)) {
    Remove-Item -Recurse -Force $RuntimeDest
}
foreach ($stale in @("RajaLauncher.exe", $ExeName, "portable.flag", "launcher_data.json")) {
    $sp = Join-Path $OutDir $stale
    if (Test-Path $sp) { Remove-Item -Force $sp }
}
Copy-Item $ExeSrc (Join-Path $OutDir $ExeName)

if ($PortableFlag) {
    Set-Content -Path (Join-Path $OutDir "portable.flag") -Value "portable"
}

Write-Host "=== [3/4] Bundling Java Runtime (runtime/) ===" -ForegroundColor Cyan
if ($SkipRuntime) {
    if (Test-Path $RuntimeDest) { Remove-Item -Recurse -Force $RuntimeDest }
    Write-Host "[SKIP] -SkipRuntime specified (standalone drop-in executable mode)." -ForegroundColor Yellow
} elseif ($ReuseExistingRuntime) {
    Write-Host "[OK] Preserved existing runtime at $RuntimeDest" -ForegroundColor Green
} elseif ($RuntimeSource -and (Test-Path $RuntimeSource)) {
    $JlinkExe = Join-Path $RuntimeSource "bin\jlink.exe"
    $JmodsDir = Join-Path $RuntimeSource "jmods"
    if ($UseJlink -and (Test-Path $JlinkExe) -and (Test-Path $JmodsDir)) {
        Write-Host "Running jlink to build minimal JavaFX-enabled JRE..." -ForegroundColor Green
        $Modules = @(
            "java.base","java.compiler","java.datatransfer","java.desktop",
            "java.instrument","java.logging","java.management","java.naming",
            "java.net.http","java.prefs","java.rmi","java.scripting",
            "java.security.jgss","java.security.sasl","java.sql","java.xml",
            "java.xml.crypto","jdk.crypto.ec","jdk.crypto.mscapi","jdk.httpserver",
            "jdk.unsupported","jdk.unsupported.desktop","jdk.zipfs",
            "javafx.base","javafx.controls","javafx.fxml","javafx.graphics",
            "javafx.media","javafx.swing","javafx.web"
        ) -join ","
        & $JlinkExe `
            --module-path $JmodsDir `
            --add-modules $Modules `
            --output $RuntimeDest `
            --strip-debug `
            --no-man-pages `
            --no-header-files `
            --compress=zip-6
    } else {
        Write-Host "Copying JRE from $RuntimeSource -> $RuntimeDest ..." -ForegroundColor Green
        Copy-Item -Recurse -Force $RuntimeSource $RuntimeDest
    }
} else {
    New-Item -ItemType Directory -Path $RuntimeDest -Force | Out-Null
    Write-Warning "No RuntimeSource provided (pass -RuntimeSource or set RAJA_RUNTIME_DIR). Place BellSoft Liberica JRE 21 Full into '$RuntimeDest' before distributing."
}

$ReleaseFile = Join-Path $RuntimeDest "release"
if (Test-Path $ReleaseFile) {
    $RelContent = Get-Content $ReleaseFile -Raw
    if ($RelContent -match "javafx\.graphics") {
        Write-Host "[OK] Bundled runtime includes JavaFX." -ForegroundColor Green
    } else {
        Write-Warning "Bundled runtime does NOT appear to include JavaFX! beatoraja MainLoader requires a Full JRE (e.g. BellSoft Liberica JRE 21 Full)."
    }
}

Write-Host "=== [4/4] Bundling Headless Everything (runtime/everything/) ===" -ForegroundColor Cyan
$EvDestDir = Join-Path $RuntimeDest "everything"
if ($SkipEverything) {
    if (Test-Path $EvDestDir) { Remove-Item -Recurse -Force $EvDestDir }
    Write-Host "[SKIP] -SkipEverything specified (ultra-compact integration mode)." -ForegroundColor Yellow
} else {
New-Item -ItemType Directory -Path $EvDestDir -Force | Out-Null

if (-not $EverythingSource -and -not (Test-Path (Join-Path $EvDestDir "Everything.exe"))) {
    foreach ($cand in @(
        "C:\Program Files\Everything\Everything.exe",
        "C:\Program Files\Everything 1.5a\Everything64.exe",
        "C:\Program Files (x86)\Everything\Everything.exe"
    )) {
        if (Test-Path $cand) {
            $EverythingSource = $cand
            Write-Host "Auto-detected Everything binary at $EverythingSource" -ForegroundColor Yellow
            break
        }
    }
}

if ($EverythingSource -and (Test-Path $EverythingSource)) {
    Copy-Item $EverythingSource (Join-Path $EvDestDir "Everything.exe") -Force
    $SrcDir = Split-Path -Parent $EverythingSource
    foreach ($extra in @("es.exe", "License.txt")) {
        $ep = Join-Path $SrcDir $extra
        if (Test-Path $ep) {
            Copy-Item $ep (Join-Path $EvDestDir $extra) -Force
        }
    }
    Write-Host "[OK] Bundled headless Everything -> $EvDestDir\Everything.exe" -ForegroundColor Green
} elseif ($DownloadEverything) {
    $ZipUrl = "https://www.voidtools.com/Everything-1.4.1.1032.x64.zip"
    $TmpZip = Join-Path $env:TEMP "Everything-portable.zip"
    Write-Host "Downloading Everything portable from $ZipUrl ..." -ForegroundColor Yellow
    Invoke-WebRequest -Uri $ZipUrl -OutFile $TmpZip
    Expand-Archive -Path $TmpZip -DestinationPath $EvDestDir -Force
    Remove-Item $TmpZip -Force
    Write-Host "[OK] Downloaded & bundled headless Everything into $EvDestDir" -ForegroundColor Green
} elseif (Test-Path (Join-Path $EvDestDir "Everything.exe")) {
    Write-Host "[OK] Preserved existing headless Everything at $EvDestDir\Everything.exe" -ForegroundColor Green
} else {
    Write-Warning "No Everything binary found. Pass -EverythingSource <path> or -DownloadEverything to bundle headless Everything into runtime\everything\."
}

# Scrub any personal Everything index/config/log artifacts from runtime\everything\
Get-ChildItem -Path $EvDestDir -File -ErrorAction SilentlyContinue |
    Where-Object { $_.Extension -match '^\.(db|ini|log|csv|tmp)$' } |
    Remove-Item -Force
}

Write-Host ""
Write-Host "Build complete! Output folder: $OutDir" -ForegroundColor Green
