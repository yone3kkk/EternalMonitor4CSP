<#
.SYNOPSIS
  Builds the unsigned .ipa on GitHub Actions and downloads it to fork/out/ipa.
.DESCRIPTION
  Default: reuses a queued or running build of -Ref if there is one, otherwise
  starts ipa-unsigned.yml on -Ref, waits for it and downloads the artifact.
  When GitHub never assigns a runner ("not acquired": the job ends without
  running a step), it starts the build again on the next image in -Runners,
  up to -Attempts builds in all.
  -Publish also puts the build on the AltStore source (a GitHub release),
  where AltStore on the iPad offers it as an update.
  -Latest skips building and downloads the newest successful build of -Ref.
  -RunId waits for and downloads a specific run (no retry).
  Exit code 1 on a failed or timed-out build; the run is left as it is.
.EXAMPLE
  pwsh fork/scripts/get-ipa.ps1
  pwsh fork/scripts/get-ipa.ps1 -Ref feature/palm-rejection
  pwsh fork/scripts/get-ipa.ps1 -Runners macos-15-intel
  pwsh fork/scripts/get-ipa.ps1 -Latest
#>
param(
    [string]$Ref = 'main',
    [switch]$Latest,
    # Also publish the build to the AltStore source (a GitHub release).
    [switch]$Publish,
    [long]$RunId = 0,
    [string[]]$Runners = @('macos-15', 'macos-15-intel', 'macos-26'),
    # A run with no runner costs nothing but ~15 minutes, so retry long enough
    # to cover a night of busy runners (about 6 hours with the delay below).
    [int]$Attempts = 20,
    [int]$RetryDelayMinutes = 3,
    [int]$TimeoutMinutes = 120,
    [int]$PollSeconds = 30
)
. "$PSScriptRoot/_common.ps1"
Start-Log 'get-ipa'
$Workflow = 'ipa-unsigned.yml'

function Get-Runs([string]$Status) {
    $a = @('run', 'list', '-R', $Repo, '-w', $Workflow, '-b', $Ref, '-L', '20',
        '--json', 'databaseId,status,conclusion,createdAt,url')
    if ($Status) { $a += @('-s', $Status) }
    @(Invoke-Checked 'gh' $a | ConvertFrom-Json)
}

function Start-Build([string]$Runner) {
    $since = (Get-Date).ToUniversalTime().AddSeconds(-5)
    Invoke-Checked 'gh' @('workflow', 'run', $Workflow, '--ref', $Ref, '-R', $Repo, '-f', "runner=$Runner", '-f', "publish=$(if ($Publish) { 'true' } else { 'false' })") | Out-Null
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Seconds 3
        $new = Get-Runs '' | Where-Object { ([datetime]$_.createdAt).ToUniversalTime() -ge $since } | Select-Object -Last 1
        if ($new) { Write-Host "ビルドを開始しました（$Runner）: $($new.url)"; return [long]$new.databaseId }
    }
    Fail 'ビルドを開始しましたが、実行 ID が見つかりません。Actions のページを確認してください。'
}

function Wait-Run([long]$Id) {
    $deadline = (Get-Date).AddMinutes($TimeoutMinutes)
    $last = ''
    while ($true) {
        $v = Invoke-Checked 'gh' @('run', 'view', "$Id", '-R', $Repo, '--json', 'status,conclusion,url') | ConvertFrom-Json
        if ($v.status -ne $last) { Write-Log "$(Get-Date -Format T) run $Id status=$($v.status)"; $last = $v.status }
        if ($v.status -eq 'completed') { return $v }
        if ((Get-Date) -gt $deadline) {
            Fail "$TimeoutMinutes 分待っても終わりません（状態: $($v.status)）。ビルドはそのまま残しています: $($v.url)`n後で pwsh fork/scripts/get-ipa.ps1 -RunId $Id で続きを取れます。"
        }
        Start-Sleep -Seconds $PollSeconds
    }
}

