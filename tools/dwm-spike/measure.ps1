<#
.SYNOPSIS
  M0 spike 3: samples GPU 3D-engine utilisation of dwm.exe and the spike
  process for one mode, and converts it to GPU milliseconds per frame.

.EXAMPLE
  ./tools/dwm-spike/measure.ps1 -Mode canvas
  ./tools/dwm-spike/measure.ps1 -Mode windows -Stress
  ./tools/dwm-spike/measure.ps1 -Mode none     # baseline, no overlay

.NOTES
  Utilisation counters are a proxy for GPU time: busy % x frame interval.
  Confirm a borderline result with PIX or GPUView (NFR-04 names both).
#>
param(
    [ValidateSet('none', 'canvas', 'windows')] [string] $Mode = 'canvas',
    [switch] $Stress,
    [int] $Preset = 0,
    [int] $Seconds = 20,
    [int] $Warmup = 5,
    [string] $Exe = (Join-Path $PSScriptRoot '..\..\target\release\dwm-spike.exe')
)

$ErrorActionPreference = 'Stop'

function Get-EngineBusy([int[]] $Pids) {
    # Sum of 3D-engine utilisation over every adapter instance of these pids.
    $samples = (Get-Counter '\GPU Engine(*engtype_3D)\Utilization Percentage').CounterSamples
    $result = @{}
    foreach ($procId in $Pids) {
        $result[$procId] = ($samples | Where-Object { $_.InstanceName -like "pid_$($procId)_*" } |
            Measure-Object -Property CookedValue -Sum).Sum
    }
    $result
}

$refresh = (Get-CimInstance Win32_VideoController | Where-Object CurrentRefreshRate |
    Select-Object -First 1).CurrentRefreshRate
if (-not $refresh) { $refresh = 60 }
$frameMs = 1000.0 / $refresh
$gpu = (Get-CimInstance Win32_VideoController | Select-Object -First 1).Name
$res = Get-CimInstance Win32_VideoController | Select-Object -First 1 |
    ForEach-Object { "$($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)" }

$dwm = (Get-Process dwm | Select-Object -First 1).Id
$spike = $null
$log = $null
if ($Mode -ne 'none') {
    $spikeArgs = @($Mode, '--preset', $Preset)
    if ($Stress) { $spikeArgs += '--stress' }
    $log = [System.IO.Path]::GetTempFileName()
    $spike = Start-Process -FilePath $Exe -ArgumentList $spikeArgs -PassThru -WindowStyle Hidden -RedirectStandardOutput $log
    Start-Sleep -Seconds $Warmup
}

$pids = @($dwm)
if ($spike) { $pids += $spike.Id }
$dwmBusy = @(); $spikeBusy = @()
try {
    for ($i = 0; $i -lt $Seconds; $i++) {
        $busy = Get-EngineBusy $pids
        $dwmBusy += [double] $busy[$dwm]
        if ($spike) { $spikeBusy += [double] $busy[$spike.Id] }
        Start-Sleep -Milliseconds 1000
    }
} finally {
    if ($spike -and -not $spike.HasExited) { Stop-Process -Id $spike.Id -Force }
}

function Summarise([double[]] $values) {
    if (-not $values -or $values.Count -eq 0) { return [pscustomobject]@{ Mean = 0.0; Max = 0.0 } }
    $stats = $values | Measure-Object -Average -Maximum
    [pscustomobject]@{ Mean = $stats.Average; Max = $stats.Maximum }
}

$d = Summarise $dwmBusy
$s = Summarise $spikeBusy
$fps = $null
if ($log) {
    Start-Sleep -Milliseconds 300
    $rates = Select-String -Path $log -Pattern "fps=([0-9.]+)" | ForEach-Object { [double] $_.Matches[0].Groups[1].Value }
    if ($rates) { $fps = ($rates | Measure-Object -Average).Average }
    Remove-Item $log -ErrorAction SilentlyContinue
}
[pscustomobject]@{
    Mode           = if ($Stress) { "$Mode (stress)" } else { $Mode }
    Gpu            = $gpu
    Resolution     = $res
    RefreshHz      = $refresh
    DwmBusyPct     = [math]::Round($d.Mean, 2)
    DwmBusyMaxPct  = [math]::Round($d.Max, 2)
    DwmMsPerFrame  = [math]::Round($d.Mean / 100 * $frameMs, 3)
    AppBusyPct     = [math]::Round($s.Mean, 2)
    AppFps         = if ($fps) { [math]::Round($fps, 1) } else { $null }
    AppMsPerFrame  = if ($fps) { [math]::Round($s.Mean / 100 * 1000 / $fps, 3) } else { $null }
}
