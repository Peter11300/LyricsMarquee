# Runs the real loop of windowsGsmtc.ps1 with made-up players. Nothing on this computer is controlled.
# -Presses: how often play / pause is pressed. -UndoSeconds 0: the presses are far apart (default: as in the script). Prints "Spotify=... Chrome=...".
param($Source, [int]$Presses, [int]$UndoSeconds = -1, $Chrome = 'Playing')

$text = [IO.File]::ReadAllText($Source)
$loop = $text.Substring($text.IndexOf('while ($true) {'))
if ($UndoSeconds -lt 0) { $UndoSeconds = [int][regex]::Match($text, '(?m)^\$undoSeconds = (\d+)').Groups[1].Value }
Add-Type 'public static class LyricsFullscreenDetector { public static bool IsForegroundFullscreen() { return false; } }'
function Await-WinRT($task, $type) { return $task }

function New-Player($name, $status) {
    $player = [pscustomobject]@{ SourceAppUserModelId = $name; Status = $status }
    $player | Add-Member ScriptMethod GetPlaybackInfo { [pscustomobject]@{ PlaybackStatus = $this.Status; PlaybackRate = 1.0 } }
    $player | Add-Member ScriptMethod GetTimelineProperties { $null }
    $player | Add-Member ScriptMethod TryGetMediaPropertiesAsync { [pscustomobject]@{ Title = $this.SourceAppUserModelId; Artist = ''; AlbumTitle = '' } }
    $player | Add-Member ScriptMethod TryTogglePlayPauseAsync { $this.Status = if ($this.Status -eq 'Playing') { 'Paused' } else { 'Playing' } }
    return $player
}
$players = @((New-Player 'Spotify' 'Playing'), (New-Player 'Chrome' $Chrome))
$manager = [pscustomobject]@{}
$manager | Add-Member ScriptMethod GetSessions { , $script:players }
$manager | Add-Member ScriptMethod GetCurrentSession { $script:players[0] }

# Every press is there at once, then the app is gone
$stdin = [pscustomobject]@{ Left = $Presses }
$stdin | Add-Member ScriptMethod ReadLineAsync {
    $line = if ($this.Left -gt 0) { 'toggle' } else { $null }
    $this.Left--
    [pscustomobject]@{ Result = $line } | Add-Member ScriptMethod Wait { $true } -PassThru
}
$request = $stdin.ReadLineAsync()

$loop = [regex]::Replace($loop, '\(\[Windows\.Media[^\]]*\]\)', '([object])')
$loop = $loop.Replace('exit 0', '$stop = $true; break').Replace('while ($true)', 'while (-not $stop)')
Invoke-Expression $loop
"Spotify=$($players[0].Status) Chrome=$($players[1].Status)"
