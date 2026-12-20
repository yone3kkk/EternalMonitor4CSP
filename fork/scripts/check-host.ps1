# Runs CLAUDE.md's Rust checks (fmt, clippy, test) on the whole workspace, host
# included, after setting up what the host's FFmpeg bindings need on Windows:
# MSVC's developer environment, the FFmpeg 7.1.1 shared SDK and libclang 18.
#
# Usage:
#   pwsh fork/scripts/check-host.ps1                # fmt + clippy + test
#   pwsh fork/scripts/check-host.ps1 -Only clippy   # one of fmt, clippy, test
#   pwsh fork/scripts/check-host.ps1 -Build         # also a release build of the host
#
# Needs (set up once, 2026-12-16):
#   - Visual Studio with the C++ build tools (MSVC). The newest install that has
#     them is used.
#   - FFMPEG_DIR, default C:\ffmpeg: ffmpeg-7.1.1-full_build-shared from
#     GyanD/codexffmpeg, as upstream CI uses.
#   - LIBCLANG_PATH, default C:\libclang18: libclang.dll 18 (PyPI libclang 18.1.1).
#     LLVM 23 is too new for the bindgen the host uses.
#
# Known failures on the owner's main PC are reported but do not fail the run:
#   - test amf_honours_keyframe_requests (no AMD GPU)
#   - rustfmt's diff in host/tests/gui_snapshots.rs (upstream's own)
param(
    [ValidateSet('fmt', 'clippy', 'test')]
    [string]$Only,
    [switch]$Build
)
. "$PSScriptRoot/_common.ps1"
Start-Log 'check-host'
Set-Location $RepoRoot

$KnownTests = @('amf_honours_keyframe_requests')
$KnownFmtFiles = @('host\tests\gui_snapshots.rs', 'host/tests/gui_snapshots.rs')

