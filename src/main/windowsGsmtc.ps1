# Persistent Windows 10/11 Global System Media Transport Controls (GSMTC) poller
# Streams compact single-line JSON payloads to stdout for Electron main process.

$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

Add-Type -AssemblyName System.Runtime.WindowsRuntime

Add-Type -ErrorAction SilentlyContinue @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class LyricsFullscreenDetector {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MONITORINFO {
        public int cbSize;
        public RECT rcMonitor;
        public RECT rcWork;
        public uint dwFlags;
    }

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

    [DllImport("user32.dll")]
    private static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO lpmi);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

    [DllImport("user32.dll")]
    private static extern int GetWindowLong(IntPtr hWnd, int nIndex);

    private const uint MONITOR_DEFAULTTONEAREST = 2;
    private const int GWL_STYLE = -16;
    private const int WS_CAPTION = 0x00C00000;

    public static bool IsForegroundFullscreen() {
        try {
            IntPtr hwnd = GetForegroundWindow();
            if (hwnd == IntPtr.Zero) return false;

            var cls = new StringBuilder(128);
            GetClassName(hwnd, cls, cls.Capacity);
            string className = cls.ToString();
            if (className == "Progman" || className == "WorkerW" ||
                className == "Shell_TrayWnd" || className == "Shell_SecondaryTrayWnd" ||
                className == "TaskListThumbnailWnd") {
                return false;
            }

            var title = new StringBuilder(128);
            GetWindowText(hwnd, title, title.Capacity);
            if (title.ToString() == "LyricsMarquee") return false;

            RECT wr;
            if (!GetWindowRect(hwnd, out wr)) return false;

            IntPtr hMon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if (hMon == IntPtr.Zero) return false;

            MONITORINFO mi = new MONITORINFO();
            mi.cbSize = Marshal.SizeOf(typeof(MONITORINFO));
            if (!GetMonitorInfo(hMon, ref mi)) return false;

            bool coversMonitor =
                wr.Left <= mi.rcMonitor.Left + 1 &&
                wr.Top <= mi.rcMonitor.Top + 1 &&
                wr.Right >= mi.rcMonitor.Right - 1 &&
                wr.Bottom >= mi.rcMonitor.Bottom - 1;

            if (!coversMonitor) return false;

            // Avoid false positives when taskbar is auto-hidden and a normal captioned window is maximized
            bool workEqualsMonitor =
                mi.rcWork.Left == mi.rcMonitor.Left &&
                mi.rcWork.Top == mi.rcMonitor.Top &&
                mi.rcWork.Right == mi.rcMonitor.Right &&
                mi.rcWork.Bottom == mi.rcMonitor.Bottom;

            if (workEqualsMonitor) {
                int style = GetWindowLong(hwnd, GWL_STYLE);
                if ((style & WS_CAPTION) == WS_CAPTION) return false;
            }

            return true;
        } catch {
            return false;
        }
    }
}
"@

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and
    $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await-WinRT($WinRtTask, $ResultType) {
    $asTask = $asTaskGeneric.MakeGenericMethod($ResultType)
    $netTask = $asTask.Invoke($null, @($WinRtTask))
    $netTask.Wait(-1) | Out-Null
    return $netTask.Result
}

$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType = WindowsRuntime]

try {
    $manager = Await-WinRT ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
} catch {
    [Console]::Out.WriteLine('{"error":"GSMTC_INIT_FAILED"}')
    exit 1
}

# Requests from the app arrive on stdin, one per line. Read in the background so the polling goes on meanwhile.
$stdin = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), [System.Text.Encoding]::UTF8)
$request = $stdin.ReadLineAsync()

# Pressing play / pause a second time soon after brings back what the first press paused, even when another player
# is still running and has taken its place on the lyrics bar.
$undoSeconds = 10
$pausedByUs = $null
$pausedAt = [DateTime]::MinValue

while ($true) {
    try {
        $sessions = $manager.GetSessions()
        $chosen = $null

        if ($sessions -and $sessions.Count -gt 0) {
            foreach ($s in $sessions) {
                $info = $s.GetPlaybackInfo()
                if ($info -and $info.PlaybackStatus.ToString() -eq 'Playing') {
                    $chosen = $s
                    break
                }
            }
        }

        if (-not $chosen) {
            $chosen = $manager.GetCurrentSession()
        }

        if ($chosen) {
            $props = Await-WinRT ($chosen.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
            $playback = $chosen.GetPlaybackInfo()
            $timeline = $chosen.GetTimelineProperties()

            $statusStr = if ($playback) { $playback.PlaybackStatus.ToString() } else { 'Closed' }
            $isPlaying = ($statusStr -eq 'Playing')
            $rate = if ($playback -and $null -ne $playback.PlaybackRate) { [double]$playback.PlaybackRate } else { if ($isPlaying) { 1.0 } else { 0.0 } }

            $positionSec = if ($timeline) { [double]$timeline.Position.TotalSeconds } else { $null }
            $durationSec = if ($timeline -and $timeline.EndTime.TotalSeconds -gt 0) { [double]$timeline.EndTime.TotalSeconds } else { $null }
            $lastUpdated = if ($timeline -and $timeline.LastUpdatedTime.Year -gt 1970) {
                $timeline.LastUpdatedTime.ToUniversalTime().ToString('o')
            } else {
                [DateTimeOffset]::UtcNow.ToString('o')
            }

            $isFullscreen = [LyricsFullscreenDetector]::IsForegroundFullscreen()

            $payload = [ordered]@{
                title         = if ($props -and $props.Title) { [string]$props.Title } else { '' }
                artist        = if ($props -and $props.Artist) { [string]$props.Artist } else { '' }
                album         = if ($props -and $props.AlbumTitle) { [string]$props.AlbumTitle } else { '' }
                sourceApp     = [string]$chosen.SourceAppUserModelId
                isPlaying     = $isPlaying
                playbackRate  = $rate
                elapsedTime   = $positionSec
                duration      = $durationSec
                timestamp     = $lastUpdated
                isFullscreen  = $isFullscreen
            }
            $json = $payload | ConvertTo-Json -Compress
            [Console]::Out.WriteLine($json)
        } else {
            $isFullscreen = [LyricsFullscreenDetector]::IsForegroundFullscreen()
            $emptyJson = ([ordered]@{ empty = $true; isFullscreen = $isFullscreen }) | ConvertTo-Json -Compress
            [Console]::Out.WriteLine($emptyJson)
        }
    } catch {
        [Console]::Out.WriteLine('{"empty":true}')
    }

    # Wait for the next poll, or less when a request comes in
    if ($request.Wait(900)) {
        $line = $request.Result
        if ($null -eq $line) { exit 0 } # the app is gone
        if ($line -eq 'toggle' -and $chosen) {
            $undo = $false
            if ($pausedByUs -and ([DateTime]::UtcNow - $pausedAt).TotalSeconds -lt $undoSeconds) {
                try { $undo = "$($pausedByUs.GetPlaybackInfo().PlaybackStatus)" -eq 'Paused' } catch {} # that player is gone
            }
            $target = if ($undo) { $pausedByUs } else { $chosen }
            try {
                $pausedByUs = if (-not $undo -and "$($target.GetPlaybackInfo().PlaybackStatus)" -eq 'Playing') { $target } else { $null }
                $pausedAt = [DateTime]::UtcNow
                $null = $target.TryTogglePlayPauseAsync()
            } catch {}
        }
        $request = $stdin.ReadLineAsync()
    }
}
