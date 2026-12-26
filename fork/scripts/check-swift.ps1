# Builds the iPad app's UIKit-free Swift and runs its XCTest tests on Windows, so
# pure logic can be checked here before spending an Actions build on it.
#
# Usage:
#   pwsh fork/scripts/check-swift.ps1
#
# The files below are copied into a SwiftPM package in fork/out/swift-check
# (upstream's files are not changed). Windows has no CoreGraphics, so the package
# adds a module of that name that only re-exports Foundation, which has CGFloat,
# CGPoint and the rest there. To check a new pure file, add it and its tests to
# the lists; a file that imports UIKit (or a test that uses UITouch) cannot be built.
#
# Needs (set up once, 2026-12-19):
#   - Swift for Windows (winget install Swift.Toolchain; 6.4.4 tested). The
#     installer sets SDKROOT and PATH for the user.
#   - Visual Studio with the C++ build tools (MSVC) and a Windows SDK.
# `--build-system native` is used because the default build system cannot find
# the C headers (stdlib.h) on this PC.
. "$PSScriptRoot/_common.ps1"
Start-Log 'check-swift'

$Sources = @(
    'Core/Distribution.swift'
    'Core/HostWindowOpener.swift'
    'Core/WindowPicker.swift'
    'Core/VersionMismatch.swift'
    'Input/FingerRelay.swift'
    'Input/KeyboardRelay.swift'
    'Input/PencilActionRelay.swift'
    'Input/PencilForceHold.swift'
    'Input/PencilRelay.swift'
    'Input/PointerRelay.swift'
    'Input/RawFingerRelay.swift'
    'Input/TouchRelay.swift'
    'Network/Talk.swift'
    'Network/WindowListWire.swift'
    'Network/WireProtocol.swift'
)
$Tests = @(
    'HostWindowOpenerTests.swift'
    'KeyboardRelayTests.swift'
    'PencilActionRelayTests.swift'
    'PencilForceHoldTests.swift'
    'RawFingerRelayTests.swift'
    'SideloadDistributionTests.swift'
    'TouchRelayTests.swift'
    'WindowPickerTests.swift'
)

function Enter-SwiftBuildEnv {
    # A shell opened before the install does not have Swift's PATH or SDKROOT yet.
    $env:PATH = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
        [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $env:SDKROOT) { $env:SDKROOT = [Environment]::GetEnvironmentVariable('SDKROOT', 'User') }
    if (-not (Get-Command swift -ErrorAction SilentlyContinue) -or -not $env:SDKROOT) {
        Fail 'Swift for Windows が見つかりません（winget install Swift.Toolchain で入れてください）。'
    }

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
    Import-Module (Join-Path $vs 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
    # VsDevCmd calls vswhere from PATH and complains when it is not there.
    if (Test-Path $vswhere) { $env:PATH = "$(Split-Path $vswhere);$env:PATH" }
    Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' 2>$null | Out-Null
    if (-not $env:INCLUDE) { Fail "MSVC の開発者環境を読み込めませんでした: $vs" }
    Write-Log "Visual Studio: $vs`nSDKROOT=$env:SDKROOT"
}

function New-SwiftPackage([string]$Dir) {
    $ios = Join-Path $RepoRoot 'ios'
    # Sources and tests are copied fresh each run; .build is kept so runs stay incremental.
    foreach ($sub in 'Sources', 'Tests') {
        $p = Join-Path $Dir $sub
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
    }
    $src = New-Item -ItemType Directory -Force (Join-Path $Dir 'Sources/EternalMonitor')
    $cg = New-Item -ItemType Directory -Force (Join-Path $Dir 'Sources/CoreGraphics')
    $tst = New-Item -ItemType Directory -Force (Join-Path $Dir 'Tests/EternalMonitorTests')
    foreach ($f in $Sources) {
        $from = Join-Path $ios "EternalMonitor/$f"
        if (-not (Test-Path $from)) { Fail "ファイルがありません: ios/EternalMonitor/$f" }
        Copy-Item $from $src
    }
    foreach ($f in $Tests) {
        $from = Join-Path $ios "EternalMonitorTests/$f"
        if (-not (Test-Path $from)) { Fail "ファイルがありません: ios/EternalMonitorTests/$f" }
        # Tests on the main actor build real views, which only a Mac can.
        (Get-Content -Raw $from) -replace "`r`n", "`n" -replace '(?ms)^    @MainActor\n    func test.*?^    }\n', '' |
            Set-Content -Encoding utf8 (Join-Path $tst (Split-Path -Leaf $f))
    }
    # Stand-ins for what the sources above take from files that need UIKit.
    @'
import Foundation

func L(_ key: String) -> String { key }
enum DeviceNoun { static let isPhone = false }
enum FrameRate { static let automatic = 0 }
enum Haptics { enum Moment: Equatable { case hold, lift } }
final class SupportDiagnostics: @unchecked Sendable {
    static let shared = SupportDiagnostics()
    func record(_ level: String, _ category: String, _ message: String) {}
}
'@ | Set-Content -Encoding utf8 (Join-Path $src 'StandIns.swift')
    '@_exported import Foundation' | Set-Content -Encoding utf8 (Join-Path $cg 'CoreGraphics.swift')
    @'
// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "EternalMonitorCore",
    targets: [
        .target(name: "CoreGraphics"),
        .target(name: "EternalMonitor", dependencies: ["CoreGraphics"]),
        .testTarget(name: "EternalMonitorTests", dependencies: ["EternalMonitor"]),
    ]
)
'@ | Set-Content -Encoding utf8 (Join-Path $Dir 'Package.swift')
}

Enter-SwiftBuildEnv
$pkg = Join-Path $OutDir 'swift-check'
New-Item -ItemType Directory -Force $pkg | Out-Null
New-SwiftPackage $pkg
Set-Location $pkg

$r = Invoke-Logged 'swift' @('test', '--build-system', 'native')
$lines = $r.Output -split "`n"
# The last "Executed" line is the total over all suites.
$total = $lines | Where-Object { $_ -match 'Executed (\d+) tests?, with (\d+) failures?' } | Select-Object -Last 1
$failed = @($lines | Where-Object { $_ -match "Test Case '(.+?)' failed" } | ForEach-Object { $Matches[1] } | Sort-Object -Unique)

if ($r.Code -ne 0 -or -not $total) {
    if ($failed.Count -gt 0) {
        $details = ($lines | Where-Object { $_ -match 'error: .*XCT|: error: -\[' } | Select-Object -First 30) -join "`n"
        Fail "test: 失敗 $($failed.Count) 件`n$($failed -join "`n")`n`n$details"
    }
    $errors = ($lines | Where-Object { $_ -match 'error:' } | Select-Object -First 30) -join "`n"
    if (-not $errors) { $errors = ($lines | Select-Object -Last 30) -join "`n" }
    Fail "swift test が失敗しました (exit $($r.Code))`n$errors"
}
$null = $total -match 'Executed (\d+) tests?'
Write-Summary @("swift test: OK（$($Matches[1]) 件成功、ソース $($Sources.Count) ファイル・テスト $($Tests.Count) ファイル）")
