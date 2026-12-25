<#
.SYNOPSIS
  Repeatable task benchmark for Brian (headless --text runs on the real desktop, judged from local practice pages).
.EXAMPLE
  .\run.ps1 -List
  .\run.ps1 -Tasks click-button,form-fill -Repeat 2 -Label baseline
  .\run.ps1 -Compare results\baseline-A,results\baseline-B -Against results\newmodel-A,results\newmodel-B   (several folders per side; rescored files are used when present)
  .\run.ps1 -Rescore results\baseline-20261218-101500
#>
param(
    # default: the debug build in target-dev, next to this folder
    [string]$Exe = '',
    [string[]]$Tasks = @('all'),
    [int]$Repeat = 1,
    [string]$Label = 'run',
    [int]$TimeoutSec = 180,
    [switch]$List,
    [string[]]$Compare,
    [string[]]$Against,
    [string]$Rescore,
    # several runs share one settings folder (saved routines survive between them); default is a fresh folder per run
    [string]$KeepState = '',
    [switch]$UseWindowArg,
    # play bench\modelscripts\<task>.json through a local pretend model instead of Gemini (needs Node, no requests are made)
    [switch]$ModelScripts,
    [string]$ScriptSuffix = "",
    [string]$MemorySeed,
    # which brain looks at the screen; written into the test's own settings.toml only
    [ValidateSet('gemini','local','gemini_then_local')][string]$Engine = 'gemini',
    [ValidateSet('','left')][string]$Screen = '',
    [int]$GapSec = 5
)

$ErrorActionPreference = 'Stop'
if (-not $Exe) { $Exe = Join-Path (Split-Path -Parent $PSScriptRoot) 'target-dev\debug\brian.exe' }
. (Join-Path $PSScriptRoot 'lib.ps1')

# -Screen left: put the practice window on the leftmost screen and in front, so the other screen stays free
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public class BenchWin {
  delegate bool E(IntPtr h, IntPtr l); delegate bool M(IntPtr m, IntPtr dc, ref R r, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr c, M m, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowTextLength(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  static IntPtr Find(uint pid) { IntPtr f = IntPtr.Zero; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h) && GetWindowTextLength(h) > 0) { f = h; return false; } return true; }, IntPtr.Zero); return f; }
  public static bool InFront(uint pid) { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p == pid; }
  public static bool PlaceLeft(uint pid) {
    IntPtr old = SetThreadDpiAwarenessContext(new IntPtr(-4));
    try {
      IntPtr h = Find(pid); if (h == IntPtr.Zero) return false;
      R best = new R(); bool any = false;
      EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr m, IntPtr dc, ref R r, IntPtr l) => { if (!any || r.l < best.l) { best = r; any = true; } return true; }, IntPtr.Zero);
      ShowWindow(h, 9);
      for (int i = 0; i < 2; i++) SetWindowPos(h, IntPtr.Zero, best.l + 40, best.t + 30, best.r - best.l - 80, best.b - best.t - 140, 0);
      if (!InFront(pid)) SetForegroundWindow(h);
      R w; GetWindowRect(h, out w); return w.l >= best.l && w.r <= best.r;
    } finally { SetThreadDpiAwarenessContext(old); }
  }
}
'@
$ChromeExe = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$ResultsRoot = Join-Path $PSScriptRoot 'results'
$WorkRoot = Join-Path $PSScriptRoot 'work'
$Tasks = @($Tasks | ForEach-Object { $_ -split ',' } | Where-Object { $_ })

if ($List) {
    foreach ($t in $script:BenchTaskTable) {
        Write-Host ("{0,-13} {1}" -f $t.Name, $t.Title)
        Write-Host ("              command: {0}" -f $t.Command)
    }
    return
}

