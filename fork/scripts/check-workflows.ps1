<#
.SYNOPSIS
  Checks that upstream's workflows cannot run on the fork.
.DESCRIPTION
  Only fork-owned workflows (ipa-unsigned.yml) may be active, plus workflows
  whose only trigger is workflow_call (they run only when an active one calls
  them). Anything else that is active is reported; -Fix disables it with
  `gh workflow disable`. Exit code 1 when a problem remains.
.EXAMPLE
  pwsh fork/scripts/check-workflows.ps1
  pwsh fork/scripts/check-workflows.ps1 -Fix
#>
param([switch]$Fix)
. "$PSScriptRoot/_common.ps1"
Start-Log 'check-workflows'

$ForkOwned = @('ipa-unsigned.yml')

# Top-level trigger names of a workflow file ("on:" block, or inline "on: x").
function Get-Triggers([string]$Path) {
    $lines = Get-Content $Path
    $triggers = @()
    $inOn = $false
    foreach ($l in $lines) {
        if ($l -match '^(on|"on"|''on''):\s*(.*)$') {
            $rest = $Matches[2].Trim()
            if ($rest -and -not $rest.StartsWith('#')) {
                return @($rest.Trim('[', ']') -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
            }
            $inOn = $true; continue
        }
        if ($inOn) {
            if ($l -match '^\S') { break }
            if ($l -match '^  ([A-Za-z_]+):') { $triggers += $Matches[1] }
        }
    }
    $triggers
}

$json = Invoke-Checked 'gh' @('api', "repos/$Repo/actions/workflows", '--paginate', '--jq', '.workflows[] | {name, path, state}')
$remote = @($json -split "`n" | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })

$problems = @(); $notes = @(); $fixed = @()
$localDir = Join-Path $RepoRoot '.github/workflows'
foreach ($file in Get-ChildItem $localDir -Filter *.yml) {
    $rel = ".github/workflows/$($file.Name)"
    $wf = $remote | Where-Object { $_.path -eq $rel } | Select-Object -First 1
    $triggers = @(Get-Triggers $file.FullName)
    Write-Log "$($file.Name): triggers=$($triggers -join ',') state=$($wf.state)"
    if (-not $wf) { $notes += "$($file.Name): GitHub に未登録（push 後にもう一度確認）"; continue }
    if ($wf.state -ne 'active') { continue }
    if ($ForkOwned -contains $file.Name) { continue }
    if ($triggers.Count -gt 0 -and -not ($triggers | Where-Object { $_ -ne 'workflow_call' })) { continue }
    $msg = "$($file.Name)（$($wf.name)）が有効です。トリガー: $($triggers -join ', ')"
    if ($Fix) {
        $r = Invoke-Logged 'gh' @('workflow', 'disable', $file.Name, '-R', $Repo)
        if ($r.Code -eq 0) { $fixed += "無効化: $($file.Name)" } else { $problems += "$msg（無効化に失敗: $($r.Output)）" }
    } else {
        $problems += $msg
    }
}

$summary = @("ワークフロー点検: 問題 $($problems.Count) 件、無効化 $($fixed.Count) 件") + $fixed + $notes
if ($problems) {
    Write-Log ($problems -join "`n")
    Write-Host ($summary -join "`n")
    Fail ("止まっていないワークフローがあります。-Fix で無効化できます。`n" + ($problems -join "`n"))
}
Write-Summary $summary
