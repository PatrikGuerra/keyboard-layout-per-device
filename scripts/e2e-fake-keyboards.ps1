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
}
"@

$ABNT2 = "00010416"; $US = "00000409"
$hklAbnt2 = [W]::LoadKeyboardLayoutW($ABNT2, 0)
$hklUs = [W]::LoadKeyboardLayoutW($US, 0)
if ($hklAbnt2 -eq [IntPtr]::Zero -or $hklUs -eq [IntPtr]::Zero) { throw "ABNT2 and US layouts must be installed" }

$work = Join-Path ([IO.Path]::GetTempPath()) ("klpd-e2e-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory $work | Out-Null
$exeCopy = Join-Path $work "keyboard-layout-per-device.exe"
Copy-Item (Resolve-Path $Exe) $exeCopy
[IO.File]::WriteAllText("$work\layouts.ini", "fake-1 = $ABNT2`nfake-2 = $US`n")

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
