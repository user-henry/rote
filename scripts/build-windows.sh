#!/usr/bin/env bash
# 在 Linux / macOS 上交叉编译出可运行的 Windows 可执行文件。
#
# 前置：rustup target add x86_64-pc-windows-gnu
#       apt-get install gcc-mingw-w64-x86-64 （Debian/Ubuntu）
set -euo pipefail
cd "$(dirname "$0")/.."

rustup target add x86_64-pc-windows-gnu >/dev/null 2>&1 || true

if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  echo "缺少 mingw 交叉编译器，尝试安装……"
  sudo apt-get update -qq
  sudo apt-get install -y -qq gcc-mingw-w64-x86-64
fi

cargo build --target x86_64-pc-windows-gnu --release -p rote-app

mkdir -p dist
cp target/x86_64-pc-windows-gnu/release/Rote.exe dist/Rote.exe
echo
echo "产物：$(pwd)/dist/Rote.exe"
ls -la dist/Rote.exe
