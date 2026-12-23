# The user's (practice) mail is in front on the main screen while Brian does a separate job on the left one.
param([Parameter(Mandatory)][string]$Exe, [ValidateSet('all','app','chat')][string]$Part = 'all')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class TS {
  public struct R { public int l, t, r, b; } delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  static string T(IntPtr h) { var s = new StringBuilder(300); GetWindowText(h, s, 300); return s.ToString(); }
  public static IntPtr Find(string part) { IntPtr f = IntPtr.Zero; EnumWindows((h, l) => { int c; DwmGetWindowAttribute(h, 14, out c, 4); if (c == 0 && IsWindowVisible(h) && T(h).Contains(part)) { f = h; return false; } return true; }, IntPtr.Zero); return f; }
  public static bool Front(IntPtr h) { return GetForegroundWindow() == h; }
  [DllImport("user32.dll")] static extern void keybd_event(byte k, byte s, uint f, IntPtr e); public static void Bring(IntPtr h) { keybd_event(0x87, 0, 0, IntPtr.Zero); keybd_event(0x87, 0, 2, IntPtr.Zero); SetForegroundWindow(h); }
  public static void Close(IntPtr h) { PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero); }
  public static int[] Rect(IntPtr h) { var o = SetThreadDpiAwarenessContext(new IntPtr(-4)); try { R r; GetWindowRect(h, out r); return new[] { r.l, r.t, r.r, r.b }; } finally { SetThreadDpiAwarenessContext(o); } }
  public static void Place(IntPtr h, int x, int y, int w, int hh) { var o = SetThreadDpiAwarenessContext(new IntPtr(-4)); try { ShowWindow(h, 9); SetWindowPos(h, IntPtr.Zero, x, y, w, hh, 0); SetWindowPos(h, IntPtr.Zero, x, y, w, hh, 0); } finally { SetThreadDpiAwarenessContext(o); } }
}
'@
$chromeExe = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$out = Join-Path $PSScriptRoot ('results\twoscreen-' + (Get-Date -Format 'yyyyMMdd-HHmmss')); New-Item -ItemType Directory $out | Out-Null
$srv = Start-BenchServer; $profiles = @()
function Open-Page($page, $run, $title, $x, $y, $w, $h) {
    $prof = Join-Path $PSScriptRoot ('work\ts-' + $run); New-Item -ItemType Directory $prof -Force | Out-Null; $script:profiles += $prof
    Start-Process $chromeExe -ArgumentList @("--user-data-dir=$prof", '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-extensions', '--new-window', "$($srv.Base)p/$page`?run=$run") | Out-Null
    for ($i = 0; $i -lt 60; $i++) { Start-Sleep -Milliseconds 400; $f = [TS]::Find($title); if ($f -ne [IntPtr]::Zero) { [TS]::Place($f, $x, $y, $w, $h); Start-Sleep 1; return $f } }
    throw "page $page did not open"
}
function Run-Brian($name, $cmd, $winArg, $mail) {
    for ($i = 0; $i -lt 20 -and -not [TS]::Front($mail); $i++) { [TS]::Bring($mail); Start-Sleep -Milliseconds 250 }
    if (-not [TS]::Front($mail)) { throw 'setup: the practice mail could not be put in front' }
    $work = Join-Path $PSScriptRoot "work\ts-$name"; New-Item -ItemType Directory $work -Force | Out-Null; $script:profiles += $work
    Copy-Item $Exe "$work\brian.exe"
    Set-Content "$work\settings.toml" "onboarded = true`r`nbubble = false`r`nvoice_on = false`r`npermission_mode = `"ask`"`r`nstt = `"off`"`r`n" -Encoding ASCII
    $a = '--text "' + $cmd + '"'; if ($winArg) { $a += ' --window "' + $winArg + '"' }
    $before = [TS]::Rect($mail) -join ','
    $p = Start-Process "$work\brian.exe" -ArgumentList $a -WorkingDirectory $work -WindowStyle Hidden -PassThru -RedirectStandardOutput "$out\$name.txt" -RedirectStandardError "$out\$name.err"
    $sw = [Diagnostics.Stopwatch]::StartNew(); $n = 0; $away = 0; $run = 0; $longest = 0; $last = 0
    while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt 120) {
        $n++; $now = $sw.ElapsedMilliseconds
        if ([TS]::Front($mail)) { $run = 0 } else { $away++; $run += $now - $last; if ($run -gt $longest) { $longest = $run } }
        $last = $now; Start-Sleep -Milliseconds 25
    }
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; "[$name] TIMED OUT" }
    Start-Sleep 1
    "[$name] $([math]::Round($sw.Elapsed.TotalSeconds,1))s; mail in front $([math]::Round(100*($n-$away)/[math]::Max(1,$n)))% of the time, longest away $longest ms, in front at the end: $([TS]::Front($mail)); mail window moved: $($before -ne ([TS]::Rect($mail) -join ','))"
}
try {
    $mail = Open-Page 'mail.html' 'mail' 'PRACTICE - Mail draft' 120 60 1600 900
    # A: an app that isn't open yet
    if ($Part -eq 'chat') { } elseif ([TS]::Find('Calculator') -ne [IntPtr]::Zero) { 'skipped A: Calculator is already open' } else {
        Run-Brian 'calc' 'Open Calculator and work out 12 times 8.' '' $mail
        $c = [TS]::Find('Calculator')
        if ($c -eq [IntPtr]::Zero) { 'A: Calculator not found' } else { $r = [TS]::Rect($c); "A: Calculator at $($r -join ','); on the left screen: $((($r[0] + $r[2]) / 2) -lt 0)"; [TS]::Close($c) }
    }
    # B: typing and Enter in a chat on the left screen while the mail keeps the focus
    if ($Part -ne 'app') {
    $chat = Open-Page 'chat.html' 'chat' 'PRACTICE - Chat practice' -2480 40 2200 1300
    Run-Brian 'chat' 'open the chat with Tomas Verrin and send the message: I will be ten minutes late.' 'Chat practice' $mail
    $ev = Get-RunEvents $srv.Shared 'chat'
    $in = @(Get-Acts $ev 'input') | Select-Object -Last 1
    "B: chat '$($in.data.chat)', text '$($in.data.text)', sent: $(@(Get-Acts $ev 'send').Count)"
    }
    $me = Get-RunEvents $srv.Shared 'mail'
    "mail text changed: $(@(Get-Acts $me 'mail-input').Count) times; mail hidden: $(@(Get-Acts $me 'mail-visible' | Where-Object { $_.data.state -eq 'hidden' }).Count) times"
} finally {
    foreach ($d in $profiles) { Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($d) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }
    Start-Sleep 1; Stop-BenchServer $srv
    foreach ($d in $profiles) { for ($i = 0; $i -lt 5 -and (Test-Path $d); $i++) { Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 400 } }
}
foreach ($f in 'calc', 'chat') { if (Test-Path "$out\$f.txt") { "--- $f"; Get-Content "$out\$f.txt" -Encoding UTF8 | Where-Object { $_ -match '^\[(step \d+\] (OK|ERR)|confirm|done|error)|Asked|Refused' } } }
