@echo off
rem Starts GlobalSTT with no window. Right-click its icon near the clock to exit.
start "" "%SystemRoot%\System32\conhost.exe" --headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0start.ps1"
