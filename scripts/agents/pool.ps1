<#
.SYNOPSIS
  Keeps N DeepSeek workers busy on agent-ready issues until stopped.

.DESCRIPTION
  Each slot runs `worker.ps1 -Task issue` on one issue at a time. The next issue is the open
  `agent-ready` issue with no `in-progress` or `needs-user` label that this pool has not tried yet:
  client before games before research, size:S before size:M before unsized. size:L is skipped
  (it needs a plan first). After each run the pool removes merged worktrees (worker.ps1 -Cleanup).
  When nothing is left it checks again every 10 minutes, because workers file new issues.
  Stop it by creating IWBTG Collection\worktrees\logs\pool.stop (running workers finish first).
  Tried issues: worktrees\logs\pool-tried.txt. Log: worktrees\logs\pool.log.
  Progress: worktrees\logs\status.md (refreshed every 2 minutes by status.py).

.EXAMPLE
  scripts\agents\pool.ps1 -Workers 10 -Exclude (Get-Content ..\.rework\code-batch-ids.txt)
#>
param(
    [int]$Workers = 10,
    [string[]]$Repos = @('client', 'games', 'research'),
    [string[]]$Exclude = @(),
    [int]$CargoJobs = 2,
    [int]$TimeoutMinutes = 90
)
$ErrorActionPreference = 'Stop'
$Workspace = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$Logs = Join-Path $Workspace 'worktrees\logs'
New-Item -ItemType Directory -Force $Logs | Out-Null
$Stop = Join-Path $Logs 'pool.stop'
$TriedFile = Join-Path $Logs 'pool-tried.txt'
$PoolLog = Join-Path $Logs 'pool.log'
$GhRepo = @{ client = 'nugamus/iwbtg-collection'; research = 'nugamus/iwbtg-collection-research'; games = 'nugamus/iwbtg-collection-games' }
$Worker = Join-Path $PSScriptRoot 'worker.ps1'
# `-File` passes "1,2,3" as one string: split it.
$Exclude = @($Exclude | ForEach-Object { $_ -split '[,\s]+' } | Where-Object { $_ })
# Fewer rustc jobs per worker so many workers can build at once (does not change the fingerprint).
$env:CARGO_BUILD_JOBS = "$CargoJobs"

function Write-PoolLog($text) { "$(Get-Date -Format 'MM-dd HH:mm') $text" | Add-Content $PoolLog }

function Get-NextIssue($tried) {
    foreach ($repo in $Repos) {
        $list = gh issue list -R $GhRepo[$repo] --state open --label agent-ready --limit 300 --json number,labels | ConvertFrom-Json
        $ready = foreach ($i in $list) {
            $names = @($i.labels.name)
            if ($names -contains 'in-progress' -or $names -contains 'needs-user' -or $names -contains 'size:L') { continue }
            $key = "$repo-$($i.number)"
            if ($tried -contains $key -or ($repo -eq 'client' -and $Exclude -contains "$($i.number)")) { continue }
            # Another run (a batch or an earlier pool) already has a worktree for it.
            if (Test-Path (Join-Path $Workspace "worktrees\$key")) { continue }
            $rank = if ($names -contains 'size:S') { 0 } elseif ($names -contains 'size:M') { 1 } else { 2 }
            [pscustomobject]@{ Repo = $repo; Number = $i.number; Rank = $rank; Key = $key }
        }
        $next = $ready | Sort-Object Rank, Number | Select-Object -First 1
        if ($next) { return $next }
    }
    return $null
}

$tried = @(if (Test-Path $TriedFile) { Get-Content $TriedFile })
Write-PoolLog "pool start: $Workers workers, repos $($Repos -join ','), cargo jobs $CargoJobs"
$status = Join-Path $PSScriptRoot 'status.py'
$lastStatus = [datetime]::MinValue
while (-not (Test-Path $Stop)) {
    # Refresh worktrees\logs\status.md every 2 minutes.
    if (((Get-Date) - $lastStatus).TotalMinutes -ge 2) { python -I $status *> $null; $lastStatus = Get-Date }
    foreach ($done in @(Get-Job -Name 'pool-*' | Where-Object { $_.State -in 'Completed', 'Failed', 'Stopped' })) {
        # A job with no output gives no string: quote it, so `.Trim()` never runs on null (the
        # pool died on that once).
        $out = "$(Receive-Job $done 2>&1 | Out-String)".Trim()
        Write-PoolLog "finished $($done.Name): $($out -split "`n" | Select-String -Pattern '^\d' | Select-Object -Last 1)"
        Remove-Job $done
        $repo = $done.Name.Split('-')[1]
        try { & $Worker -Repo $repo -Cleanup *> $null } catch { Write-PoolLog "cleanup error: $_" }
    }
    if (@(Get-Job -Name 'pool-*' | Where-Object State -eq 'Running').Count -ge $Workers) { Start-Sleep -Seconds 30; continue }
    # A gh or network error must not end the pool (it stopped silently once): log it and retry.
    try { $next = Get-NextIssue $tried } catch { Write-PoolLog "error: $_"; Start-Sleep -Seconds 120; continue }
    if (-not $next) { Start-Sleep -Seconds 600; continue }
    $tried += $next.Key
    Add-Content $TriedFile $next.Key
    Write-PoolLog "start $($next.Key)"
    Start-Job -Name "pool-$($next.Key)" -ArgumentList $Worker, $next.Repo, $next.Number, $TimeoutMinutes -ScriptBlock {
        param($worker, $repo, $n, $timeout)
        & $worker -Repo $repo -Task issue -Issue $n -Parallel 1 -TimeoutMinutes $timeout 2>&1 | Out-String -Width 200
    } | Out-Null
    Start-Sleep -Seconds 20
}
Write-PoolLog 'pool.stop found: waiting for running workers'
Get-Job -Name 'pool-*' | Wait-Job | Out-Null
Write-PoolLog 'pool stopped'