function Enter-HostBuildEnv {
    $vswhere = 'C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe'
    $vs = $null
    if (Test-Path $vswhere) {
        $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    }
    if (-not $vs) {
        $vs = Get-ChildItem 'C:\Program Files*\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\bin\Hostx64\x64\link.exe' -ErrorAction SilentlyContinue |
            Select-Object -First 1 | ForEach-Object { $_.FullName -replace '\\VC\\Tools\\MSVC\\.*$', '' }
    }
    if (-not $vs) { Fail 'MSVC（Visual Studio の C++ ビルドツール）が見つかりません。' }
    Write-Log "Visual Studio: $vs"
    Import-Module (Join-Path $vs 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
    # VsDevCmd calls vswhere from PATH and complains when it is not there.
    if (Test-Path $vswhere) { $env:PATH = "$(Split-Path $vswhere);$env:PATH" }
    Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' 2>$null | Out-Null
    if (-not $env:INCLUDE) { Fail "MSVC の開発者環境を読み込めませんでした: $vs" }

    $ffmpeg = if ($env:FFMPEG_DIR) { $env:FFMPEG_DIR } else { 'C:\ffmpeg' }
    if (-not (Test-Path (Join-Path $ffmpeg 'include\libavcodec\avcodec.h'))) {
        Fail "FFmpeg 7.1.1 shared SDK が $ffmpeg にありません（ffmpeg-7.1.1-full_build-shared.7z を展開してください）。"
    }
    $clang = if ($env:LIBCLANG_PATH -and (Test-Path (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) {
        $env:LIBCLANG_PATH
    } else { 'C:\libclang18' }
    if (-not (Test-Path (Join-Path $clang 'libclang.dll'))) {
        Fail "libclang.dll（18）が $clang にありません（PyPI の libclang 18.1.1 から取り出してください）。"
    }
    $env:FFMPEG_DIR = $ffmpeg
    $env:LIBCLANG_PATH = $clang
    $env:PATH = "$(Join-Path $ffmpeg 'bin');$env:PATH"
    Write-Log "FFMPEG_DIR=$ffmpeg LIBCLANG_PATH=$clang"
}

Enter-HostBuildEnv
$summary = [System.Collections.Generic.List[string]]::new()
$failures = [System.Collections.Generic.List[string]]::new()

if (-not $Only -or $Only -eq 'fmt') {
    $r = Invoke-Logged 'cargo' @('fmt', '--all', '--check')
    $files = @($r.Output -split "`n" | Where-Object { $_ -match '^Diff in (.+?):\d+:' } |
        ForEach-Object { ($Matches[1] -replace '^\\\\\?\\', '') } | Sort-Object -Unique)
    $known = @($files | Where-Object { $f = $_; $KnownFmtFiles | Where-Object { $f.EndsWith($_) } })
    $new = @($files | Where-Object { $known -notcontains $_ })
    if ($new.Count -gt 0) {
        $failures.Add("fmt: 整形の差分があります`n$($new -join "`n")")
    } elseif ($r.Code -ne 0 -and $files.Count -eq 0) {
        $failures.Add("fmt: cargo fmt が失敗しました (exit $($r.Code))`n$($r.Output)")
    } else {
        $summary.Add("fmt: OK$(if ($known.Count) { "（既知の差分 $($known.Count) ファイル）" })")
    }
}

if (-not $Only -or $Only -eq 'clippy') {
    $r = Invoke-Logged 'cargo' @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
    if ($r.Code -ne 0) {
        $errors = ($r.Output -split "`n" | Where-Object { $_ -match '^(error|warning)' } | Select-Object -First 20) -join "`n"
        $failures.Add("clippy: 失敗 (exit $($r.Code))`n$errors")
    } else {
        $summary.Add('clippy: OK')
    }
}

if (-not $Only -or $Only -eq 'test') {
    $r = Invoke-Logged 'cargo' @('test', '--workspace', '--locked', '--no-fail-fast')
    $lines = $r.Output -split "`n"
    $failed = @($lines | Where-Object { $_ -match '^test (\S+) \.\.\. FAILED' } | ForEach-Object { ($_ -split ' ')[1] })
    $passed = ($lines | Where-Object { $_ -match '^test result: .*? (\d+) passed' } |
        ForEach-Object { [int]([regex]::Match($_, '(\d+) passed').Groups[1].Value) } | Measure-Object -Sum).Sum
    $known = @($failed | Where-Object { $KnownTests -contains $_ })
    $new = @($failed | Where-Object { $KnownTests -notcontains $_ })
    if ($new.Count -gt 0) {
        $failures.Add("test: 失敗 $($new.Count) 件`n$($new -join "`n")")
    } elseif ($r.Code -ne 0 -and $failed.Count -eq 0) {
        $tail = ($lines | Select-Object -Last 30) -join "`n"
        $failures.Add("test: cargo test が失敗しました (exit $($r.Code))`n$tail")
    } else {
        $summary.Add("test: OK（$passed 件成功$(if ($known.Count) { "、既知の失敗 $($known -join ', ')" })）")
    }
}

if ($Build -and $failures.Count -eq 0) {
    $r = Invoke-Logged 'cargo' @('build', '--release', '--locked', '-p', 'eternal-host')
    if ($r.Code -ne 0) {
        $failures.Add("build: 失敗 (exit $($r.Code))`n$(($r.Output -split "`n" | Select-Object -Last 30) -join "`n")")
    } else {
        $exe = Get-ChildItem (Join-Path $RepoRoot 'target\release') -Filter '*.exe' |
            Where-Object { $_.Name -match 'host' } | Select-Object -First 1
        $summary.Add("build: OK $(if ($exe) { $exe.FullName })")
    }
}

if ($failures.Count -gt 0) {
    $summary | ForEach-Object { Write-Host $_; Write-Log $_ }
    Fail ($failures -join "`n`n")
}
Write-Summary $summary
# cargo's exit code (101 for a known failure) must not leak out as ours.
exit 0
