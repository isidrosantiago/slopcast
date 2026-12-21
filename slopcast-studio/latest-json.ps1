# Writes latest.json, the file Studio's updater reads on the latest GitHub
# release (tauri.conf.json, plugins > updater > endpoints), for a setup that
# `cargo tauri build` has made and signed.
#
#   ./latest-json.ps1 -Version 1.2.0 [-NotesFile notes.md]
#
# Upload the result to the release together with
# Slopcast-Studio-Setup-<version>.exe: the URL in it names that file.

param(
    [Parameter(Mandatory)] [string] $Version,
    [string] $NotesFile,
    [string] $Repo = "isidrosantiago/slopcast",
    [string] $Out = "latest.json"
)

$ErrorActionPreference = "Stop"
$sig = Join-Path $PSScriptRoot "target/release/bundle/nsis/Slopcast Studio_${Version}_x64-setup.exe.sig"
if (-not (Test-Path -LiteralPath $sig)) {
    throw "No signature at $sig. Build with TAURI_SIGNING_PRIVATE_KEY (and its password) set, and check -Version."
}

$notes = if ($NotesFile) { Get-Content -Raw -LiteralPath $NotesFile } else { "Slopcast v$Version" }
$latest = [ordered]@{
    version   = $Version
    notes     = $notes.Trim()
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    platforms = [ordered]@{
        "windows-x86_64" = [ordered]@{
            signature = (Get-Content -Raw -LiteralPath $sig).Trim()
            url       = "https://github.com/$Repo/releases/download/v$Version/Slopcast-Studio-Setup-$Version.exe"
        }
    }
}

# UTF-8 without a BOM: the updater parses it as JSON.
[IO.File]::WriteAllText((Join-Path (Get-Location) $Out), ($latest | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
Write-Host "Wrote $Out for v$Version"
