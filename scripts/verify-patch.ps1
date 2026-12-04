[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$CandidatePath,
    [Parameter(Mandatory)][string]$MetadataPath,
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'lib/proxy-chain-build.ps1')
$candidate = [IO.Path]::GetFullPath($CandidatePath)
$output = [IO.Path]::GetFullPath($OutputDirectory)
if ($output.TrimEnd([IO.Path]::DirectorySeparatorChar) -eq $candidate.TrimEnd([IO.Path]::DirectorySeparatorChar) -or $output.StartsWith($candidate.TrimEnd([IO.Path]::DirectorySeparatorChar) + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) { throw 'Keep verification evidence outside the candidate source tree.' }
New-Item -ItemType Directory -Force -Path $output | Out-Null
$meta = Get-Content -Raw -LiteralPath $MetadataPath | ConvertFrom-Json
function SourceIdentity {
    $head = (& git -C $candidate rev-parse HEAD).Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read candidate commit.' }
    $tree = (& git -C $candidate rev-parse 'HEAD^{tree}').Trim()
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read candidate tree.' }
    if ($meta.schema -ne 1 -or $meta.result -ne 'applied' -or $head -ne $meta.candidate_commit -or $tree -ne $meta.source_tree) { throw 'Candidate provenance does not match the patch application receipt.' }
    Assert-ProxyChainCleanSource $candidate
}
function Step([string]$Name, [string]$Command, [string[]]$Arguments) {
    Write-Output "Running $Name"
    $script:checks += Invoke-ProxyChainLoggedCommand -Name $Name -Command $Command -Arguments $Arguments -OutputDirectory $output
}
$checks = @()
SourceIdentity
if ($IsWindows -and [string]::IsNullOrWhiteSpace($env:LIBCLANG_PATH)) {
    $clang = @('C:/Program Files/LLVM/bin', 'C:/Program Files (x86)/LLVM/bin') | Where-Object { Test-Path -LiteralPath (Join-Path $_ 'libclang.dll') } | Select-Object -First 1
    if ($clang) { $env:LIBCLANG_PATH = $clang }
    else { throw 'libclang.dll is required for default automation features; install LLVM or set LIBCLANG_PATH explicitly.' }
}
foreach ($tool in @('git','node','npm','cargo','rustc','cmake','nasm','go')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "Required native build tool is missing from PATH: $tool. Default automation features must not be disabled to bypass this dependency." }
}
if (-not (Test-Path -LiteralPath (Join-Path $candidate 'src-tauri/src/proxy_chain/mod.rs'))) { throw 'Proxy-chain Rust module is missing.' }
$uiTests = @(
    'proxy-chain-settings.spec.ts', 'proxy-chain-errors.spec.ts', 'proxy-chain-policy.spec.ts',
    'settings-save.spec.ts', 'settings-secret.spec.ts', 'profile-password.spec.ts',
    'sidebar-simple.spec.ts', 'sidebar.spec.ts', 'personalization.spec.ts',
    'list-order.spec.ts', 'nested-folders.spec.ts', 'folders.spec.ts',
    'profile-defaults.spec.ts', 'tnb-extract.spec.ts', 'tnb-locations.spec.ts', 'settings.spec.ts',
    'engine-update.spec.ts', 'profile-window-maximized.spec.ts', 'team-created.spec.ts',
    'profile-route.spec.ts', 'profile-route-summary.spec.ts', 'ps-trial.spec.ts',
    'pc17-theme-shortcuts.spec.ts', 'proxy-export-safety.spec.ts', 'provider-defaults.spec.ts',
    'proxy-option-layout.spec.ts'
)
foreach ($uiTest in $uiTests) {
    if (-not (Test-Path -LiteralPath (Join-Path $candidate "e2e/$uiTest") -PathType Leaf)) { throw "Required browser test is missing: $uiTest" }
}
Push-Location -LiteralPath $candidate
try {
    Step 'pipeline-offline' 'pwsh' @('-NoProfile','-File',(Join-Path $PSScriptRoot 'test-proxy-chain-pipeline.ps1'),'-OutputDirectory',(Join-Path $output 'pipeline-offline'))
    Step 'npm-install' 'npm' @('ci', '--no-audit', '--no-fund')
    Step 'ui-kit' 'npm' @('run', 'build:ui-kit')
    Step 'ui-check' 'npm' @('run', 'check')
    # The kit is already built above; do not reinstall it for this production UI check.
    Step 'ui-production' 'npm' @('--ignore-scripts', 'run', 'build')
    Step 'rust-chain-list' 'cargo' @('test', '--manifest-path', 'src-tauri/Cargo.toml', '--locked', 'proxy_chain', '--', '--list')
    $listed = Get-Content -Raw -LiteralPath (Join-Path $output 'rust-chain-list.log')
    if ($listed -notmatch '(?m)^proxy_chain::[^\r\n]+: test\s*$') { throw 'Rust proxy-chain test filter matched no tests.' }
    Step 'rust-chain' 'cargo' @('test', '--manifest-path', 'src-tauri/Cargo.toml', '--locked', 'proxy_chain')
    Step 'rust-full' 'cargo' @('test', '--manifest-path', 'src-tauri/Cargo.toml', '--locked')
    Step 'playwright-install' 'npx' @('playwright', 'install', 'chromium')

    # Upstream's package scripts use POSIX env syntax. This config uses Playwright's
    # env map, which works on native Windows without a shell-specific assignment.
    $node = (Get-Command node).Source
    $port = 43127
    $config = New-ProxyChainPlaywrightConfig $candidate $output $node $port
    $configPath = Join-Path $output 'playwright-proxy-chain.config.mjs'
    ('export default ' + ($config | ConvertTo-Json -Depth 12) + ';') | Set-Content -LiteralPath $configPath -Encoding utf8
    # Run each browser test file in its own Playwright process. A single long-lived
    # process can lose progress on a hosted Windows runner after many suites;
    # per-file logs preserve the same coverage while making the failing/stuck
    # suite independently observable and allowing the next suite to continue
    # only after the previous process has exited.
    foreach ($uiTest in $uiTests) {
        $npx = (Get-Command 'npx.cmd' -ErrorAction SilentlyContinue).Source
        if ([string]::IsNullOrWhiteSpace($npx)) { $npx = (Get-Command 'npx').Source }
        $script:checks += Invoke-ProxyChainTimedCommand ('ui-browser-' + [IO.Path]::GetFileNameWithoutExtension($uiTest)) $npx @('playwright','test','--config',$configPath,$uiTest,'--project=dev','--workers=1') $candidate $output 900
    }
    SourceIdentity
    $receipt = [ordered]@{
        schema=1; kind='proxy-chain-verification'; result='passed'; completed_at_utc=[DateTime]::UtcNow.ToString('o')
        candidate_commit=$meta.candidate_commit; source_tree=$meta.source_tree; patch_sha256=$meta.patch_sha256
        checks=$checks
    }
    $receipt | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $output 'verification.json') -Encoding utf8
} finally { Pop-Location }
