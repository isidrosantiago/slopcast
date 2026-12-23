# Builds the mod and Studio for a release, without this computer's folders in
# them: Rust writes the paths of source files into what it builds, and they
# start with the Windows account's name.
#
#   ./release-build.ps1            the mod, the installer and Studio
#   ./release-build.ps1 -Setup     and Studio's signed setup: set
#                                  TAURI_SIGNING_PRIVATE_KEY and
#                                  TAURI_SIGNING_PRIVATE_KEY_PASSWORD first

param([switch] $Setup)

$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }

# The last one that matches a path counts, so the widest goes first.
$flags = @("$env:USERPROFILE=home", "$cargoHome=cargo", "$root=slopcast") | ForEach-Object { "--remap-path-prefix=$_" }
$before = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f

function Invoke-Build([string] $Folder, [string[]] $What) {
    Push-Location $Folder
    try {
        & cargo @What
        if ($LASTEXITCODE -ne 0) { throw "cargo $What failed in $Folder" }
    } finally { Pop-Location }
}

try {
    Invoke-Build $root @("build", "--release", "--locked")
    $studio = Join-Path $root "slopcast-studio"
    if ($Setup) { Invoke-Build $studio @("tauri", "build") } else { Invoke-Build $studio @("build", "--release", "--locked") }
} finally { $env:CARGO_ENCODED_RUSTFLAGS = $before }

# Latin-1 keeps every byte as one character.
$latin1 = [Text.Encoding]::GetEncoding(28591)
$name = [regex]::Escape("\Users\" + (Split-Path $env:USERPROFILE -Leaf))
foreach ($file in "target/release/slopcast.dll", "target/release/slopcast-setup.exe", "slopcast-studio/target/release/slopcast-studio.exe") {
    $text = $latin1.GetString([IO.File]::ReadAllBytes((Join-Path $root $file)))
    $found = [regex]::Matches($text, $name, "IgnoreCase").Count
    if ($found) { throw "$file still names this Windows account $found times" }
    Write-Host "$file names no Windows account"
}