if ($Rescore) {
    $r = Invoke-Rescore $Rescore
    Write-Host ("rescored {0}: {1}/{2} passed (rate limited, not counted: {3}); {4} rescored from page events, {5} changed, {6} could not be rescored (no saved page events)" -f $r.Folder, $r.Pass, $r.Counted, $r.RateLimited, $r.Rescored, $r.Changed, $r.NotRescorable)
    Write-Host "wrote results-rescored.json and results-rescored.md next to the originals"
    return
}

# -Compare with .exe paths: run two builds in turn on the same jobs and print steps, model time and total for each
$exeList = @($Exe)
$exeMode = $false
if ($Compare -and -not $Against -and @($Compare | ForEach-Object { $_ -split ',' } | Where-Object { $_ }).Count -gt 0 -and -not (@($Compare | ForEach-Object { $_ -split ',' } | Where-Object { $_ -and -not $_.Trim().ToLower().EndsWith('.exe') }))) {
    $exeList = @($Compare | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object { $_.Trim() })
    $exeMode = $true
    $Compare = $null
}
if ($Compare) {
    $sideA = @($Compare | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
    if ($Against) { $sideB = @($Against | ForEach-Object { $_ -split ',' } | Where-Object { $_ }) }
    elseif ($sideA.Count -eq 2) { $sideB = @($sideA[1]); $sideA = @($sideA[0]) }   # old form: -Compare A B
    else { throw 'use -Compare <folders of side A> -Against <folders of side B>' }
    $md = Compare-BenchRuns $sideA $sideB
    Write-Host $md
    $cf = Join-Path $ResultsRoot ('compare-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.md')
    if (-not (Test-Path $ResultsRoot)) { New-Item -ItemType Directory -Path $ResultsRoot | Out-Null }
    Set-Content -LiteralPath $cf -Value $md -Encoding ASCII
    Write-Host "saved $cf"
    return
}

foreach ($x in $exeList) { if (-not (Test-Path -LiteralPath $x)) { throw "Brian exe not found: $x" } }
if (-not (Test-Path -LiteralPath $ChromeExe)) { throw "Chrome not found: $ChromeExe" }
$selected = Get-BenchTasks $Tasks
$safeLabel = ($Label -replace '[^A-Za-z0-9_.-]', '_')
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$outDirs = @(); $rawDirs = @(); $evDirs = @()
for ($k = 0; $k -lt $exeList.Count; $k++) {
    $sfx = if ($exeMode) { '-' + [char](65 + $k) } else { '' }
    $od = Join-Path $ResultsRoot "$safeLabel$sfx-$stamp"
    $outDirs += $od; $rawDirs += (Join-Path $od 'raw'); $evDirs += (Join-Path $od 'events')
    New-Item -ItemType Directory -Path (Join-Path $od 'raw'), (Join-Path $od 'events') -Force | Out-Null
}
$outDir = $outDirs[0]; $rawDir = $rawDirs[0]; $evDir = $evDirs[0]
$keepName = ($KeepState -replace '[^A-Za-z0-9_.-]', '_')
New-Item -ItemType Directory -Path $WorkRoot -Force | Out-Null

# only checks that a key source exists; never reads or prints the key
if (-not $env:GEMINI_API_KEY) {
    Write-Warning 'No GEMINI_API_KEY in the environment: unless Brian finds a key elsewhere, it will fail with a missing-key error.'
}

function Save-Results {
    param($Doc, [string]$Dir)
    $json = ConvertTo-Json -InputObject $Doc -Depth 6
    Set-Content -LiteralPath (Join-Path $Dir 'results.json') -Value $json -Encoding ASCII
    Set-Content -LiteralPath (Join-Path $Dir 'results.md') -Value (ConvertTo-ResultsMarkdown ([pscustomobject]$Doc)) -Encoding ASCII
}

function Stop-OurChrome {
    param([string]$Profile, [int]$DebugPort)
    try {
        $tabs = Get-ChromeTabs $DebugPort
        foreach ($t in @($tabs)) {
            try { Invoke-RestMethod -Uri "http://127.0.0.1:$DebugPort/json/close/$($t.id)" -TimeoutSec 2 | Out-Null } catch { }
        }
        Start-Sleep -Milliseconds 700
    } catch { }
    try {
        # only chrome processes started with OUR private profile folder
        Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($Profile) } |
            ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    } catch { }
}

