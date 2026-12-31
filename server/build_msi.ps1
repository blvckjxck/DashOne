<#
.SYNOPSIS
    Собирает установщик DashOne Server (.msi) из готовых файлов в server\dist\.

.DESCRIPTION
    Требуется готовый server\dist\DashOneServer.exe вместе с LhmHelper.exe,
    LibreHardwareMonitorLib.dll, HidSharp.dll и lib\PresentMon.exe
    (см. server\build.bat — сборка Rust-сервера и хелпера).
    WiX Toolset 3.14 скачивается автоматически при первом запуске в server\tools\wix314.

.EXAMPLE
    .\build_msi.ps1
    .\build_msi.ps1 -Version 1.0.2
#>
[CmdletBinding()]
param(
    [string]$Version = "1.0.2",
    [string]$ExePath,
    [string]$OutputPath,
    [switch]$NoDownload
)

$ErrorActionPreference = "Stop"

$serverDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$wixDir    = Join-Path $serverDir "tools\wix314"
$wxs       = Join-Path $serverDir "installer\DashOneServer.wxs"
$buildDir  = Join-Path $serverDir "build\msi"
$distDir   = Join-Path $serverDir "dist"

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Версия должна быть в формате X.Y.Z (например 1.0.2), получено: '$Version'"
}

if (-not $ExePath) { $ExePath = Join-Path $distDir "DashOneServer.exe" }
if (-not (Test-Path $ExePath)) {
    throw "Не найден EXE: $ExePath. Сначала соберите сервер: server\build.bat"
}
$ExePath = (Resolve-Path $ExePath).Path

# Файлы, которые Rust-серверу нужны рядом с EXE (хелпер сенсоров и PresentMon)
$helperPath    = Join-Path $distDir "LhmHelper.exe"
$lhmDllPath    = Join-Path $distDir "LibreHardwareMonitorLib.dll"
$hidSharpPath  = Join-Path $distDir "HidSharp.dll"
$presentMonPath = Join-Path $distDir "lib\PresentMon.exe"
foreach ($f in @($helperPath, $lhmDllPath, $hidSharpPath, $presentMonPath)) {
    if (-not (Test-Path $f)) {
        throw "Не найден обязательный файл для установщика: $f. Сначала соберите сервер: server\build.bat"
    }
}

$IconPath = Join-Path $serverDir "..\icon.ico"
if (-not (Test-Path $IconPath)) { throw "Не найден icon.ico: $IconPath" }
$IconPath = (Resolve-Path $IconPath).Path

if (-not $OutputPath) { $OutputPath = Join-Path $distDir "DashOneServer-$Version-x64.msi" }

$candle = Join-Path $wixDir "candle.exe"
$light  = Join-Path $wixDir "light.exe"

# ── WiX Toolset ──────────────────────────────────────────────────────────────
if (-not (Test-Path $candle)) {
    if ($NoDownload) {
        throw "WiX Toolset не найден в $wixDir (запуск с -NoDownload)."
    }
    Write-Host "[*] WiX Toolset не найден, скачивание wix314-binaries.zip..."
    $toolsDir = Split-Path -Parent $wixDir
    New-Item -ItemType Directory -Force -Path $toolsDir | Out-Null
    $zip = Join-Path $toolsDir "wix314-binaries.zip"
    $url = "https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip"

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    if (-not (Test-Path $zip)) {
        Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    }
    Expand-Archive -Path $zip -DestinationPath $wixDir -Force
    Write-Host "    WiX распакован в $wixDir"
}

New-Item -ItemType Directory -Force -Path $buildDir | Out-Null
$wixobj = Join-Path $buildDir "DashOneServer.wixobj"

# ── Компиляция и линковка ────────────────────────────────────────────────────
Write-Host "[1/2] Компиляция WiX-исходника..."
& $candle -nologo -arch x64 -ext WixFirewallExtension "-dVersion=$Version" "-dExePath=$ExePath" "-dHelperPath=$helperPath" "-dLhmDllPath=$lhmDllPath" "-dHidSharpPath=$hidSharpPath" "-dPresentMonPath=$presentMonPath" "-dIconPath=$IconPath" -out $wixobj $wxs
if ($LASTEXITCODE -ne 0) { throw "candle.exe завершился с ошибкой ($LASTEXITCODE)." }

Write-Host "[2/2] Сборка MSI..."
& $light -nologo -ext WixFirewallExtension -out $OutputPath $wixobj
if ($LASTEXITCODE -ne 0) { throw "light.exe завершился с ошибкой ($LASTEXITCODE)." }

Write-Host ""
Write-Host "Готово: $OutputPath" -ForegroundColor Green
