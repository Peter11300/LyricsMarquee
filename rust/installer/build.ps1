# Builds the installer and the ZIP into rust/target/dist. Needs cargo, node and NSIS 3 (makensis).
#   pwsh installer/build.ps1 [-MakeNsis path] [-Trial]
param([string]$MakeNsis, [switch]$Trial)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')

if (-not $MakeNsis) {
    $MakeNsis = (Get-Command makensis -ErrorAction Ignore)?.Source
    # electron-builder has downloaded one for the Electron version
    if (-not $MakeNsis) { $MakeNsis = Get-ChildItem "$env:LOCALAPPDATA\electron-builder\Cache" -Recurse -Depth 4 -Filter makensis.exe -ErrorAction Ignore | Select-Object -First 1 -ExpandProperty FullName }
    if (-not $MakeNsis) { throw 'makensis was not found: install NSIS 3 or pass -MakeNsis' }
}

cargo build --release --locked
$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
$program = (Resolve-Path 'target\release\lyrics-marquee.exe').Path
$dist = (New-Item -ItemType Directory -Force 'target\dist').FullName
$licenses = Join-Path $dist 'THIRD-PARTY-LICENSES.txt'
node installer/licenses.js $licenses

$setup = Join-Path $dist ($Trial ? "LyricsMarquee-Trial-$version.exe" : "LyricsMarquee-Setup-$version.exe")
$options = @('-V2', '-WX', '-INPUTCHARSET', 'UTF8', "-DVERSION=$version", "-DOUT=$setup", "-DPROGRAM=$program", "-DLICENSES=$licenses")
if ($Trial) { $options += '-DTRIAL' }
& $MakeNsis @options installer\installer.nsi
$files = @($setup)

if (-not $Trial) {
    $folder = Join-Path $dist 'zip'
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item $program (Join-Path $folder 'LyricsMarquee.exe')
    Copy-Item ..\LICENSE (Join-Path $folder 'LICENSE.txt')
    Copy-Item $licenses $folder
    $zip = Join-Path $dist "LyricsMarquee-$version-win.zip"
    Compress-Archive -Path "$folder\*" -DestinationPath $zip -Force
    $files += $zip
}
foreach ($file in $files) {
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText("$file.sha256", "$hash  $(Split-Path $file -Leaf)`n")
    "{0,10:N0} bytes  {1}" -f (Get-Item $file).Length, $file
}
