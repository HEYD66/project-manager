# Dev helper: run a cdp.mjs expression with a hard timeout so a hung page can't block the shell.
param([string]$Expr, [string]$Win = "main", [int]$Timeout = 15)
$root = Split-Path $PSScriptRoot -Parent
$j = Start-Job -ArgumentList $root, $Win, $Expr { param($r, $w, $e) Set-Location $r; node scripts/cdp.mjs $w $e 2>&1 }
if (Wait-Job $j -Timeout $Timeout) { Receive-Job $j } else { "TIMEOUT after $Timeout s" }
Remove-Job $j -Force
