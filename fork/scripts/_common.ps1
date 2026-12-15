# Shared helpers for the fork's scripts. Dot-source it: . "$PSScriptRoot/_common.ps1"
# Success prints a short summary; details go to fork/out/logs. Failures print the
# full error and exit non-zero.

$ErrorActionPreference = 'Stop'
$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$script:OutDir = Join-Path $RepoRoot 'fork/out'
$script:Repo = 'yone3kkk/EternalMonitor4CSP'

function Start-Log([string]$Name) {
    $dir = Join-Path $OutDir 'logs'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $script:LogFile = Join-Path $dir ("{0}-{1:yyyyMMdd-HHmmss}.log" -f $Name, (Get-Date))
    "# $Name $(Get-Date -Format o)" | Set-Content -Encoding utf8 $LogFile
}

function Write-Log([string]$Text) {
    $Text | Add-Content -Encoding utf8 $LogFile
}

# Runs a native command, appends its output to the log and returns
# [pscustomobject]@{ Code; Output }. Never throws on a non-zero exit.
function Invoke-Logged([string]$Exe, [string[]]$CmdArgs) {
    Write-Log "`n> $Exe $($CmdArgs -join ' ')"
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $out = & $Exe @CmdArgs 2>&1 | ForEach-Object { "$_" }
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    if ($out) { $out | Add-Content -Encoding utf8 $LogFile }
    [pscustomobject]@{ Code = $code; Output = ($out -join "`n") }
}

# Like Invoke-Logged, but stops the script with the full output on failure.
function Invoke-Checked([string]$Exe, [string[]]$CmdArgs) {
    $r = Invoke-Logged $Exe $CmdArgs
    if ($r.Code -ne 0) {
        Fail "$Exe $($CmdArgs -join ' ') が失敗しました (exit $($r.Code))`n$($r.Output)"
    }
    $r.Output
}

function Fail([string]$Message) {
    if ($LogFile) { Write-Log "FAILED: $Message" }
    Write-Host "失敗: $Message" -ForegroundColor Red
    if ($LogFile) { Write-Host "ログ: $LogFile" }
    exit 1
}

function Write-Summary([string[]]$Lines) {
    $Lines | ForEach-Object { Write-Host $_; Write-Log $_ }
    Write-Host "ログ: $LogFile"
}
