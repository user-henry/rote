# 在 Windows 上原生构建（推荐给最终用户）
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

cargo build --release -p rote-app

New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item "target\release\Rote.exe" "dist\Rote.exe" -Force

Write-Host ""
Write-Host ("产物：" + (Resolve-Path "dist\Rote.exe"))
Write-Host "双击即可运行；数据写在 %APPDATA%\Rote"
