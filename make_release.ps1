<#
.SYNOPSIS
    Собирает файлы релиза DashOne: установщик сервера (MSI) и Android-приложение (APK).

.DESCRIPTION
    Кладёт готовые файлы в папку release\ с именами:
        DashOneServer-<версия>-x64.msi
        DashOne-<версия>.apk
    Эти два файла достаточно прикрепить к GitHub Releases.

    Если MSI ещё не собран, он будет собран автоматически: сначала сервер
    (server\build.ps1 — Rust + LhmHelper), затем установщик (server\build_msi.ps1).
    APK ищется в стандартных папках сборки Gradle, если не указан явно.

.EXAMPLE
    .\make_release.ps1
    .\make_release.ps1 -Version 1.0.2
    .\make_release.ps1 -Version 1.0.2 -ApkPath .\android\app\build\outputs\apk\release\app-release.apk
#>
[CmdletBinding()]
param(
    [string]$Version = "1.0.2",
    [string]$ServerVersion = "1.0.2",
    [string]$MsiPath,
    [string]$ApkPath,
    [string]$OutputDir
)

$ErrorActionPreference = "Stop"

$rootDir = Split-Path -Parent $MyInvocation.MyCommand.Path

if (-not $OutputDir) { $OutputDir = Join-Path $rootDir "release" }

# ── MSI ─────────────────────────────────────────────────────────────────────
if (-not $MsiPath) {
    $MsiPath = Join-Path $rootDir "server\dist\DashOneServer-$ServerVersion-x64.msi"
    if (-not (Test-Path $MsiPath)) {
        $serverExe = Join-Path $rootDir "server\dist\DashOneServer.exe"
        if (-not (Test-Path $serverExe)) {
            Write-Host "[*] Сервер не собран, запуск сборки Rust-сервера..."
            & (Join-Path $rootDir "server\build.ps1")
            if ($LASTEXITCODE -ne 0) { throw "Сборка сервера завершилась с ошибкой ($LASTEXITCODE)." }
        }
        Write-Host "[*] MSI не найден, запуск сборки установщика..."
        & (Join-Path $rootDir "server\build_msi.ps1") -Version $ServerVersion
    }
}
if (-not (Test-Path $MsiPath)) { throw "MSI не найден: $MsiPath" }
$MsiPath = (Resolve-Path $MsiPath).Path

# ── APK ─────────────────────────────────────────────────────────────────────
if (-not $ApkPath) {
    $candidates = @(
        (Join-Path $rootDir "android\app\build\outputs\apk\release\app-release.apk"),
        (Join-Path $rootDir "android\app\build\outputs\apk\release\app-release-unsigned.apk"),
        (Join-Path $rootDir "android\app\build\outputs\apk\debug\app-debug.apk")
    )
    $ApkPath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $ApkPath -or -not (Test-Path $ApkPath)) {
    Write-Warning "APK не найден. Соберите приложение (android\gradlew.bat assembleDebug / assembleRelease) и запустите скрипт снова."
    $ApkPath = $null
} else {
    $ApkPath = (Resolve-Path $ApkPath).Path
}

# ── Копирование ─────────────────────────────────────────────────────────────
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

$msiDst = Join-Path $OutputDir "DashOneServer-$ServerVersion-x64.msi"
Copy-Item $MsiPath $msiDst -Force
Write-Host "  + $msiDst" -ForegroundColor Green

if ($ApkPath) {
    $apkDst = Join-Path $OutputDir "DashOne-$Version.apk"
    Copy-Item $ApkPath $apkDst -Force
    Write-Host "  + $apkDst" -ForegroundColor Green
}

Write-Host ""
Write-Host "Релиз готов: $OutputDir"
Write-Host "Загрузите файлы на GitHub Releases, например:"
Write-Host "  gh release create v$ServerVersion `"$OutputDir\*`" --title `"DashOne $ServerVersion`" --generate-notes"
