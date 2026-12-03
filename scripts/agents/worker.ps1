<#
.SYNOPSIS
  Runs Claude Code workers on GitHub issues through Ollama Cloud, several at a time.

.DESCRIPTION
  Each issue gets its own git worktree (IWBTG Collection\worktrees\<repo>-<n>) on branch
  issue-<n>-w from origin/main, and one headless `claude -p` run started by `ollama launch`.
  -Task rewrite only rewrites the issue body (no worktree, no code changes).
  Logs: IWBTG Collection\worktrees\logs\<repo>-<n>.json. A summary table prints at the end.
  Needs: the Ollama app signed in (cloud models), gh signed in, Claude Code installed.

.EXAMPLE
  scripts\agents\worker.ps1 -Issue 1390,1391 -Parallel 2
  scripts\agents\worker.ps1 -Repo research -Issue 282 -Task issue
  scripts\agents\worker.ps1 -Issue 1146,1151 -Task rewrite -Parallel 4
  scripts\agents\worker.ps1 -Cleanup
#>
param(
    [int[]]$Issue = @(),
    [ValidateSet('client', 'research', 'games')][string]$Repo = 'client',
    [ValidateSet('issue', 'rewrite')][string]$Task = 'issue',
    [string]$Model = 'deepseek-v4.1-flash:cloud',
    [int]$Parallel = 4,
    [int]$MaxTurns = 250,
    [int]$TimeoutMinutes = 90,
    [switch]$Cleanup
)
$ErrorActionPreference = 'Stop'
$Workspace = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
$RepoDir = Join-Path $Workspace $Repo
$GhRepo = @{ client = 'nugamus/iwbtg-collection'; research = 'nugamus/iwbtg-collection-research'; games = 'nugamus/iwbtg-collection-games' }[$Repo]
$Trees = Join-Path $Workspace 'worktrees'
$Logs = Join-Path $Trees 'logs'
New-Item -ItemType Directory -Force $Logs | Out-Null

if ($Cleanup) {
    # Remove worker worktrees whose branch is merged, or that have no commits and no changes of their own.
    git -C $RepoDir fetch -q origin
    foreach ($dir in Get-ChildItem $Trees -Directory -Filter "$Repo-*") {
        # Never touch a worktree a worker is still using: its log is empty until the run ends.
        $log = Join-Path $Logs "$($dir.Name).json"
        $prompt = "$log.prompt.md"
        $running = (Test-Path $prompt) -and -not ((Test-Path $log) -and (Get-Item $log).Length -gt 0) -and
            ((Get-Date) - (Get-Item $prompt).LastWriteTime).TotalMinutes -lt 180
        if ($running -or $dir.Name -like '*-read') { continue }
        $branch = git -C $dir.FullName branch --show-current
        $ahead = [int](git -C $dir.FullName rev-list --count "origin/main..HEAD")
        # Uncommitted work from a stopped run is kept for a resume run.
        $dirty = [bool](git -C $dir.FullName status --porcelain)
        $merged = (gh pr list -R $GhRepo --head $branch --state merged --json number --jq 'length') -as [int]
        if (($ahead -eq 0 -and -not $dirty) -or $merged -gt 0) {
            git -C $RepoDir worktree remove --force $dir.FullName
            Write-Host "removed $($dir.Name)"
        }
    }
    git -C $RepoDir worktree prune
    return
}
if ($Issue.Count -eq 0) { throw 'Give -Issue <numbers> (or -Cleanup).' }

ollama ps *> $null
if ($LASTEXITCODE -ne 0) { throw 'The Ollama server is not running: start the Ollama app (signed in).' }

$promptFile = if ($Task -eq 'rewrite') { 'REWRITE_PROMPT.md' } else { 'WORKER_PROMPT.md' }
$basePrompt = Get-Content -Raw (Join-Path $PSScriptRoot $promptFile)
git -C $RepoDir fetch -q origin

