# Records where the Windows cursor is, every few milliseconds, so a device
# test of phase 1.5 (the cursor going back after the pen) can be lined up with
# the host's log by time. Writes only the changes, as UTC time, x,y, the
# cursor's clip rectangle (ClipCursor) and the foreground window's process.
#
# Usage:
#   pwsh fork/probes/cursor-trace/trace.ps1               # 40 seconds
#   pwsh fork/probes/cursor-trace/trace.ps1 -Seconds 60
# Output: fork/out/logs/cursor-trace-<time>.csv (not committed: fork/out is ignored)

param([int]$Seconds = 40)

Add-Type -Namespace Probe -Name Cursor -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
[DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L; public int T; public int R; public int B; }
[DllImport("user32.dll")] public static extern bool GetClipCursor(out RECT r);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
[DllImport("winmm.dll")] public static extern uint timeBeginPeriod(uint ms);
'@

# Per-monitor aware, like the host, so both read the same physical pixels.
[void][Probe.Cursor]::SetProcessDpiAwarenessContext([IntPtr]-4)
[void][Probe.Cursor]::timeBeginPeriod(1)

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$dir = Join-Path $root 'out/logs'
New-Item -ItemType Directory -Force $dir | Out-Null
$path = Join-Path $dir ("cursor-trace-{0}.csv" -f (Get-Date -Format 'yyyyMMdd-HHmmss'))

$lines = [System.Collections.Generic.List[string]]::new()
$lines.Add('utc,x,y,clip,foreground')
$names = @{}
$last = $null
$end = [DateTime]::UtcNow.AddSeconds($Seconds)
Write-Host "Recording the cursor for $Seconds s..."
while ([DateTime]::UtcNow -lt $end) {
    $p = New-Object Probe.Cursor+POINT
    $c = New-Object Probe.Cursor+RECT
    if ([Probe.Cursor]::GetCursorPos([ref]$p) -and [Probe.Cursor]::GetClipCursor([ref]$c)) {
        [uint32]$procId = 0
        [void][Probe.Cursor]::GetWindowThreadProcessId([Probe.Cursor]::GetForegroundWindow(), [ref]$procId)
        if (-not $names.ContainsKey($procId)) {
            $names[$procId] = (Get-Process -Id $procId -ErrorAction SilentlyContinue).ProcessName
        }
        $key = "$($p.X),$($p.Y),$($c.L) $($c.T) $($c.R) $($c.B),$($names[$procId])"
        if ($key -ne $last) {
            $lines.Add(('{0},{1}' -f [DateTime]::UtcNow.ToString('HH:mm:ss.fff'), $key))
            $last = $key
        }
    }
    Start-Sleep -Milliseconds 2
}
[IO.File]::WriteAllLines($path, $lines)
Write-Host "Saved $($lines.Count - 1) positions: $path"
