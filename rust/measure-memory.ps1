# Samples a running bot's memory, for comparing the Bun and Rust versions.
#
#   .\rust\measure-memory.ps1 -Name bun        # the Bun bot (bun start)
#   .\rust\measure-memory.ps1 -Name gybe-bot   # the Rust bot
#
# Working set is what Task Manager shows by default and what Railway's graph is
# closest to; private bytes is memory the process has committed for itself.
param(
    [Parameter(Mandatory)] [string] $Name,
    [int] $Minutes = 10,
    [int] $IntervalSeconds = 5
)

$samples = @()
$end = (Get-Date).AddMinutes($Minutes)
while ((Get-Date) -lt $end) {
    $proc = Get-Process -Name $Name -ErrorAction SilentlyContinue | Sort-Object WorkingSet64 -Descending | Select-Object -First 1
    if (-not $proc) {
        Write-Host "No process named '$Name' is running."
        exit 1
    }
    $sample = [pscustomobject]@{
        WorkingSetMB = [math]::Round($proc.WorkingSet64 / 1MB, 1)
        PrivateMB    = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1)
        PeakMB       = [math]::Round($proc.PeakWorkingSet64 / 1MB, 1)
        Threads      = $proc.Threads.Count
    }
    $samples += $sample
    Write-Host ("{0:HH:mm:ss}  working set {1,7} MB   private {2,7} MB   peak {3,7} MB   threads {4}" -f (Get-Date), $sample.WorkingSetMB, $sample.PrivateMB, $sample.PeakMB, $sample.Threads)
    Start-Sleep -Seconds $IntervalSeconds
}

$ws = $samples | Measure-Object WorkingSetMB -Average -Minimum -Maximum
$pv = $samples | Measure-Object PrivateMB -Average -Minimum -Maximum
Write-Host ""
Write-Host ("{0}: {1} samples" -f $Name, $samples.Count)
Write-Host ("  working set  min {0:N1}  avg {1:N1}  max {2:N1} MB" -f $ws.Minimum, $ws.Average, $ws.Maximum)
Write-Host ("  private      min {0:N1}  avg {1:N1}  max {2:N1} MB" -f $pv.Minimum, $pv.Average, $pv.Maximum)
Write-Host ("  peak working set {0:N1} MB" -f $samples[-1].PeakMB)
