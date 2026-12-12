#Requires -Version 7.0
[CmdletBinding(DefaultParameterSetName='Launch')]
param(
    [ValidateRange(1, 600)][int]$SampleSeconds = 5,
    [ValidateRange(1, 1440)][int]$Count = 1,
    [Parameter(ParameterSetName='Attach', Mandatory)][ValidateRange(1, 2147483647)][int]$ProcessId,
    [Parameter(ParameterSetName='Launch')][string]$Exe = (Join-Path $PSScriptRoot '../src-tauri/target/x86_64-pc-windows-msvc/release/wtools.exe')
)
$ErrorActionPreference = 'Stop'

function Get-LauncherSample([int]$RootId) {
    $webviews = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -Property ProcessId,ParentProcessId
    $ids = [Collections.Generic.HashSet[int]]::new()
    $null = $ids.Add($RootId)
    do {
        $previous = $ids.Count
        foreach ($process in $webviews) {
            if ($ids.Contains($process.ParentProcessId)) { $null = $ids.Add($process.ProcessId) }
        }
    } while ($previous -ne $ids.Count)
    $processes = Get-Process -Id @($ids) -ErrorAction SilentlyContinue
    $hostProcess = Get-Process -Id $RootId
    $webViewCpu = @{}
    foreach ($process in $processes) {
        if ($process.Id -ne $RootId -and $null -ne $process.CPU) {
            $webViewCpu[$process.Id] = $process.CPU
        }
    }
    [pscustomobject]@{
        Time = [Diagnostics.Stopwatch]::GetTimestamp()
        CpuSeconds = $hostProcess.CPU
        WebViewCpu = $webViewCpu
        HostPrivateMiB = [math]::Round($hostProcess.PrivateMemorySize64 / 1MB, 1)
        WebViewProcesses = @($processes).Count - 1
        TotalPrivateMiB = [math]::Round(($processes | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB, 1)
    }
}

$startup = $null
if ($PSCmdlet.ParameterSetName -eq 'Attach') {
    $app = Get-Process -Id $ProcessId
    if ($app.ProcessName -notin 'wtools', 'wtools-smoke') { throw 'Select a WTools process.' }
} else {
    if (Get-Process -Name wtools -ErrorAction SilentlyContinue) {
        throw 'Use -ProcessId to sample the existing WTools instance, or exit it before measuring startup.'
    }
    $token = [Guid]::NewGuid().ToString('N')
    $ready = [Threading.EventWaitHandle]::new($false, 'ManualReset', "Local\WTools-Started-$token")
    try {
        $info = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $exe).Path, '--background')
        $info.UseShellExecute = $false
        $info.WindowStyle = 'Hidden'
        $info.Environment['WTOOLS_UPDATE_TOKEN'] = $token
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $app = [Diagnostics.Process]::Start($info)
        if (!$ready.WaitOne(45000)) { throw 'No initial search confirmation within 45 seconds.' }
        $startup = $timer.ElapsedMilliseconds
    } finally {
        $ready.Dispose()
    }
    Start-Sleep -Seconds 3
}
$start = Get-LauncherSample $app.Id
for ($i = 0; $i -lt $Count; $i++) {
    Start-Sleep -Seconds $SampleSeconds
    if ($app.HasExited) { throw "WTools exited before the sample finished." }
    $end = Get-LauncherSample $app.Id
    $seconds = ($end.Time - $start.Time) / [Diagnostics.Stopwatch]::Frequency
    # Exited WebViews have no end sample, so this is a lower bound during process churn.
    $webViewSeconds = 0.0
    foreach ($id in $end.WebViewCpu.Keys) {
        $webViewSeconds += [math]::Max(0.0, $end.WebViewCpu[$id] - $start.WebViewCpu[$id])
    }
    [pscustomobject]@{
        ProcessId = $app.Id
        SampleTime = Get-Date -Format o
        TotalPrivateDeltaMiB = [math]::Round($end.TotalPrivateMiB - $start.TotalPrivateMiB, 1)
        WebViewCpuPercentOfOneCore = [math]::Round(100 * $webViewSeconds / $seconds, 2)
        TotalCpuPercentOfOneCore = [math]::Round(100 * ($end.CpuSeconds - $start.CpuSeconds + $webViewSeconds) / $seconds, 2)
        FirstSearchMs = $startup
        HostCpuPercentOfOneCore = [math]::Round(100 * ($end.CpuSeconds - $start.CpuSeconds) / $seconds, 2)
        HostPrivateMiB = $end.HostPrivateMiB
        WebViewProcesses = $end.WebViewProcesses
        TotalPrivateMiB = $end.TotalPrivateMiB
    }
    $start = $end
}
