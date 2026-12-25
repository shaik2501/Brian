# Builds the release exe and packs it with a short README and the licences:
#   bench\exe\Brian-<version>-windows-x64.zip  holding in Brian\: brian.exe, README.txt, LICENSE, THIRD-PARTY-NOTICES.txt
# Builds in target-dev, so an installed target\release\brian.exe is not touched.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$cargo = Join-Path $cargoHome 'bin\cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) { $cargo = 'cargo' }

$env:CARGO_TARGET_DIR = Join-Path $root 'target-dev'
# no folder of the building PC ends up in the exe; this replaces .cargo\config.toml's flags, so crt-static is repeated
$flags = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$root=brian", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$rustupHome=rustup")
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [string][char]0x1f
# the C code some crates build (aws-lc) keeps source paths in its assert texts, which the remap above does not reach
if ($cargoHome -match '\s') { throw 'CARGO_HOME holds a space: its path cannot be trimmed out of the C code' }
$env:CFLAGS = "/d1trimfile:$($cargoHome.TrimEnd('\'))\"
Push-Location $root
try {
    $ErrorActionPreference = 'Continue'
    & $cargo build --release
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "cargo build failed ($code)" }
} finally { Pop-Location }

$exe = Join-Path $env:CARGO_TARGET_DIR 'release\brian.exe'
$bytes = [IO.File]::ReadAllBytes($exe)
# read as one byte per character, and once more as UTF-16
$texts = @([Text.Encoding]::GetEncoding(28591).GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes))
foreach ($t in $texts) {
    if ($env:USERNAME -and $t.IndexOf("C:\Users\$env:USERNAME", [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'the exe holds a path into the user folder' }
    foreach ($folder in $cargoHome, $rustupHome, $root) {
        if ($t.IndexOf($folder, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw 'the exe holds a folder of the building PC' }
    }
    if ($t -cmatch 'AIza[0-9A-Za-z_\-]{35}|sk-[A-Za-z0-9]{32,}|fc-[0-9a-f]{32}') { throw 'the exe holds text that looks like a key' }
}

$version = [regex]::Match((Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
$out = Join-Path $root 'bench\exe'
New-Item -ItemType Directory -Force $out | Out-Null
$readme = @"
Brian $version

1. Unzip this folder to a normal place, for example your Documents or Desktop. Not Program Files.
2. Open brian.exe.
3. Follow the steps on screen. Brian tells you what it downloads before it downloads it.
4. You need your own free Google Gemini API key. The first step shows where to get it.

Later: the Setup page shows what works and holds your Gemini keys (a backup key is used if one stops working; it adds no free requests).
The Activity page saves past jobs to Documents as PDF, Text, Word or Markdown.
Brian can speak its replies (Settings, Voice; off at first, needs voice files the setup does not install yet).

Windows may warn you, because the app is not signed. If you trust where you got it, choose "More info", then "Run anyway".
"@
$zip = Join-Path $out "Brian-$version-windows-x64.zip"
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$stream = [IO.File]::Open($zip, [IO.FileMode]::Create)
$archive = New-Object IO.Compression.ZipArchive($stream, [IO.Compression.ZipArchiveMode]::Create)
try {
    [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $exe, 'Brian/brian.exe') | Out-Null
    $writer = New-Object IO.StreamWriter($archive.CreateEntry('Brian/README.txt').Open())
    $writer.Write(($readme -replace "`r?`n", "`r`n"))
    $writer.Dispose()
    foreach ($name in 'LICENSE', 'THIRD-PARTY-NOTICES.txt') {
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, (Join-Path $root $name), "Brian/$name") | Out-Null
    }
} finally { $archive.Dispose(); $stream.Dispose() }

foreach ($f in $exe, $zip) {
    '{0}  {1} bytes  SHA-256 {2}' -f $f, (Get-Item -LiteralPath $f).Length, (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLower()
}
