<#
.SYNOPSIS
  Brings an upstream update all the way in: sync, check and build, secrets
  check, push, and a new .ipa on the AltStore source when the iPad side
  changed.
.DESCRIPTION
  1. sync-upstream.ps1: merges -Ref into main and rebases every feature/*
     branch onto it. Stops on a conflict (that one needs Claude Code).
  2. check-host.ps1 -Build on -IpaRef: fmt, clippy, tests, release build.
  3. check-secrets.ps1 for each branch, then pushes main and the feature
     branches (--force-with-lease, as fork/upstream-sync.md asks).
  4. get-ipa.ps1 -Publish on -IpaRef when upstream changed ios/ or proto/:
     AltStore on the iPad then offers the new app as an update.
  Stops at the first step that fails and says which; nothing after it runs.
  EternalMonitor must not be running: the build replaces its exe, and the
  tests start hosts that turn the shared virtual display off.
  The host's Update now runs this with -AfterHostExits -RestartHost: it
  waits for the host to quit, and starts it again once the build is done,
  or wherever it stops (the old exe stays when a step fails).
  A -Ref tag upstream does not have yet falls back to upstream/main.
  -NoPush stops after the checks; -NoIpa skips the .ipa.
.EXAMPLE
  pwsh fork/scripts/update.ps1
  pwsh fork/scripts/update.ps1 -Ref v0.3.8
  pwsh fork/scripts/update.ps1 -NoPush
#>
param(
    [string]$Ref = 'upstream/main',
    [string]$IpaRef = 'feature/palm-rejection',
    [switch]$NoPush,
    [switch]$NoIpa,
    [switch]$AfterHostExits,
    [switch]$RestartHost
)
. "$PSScriptRoot/_common.ps1"
Start-Log 'update'
Set-Location $RepoRoot
$HostExe = Join-Path $RepoRoot 'target\release\eternal-host.exe'
$script:restarted = -not $RestartHost

# Runs another fork script, keeps its output in this log and returns its last
# lines. Those scripts exit 1 on failure (see Fail in _common.ps1).
function Invoke-Step([string]$Name, [string]$Script, [string[]]$StepArgs) {
    Write-Host "== $Name"
    Write-Log "== $Name"
    $out = [System.Collections.Generic.List[string]]::new()
    & pwsh -NoProfile -File (Join-Path $PSScriptRoot $Script) @StepArgs *>&1 |
        ForEach-Object { Write-Log "$_"; $out.Add("$_") }
    if ($LASTEXITCODE -eq 1) {
        Fail "$Name で止まりました。`n$(($out | Select-Object -Last 40) -join "`n")"
    }
    $out
}

function Start-HostAgain {
    if ($script:restarted) { return }
    $script:restarted = $true
    if (Test-Path $HostExe) {
        Start-Process $HostExe -WorkingDirectory (Split-Path $HostExe)
        Write-Host 'EternalMonitor を起動し直しました。'
    } else {
        Write-Host "EternalMonitor を起動できません（$HostExe がありません）。" -ForegroundColor Red
    }
}

try {
    if ($AfterHostExits) {
        $deadline = (Get-Date).AddSeconds(60)
        while ((Get-Process eternal-host -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 500
        }
    }
    if (Get-Process eternal-host -ErrorAction SilentlyContinue) {
        $script:restarted = $true  # still running: nothing to start again
        Fail 'EternalMonitor（ホスト）が動いています。終了してから実行してください（ビルドが exe を置き換えられず、テストが拡張画面を消すため）。'
    }

    Invoke-Checked 'git' @('fetch', 'upstream', '--tags', '--quiet') | Out-Null
    $notes = @()
    if ((Invoke-Logged 'git' @('rev-parse', '--verify', '--quiet', "$Ref^{commit}")).Code -ne 0) {
        $notes += "$Ref は本家にまだないので、upstream/main を取り込みました。"
        $Ref = 'upstream/main'
    }

    $before = Invoke-Checked 'git' @('rev-parse', 'main')
    $sync = Invoke-Step '本家の取り込み' 'sync-upstream.ps1' @('-Ref', $Ref)
    $after = Invoke-Checked 'git' @('rev-parse', 'main')
    if ($before -eq $after) {
        Write-Summary (@('本家に新しい変更はありません。何もしていません。') + $notes)
        exit 0
    }
    $report = @($sync | Where-Object { $_ -match '^本家の新しいコミット|^  .*ファイル変更' }) + $notes
    $appChanged = [bool](Invoke-Checked 'git' @('diff', '--name-only', $before, $after, '--', 'ios', 'proto'))

    Invoke-Checked 'git' @('switch', '--quiet', $IpaRef) | Out-Null
    $check = Invoke-Step "$IpaRef の点検とビルド" 'check-host.ps1' @('-Build')
    $report += @($check | Where-Object { $_ -match '^(fmt|clippy|test|build):' })
    Start-HostAgain

    if ($NoPush) {
        $report += 'push はしていません（-NoPush）。'
    } else {
        $branches = @('main') + @((Invoke-Checked 'git' @('for-each-ref', '--format=%(refname:short)', 'refs/heads/feature/')) -split "`n" | Where-Object { $_ })
        foreach ($b in $branches) {
            $remote = if ((Invoke-Logged 'git' @('rev-parse', '--verify', '--quiet', "origin/$b")).Code -eq 0) { "origin/$b" } else { 'origin/main' }
            Invoke-Step "$b の秘密情報チェック" 'check-secrets.ps1' @('-Range', "$remote..$b") | Out-Null
        }
        foreach ($b in $branches) {
            $pushArgs = if ($b -eq 'main') { @('push', '--quiet', 'origin', 'main') } else { @('push', '--quiet', '--force-with-lease', 'origin', $b) }
            Invoke-Checked 'git' $pushArgs | Out-Null
        }
        $report += "push しました: $($branches -join ', ')"
    }

    if ($NoIpa) {
        $report += 'iPad アプリ: 省略（-NoIpa）'
    } elseif (-not $appChanged) {
        $report += 'iPad アプリ: 本家は iPad アプリと通信形式を変えていないので、作り直していません。'
    } elseif ($NoPush) {
        $report += "iPad アプリ: iPad 側が変わりましたが、push していないので作っていません。push してから pwsh fork/scripts/get-ipa.ps1 -Ref $IpaRef -Publish"
    } else {
        $ipa = Invoke-Step 'iPad アプリのビルドと AltStore への公開' 'get-ipa.ps1' @('-Ref', $IpaRef, '-Publish')
        $report += @($ipa | Select-Object -Last 3)
        $report += 'iPad アプリ: AltStore の「My Apps」で更新してください。'
    }

    $report += '次: iPad で実際に描いて確かめる。'
    Write-Summary $report
} finally {
    Start-HostAgain
    # Started by the host's Update now in its own window: keep it open.
    if ($AfterHostExits) { Read-Host 'Enter で閉じます' | Out-Null }
}
exit 0
