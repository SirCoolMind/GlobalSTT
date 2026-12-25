# Stops only the whisper-server.exe in this folder. See README.md.
# -Pause keeps the window open long enough to read (used by the desktop shortcut).
param([switch]$Pause)

$Exe  = Join-Path $PSScriptRoot 'bin\whisper-server.exe'
$code = 0

$running = Get-Process -Name 'whisper-server' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }
if (-not $running) {
    Write-Host 'The Whisper server was not running.'
} else {
    try {
        $running | Stop-Process -Force -ErrorAction Stop
        $running | Wait-Process -Timeout 10 -ErrorAction Stop
        Write-Host 'The Whisper server was running. It is now stopped.' -ForegroundColor Green
    } catch {
        Write-Host "The Whisper server could not be stopped: $_" -ForegroundColor Red
        $code = 1
    }
}

if ($Pause) {
    if ($code -eq 0) { Start-Sleep -Seconds 4 } else { Read-Host 'Press Enter to close' | Out-Null }
}
exit $code
