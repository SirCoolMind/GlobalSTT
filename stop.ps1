# Stops only the servers in this folder. See README.md.
# -Pause keeps the window open long enough to read (used by the desktop shortcut).
param([switch]$Pause)

$Exes = 'bin\whisper-server.exe', 'tinyasr-server\target\release\tinyasr-server.exe' | ForEach-Object { Join-Path $PSScriptRoot $_ }
$code = 0

$running = Get-Process -Name 'whisper-server', 'tinyasr-server' -ErrorAction SilentlyContinue | Where-Object { $Exes -contains $_.Path }
if (-not $running) {
    Write-Host 'The speech-to-text server was not running.'
} else {
    try {
        $running | Stop-Process -Force -ErrorAction Stop
        $running | Wait-Process -Timeout 10 -ErrorAction Stop
        Write-Host 'The speech-to-text server was running. It is now stopped.' -ForegroundColor Green
    } catch {
        Write-Host "The speech-to-text server could not be stopped: $_" -ForegroundColor Red
        $code = 1
    }
}

if ($Pause) {
    if ($code -eq 0) { Start-Sleep -Seconds 4 } else { Read-Host 'Press Enter to close' | Out-Null }
}
exit $code
