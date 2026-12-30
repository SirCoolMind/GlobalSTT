# Runs the local speech-to-text server with an icon near the clock. See README.md.
# Start it with start.bat, which hides the PowerShell window.

$Root   = $PSScriptRoot
$Log    = Join-Path $Root 'server.log'
$Port   = 8178
$Health = "http://127.0.0.1:$Port/health"

# Both engines use the same address and the same format, so apps need no change when you switch.
$Default = 'TinyASR'
$Engines = [ordered]@{
    TinyASR = @{
        Exe       = Join-Path $Root 'tinyasr-server\target\release\tinyasr-server.exe'
        Models    = @('en-es-it-pt.tzf', 'id-ms.tzf', 'ko.tzf', 'silero_vad.onnx', 'tinylid.bin' | ForEach-Object { Join-Path $Root "models\tinyasr\$_" })
        Arguments = "--models `"$(Join-Path $Root 'models\tinyasr')`" --port $Port"
    }
    Whisper = @{
        Exe       = Join-Path $Root 'bin\whisper-server.exe'
        Models    = @('ggml-large-v3-turbo-q5_0.bin', 'ggml-silero-v6.2.0.bin' | ForEach-Object { Join-Path $Root "models\$_" })
        # --vad finds the speech first, so silence gives no text.
        # The server wraps lines after 60 characters, also in the middle of a word. --max-len and --split-on-word prevent it.
        Arguments = "-m `"$(Join-Path $Root 'models\ggml-large-v3-turbo-q5_0.bin')`" -l auto --max-len 2000 --split-on-word --vad --vad-model `"$(Join-Path $Root 'models\ggml-silero-v6.2.0.bin')`" --host 127.0.0.1 --port $Port --inference-path /v1/audio/transcriptions"
        # whisper.cpp v1.9.2 crashes when the first recording has no speech and the request asks for verbose_json.
        # One recording with speech prevents it.
        WarmUp    = Join-Path $Root 'warmup.wav'
    }
}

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

# Gives the name and the process of the engine that runs, or nothing.
function Get-OurServer {
    foreach ($name in $Engines.Keys) {
        $process = Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($Engines[$name].Exe)) -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $Engines[$name].Exe } | Select-Object -First 1
        if ($process) { return @{ Name = $name; Process = $process } }
    }
}

# Gives the reason why an engine cannot start, or nothing.
function Get-Problem([string]$Name) {
    foreach ($file in @($Engines[$Name].Exe) + $Engines[$Name].Models + @($Engines[$Name].WarmUp)) {
        if ($file -and -not (Test-Path -LiteralPath $file)) { return "$Name cannot start. Missing file: $file" }
    }
    $listener = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($listener) {
        $owner = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
        return "Port $Port is already used by $($owner.ProcessName) (process $($listener.OwningProcess)). The server was not started."
    }
}

