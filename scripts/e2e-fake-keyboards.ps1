# End-to-end test with fake keyboards (no hardware needed).
# Starts the exe with --test-hooks, opens a test window and plays two fake keyboards
# through the WM_TEST_KEY hook. Checks that the window's layout follows the keyboard
# and that "Learn next keyboard" saves the current layout.
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\e2e-fake-keyboards.ps1 [path\to\exe]
param([string]$Exe = "$PSScriptRoot\..\target\release\keyboard-layout-per-device.exe")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string n);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint t);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayoutW(string k, uint f);
  [DllImport("user32.dll")] public static extern IntPtr ActivateKeyboardLayout(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessageW(string s);
  [DllImport("user32.dll")] public static extern int GetKeyboardLayoutList(int n, IntPtr[] list);
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  public struct NID {
    public int cbSize; public IntPtr hWnd; public uint uID; public uint uFlags; public uint uCallbackMessage; public IntPtr hIcon;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string szTip;
    public uint dwState; public uint dwStateMask;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=256)] public string szInfo;
    public uint uVersion;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=64)] public string szInfoTitle;
    public uint dwInfoFlags; public Guid guidItem; public IntPtr hBalloonIcon;
  }
  [DllImport("shell32.dll", CharSet=CharSet.Unicode)] public static extern bool Shell_NotifyIconW(uint msg, ref NID data);
  // Touches the app's tray icon (hwnd + id 1) with an empty tip change: true if the icon exists.
  public static bool TrayIconExists(IntPtr app) {
    var n = new NID(); n.cbSize = Marshal.SizeOf(typeof(NID)); n.hWnd = app; n.uID = 1; n.uFlags = 0;
    return Shell_NotifyIconW(1, ref n);
  }
  public static bool DeleteTrayIcon(IntPtr app) {
    var n = new NID(); n.cbSize = Marshal.SizeOf(typeof(NID)); n.hWnd = app; n.uID = 1;
    return Shell_NotifyIconW(2, ref n);
  }
}
"@

$ABNT2 = "00010416"; $US = "00000409"
# German: used as "in layouts.ini but not installed". Its handle is 0x04070407.
$GERMAN = "00000407"; $hklGerman = [IntPtr]0x04070407
$hklAbnt2 = [W]::LoadKeyboardLayoutW($ABNT2, 0)
$hklUs = [W]::LoadKeyboardLayoutW($US, 0)
if ($hklAbnt2 -eq [IntPtr]::Zero -or $hklUs -eq [IntPtr]::Zero) { throw "ABNT2 and US layouts must be installed" }

$work = Join-Path ([IO.Path]::GetTempPath()) ("klpd-e2e-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory $work | Out-Null
$exeCopy = Join-Path $work "keyboard-layout-per-device.exe"
Copy-Item (Resolve-Path $Exe) $exeCopy
[IO.File]::WriteAllText("$work\layouts.ini", "fake-1 = $ABNT2`nfake-2 = $US`nfake-5 = $GERMAN`n")

$form = New-Object Windows.Forms.Form
$form.Text = "klpd e2e"; $form.TopMost = $true
$box = New-Object Windows.Forms.TextBox; $form.Controls.Add($box)
$form.Show(); $form.Activate(); $box.Focus() | Out-Null
$formThread = [W]::GetWindowThreadProcessId($form.Handle, [IntPtr]::Zero)

function Pump([int]$ms = 400) {
  $end = [DateTime]::Now.AddMilliseconds($ms)
  while ([DateTime]::Now -lt $end) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 }
}
function Layout { [W]::GetKeyboardLayout($formThread) }

$proc = Start-Process $exeCopy -ArgumentList "--test-hooks", "--debug" -PassThru
$app = [IntPtr]::Zero
for ($i = 0; $i -lt 50 -and $app -eq [IntPtr]::Zero; $i++) { Pump 100; $app = [W]::FindWindowW("KeyboardLayoutPerDevice", [NullString]::Value) }
if ($app -eq [IntPtr]::Zero) { throw "app window not found" }

