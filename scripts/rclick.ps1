# Dev helper: real right-click at a point relative to the project-manager window, then screenshot.
param([int]$X, [int]$Y, [string]$Out)
Add-Type @"
using System; using System.Runtime.InteropServices;
public class M {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  public struct RECT { public int L, T, R, B; }
}
"@
[M]::SetProcessDPIAware() | Out-Null
$h = (Get-Process project-manager | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle
[M]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero); [M]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
[M]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 400
$r = New-Object M+RECT; [M]::GetWindowRect($h, [ref]$r) | Out-Null
[M]::SetCursorPos($r.L + $X, $r.T + $Y) | Out-Null
Start-Sleep -Milliseconds 150
[M]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero); [M]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 700
& (Join-Path $PSScriptRoot "shot.ps1") -Screen -Out $Out
# Esc 关掉菜单
[M]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero); [M]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
