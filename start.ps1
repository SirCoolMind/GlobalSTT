# Runs the local speech-to-text server with an icon near the clock. See README.md.
# Start it with start.bat, which hides the PowerShell window.

$Root   = $PSScriptRoot
$Exe    = Join-Path $Root 'bin\whisper-server.exe'
$Model  = Join-Path $Root 'models\ggml-large-v3-turbo-q5_0.bin'
$Vad    = Join-Path $Root 'models\ggml-silero-v6.2.0.bin'   # finds speech, so silence gives no text
$Log    = Join-Path $Root 'server.log'
$Port   = 8178
$Health = "http://127.0.0.1:$Port/health"

Add-Type -AssemblyName System.Windows.Forms, System.Drawing

# There is no window to print to, so messages are shown in a box on top of other windows.
function Show-Message([string]$Text, [string]$Kind = 'Error') {
    $owner = New-Object Windows.Forms.Form -Property @{ TopMost = $true }
    [void][Windows.Forms.MessageBox]::Show($owner, $Text, 'GlobalSTT', 'OK', $Kind)
    $owner.Dispose()
}

# Lets GlobalSTT be started again while a last message is still open.
function Unlock-Start {
    $mutex.ReleaseMutex()
    $mutex.Dispose()
}

function Get-LogEnd {
    if (Test-Path -LiteralPath $Log) { (Get-Content -LiteralPath $Log -Tail 12) -join "`n" }
}

function Get-OurServer {
    Get-Process -Name 'whisper-server' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }
}

function Test-Ready {
    try {
        $request = [Net.WebRequest]::Create($Health)
        $request.Proxy = $null
        $request.Timeout = 500
        $request.GetResponse().Close()
        return $true
    } catch { return $false }
}

# Draws a white microphone on a coloured circle.
function New-MicIcon([string]$Colour) {
    $bitmap = New-Object Drawing.Bitmap 32, 32
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $fill = New-Object Drawing.SolidBrush ([Drawing.ColorTranslator]::FromHtml($Colour))
    $pen = New-Object Drawing.Pen ([Drawing.Color]::White), 2.5
    $g.FillEllipse($fill, 0, 0, 31, 31)
    $g.FillEllipse([Drawing.Brushes]::White, 12, 5, 8, 8)
    $g.FillRectangle([Drawing.Brushes]::White, 12, 9, 8, 6)
    $g.FillEllipse([Drawing.Brushes]::White, 12, 11, 8, 8)
    $g.DrawArc($pen, 8, 8, 16, 14, 0, 180)
    $g.DrawLine($pen, 16, 22, 16, 26)
    $g.DrawLine($pen, 11, 26, 21, 26)
    $g.Dispose()
    [Drawing.Icon]::FromHandle($bitmap.GetHicon())
}

function Set-Status([string]$Text, $Icon) {
    $tray.Text = "GlobalSTT - $Text"
    $statusItem.Text = "GlobalSTT - $Text"
    $tray.Icon = $Icon
}

function Close-Tray([string]$Message) {
    $timer.Stop()
    $tray.Visible = $false
    Unlock-Start
    if ($Message) { Show-Message $Message }   # must come before Exit, which closes message boxes
    [Windows.Forms.Application]::Exit()
}

# Only one icon at a time.
$isFirst = $false
$mutex = New-Object Threading.Mutex $true, 'Local\GlobalSTT-tray', ([ref]$isFirst)
if (-not $isFirst) {
    Show-Message 'GlobalSTT is already running. Right-click its icon near the clock to exit.' 'Information'
    exit 0
}

foreach ($file in $Exe, $Model, $Vad) {
    if (-not (Test-Path -LiteralPath $file)) {
        Unlock-Start
        Show-Message "Missing file: $file"
        exit 1
    }
}

# If the server already runs without an icon, use it. Do not start a second one.
$launcher = $null
$server = Get-OurServer | Select-Object -First 1
if (-not $server) {
    $listener = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($listener) {
        $owner = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
        Unlock-Start
        Show-Message "Port $Port is already used by $($owner.ProcessName) (process $($listener.OwningProcess)). The server was not started."
        exit 1
    }

    # The server wraps lines after 60 characters, also in the middle of a word. --max-len and --split-on-word prevent it.
    # cmd.exe only joins normal output and errors into one log file. It closes when the server stops.
    $command = "`"$Exe`" -m `"$Model`" -l auto --max-len 2000 --split-on-word --vad --vad-model `"$Vad`" --host 127.0.0.1 --port $Port --inference-path /v1/audio/transcriptions"
    $launcher = Start-Process -FilePath $env:ComSpec -ArgumentList "/d /c `"$command > `"$Log`" 2>&1`"" `
        -WorkingDirectory (Split-Path $Exe) -WindowStyle Hidden -PassThru
    [void]$launcher.Handle   # keeps the exit code readable later
}
$watched = if ($launcher) { $launcher } else { $server }

$busyIcon  = New-MicIcon '#C77700'
$readyIcon = New-MicIcon '#1A7F37'

$menu = New-Object Windows.Forms.ContextMenuStrip
$statusItem = $menu.Items.Add('GlobalSTT')
$statusItem.Enabled = $false
[void]$menu.Items.Add('-')
$logItem  = $menu.Items.Add('Open log')
$exitItem = $menu.Items.Add('Exit GlobalSTT')

$tray = New-Object Windows.Forms.NotifyIcon
$tray.ContextMenuStrip = $menu
Set-Status 'starting' $busyIcon
$tray.Visible = $true

$state = @{ Ready = $false; Warned = $false; Clock = [Diagnostics.Stopwatch]::StartNew() }
$timer = New-Object Windows.Forms.Timer
$timer.Interval = 500

$logItem.add_Click({ Start-Process notepad.exe -ArgumentList "`"$Log`"" })

$exitItem.add_Click({
    $timer.Stop()
    & (Join-Path $Root 'stop.ps1')
    if ($LASTEXITCODE -eq 0) {
        Close-Tray
    } else {
        Show-Message 'The server could not be stopped. Try again, or end whisper-server.exe in Task Manager.'
        $timer.Start()
    }
})

$timer.add_Tick({
    if ($watched.HasExited) {
        # Stop Whisper ends the server with code -1. Anything else is a failure.
        if ($launcher -and $launcher.ExitCode -ne -1) {
            Close-Tray "The server stopped by itself. End of the log:`n`n$(Get-LogEnd)"
        } else {
            Close-Tray
        }
        return
    }
    if ($state.Ready) { return }

    if (Test-Ready) {
        $state.Ready = $true
        Set-Status 'ready' $readyIcon
        $tray.ShowBalloonTip(3000, 'GlobalSTT', 'Speech-to-text is ready.', 'Info')
    } elseif (-not $state.Warned -and $state.Clock.Elapsed.TotalSeconds -ge 60) {
        $state.Warned = $true
        Show-Message "The server is not ready after 60 seconds. It may still be loading. End of the log:`n`n$(Get-LogEnd)" 'Warning'
    }
})

$timer.Start()
[Windows.Forms.Application]::Run()
$tray.Dispose()
