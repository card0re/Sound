# Быстрый замер: запускает release-сборку, ждёт N секунд, печатает память и CPU.
param([int]$Seconds = 20, [string]$Exe = ".\target\release\sound.exe", [string]$AppArgs = "")
$p = if ($AppArgs) { Start-Process -FilePath $Exe -ArgumentList $AppArgs -PassThru } else { Start-Process -FilePath $Exe -PassThru }
Start-Sleep -Seconds ([math]::Max(1, $Seconds - 10))
$p.Refresh(); $cpu0 = $p.TotalProcessorTime.TotalSeconds
Start-Sleep -Seconds 10
$p.Refresh(); $cpu1 = $p.TotalProcessorTime.TotalSeconds
"private={0:N1} MB  working_set={1:N1} MB  cpu_last_10s={2:N2} s  alive={3}" -f ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB), ($cpu1-$cpu0), (-not $p.HasExited)
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