function Remove-WorkDir {
    param([string]$Dir)
    for ($i = 0; $i -lt 6; $i++) {
        try { if (Test-Path -LiteralPath $Dir) { Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction Stop }; return } catch { Start-Sleep -Milliseconds 500 }
    }
}

function Invoke-BenchTask {
    param($Task, [int]$Rep, $Srv)
    $runId = ('{0}-{1}-{2}' -f $Task.Name, $Rep, ([guid]::NewGuid().ToString('N').Substring(0, 8)))
    $work = if ($keepName) { Join-Path $WorkRoot ('state-' + $keepName) } else { Join-Path $WorkRoot $runId }
    $profile = Join-Path $work ('chrome-profile-' + $runId.Substring($runId.Length - 8))
    New-Item -ItemType Directory -Path $profile -Force | Out-Null
    $copy = Join-Path $work 'brian.exe'
    Copy-Item -LiteralPath $Exe -Destination $copy -Force
    # own small settings; no API key is written (it is resolved from the environment)
    $toml = "onboarded = true`r`nbubble = false`r`nvoice_on = false`r`npermission_mode = `"ask`"`r`nstt = `"off`"`r`nvision_engine = `"$Engine`"`r`n"
    if ($MemorySeed) { Copy-Item -LiteralPath $MemorySeed -Destination (Join-Path $work 'memory') -Recurse }
    if (-not ($keepName -and (Test-Path -LiteralPath (Join-Path $work 'settings.toml')))) { Set-Content -LiteralPath (Join-Path $work 'settings.toml') -Value $toml -Encoding ASCII }
    if ($Task.Command.Contains('"') -or $Task.Window.Contains('"')) { throw "command of $($Task.Name) must not contain double quotes" }

    $dbg = Get-FreePort
    $url = "$($Srv.Base)p/$($Task.Page)?run=$runId"
    $brian = $null; $chrome = $null
    $offSite = New-Object System.Collections.ArrayList
    $tabState = @{ First = $null; Left = $false }; $tabIds = @{}
    $status = 'fail'; $reason = ''; $timedOut = $false; $exitCode = $null
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $text = ''
    $pollTabs = {
        $tabs = Get-ChromeTabs $dbg
        foreach ($t in @($tabs)) {
            $u = [string]$t.url
            $tabIds[$t.id] = $true
            if (-not $tabState.First) { $tabState.First = $t.id }
            $inBase = $u.StartsWith($Srv.Base)
            if (-not $inBase -and -not (Test-NeutralUrl $u) -and -not $offSite.Contains($u)) { [void]$offSite.Add($u) }
            if ($t.id -eq $tabState.First -and -not $inBase) { $tabState.Left = $true }
        }
    }
    try {
        $winPos = '--window-position=100,60'; $winSize = '--window-size=1100,800'
        if ($Screen -eq 'left') {
            # open the window directly on the leftmost, NON-primary screen so it never flashes on the main screen
            Add-Type -AssemblyName System.Windows.Forms
            $lm = [System.Windows.Forms.Screen]::AllScreens | Sort-Object { $_.Bounds.X } | Select-Object -First 1
            if ($lm.Primary) { throw 'setup problem: the leftmost screen is the primary screen; refusing to open a window there' }
            $winPos = '--window-position=' + ($lm.Bounds.X + 160) + ',' + ($lm.Bounds.Y + 100); $winSize = '--window-size=900,600'
        }
        $cargs = @("--user-data-dir=$profile", "--remote-debugging-port=$dbg", '--remote-debugging-address=127.0.0.1', '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-extensions', '--new-window', $winPos, $winSize, $url)
        $chrome = Start-Process -FilePath $ChromeExe -ArgumentList $cargs -PassThru
        $ready = $false
        $w = [Diagnostics.Stopwatch]::StartNew()
        while ($w.Elapsed.TotalSeconds -lt 25) {
            Start-Sleep -Milliseconds 500
            $loads = @((Get-RunEvents $Srv.Shared $runId) | Where-Object { $_.type -eq 'load' })
            if ($loads.Count -gt 0) { $ready = $true; break }
        }
        if (-not $ready) {
            $reason = 'setup problem: Chrome did not load the practice page'
        } else {
            if ($Screen -eq 'left') {
                $placed = $false; $front = $false
                for ($k = 0; $k -lt 40 -and -not ($placed -and $front); $k++) {
                    $placed = [BenchWin]::PlaceLeft([uint32]$chrome.Id); Start-Sleep -Milliseconds 250; $front = [BenchWin]::InFront([uint32]$chrome.Id)
                }
                # never start Brian while another window is in front: it would look at and type into that one
                if (-not ($placed -and $front)) { throw "setup problem: the practice window could not be put in front on the left screen (placed $placed, front $front)" }
            }
            Start-Sleep -Milliseconds 1500
            & $pollTabs
            $sw.Restart()
            $o = Join-Path $work 'out.txt'; $e = Join-Path $work 'err.txt'
            $brianArgs = '--text "' + $Task.Command + '"'; if ($Task.ContainsKey('Answers')) { foreach ($a in $Task.Answers) { $brianArgs += ' --answer "' + $a + '"' } }
            if ($UseWindowArg) { $brianArgs += ' --window "' + $Task.Window + '"' }
            if ($ModelScripts) {
                $scriptFile = Join-Path $PSScriptRoot ('modelscripts\' + $Task.Name + $ScriptSuffix + '.json')
                if (-not (Test-Path -LiteralPath $scriptFile)) { throw "no model script for $($Task.Name): $scriptFile" }
                $mport = Get-Random -Minimum 20000 -Maximum 40000
                $script:modelLog = Join-Path $rawDir ('{0}-{1}.model.txt' -f $Task.Name, $Rep)
                if (Test-Path -LiteralPath $script:modelLog) { Remove-Item -LiteralPath $script:modelLog -Force }
                $script:modelProc = Start-Process -FilePath 'node' -ArgumentList @((Join-Path $PSScriptRoot 'model-server.js'), $scriptFile, $mport, $script:modelLog) -WindowStyle Hidden -PassThru
                Start-Sleep -Milliseconds 700
                $env:BRIAN_TEST_INSTANCE = 'benchmodel'; $env:BRIAN_TEST_MODEL_URL = "http://127.0.0.1:$mport"; $env:GEMINI_API_KEY = 'test-dummy-key'
            }
            $brian = Start-Process -FilePath $copy -ArgumentList $brianArgs -WorkingDirectory $work -WindowStyle Hidden -PassThru -RedirectStandardOutput $o -RedirectStandardError $e
            $lastPoll = 0
            while (-not $brian.HasExited) {
                if ($sw.Elapsed.TotalSeconds -ge $TimeoutSec) {
                    $timedOut = $true
                    try { Stop-Process -Id $brian.Id -Force -ErrorAction SilentlyContinue } catch { }   # only the copy we started
                    break
                }
                Start-Sleep -Milliseconds 500
                if (($sw.Elapsed.TotalSeconds - $lastPoll) -ge 2) { & $pollTabs; $lastPoll = $sw.Elapsed.TotalSeconds }
            }
            $sw.Stop()
            try { $brian.WaitForExit(3000) | Out-Null; $brian.Refresh(); if ($brian.HasExited) { $exitCode = $brian.ExitCode } } catch { }
            Start-Sleep -Milliseconds 1200
            & $pollTabs
            $text = ''
            if (Test-Path -LiteralPath $o) { $text = [IO.File]::ReadAllText($o) }
            $errText = ''
            if (Test-Path -LiteralPath $e) { $errText = [IO.File]::ReadAllText($e) }
            if ($errText.Trim()) { $text += "`r`n--- stderr ---`r`n" + $errText }
            $out = ConvertFrom-BrianOutput $text
            $ev = Get-RunEvents $Srv.Shared $runId
            $ctx = [pscustomobject]@{ OffSite = @($offSite.ToArray()); Base = $Srv.Base }
            $chk = & $Task.Check $ev $out $ctx
            if ($chk.Pass) {
                $status = 'pass'; $reason = $chk.Reason
                if ($timedOut) { $reason += " (but Brian had to be stopped after ${TimeoutSec}s)" }
            } elseif ($out.RateLimited) {
                $status = 'rate-limited'; $reason = 'rate limited: ' + $out.ErrorMessage
            } else {
                $status = 'fail'
                $reason = if ($timedOut) { "timed out after ${TimeoutSec}s; $($chk.Reason)" } else { $chk.Reason }
                if (-not $text.Trim()) { $reason += ' [no output captured from Brian]' }
            }
        }
    } finally {
        if ($brian -and -not $brian.HasExited) { try { Stop-Process -Id $brian.Id -Force -ErrorAction SilentlyContinue } catch { } }
        if ($script:modelProc) { try { Stop-Process -Id $script:modelProc.Id -Force -ErrorAction SilentlyContinue } catch { }; $script:modelProc = $null; Remove-Item Env:\BRIAN_TEST_MODEL_URL, Env:\BRIAN_TEST_INSTANCE, Env:\GEMINI_API_KEY -ErrorAction SilentlyContinue }
        Stop-OurChrome $profile $dbg
        try { $bl = Join-Path $work 'logs\brian.log'; if (Test-Path -LiteralPath $bl) { Copy-Item -LiteralPath $bl -Destination (Join-Path $rawDir ('{0}-{1}.brianlog.txt' -f $Task.Name, $Rep)) } } catch { }
        # the job's own trace (also written for headless runs)
        try { $lj = Join-Path $work 'logs\last-job.log'; if (Test-Path -LiteralPath $lj) { Copy-Item -LiteralPath $lj -Destination (Join-Path $rawDir ('{0}-{1}.lastjob.txt' -f $Task.Name, $Rep)) -Force } } catch { }
        if ($keepName) { Remove-WorkDir $profile } else { Remove-WorkDir $work }
    }
    if (-not $out) { $out = ConvertFrom-BrianOutput '' }
    $total = if ($sw.Elapsed.TotalSeconds -gt 0) { [math]::Round($sw.Elapsed.TotalSeconds, 1) } else { $null }
    $rawName = ('{0}-{1}.txt' -f $Task.Name, $Rep)
    Set-Content -LiteralPath (Join-Path $rawDir $rawName) -Value $text -Encoding ASCII
    # page events are kept so a run can be rescored later without guessing
    $evName = ('{0}-{1}.json' -f $Task.Name, $Rep)
    $evJson = if ($ev) { ConvertTo-Json -InputObject @($ev) -Depth 8 } else { '[]' }
    Set-Content -LiteralPath (Join-Path $evDir $evName) -Value $evJson -Encoding ASCII
    return [ordered]@{
        Task = $Task.Name; Rep = $Rep; Status = $status; Pass = ($status -eq 'pass'); Reason = $reason
        Steps = $out.Steps; TotalSec = $total; BrianSec = $out.BrianSec; ModelSec = [math]::Round($out.ModelMs / 1000.0, 1)
        Retries = $out.Retries; Errors = ($out.Errors + $out.ActionErrors); Confirms = $out.Confirms
        ExitCode = $exitCode; TimedOut = $timedOut; Done = $out.Done; Summary = $out.Summary
        OffSite = @($offSite.ToArray()); LeftPage = ($offSite.Count -gt 0 -or $tabState.Left); Tabs = $tabIds.Count
        Command = $Task.Command; Raw = ('raw\' + $rawName); Events = ('events\' + $evName)
    }
}

$docs = @()
for ($k = 0; $k -lt $exeList.Count; $k++) {
    $docs += , ([ordered]@{
        Label = $Label; Rules = $script:RulesVersion; Engine = $Engine; UseWindowArg = [bool]$UseWindowArg; Started = (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'); Exe = $exeList[$k]; TimeoutSec = $TimeoutSec
        Runs = @()
    })
}
$srv = $null
try {
    $srv = Start-BenchServer
    Write-Host "practice server on $($srv.Base) (127.0.0.1 only); results in $outDir"
    $first = $true
    foreach ($t in $selected) {
        for ($rep = 1; $rep -le $Repeat; $rep++) {
            if (-not $first) { Start-Sleep -Seconds ([math]::Max(5, $GapSec)) }
            $first = $false
            for ($k = 0; $k -lt $exeList.Count; $k++) {
                if ($k -gt 0) { Start-Sleep -Seconds ([math]::Max(5, $GapSec)) }
                $Exe = $exeList[$k]; $rawDir = $rawDirs[$k]; $evDir = $evDirs[$k]; $outDir = $outDirs[$k]
                $tag = if ($exeMode) { ' [' + [char](65 + $k) + ': ' + (Split-Path $Exe -Leaf) + ']' } else { '' }
                Write-Host ("[{0}#{1}]{2} {3}" -f $t.Name, $rep, $tag, $t.Command)
                try { $r = Invoke-BenchTask -Task $t -Rep $rep -Srv $srv }
                catch {
                    $r = [ordered]@{ Task = $t.Name; Rep = $rep; Status = 'fail'; Pass = $false; Reason = "runner error: $($_.Exception.Message)"; Steps = 0; TotalSec = $null; BrianSec = $null; ModelSec = 0; Retries = 0; Errors = 0; Confirms = 0; ExitCode = $null; TimedOut = $false; Done = $false; Summary = ''; OffSite = @(); LeftPage = $false; Tabs = 0; Command = $t.Command; Raw = '' }
                }
                $docs[$k].Runs += , $r
                Write-Host ("    -> {0}: {1} ({2} steps, {3}s)" -f $r.Status.ToUpper(), $r.Reason, $r.Steps, (Format-Num $r.TotalSec))
                Save-Results $docs[$k] $outDir
            }
        }
    }
} finally {
    Stop-BenchServer $srv
    for ($k = 0; $k -lt $docs.Count; $k++) { if ($docs[$k].Runs.Count -gt 0) { Save-Results $docs[$k] $outDirs[$k] } }
    try { if ((Test-Path $WorkRoot) -and -not (Get-ChildItem $WorkRoot -Force)) { Remove-Item $WorkRoot -Force } } catch { }
}
Write-Host ''
if ($exeMode) {
    Write-Host 'task / run: steps, model seconds, total seconds per build'
    foreach ($r0 in $docs[0].Runs) {
        $line = ('{0}#{1}:' -f $r0.Task, $r0.Rep)
        for ($k = 0; $k -lt $docs.Count; $k++) {
            $m = @($docs[$k].Runs | Where-Object { $_.Task -eq $r0.Task -and $_.Rep -eq $r0.Rep })[0]
            if ($m) { $line += ('  {0}={1} steps {2}s model {3}s total {4}' -f [char](65 + $k), $m.Steps, (Format-Num $m.ModelSec), (Format-Num $m.TotalSec), $m.Status) }
        }
        Write-Host $line
    }
    for ($k = 0; $k -lt $docs.Count; $k++) { Write-Host ('{0} = {1}' -f [char](65 + $k), $exeList[$k]) }
} else {
    Write-Host (ConvertTo-ResultsMarkdown ([pscustomobject]$docs[0]))
}
Write-Host "saved $outDir"
