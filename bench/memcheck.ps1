# Memory check with a temporary copy of the exe and its own memory folder (deleted at the end).
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$w = Join-Path $PSScriptRoot 'work\memtest'
if (Test-Path $w) { Remove-Item $w -Recurse -Force }
New-Item -ItemType Directory $w | Out-Null
Copy-Item $Exe (Join-Path $w 'brian.exe')
Set-Content (Join-Path $w 'settings.toml') "onboarded = true`r`nbubble = false`r`nvoice_on = false`r`npermission_mode = `"ask`"`r`nstt = `"off`"`r`nmemory_on = true`r`n" -Encoding ASCII
$o = Join-Path $w 'out1.txt'; $e = Join-Path $w 'err1.txt'
$p = Start-Process (Join-Path $w 'brian.exe') -ArgumentList '--text "Remember that Tomas Verrin''s favourite city is Lisbon."' -WorkingDirectory $w -WindowStyle Hidden -PassThru -RedirectStandardOutput $o -RedirectStandardError $e
if (-not $p.WaitForExit(90000)) { Stop-Process -Id $p.Id -Force; 'command 1 timed out' }
'--- command 1 output'; Get-Content $o
'--- memory folder'; Get-ChildItem (Join-Path $w 'memory') -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { '{0} ({1} bytes)' -f $_.FullName.Substring($w.Length), $_.Length }
'--- Lisbon in memory files'; Get-ChildItem (Join-Path $w 'memory') -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'Lisbon' | ForEach-Object { '{0}: {1}' -f $_.Filename, $_.Line.Substring(0, [math]::Min(200, $_.Line.Length)) }
'--- log lines about memory'; Get-Content (Join-Path $w 'logs\brian.log') -ErrorAction SilentlyContinue | Select-String -Pattern 'memory|embed|recall' | Select-Object -First 10 | ForEach-Object { $_.Line }
