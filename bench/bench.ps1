# Benchmark: samples memory and CPU of a whole process tree once per second.
#
#   Sound:        .\bench\bench.ps1 -App sound -Minutes 10
#   Official app: start the official SoundCloud app, start playing your likes, then
#                 .\bench\bench.ps1 -App official -Minutes 10
#
# The official app is a web app hosted by Microsoft Edge / WebView2, so it runs as many
# processes: the script finds the window titled "*SoundCloud*" and sums its whole process tree.
# Close other Edge windows first, otherwise they share processes and inflate the numbers.
param(
    [ValidateSet("sound", "official")] [string]$App = "sound",
    [double]$Minutes = 10,
    [string]$Exe = ".\target\release\sound.exe",
    [string]$AppArgs = "--autoplay likes",
    [string]$WindowTitle = "SoundCloud",
    [string]$Out = ""
)

$ErrorActionPreference = "Stop"
# точка как десятичный разделитель — иначе CSV ломается на русской локали
[System.Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture

function Get-Tree([int]$rootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($rootId)
    do {
        $added = $false
        foreach ($p in $all) {
            if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true }
        }
    } while ($added)
    Get-Process -Id ([int[]]$ids) -ErrorAction SilentlyContinue
}

$coldStartMs = $null
if ($App -eq "sound") {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $root = Start-Process -FilePath $Exe -ArgumentList $AppArgs -PassThru
    while ($root.MainWindowHandle -eq 0 -and $sw.ElapsedMilliseconds -lt 30000) { Start-Sleep -Milliseconds 20; $root.Refresh() }
    $coldStartMs = $sw.ElapsedMilliseconds
    Start-Sleep -Seconds 10 # дать загрузиться лайкам и начать играть
} else {
    $root = Get-Process | Where-Object { $_.MainWindowTitle -like "*$WindowTitle*" -and $_.ProcessName -ne "sound" } | Select-Object -First 1
    if (-not $root) { throw "No window titled '*$WindowTitle*' found. Start the official app first." }
}

if (-not $Out) { $Out = "bench\results\$App-$(Get-Date -Format yyyyMMdd-HHmmss).csv" }
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
# строки копим в памяти и пишем один раз: файл в процессе замера может держать антивирус или индексатор
$csv = [System.Collections.Generic.List[string]]::new()
$csv.Add("seconds,processes,private_mb,working_set_mb,cpu_pct_one_core")

$samples = @()
$procCount = 0
$prevCpu = $null
$prevTime = $null
$sw = [Diagnostics.Stopwatch]::StartNew()
while ($sw.Elapsed.TotalMinutes -lt $Minutes) {
    $tree = Get-Tree $root.Id
    $cpuSec = ($tree | ForEach-Object { $_.TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum
    $now = $sw.Elapsed.TotalSeconds
    $private = ($tree | Measure-Object -Property PrivateMemorySize64 -Sum).Sum / 1MB
    $ws = ($tree | Measure-Object -Property WorkingSet64 -Sum).Sum / 1MB
    $procCount = [math]::Max($procCount, @($tree).Count)
    if ($null -ne $prevCpu) {
        $pct = [math]::Max(0, ($cpuSec - $prevCpu) / ($now - $prevTime) * 100)
        $samples += [pscustomobject]@{ Private = $private; WS = $ws; Cpu = $pct }
        $csv.Add(("{0:F0},{1},{2:F1},{3:F1},{4:F2}" -f $now, @($tree).Count, $private, $ws, $pct))
    }
    $prevCpu = $cpuSec
    $prevTime = $now
    Start-Sleep -Seconds 1
}

if ($App -eq "sound") { Stop-Process -Id $root.Id -Force -ErrorAction SilentlyContinue }
$csv | Set-Content -Encoding utf8 $Out

$avg = { param($n) ($samples | Measure-Object -Property $n -Average).Average }
$max = { param($n) ($samples | Measure-Object -Property $n -Maximum).Maximum }
"| app | processes | private MB avg / peak | working set MB avg / peak | CPU % of one core avg |"
"|---|---|---|---|---|"
"| {0} | {1} | {2:N1} / {3:N1} | {4:N1} / {5:N1} | {6:N2} |" -f $App, $procCount, (& $avg "Private"), (& $max "Private"), (& $avg "WS"), (& $max "WS"), (& $avg "Cpu")
if ($coldStartMs) { "cold start to window: $coldStartMs ms" }
"samples: $($samples.Count), csv: $Out"
