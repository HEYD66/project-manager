# 一键从源码启动项目管理器。由根目录的 start.cmd 调用；加 -Check 只检查环境不启动。
param([switch]$Check)
$ErrorActionPreference = "Stop"
$Host.UI.RawUI.WindowTitle = "项目管理器（源码运行）"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Fail($msg) { Write-Host ""; Write-Host $msg -ForegroundColor Red; exit 1 }

# Rust 装在用户目录下，但不一定在系统 PATH 里
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

Write-Host "==== 检查环境 ====" -ForegroundColor Cyan
if (-not (Get-Command node -ErrorAction SilentlyContinue)) { Fail "缺少 Node.js，请先安装：https://nodejs.org" }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Fail "缺少 Rust，请先安装：https://rustup.rs" }
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Write-Host "提示：没有找到 Git，Git 相关功能不可用，其他功能照常" -ForegroundColor Yellow }
Write-Host ("Node  " + (node -v))
Write-Host ("Cargo " + ((cargo -V) -split ' ')[1])

if (-not (Test-Path node_modules)) {
  Write-Host ""
  Write-Host "==== 第一次运行，安装前端依赖 ====" -ForegroundColor Cyan
  npm install --no-fund --no-audit
  if ($LASTEXITCODE -ne 0) { Fail "依赖安装失败" }
}

if ($Check) { Write-Host ""; Write-Host "环境检查通过。" -ForegroundColor Green; exit 0 }

# 已经有一个在运行时先问一下，避免开出两个实例
if (Get-Process project-manager -ErrorAction SilentlyContinue) {
  Write-Host ""
  $a = Read-Host "项目管理器已经在运行了。关掉旧的再重新启动吗？(Y/N)"
  if ($a -notmatch '^[yY]') { exit 0 }
  Get-Process project-manager -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep 2
}
# 上次没关干净的开发服务器会占住 1420 端口
$busy = Get-NetTCPConnection -LocalPort 1420 -State Listen -ErrorAction SilentlyContinue
if ($busy) {
  Write-Host "1420 端口被上次残留的开发服务器占用，正在结束它…" -ForegroundColor Yellow
  $busy | ForEach-Object { Stop-Process -Id $_.OwningProcess -Force -ErrorAction SilentlyContinue }
  Start-Sleep 1
}

Write-Host ""
Write-Host "==== 启动（第一次编译需要几分钟，之后几十秒）====" -ForegroundColor Cyan
Write-Host "关闭这个窗口会同时关闭程序。"
npm run tauri dev
