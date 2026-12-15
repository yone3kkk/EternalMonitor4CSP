# Checks the commits about to be pushed for things CLAUDE.md 5.2 keeps out of this
# public repository: secrets, signing files, logs, Tailscale addresses, personal
# email addresses, and any private strings listed in fork/private-patterns.txt.
#
# Usage:
#   pwsh fork/scripts/check-secrets.ps1               # commits not yet on the upstream branch (or origin/main)
#   pwsh fork/scripts/check-secrets.ps1 -Range a..b   # a specific range
#   pwsh fork/scripts/check-secrets.ps1 -All          # every commit of our own
#   pwsh fork/scripts/check-secrets.ps1 -AllowImages  # images were checked by eye
#
# Commits that already exist in upstream/main are skipped: they are public already
# and not ours to fix. Merge commits show no diff here, so conflict resolutions
# inside upstream merges are not scanned.
#
# fork/private-patterns.txt (gitignored) holds one regex per line for strings that
# must never be named in the repo itself: Apple ID, real email, device names.
# Lines starting with # are comments.
param(
    [string]$Range,
    [switch]$All,
    [switch]$AllowImages
)
. "$PSScriptRoot/_common.ps1"
Start-Log 'check-secrets'
Set-Location $RepoRoot

if (-not $All -and -not $Range) {
    $up = Invoke-Logged 'git' @('rev-parse', '--abbrev-ref', '--symbolic-full-name', '@{u}')
    $base = if ($up.Code -eq 0) { $up.Output.Trim() } else { 'origin/main' }
    $Range = "$base..HEAD"
}
$revs = @()
if ($Range) { $revs += $Range } else { $revs += 'HEAD' }
$hasUpstream = (Invoke-Logged 'git' @('rev-parse', '--verify', '--quiet', 'upstream/main')).Code -eq 0
if ($hasUpstream) { $revs += @('--not', 'upstream/main') }

$commits = @((Invoke-Checked 'git' (@('rev-list', '--no-merges') + $revs)) -split "`n" | Where-Object { $_ })
$label = if ($Range) { $Range } else { 'all' }
if ($commits.Count -eq 0) {
    Write-Summary @("確認する commit はありません（$label）。")
    exit 0
}

$findings = [System.Collections.Generic.List[string]]::new()

# 1. gitleaks: API keys, tokens, private keys and the like.
if (Get-Command gitleaks -ErrorAction SilentlyContinue) {
    $report = Join-Path $OutDir 'logs/gitleaks-report.json'
    $logOpts = ($revs | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }) -join ' '
    $g = Invoke-Logged 'gitleaks' @('git', '--no-banner', '--redact', "--log-opts=$logOpts",
        '--report-format', 'json', '--report-path', $report, '.')
    if ($g.Code -eq 1) {
        foreach ($f in (Get-Content $report -Raw | ConvertFrom-Json)) {
            $findings.Add("gitleaks: $($f.RuleID) $($f.File):$($f.StartLine) (commit $($f.Commit.Substring(0, 8)))")
        }
    } elseif ($g.Code -ne 0) {
        Fail "gitleaks が失敗しました (exit $($g.Code))`n$($g.Output)"
    }
} else {
    Fail 'gitleaks が見つかりません。winget install Gitleaks.Gitleaks で入れてください。'
}

# 2. Author and committer emails must be GitHub noreply addresses.
$emails = Invoke-Checked 'git' (@('log', '--no-merges', '--format=%h %ae %ce') + $revs)
foreach ($line in ($emails -split "`n" | Where-Object { $_ })) {
    $h, $ae, $ce = $line -split ' '
    foreach ($e in @($ae, $ce) | Select-Object -Unique) {
        if ($e -notmatch '@users\.noreply\.github\.com$') {
            $findings.Add("commit $h の作者かコミッターのメールが noreply ではありません: $e")
        }
    }
}

# 3. Files that must never be committed.
$forbidden = '\.(p12|pfx|mobileprovision|cer|pem|key|keychain|log)$|(^|/)\.env(\.|$)|^fork/out/|(^|/)credentials'
$images = '\.(png|jpe?g|heic|gif|webp|bmp)$'
$files = Invoke-Checked 'git' (@('log', '--no-merges', '--diff-filter=AM', '--name-only', '--format=') + $revs)
foreach ($f in ($files -split "`n" | Where-Object { $_ } | Select-Object -Unique)) {
    if ($f -match $forbidden) { $findings.Add("入れてはいけない種類のファイル: $f") }
    elseif ($f -match $images -and -not $AllowImages) {
        $findings.Add("画像: $f（ペアリングコードや QR が写っていないか目で確認し、問題なければ -AllowImages）")
    }
}

# 4. Added lines: Tailscale addresses, LAN addresses, personal emails, private strings.
$rules = [ordered]@{
    'Tailscale の IP'  = '\b100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}\b'
    'Tailscale の機器名' = '\b[\w-]+\.[\w-]+\.ts\.net\b'
    'LAN の IP'       = '\b192\.168\.\d{1,3}\.\d{1,3}\b'
}
$privateFile = Join-Path $RepoRoot 'fork/private-patterns.txt'
$privateCount = 0
if (Test-Path $privateFile) {
    $i = 0
    foreach ($p in Get-Content $privateFile -Encoding utf8) {
        if ($p.Trim() -and -not $p.TrimStart().StartsWith('#')) {
            $i++; $rules["個人用パターン$i"] = $p.Trim()
        }
    }
    $privateCount = $i
}
$emailRe = '[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}'
$emailOk = '@(users\.noreply\.github\.com|anthropic\.com|example\.(com|org|net))$|^noreply@'

$patch = Invoke-Checked 'git' (@('log', '--no-merges', '-p', '--no-color', '--no-ext-diff', '--format=commit %h') + $revs)
$commit = ''; $file = ''
foreach ($line in ($patch -split "`n")) {
    if ($line -match '^commit (\w+)$') { $commit = $Matches[1]; continue }
    if ($line -match '^\+\+\+ b/(.+)$') { $file = $Matches[1]; continue }
    if (-not $line.StartsWith('+') -or $line.StartsWith('+++')) { continue }
    $text = $line.Substring(1)
    foreach ($name in $rules.Keys) {
        # Private patterns are reported without the match so the console never echoes them.
        if ($text -match $rules[$name]) {
            $shown = if ($name -like '個人用*') { '' } else { ": $($Matches[0])" }
            $findings.Add("${name}${shown}  ($file, commit $commit)")
        }
    }
    foreach ($m in [regex]::Matches($text, $emailRe)) {
        if ($m.Value -notmatch $emailOk) {
            $findings.Add("メールアドレス: $($m.Value)  ($file, commit $commit)")
        }
    }
}

if ($findings.Count -gt 0) {
    $findings | ForEach-Object { Write-Log $_ }
    Fail ("push 前に確認が必要なものが {0} 件あります:`n  {1}" -f $findings.Count, ($findings -join "`n  "))
}

$note = if ($privateCount) { "個人用パターン $privateCount 件も確認" } else { 'fork/private-patterns.txt がないため個人用パターンは未確認' }
Write-Summary @("問題なし: $($commits.Count) commit（$label）。gitleaks、メール、ファイル種別、IP を確認。$note。")
