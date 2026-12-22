# Installs the last Electron version, updates it with the installer in target/dist, uses the program and removes it.
# It changes the installed program and the settings of the current user, so it only runs on a CI computer.
#   pwsh installer/upgrade-test.ps1
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'Only for GitHub Actions: this replaces the LyricsMarquee installed on this computer' }
Set-Location (Join-Path $PSScriptRoot '..')

$oldUrl = 'https://github.com/Peter11300/LyricsMarquee/releases/download/v1.5.1/LyricsMarquee-Setup-1.5.1.exe'
$oldHash = '9a1ff69b6fbde7fd4351ea14587eb35c438bb601d6b63902e6e39d4add974625'
$new = (Get-ChildItem 'target\dist\LyricsMarquee-Setup-*.exe' | Sort-Object LastWriteTime | Select-Object -Last 1)
$version = $new.BaseName -replace '^LyricsMarquee-Setup-'
$folder = "$env:LOCALAPPDATA\Programs\lyrics-marquee"
$exe = "$folder\LyricsMarquee.exe"
$data = "$env:APPDATA\lyrics-marquee"
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'electron.app.LyricsMarquee'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ec9538ca-86d2-5de0-8569-6a75c6113c1e'
$shortcuts = @("$([Environment]::GetFolderPath('Desktop'))\LyricsMarquee.lnk", "$([Environment]::GetFolderPath('Programs'))\LyricsMarquee.lnk")

function Assert-That($What, $Ok) {
    if (-not $Ok) { throw "FAILED: $What" }
    "ok - $What"
}
function Wait-Until($What, $Seconds, [scriptblock]$Ready) {
    $end = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Ready)) {
        if ((Get-Date) -gt $end) { throw "FAILED: $What (waited $Seconds s)" }
        Start-Sleep -Milliseconds 500
    }
    "ok - $What"
}
function Invoke-Setup($File, $Arguments, $Seconds) {
    $options = @{ FilePath = $File; PassThru = $true }
    if ($Arguments) { $options.ArgumentList = $Arguments }
    $process = Start-Process @options
    $null = $process.Handle # without it the exit code is lost
    if (-not $process.WaitForExit($Seconds * 1000)) { throw "FAILED: $File is still open after $Seconds s, probably with a question" }
    Assert-That "$(Split-Path $File -Leaf) ends without an error (code $($process.ExitCode))" ($process.ExitCode -eq 0)
}
function Get-App { Get-Process LyricsMarquee -ErrorAction Ignore | Where-Object Path -eq $exe }

'--- the old version, open and with settings of its own'
$old = Join-Path $env:RUNNER_TEMP 'LyricsMarquee-Setup-1.5.1.exe'
Invoke-WebRequest $oldUrl -OutFile $old
Assert-That 'the old installer is the released one' ((Get-FileHash $old).Hash -eq $oldHash)
Invoke-Setup $old '/S' 180
Assert-That 'the Electron version is installed' (Test-Path "$folder\resources\app.asar")
New-Item -ItemType Directory -Force $data | Out-Null
Set-Content "$data\settings.json" '{"fontSize":32,"language":"en"}'
Set-Content "$data\track-offsets.json" '{"some song":1.5}'
if (-not (Test-Path $runKey)) { New-Item $runKey | Out-Null } # not there yet for a user nothing starts for
Set-ItemProperty $runKey $runName "`"$exe`""
Start-Process $exe
Wait-Until 'the Electron version is running' 60 { (Get-App).Count -ge 2 }
Start-Sleep 5

'--- the update, started the way the old version does it: with its window and while it is still open'
Invoke-Setup $new.FullName $null 120
Assert-That 'nothing of the Electron version is left' (-not (Test-Path "$folder\resources"))
Assert-That 'the program is the new one' ((Get-Item $exe).Length -lt 20MB)
Assert-That "Windows lists version $version" ((Get-ItemProperty $uninstallKey).DisplayVersion -eq $version)
foreach ($link in $shortcuts) { Assert-That "$link is there" (Test-Path $link) }
Assert-That 'it still starts with Windows' ((Get-ItemProperty $runKey).$runName -eq "`"$exe`"")
Wait-Until 'the new version has started by itself' 30 { @(Get-App).Count -eq 1 }
Start-Sleep 8
Assert-That 'the new version keeps running' (@(Get-App).Count -eq 1)
$settings = Get-Content "$data\settings.json" -Raw | ConvertFrom-Json
Assert-That 'the settings are kept' ($settings.fontSize -eq 32 -and $settings.language -eq 'en')
Assert-That 'the timing of songs is kept' ((Get-Content "$data\track-offsets.json" -Raw | ConvertFrom-Json).'some song' -eq 1.5)

'--- the same version once more, over the open program'
Invoke-Setup $new.FullName '/S' 60
Assert-That 'it was closed for that' (@(Get-App).Count -eq 0)

'--- removing it'
Start-Process $exe
Wait-Until 'the program is running' 30 { @(Get-App).Count -eq 1 }
Start-Sleep 3
Start-Process "$folder\Uninstall LyricsMarquee.exe" '/S' # goes on in a copy of itself
Wait-Until 'the folder is gone' 60 { -not (Test-Path $folder) }
Wait-Until 'Windows does not list it any more' 10 { -not (Test-Path $uninstallKey) }
foreach ($link in $shortcuts) { Assert-That "$link is gone" (-not (Test-Path $link)) }
Assert-That 'it does not start with Windows any more' ($null -eq (Get-ItemProperty $runKey).$runName)
Assert-That 'the settings stay' (Test-Path "$data\settings.json")
"The update from 1.5.1 to $version works."
