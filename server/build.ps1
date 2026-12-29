# Сборка Rust-сервера и LhmHelper в server\dist\:
#   DashOneServer.exe                    — нативный сервер (порт 5069)
#   LhmHelper.exe                        — .NET-хелпер LibreHardwareMonitor (спавнится сервером)
#   LibreHardwareMonitorLib.dll, HidSharp.dll — рядом с хелпером (загрузка сборок .NET)
#   lib\PresentMon.exe                   — захват FPS
# Не 'Stop': cargo/csc пишут прогресс в stderr, что PS 5.1 трактует как ошибку.
# Проверки $LASTEXITCODE ниже обязательны.
$ErrorActionPreference = 'Continue'
$root = $PSScriptRoot
$dist = Join-Path $root 'dist'
$lib = Join-Path $root 'lib'

Push-Location $root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed: $LASTEXITCODE" }

    New-Item -ItemType Directory -Force -Path $dist, (Join-Path $dist 'lib') | Out-Null

    # Запущенный от прошлого сервера хелпер держит LhmHelper.exe — иначе csc не перезапишет.
    Get-Process LhmHelper -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

    $csc = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (-not (Test-Path $csc)) { throw "csc.exe not found: $csc" }
    $lhmDll = Join-Path $lib 'LibreHardwareMonitorLib.dll'
    $helperSrc = Join-Path $root 'helper\LhmHelper.cs'
    $helperExe = Join-Path $dist 'LhmHelper.exe'
    & $csc /nologo /optimize+ /out:$helperExe /reference:$lhmDll $helperSrc
    if ($LASTEXITCODE -ne 0) { throw "LhmHelper compile failed: $LASTEXITCODE" }

    Copy-Item (Join-Path $root 'target\release\DashOneServer.exe') $dist -Force
    Copy-Item $lhmDll, (Join-Path $lib 'HidSharp.dll') $dist -Force
    Copy-Item $lhmDll, (Join-Path $lib 'HidSharp.dll'), (Join-Path $lib 'PresentMon.exe') (Join-Path $dist 'lib') -Force

    Get-ChildItem -Recurse $dist | Select-Object FullName, Length
    Write-Host "`nDone: $dist\DashOneServer.exe"
}
finally {
    Pop-Location
}
