# Dev helper: send real keystrokes to the project-manager main window.
# Usage: press.ps1 -Keys "^s"          (SendKeys syntax; ^ = Ctrl, + = Shift, % = Alt)
#        press.ps1 -Global             (Ctrl+Alt+Space, to test the global shortcut)
param([string]$Keys = "", [switch]$Global)
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public class K {
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
}
"@
if ($Global) {
  # 变量名不能叫 $keys：PowerShell 变量不分大小写，会和参数 $Keys（字符串）冲突
  [byte[]]$vk = 0x11, 0x12, 0x20
  foreach ($k in $vk) { [K]::keybd_event($k, 0, 0, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 80
  [array]::Reverse($vk)
  foreach ($k in $vk) { [K]::keybd_event($k, 0, 2, [UIntPtr]::Zero) }
  exit
}
$h = (Get-Process project-manager -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1).MainWindowHandle
if (-not $h) { Write-Error "window not found"; exit 1 }
[K]::ShowWindow($h, 9) | Out-Null
# Alt 键按一下，绕过 Windows 对 SetForegroundWindow 的限制
[K]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [K]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
[K]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 400
[System.Windows.Forms.SendKeys]::SendWait($Keys)