# True when no job got a runner: every job finished without running a step.
function Test-NotAcquired([long]$Id) {
    $jobs = @((Invoke-Checked 'gh' @('api', "repos/$Repo/actions/runs/$Id/jobs", '--jq', '.jobs[] | {conclusion, steps: (.steps | length)}')) -split "`n" |
        Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
    $jobs.Count -gt 0 -and -not ($jobs | Where-Object { $_.steps -gt 0 })
}

$history = @()
if ($RunId -ne 0 -or $Latest) {
    if ($RunId -eq 0) {
        $run = Get-Runs 'success' | Select-Object -First 1
        if (-not $run) { Fail "$Ref で成功したビルドがありません。-Latest を外して実行してください。" }
        $RunId = $run.databaseId
    }
    $v = Wait-Run $RunId
} else {
    # A build already running may not publish, so -Publish always starts one.
    $pending = if ($Publish) { $null } else { Get-Runs '' | Where-Object { $_.status -ne 'completed' } | Select-Object -First 1 }
    for ($n = 1; $n -le $Attempts; $n++) {
        if ($n -eq 1 -and $pending) {
            $RunId = $pending.databaseId
            $runner = '既存'
            Write-Host "実行中のビルドを待ちます: $($pending.url)"
        } else {
            $runner = $Runners[($n - 1) % $Runners.Count]
            $RunId = Start-Build $runner
        }
        $v = Wait-Run $RunId
        if ($v.conclusion -eq 'success') { $history += "run $RunId（$runner）: 成功"; break }
        if ($n -lt $Attempts -and (Test-NotAcquired $RunId)) {
            $history += "run $RunId（$runner）: マシンが割り当てられず"
            Write-Host "$(Get-Date -Format t) マシンが割り当てられませんでした。$RetryDelayMinutes 分後に別のマシンで再実行します（$n/$Attempts）。"
            Start-Sleep -Seconds ($RetryDelayMinutes * 60)
            continue
        }
        break
    }
}

if ($v.conclusion -ne 'success') {
    $detail = (Invoke-Logged 'gh' @('run', 'view', "$RunId", '-R', $Repo)).Output
    $failed = (Invoke-Logged 'gh' @('run', 'view', "$RunId", '-R', $Repo, '--log-failed')).Output
    if ($failed) { $failed = (($failed -split "`n") | Select-Object -Last 80) -join "`n" }
    Fail "ビルドが $($v.conclusion) で終わりました: $($v.url)`n$($history -join "`n")`n$detail`n$failed"
}

# Download. Artifacts are kept 14 days (retention-days in the workflow).
$arts = @((Invoke-Checked 'gh' @('api', "repos/$Repo/actions/runs/$RunId/artifacts", '--jq', '.artifacts[] | {name, expired}')) -split "`n" |
    Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
if (-not ($arts | Where-Object { -not $_.expired })) {
    Fail "run $RunId の .ipa は保存期間（14日）を過ぎて消えています。-Latest を外して新しくビルドしてください。"
}
$dest = Join-Path $OutDir "ipa/run-$RunId"
if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
New-Item -ItemType Directory -Force $dest | Out-Null
Invoke-Checked 'gh' @('run', 'download', "$RunId", '-R', $Repo, '-D', $dest) | Out-Null
$ipa = Get-ChildItem $dest -Recurse -Filter *.ipa | Select-Object -First 1
if (-not $ipa) { Fail "成果物に .ipa がありません: $dest" }
$sha = (Get-FileHash $ipa.FullName -Algorithm SHA256).Hash.ToLower()

Write-Summary (@($history) + @(
    "ビルド: run $RunId（$Ref）"
    ".ipa: $($ipa.FullName)"
    "sha256: $sha"
    "次: この .ipa を iPad に送り、AltStore の My Apps 左上「＋」から入れる"
))
