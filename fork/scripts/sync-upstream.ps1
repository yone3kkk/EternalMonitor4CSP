<#
.SYNOPSIS
  Brings upstream (sidebandstudio/EternalMonitor) into the fork. Never pushes.
.DESCRIPTION
  Follows fork/upstream-sync.md: fetch upstream, merge upstream/main into main,
  rebase each feature branch onto main, run the protocol tests, then check that
  upstream's workflows stay disabled. Stops on the first conflict and leaves
  it for you to resolve (rerere remembers the resolution next time).
  -DryRun only reports what upstream changed.
  -Ref picks what to bring in (default upstream/main). Upstream cuts releases
  on tags that main does not always contain yet, so pass a tag such as v0.3.7
  to bring in a release.
.EXAMPLE
  pwsh fork/scripts/sync-upstream.ps1 -DryRun
  pwsh fork/scripts/sync-upstream.ps1
  pwsh fork/scripts/sync-upstream.ps1 -Branches feature/palm-rejection
  pwsh fork/scripts/sync-upstream.ps1 -Ref v0.3.7
#>
param(
    [string[]]$Branches,
    [string]$Ref = 'upstream/main',
    [switch]$SkipTests,
    [switch]$DryRun
)
. "$PSScriptRoot/_common.ps1"
Start-Log 'sync-upstream'
Set-Location $RepoRoot

function Invoke-Git([string[]]$a) { Invoke-Checked 'git' $a }
function Get-Conflicts { (Invoke-Logged 'git' @('diff', '--name-only', '--diff-filter=U')).Output }

if (-not $DryRun -and (Invoke-Logged 'git' @('status', '--porcelain', '--untracked-files=no')).Output) {
    Fail "commit していない変更があります。commit か stash してから実行してください。`n$((Invoke-Logged 'git' @('status', '--short')).Output)"
}
Invoke-Git @('config', 'rerere.enabled', 'true') | Out-Null
$orig = Invoke-Git @('branch', '--show-current')
if (-not $Branches) {
    $Branches = @((Invoke-Git @('for-each-ref', '--format=%(refname:short)', 'refs/heads/feature/')) -split "`n" | Where-Object { $_ })
}

Invoke-Git @('fetch', 'upstream', '--quiet') | Out-Null
$count = [int](Invoke-Git @('rev-list', '--count', "main..$Ref"))
$files = @((Invoke-Git @('diff', '--name-only', 'main', $Ref)) -split "`n" | Where-Object { $_ })
# Fork-only files show up as "deleted" in this diff; they are not upstream changes.
$files = @($files | Where-Object { $_ -notmatch '^(CLAUDE\.md|fork/|\.github/workflows/ipa-unsigned\.yml)' })
$version = (Invoke-Logged 'git' @('describe', '--tags', '--abbrev=0', '--match', 'v*', $Ref)).Output

$report = @("本家の新しいコミット: $count 件$(if ($version) { "（最新タグ $version）" })")
$watch = [ordered]@{
    '指・ペンの入力（目玉機能の前提）' = '^ios/EternalMonitor/Input/'
    'iPad アプリ全体'                 = '^ios/'
    '通信形式（proto）'               = '^proto/'
    '本家のワークフロー'              = '^\.github/workflows/'
}
foreach ($k in $watch.Keys) {
    $n = @($files | Where-Object { $_ -match $watch[$k] }).Count
    if ($n) { $report += "  $k`: $n ファイル変更" }
}
$iosChanged = [bool]($files | Where-Object { $_ -match '^ios/' })

if ($DryRun -or $count -eq 0) {
    if ($count -eq 0) { $report += '取り込むものはありません。' }
    Write-Summary $report
    exit 0
}

# 1. main
Invoke-Git @('switch', '--quiet', 'main') | Out-Null
$ff = Invoke-Logged 'git' @('merge', '--ff-only', $Ref)
if ($ff.Code -ne 0) {
    $m = Invoke-Logged 'git' @('merge', '--no-ff', '--no-edit', '-m', "Merge upstream $version into fork main", $Ref)
    if ($m.Code -ne 0) {
        Fail "main への merge で衝突しました。解消して git commit するか、git merge --abort で取り消してください。`n衝突したファイル:`n$(Get-Conflicts)"
    }
}
$report += 'main: 本家を取り込みました'

function Test-Proto([string]$Where) {
    if ($SkipTests) { return }
    $t = Invoke-Logged 'cargo' @('test', '-p', 'eternal-wire', '--locked', '--quiet')
    if ($t.Code -ne 0) {
        Fail "$Where で eternal-wire のテストが失敗しました。`n$((($t.Output -split "`n") | Select-Object -Last 60) -join "`n")"
    }
}
Test-Proto 'main'

# 2. feature branches
foreach ($b in $Branches) {
    Invoke-Git @('switch', '--quiet', $b) | Out-Null
    $r = Invoke-Logged 'git' @('rebase', 'main')
    if ($r.Code -ne 0) {
        Fail "$b の rebase で衝突しました。解消して git rebase --continue するか、git rebase --abort で取り消してください。`n衝突したファイル:`n$(Get-Conflicts)"
    }
    Test-Proto $b
    $report += "$b`: main の上に積み直しました"
}
if ($orig) { Invoke-Git @('switch', '--quiet', $orig) | Out-Null }
$report += if ($SkipTests) { 'テスト: 省略' } else { 'テスト: eternal-wire 合格（ホスト全体の cargo test は FFmpeg SDK が要るので別途）' }

# 3. workflows
& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-workflows.ps1') *>&1 | ForEach-Object { Write-Log "$_" }
$report += if ($LASTEXITCODE -eq 0) { 'ワークフロー点検: 問題なし' } else { 'ワークフロー点検: 有効な本家ワークフローあり → pwsh fork/scripts/check-workflows.ps1 -Fix' }

$report += '次（push はしていません）:'
$report += '  git push origin main'
foreach ($b in $Branches) { $report += "  git push --force-with-lease origin $b" }
if ($iosChanged) { $report += '  iPad アプリが変わったので pwsh fork/scripts/get-ipa.ps1 で .ipa を作り直す' }
Write-Summary $report