function Start-Engine([string]$Name) {
    $engine = $Engines[$Name]
    # cmd.exe only joins normal output and errors into one log file. It closes when the server stops.
    $process = Start-Process -FilePath $env:ComSpec -ArgumentList "/d /c `"`"$($engine.Exe)`" $($engine.Arguments) > `"$Log`" 2>&1`"" `
        -WorkingDirectory (Split-Path $engine.Exe) -WindowStyle Hidden -PassThru
    [void]$process.Handle   # keeps the exit code readable later
    return $process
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
    $tray.Text = "GlobalSTT - $($state.Engine) $Text"
    $statusItem.Text = $tray.Text
    foreach ($name in $Engines.Keys) { $engineItems[$name].Checked = $name -eq $state.Engine }
    $tray.Icon = $Icon
}

# Starts to watch an engine. Launched: this script started it, so its exit code is known.
function Watch-Engine([string]$Name, $Process, [bool]$Launched) {
    $state.Engine = $Name; $state.Process = $Process; $state.Launched = $Launched
    $state.Ready = $false; $state.Warned = $false; $state.Clock = [Diagnostics.Stopwatch]::StartNew()
    Set-Status 'starting' $busyIcon
}

function Stop-Engine {
    & (Join-Path $Root 'stop.ps1') | Out-Null
    if ($LASTEXITCODE -eq 0) { return $true }
    Show-Message 'The server could not be stopped. Try again, or end it in Task Manager.'
    return $false
}

function Switch-Engine([string]$Name) {
    if ($Name -eq $state.Engine) { return }
    $timer.Stop()
    if (Stop-Engine) {
        # The old engine keeps the log file and the port for a moment after it stops.
        [void]$state.Process.WaitForExit(10000)
        $wait = [Diagnostics.Stopwatch]::StartNew()
        do {
            $problem = Get-Problem $Name
            if ($problem) { Start-Sleep -Milliseconds 200 }
        } while ($problem -and $wait.Elapsed.TotalSeconds -lt 5)
        if ($problem) {
            Close-Tray $problem
            return
        }
        Watch-Engine $Name (Start-Engine $Name) $true
    }
    $timer.Start()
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

# If a server already runs without an icon, use it. Do not start a second one.
$running = Get-OurServer
if (-not $running) {
    $problem = Get-Problem $Default
    if ($problem) {
        Unlock-Start
        Show-Message $problem
        exit 1
    }
}

$busyIcon  = New-MicIcon '#C77700'
$readyIcon = New-MicIcon '#1A7F37'

$menu = New-Object Windows.Forms.ContextMenuStrip
$statusItem = $menu.Items.Add('GlobalSTT')
$statusItem.Enabled = $false
[void]$menu.Items.Add('-')
$engineItems = @{}
foreach ($name in $Engines.Keys) {
    $engineItems[$name] = $menu.Items.Add("Use $name")
    $engineItems[$name].Tag = $name
    $engineItems[$name].add_Click({ Switch-Engine $this.Tag })
}
[void]$menu.Items.Add('-')
$logItem  = $menu.Items.Add('Open log')
$exitItem = $menu.Items.Add('Exit GlobalSTT')

$tray = New-Object Windows.Forms.NotifyIcon
$tray.ContextMenuStrip = $menu
$state = @{}
if ($running) { Watch-Engine $running.Name $running.Process $false } else { Watch-Engine $Default (Start-Engine $Default) $true }
$tray.Visible = $true

$timer = New-Object Windows.Forms.Timer
$timer.Interval = 500

$logItem.add_Click({ Start-Process notepad.exe -ArgumentList "`"$Log`"" })

$exitItem.add_Click({
    $timer.Stop()
    if (Stop-Engine) { Close-Tray } else { $timer.Start() }
})

$timer.add_Tick({
    if ($state.Process.HasExited) {
        # stop.ps1 ends the server with code -1. Anything else is a failure.
        if ($state.Launched -and $state.Process.ExitCode -ne -1) {
            Close-Tray "The server stopped by itself. End of the log:`n`n$(Get-LogEnd)"
        } else {
            Close-Tray
        }
        return
    }
    if ($state.Ready) { return }

    if (Test-Ready) {
        $warmUp = $Engines[$state.Engine].WarmUp
        if ($warmUp) { & curl.exe --silent --noproxy '*' --max-time 30 --output NUL --form "file=@$warmUp" "http://127.0.0.1:$Port/v1/audio/transcriptions" }
        $state.Ready = $true
        Set-Status 'ready' $readyIcon
        $tray.ShowBalloonTip(3000, 'GlobalSTT', "Speech-to-text is ready ($($state.Engine)).", 'Info')
    } elseif (-not $state.Warned -and $state.Clock.Elapsed.TotalSeconds -ge 60) {
        $state.Warned = $true
        Show-Message "The server is not ready after 60 seconds. It may still be loading. End of the log:`n`n$(Get-LogEnd)" 'Warning'
    }
})

$timer.Start()
[Windows.Forms.Application]::Run()
$tray.Dispose()