$jobs = foreach ($n in $Issue) {
    while (@(Get-Job -State Running).Count -ge $Parallel) { Start-Sleep -Seconds 5 }
    # Rewrites read a detached copy of the local checkout, so they never share its target/ or files.
    $dir = Join-Path $Trees "$Repo-read"
    if ($Task -eq 'rewrite' -and -not (Test-Path $dir)) {
        git -C $RepoDir worktree add -q --detach $dir HEAD
    }
    if ($Task -eq 'issue') {
        $dir = Join-Path $Trees "$Repo-$n"
        if (-not (Test-Path $dir)) {
            git -C $RepoDir worktree add -q -b "issue-$n-w" $dir origin/main
        }
    }
    $prompt = "$basePrompt`n`nRepository: $GhRepo. Issue: #$n."
    $log = Join-Path $Logs "$Repo-$n.json"
    Start-Job -Name "$Repo-$n" -ArgumentList $dir, $prompt, $log, $Model, $MaxTurns, $TimeoutMinutes -ScriptBlock {
        param($dir, $prompt, $log, $model, $maxTurns, $timeoutMinutes)
        Set-Location $dir
        $env:IWBTG_MUTE = '1'
        $start = Get-Date
        # The prompt goes in on stdin: `claude -p` with no prompt argument reads it from there.
        $promptFile = "$log.prompt.md"
        # Drop an earlier run's log first, so -Cleanup sees this run as running (empty log).
        Remove-Item -LiteralPath $log, "$log.err" -ErrorAction SilentlyContinue
        Set-Content -Path $promptFile -Value $prompt -Encoding utf8
        # No rust-analyzer per worker: each one holds 1-2 GB, and 10 workers exhausted 64 GB of RAM.
        $settings = Join-Path $using:PSScriptRoot 'worker-settings.json'
        $proc = Start-Process -FilePath 'ollama' -NoNewWindow -PassThru `
            -RedirectStandardInput $promptFile -RedirectStandardOutput $log -RedirectStandardError "$log.err" `
            -ArgumentList @('launch', 'claude', '--model', $model, '--yes', '--', '-p',
                '--output-format', 'json', '--max-turns', "$maxTurns", '--permission-mode', 'bypassPermissions',
                '--settings', "`"$settings`"")
        if (-not $proc.WaitForExit($timeoutMinutes * 60 * 1000)) { $proc.Kill($true); $timedOut = $true }
        [pscustomobject]@{ Minutes = [math]::Round(((Get-Date) - $start).TotalMinutes, 1); Exit = $proc.ExitCode; TimedOut = [bool]$timedOut }
    }
}
$null = $jobs | Wait-Job

$rows = foreach ($job in $jobs) {
    $r = Receive-Job $job
    $n = $job.Name.Split('-')[-1]
    $log = Join-Path $Logs "$($job.Name).json"
    # A killed run leaves an empty log, and Get-Content -Raw returns null for an empty file.
    $text = if (Test-Path $log) { [string](Get-Content -Raw $log) } else { '' }
    $json = $null
    $start = $text.IndexOf('{"')
    if ($start -ge 0) { try { $json = $text.Substring($start) | ConvertFrom-Json } catch {} }
    $result = if ($json -and $json.result -match 'RESULT:\s*(.+)') { $Matches[1].Trim() } else { '?' }
    [pscustomobject]@{
        Issue   = $n
        Minutes = $r.Minutes
        Turns   = $json.num_turns
        InTok   = $json.usage.input_tokens + $json.usage.cache_read_input_tokens
        OutTok  = $json.usage.output_tokens
        Result  = if ($r.TimedOut) { 'TIMEOUT' } else { $result }
    }
    Remove-Job $job
}
$rows | Format-Table -AutoSize
$rows | ConvertTo-Json | Set-Content (Join-Path $Logs ("summary-{0:yyyyMMdd-HHmmss}.json" -f (Get-Date)))
