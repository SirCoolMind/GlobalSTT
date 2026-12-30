# Runs the local speech-to-text server with an icon near the clock. See README.md.
# Start it with start.bat, which hides the PowerShell window.

$Root   = $PSScriptRoot
$Log    = Join-Path $Root 'server.log'
$Port   = 8178
$Health = "http://127.0.0.1:$Port/health"

$Exe    = Join-Path $Root 'tinyasr-server\target\release\globalstt-server.exe'

# The menu names and the model ids of the two engines. The server runs one at a time.
$Default = 'TinyASR'
$Engines = [ordered]@{ TinyASR = 'tinyasr'; Whisper = 'whisper-large-v3-turbo' }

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
    Get-Process -Name 'globalstt-server' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Select-Object -First 1
}

# Gives the reason why the server cannot start, or nothing.
function Get-Problem {
    if (-not (Test-Path -LiteralPath $Exe)) { return "Missing file: $Exe`n`nREADME.md tells how to build it." }
    $listener = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($listener) {
        $owner = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
        return "Port $Port is already used by $($owner.ProcessName) (process $($listener.OwningProcess)). The server was not started."
    }
}

function Start-Server {
    # cmd.exe only joins normal output and errors into one log file. It closes when the server stops.
    $process = Start-Process -FilePath $env:ComSpec -ArgumentList "/d /c `"`"$Exe`" --root `"$Root`" --model $($Engines[$Default]) --port $Port > `"$Log`" 2>&1`"" `
        -WorkingDirectory $Root -WindowStyle Hidden -PassThru
    [void]$process.Handle   # keeps the exit code readable later
    return $process
}

# Gives the status and the engine, for example 'ok' and 'TinyASR', or nothing if the server does not answer.
function Get-Health {
    try {
        $request = [Net.WebRequest]::Create($Health)
        $request.Proxy = $null
        $request.Timeout = 500
        try { $response = $request.GetResponse() }
        catch [Net.WebException] { $response = $_.Exception.Response }   # 503 while an engine starts
        $reader = New-Object IO.StreamReader $response.GetResponseStream()
        $answer = $reader.ReadToEnd() | ConvertFrom-Json
        $reader.Dispose()
        return @{ Status = $answer.status; Engine = @($Engines.Keys | Where-Object { $Engines[$_] -eq $answer.model })[0] }
    } catch { }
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

function Set-Status([string]$Engine, [string]$Status) {
    if ($Engine -eq $state.Engine -and $Status -eq $state.Status) { return }
    $state.Engine = $Engine
    $state.Status = $Status
    $tray.Text = "GlobalSTT - $Engine $Status"
    $statusItem.Text = $tray.Text
    foreach ($name in $Engines.Keys) { $engineItems[$name].Checked = $name -eq $Engine }
    if ($Status -eq 'ready') {
        $tray.Icon = $readyIcon
        $tray.ShowBalloonTip(3000, 'GlobalSTT', "Speech-to-text is ready ($Engine).", 'Info')
    } else {
        $tray.Icon = $busyIcon
    }
}

function Stop-Server {
    & (Join-Path $Root 'stop.ps1') | Out-Null
    if ($LASTEXITCODE -eq 0) { return $true }
    Show-Message 'The server could not be stopped. Try again, or end it in Task Manager.'
    return $false
}

# Asks the server to change the engine. curl.exe waits for it in the background, so the menu keeps working.
function Switch-Engine([string]$Name) {
    if ($Name -eq $state.Engine -or $state.Change) { return }
    $state.Change = Start-Process -FilePath curl.exe -WindowStyle Hidden -PassThru `
        -ArgumentList "--silent --fail --noproxy * --max-time 90 --output NUL --request POST http://127.0.0.1:$Port/v1/models/$($Engines[$Name])/load"
    [void]$state.Change.Handle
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
    $problem = Get-Problem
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
# Launched: this script started the server, so its exit code is known.
$state = @{ Launched = -not $running; Warned = $false; Clock = [Diagnostics.Stopwatch]::StartNew() }
$state.Process = if ($running) { $running } else { Start-Server }
Set-Status $Default 'starting'
$tray.Visible = $true

$timer = New-Object Windows.Forms.Timer
$timer.Interval = 500

$logItem.add_Click({ Start-Process notepad.exe -ArgumentList "`"$Log`"" })

$exitItem.add_Click({
    $timer.Stop()
    if (Stop-Server) { Close-Tray } else { $timer.Start() }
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
    if ($state.Change -and $state.Change.HasExited) {
        $failed = $state.Change.ExitCode -ne 0
        $state.Change = $null
        if ($failed) { Show-Message "The engine could not be changed. End of the log:`n`n$(Get-LogEnd)" 'Warning' }
    }

    # An app can also change the engine, so the icon always follows what the server says.
    $now = Get-Health
    if ($now.Engine) {
        $state.Warned = $true
        Set-Status $now.Engine $(if ($now.Status -eq 'ok') { 'ready' } else { $now.Status })
    } elseif (-not $state.Warned -and $state.Clock.Elapsed.TotalSeconds -ge 60) {
        $state.Warned = $true
        Show-Message "The server is not ready after 60 seconds. It may still be loading. End of the log:`n`n$(Get-LogEnd)" 'Warning'
    }
})

$timer.Start()
[Windows.Forms.Application]::Run()
$tray.Dispose()