$fails = 0
function Check($name, $ok) {
  if ($ok) { "PASS $name" } else { "FAIL $name"; $script:fails++ }
}
function Key([int]$id) {
  [W]::SetForegroundWindow($form.Handle) | Out-Null; $box.Focus() | Out-Null; Pump 150
  [W]::PostMessageW($app, 0x8002, [IntPtr]$id, [IntPtr]::Zero) | Out-Null; Pump 500
}

try {
  [W]::ActivateKeyboardLayout($hklUs, 0) | Out-Null; Pump
  Key 1; Check "keyboard 1 -> ABNT2" ((Layout) -eq $hklAbnt2)
  Key 2; Check "keyboard 2 -> US" ((Layout) -eq $hklUs)
  Key 1; Check "back to keyboard 1 -> ABNT2" ((Layout) -eq $hklAbnt2)
  Key 3; Check "unknown keyboard 3 keeps ABNT2" ((Layout) -eq $hklAbnt2)

  # Learn: layout US by hand, toggle learn (WM_COMMAND ID_LEARN = 1), key from fake 4.
  [W]::ActivateKeyboardLayout($hklUs, 0) | Out-Null; Pump
  [W]::PostMessageW($app, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Pump
  Key 4
  $ini = [IO.File]::ReadAllText("$work\layouts.ini")
  Check "learn saves keyboard 4 = US" ($ini -match "(?m)^fake-4 = $US\s*$")
  Key 1; Check "after learn, keyboard 1 -> ABNT2" ((Layout) -eq $hklAbnt2)
  Key 4; Check "learned keyboard 4 -> US" ((Layout) -eq $hklUs)

  # Unlock: Windows can leave another layout after the lock screen. Same keyboard,
  # same window, so only the unlock notice (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK=8)
  # can make the next key re-apply the layout.
  Key 1; Check "before lock, keyboard 1 -> ABNT2" ((Layout) -eq $hklAbnt2)
  [W]::ActivateKeyboardLayout($hklUs, 0) | Out-Null; Pump
  [W]::PostMessageW($app, 0x02B1, [IntPtr]8, [IntPtr]::Zero) | Out-Null; Pump
  Key 1; Check "after unlock, keyboard 1 -> ABNT2 again" ((Layout) -eq $hklAbnt2)

  # Resume from sleep (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC=0x12).
  [W]::ActivateKeyboardLayout($hklUs, 0) | Out-Null; Pump
  [W]::PostMessageW($app, 0x0218, [IntPtr]0x12, [IntPtr]::Zero) | Out-Null; Pump
  Key 1; Check "after resume, keyboard 1 -> ABNT2 again" ((Layout) -eq $hklAbnt2)

  # Layout in layouts.ini but not installed: no change and nothing added to the list.
  function LayoutList { $n = [W]::GetKeyboardLayoutList(0, $null); $l = New-Object IntPtr[] $n; [W]::GetKeyboardLayoutList($n, $l) | Out-Null; $l }
  if ((LayoutList) -contains $hklGerman) {
    "SKIP not-installed layout: German is installed here"
  } else {
    $before = (LayoutList).Count
    Key 5
    Check "not installed layout keeps ABNT2" ((Layout) -eq $hklAbnt2)
    Check "not installed layout is not added to the list" ((LayoutList).Count -eq $before -and -not ((LayoutList) -contains $hklGerman))
  }

  # Second copy: exits right away while the first one keeps running.
  $second = Start-Process $exeCopy -ArgumentList "--test-hooks" -PassThru
  $exited = $second.WaitForExit(5000)
  if (-not $exited) { $second.Kill() }
  Check "second copy exits" $exited
  Check "first copy still running" (-not $proc.HasExited)

  # Explorer restart: the shell sends "TaskbarCreated" and the icon must come back.
  if ([W]::TrayIconExists($app)) {
    [W]::DeleteTrayIcon($app) | Out-Null
    Check "tray icon removed for the test" (-not [W]::TrayIconExists($app))
    [W]::PostMessageW($app, [W]::RegisterWindowMessageW("TaskbarCreated"), [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Pump
    Check "tray icon is back after TaskbarCreated" ([W]::TrayIconExists($app))
  } else {
    "SKIP tray icon: no shell tray on this machine"
  }

  # layouts.ini that cannot be written: learn must report it, not fail silently.
  Set-ItemProperty "$work\layouts.ini" -Name IsReadOnly -Value $true
  [W]::PostMessageW($app, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Pump
  Key 6
  Set-ItemProperty "$work\layouts.ini" -Name IsReadOnly -Value $false
  Check "read-only layouts.ini is reported" ((Get-Content "$work\debug.log" -Raw) -match "save failed")

  # Update check (ID_UPDATE = 5) uses the network. GitHub may rate-limit a shared CI address,
  # so this only checks that the check runs to the end without hurting the app.
  $proc.Refresh(); $memBefore = $proc.PrivateMemorySize64
  [W]::PostMessageW($app, 0x0111, [IntPtr]5, [IntPtr]::Zero) | Out-Null
  $found = $false
  for ($i = 0; $i -lt 100 -and -not $found; $i++) { Pump 150; $found = (Get-Content "$work\debug.log" -Raw) -match "update check:" }
  Check "update check finishes" $found
  Check "app still running after the update check" (-not $proc.HasExited)
  # The network library must not stay in the tray process (it was +1 MB when it did).
  Pump 1000; $proc.Refresh()
  $grow = [int](($proc.PrivateMemorySize64 - $memBefore) / 1KB)
  "INFO private memory change after the update check: $grow KB"
  Check "no memory kept after the update check" ($grow -lt 300)
  Check "winhttp.dll not loaded in the tray process" (-not ($proc.Modules | Where-Object { $_.ModuleName -ieq "winhttp.dll" }))
  Get-Content "$work\debug.log" | Select-String "update check:" | ForEach-Object { "INFO " + $_.Line }

  # Remote Desktop: the layout comes from the client computer (rdp:<name>), then rdp:*.
  $proc.Kill(); $proc.WaitForExit(); Pump 300
  function RdpCase($client, $ini, $start, $want, $label, [switch]$learn) {
    [IO.File]::WriteAllText("$work\layouts.ini", $ini)
    $p = Start-Process $exeCopy -ArgumentList "--test-hooks", "--fake-rdp=$client" -PassThru
    $script:app = [IntPtr]::Zero
    for ($i = 0; $i -lt 50 -and $script:app -eq [IntPtr]::Zero; $i++) { Pump 100; $script:app = [W]::FindWindowW("KeyboardLayoutPerDevice", [NullString]::Value) }
    [W]::ActivateKeyboardLayout($start, 0) | Out-Null; Pump
    if ($learn) { [W]::PostMessageW($script:app, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Pump }
    Key 1
    Check $label ((Layout) -eq $want)
    $p.Kill(); $p.WaitForExit(); Pump 300
  }
  RdpCase "Laptop-A" "fake-1 = $ABNT2`nrdp:laptop-a = $US`n" $hklAbnt2 $hklUs "rdp client rule beats the device rule"
  RdpCase "Other" "rdp:laptop-a = $US`nrdp:* = $ABNT2`n" $hklUs $hklAbnt2 "rdp:* is used for an unknown client"
  RdpCase "Other" "rdp:laptop-a = $US`n" $hklAbnt2 $hklAbnt2 "no rdp rule leaves the layout alone"
  RdpCase "Laptop-A" "" $hklUs $hklUs "learn in rdp saves rdp:<client>" -learn
  Check "learn wrote rdp:laptop-a" ((Get-Content "$work\layouts.ini" -Raw) -match "(?m)^rdp:laptop-a = $US\s*$")
}
finally {
  if (-not $proc.HasExited) { $proc.Kill() }
  $form.Close()
  "--- foreground was " + ($(if ([W]::GetForegroundWindow() -eq $form.Handle) { "the test window" } else { "another window" }))
  "--- debug.log"; if (Test-Path "$work\debug.log") { Get-Content "$work\debug.log" }
  "--- layouts.ini"; Get-Content "$work\layouts.ini"
}
if ($fails -gt 0) { "$fails check(s) failed"; exit 1 }
"all checks passed"
