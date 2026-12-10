[CmdletBinding()]
param([string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'lib/proxy-chain-build.ps1')
if (-not $OutputDirectory) { $OutputDirectory = Join-Path ([IO.Path]::GetTempPath()) ("proxy-chain-pipeline-test-" + [Guid]::NewGuid().ToString('N')) }
$root = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $root) { throw 'Offline test output must be a new directory.' }
New-Item -ItemType Directory -Path $root | Out-Null
$results = [Collections.Generic.List[object]]::new()
function Invoke-Git([Parameter(ValueFromRemainingArguments=$true)][string[]]$Arguments) {
    $out = & git @Arguments 2>&1
    if ($LASTEXITCODE -ne 0) { throw "Synthetic git operation failed: $($out -join "`n")" }
    $out
}
function Json([string]$Path, $Value) { $Value | ConvertTo-Json -Depth 15 | Set-Content -LiteralPath $Path -Encoding utf8 }
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
function Case([string]$Name, [scriptblock]$Body) {
    try { & $Body; $results.Add(@{id=$Name;status='passed'}); Write-Output "PASS $Name" }
    catch { $results.Add(@{id=$Name;status='failed';message=$_.Exception.Message}); throw }
}
function Refused([scriptblock]$Body, [string]$Pattern) {
    $rejected = $false
    try { & $Body | Out-Null } catch { $rejected = $true; Assert ($_.Exception.Message -match $Pattern) "Unexpected refusal: $($_.Exception.Message)" }
    Assert $rejected 'Operation was not refused.'
}
$upstream = Join-Path $root 'synthetic-upstream'
$fixtures = Join-Path $root 'fixtures'
$patchDir = Join-Path $root 'patches'
New-Item -ItemType Directory -Path $upstream,$fixtures,$patchDir | Out-Null
Invoke-Git init $upstream | Out-Null
Invoke-Git -C $upstream config user.name 'Synthetic test' | Out-Null
Invoke-Git -C $upstream config user.email 'synthetic@example.invalid' | Out-Null
New-Item -ItemType Directory -Path (Join-Path $upstream 'src-tauri') | Out-Null
"[package]`nname = `"synthetic-launcher`"`nversion = `"2.1.2`"" | Set-Content (Join-Path $upstream 'src-tauri/Cargo.toml') -Encoding utf8
"original`nsecond line" | Set-Content (Join-Path $upstream 'feature.txt') -Encoding utf8
Invoke-Git -C $upstream add . | Out-Null
Invoke-Git -C $upstream -c commit.gpgsign=false commit -m baseline | Out-Null
$base = [string](Invoke-Git -C $upstream rev-parse HEAD)
Invoke-Git -C $upstream tag v2.1.2 | Out-Null
"patched`nsecond line" | Set-Content (Join-Path $upstream 'feature.txt') -Encoding utf8
Invoke-Git -C $upstream add . | Out-Null
Invoke-Git -C $upstream -c commit.gpgsign=false commit -m patch | Out-Null
$patchCommit = [string](Invoke-Git -C $upstream rev-parse HEAD)
$patch = Join-Path $patchDir 'proxy-chain.patch'
Invoke-Git -C $upstream diff --binary $base $patchCommit "--output=$patch" | Out-Null
$hash = (Get-FileHash -LiteralPath $patch -Algorithm SHA256).Hash.ToLowerInvariant()
$manifest = @{schema=1;upstream_repository='ProxyShard/ShardBrowser';patch_revision='pc1';base_tag='v2.1.2';base_commit=$base;patch_file='proxy-chain.patch';patch_sha256=$hash;patch_commit=$patchCommit;ready=$true}
$manifestPath = Join-Path $patchDir 'manifest.json'
Json $manifestPath $manifest
$state = Join-Path $root 'success.json'
$discovery = Join-Path $root 'discovery.json'
function Fixtures([string]$Tag, [string]$Commit, [bool]$Annotated=$false) {
    Json (Join-Path $fixtures 'releases.json') @(@{tag_name='v999.0.0-beta';draft=$false;prerelease=$true},@{tag_name='v999.0.0';draft=$true;prerelease=$false},@{tag_name=$Tag;draft=$false;prerelease=$false})
    if ($Annotated) {
        $tagObject = '1234567890123456789012345678901234567890'
        Json (Join-Path $fixtures 'tag-ref.json') @{ref="refs/tags/$Tag";object=@{type='tag';sha=$tagObject}}
        Json (Join-Path $fixtures "tag-$tagObject.json") @{object=@{type='commit';sha=$Commit}}
    } else { Json (Join-Path $fixtures 'tag-ref.json') @{ref="refs/tags/$Tag";object=@{type='commit';sha=$Commit}} }
}
function Discover {
    & (Join-Path $PSScriptRoot 'check-upstream.ps1') -ManifestPath $manifestPath -CompletedStatePath $state -FixtureDirectory $fixtures -OutputPath $discovery
}
try {
    Fixtures 'v2.1.2' $base
    Case 'new-stable-is-built-and-prerelease-is-ignored' {
        Discover
        $d = Get-Content -Raw $discovery | ConvertFrom-Json
        Assert ($d.should_build -and $d.upstream_tag -eq 'v2.1.2' -and $d.upstream_commit -eq $base) 'Wrong stable selection.'
    }
    Json $state @{schema=1;result='success';upstream_tag='v2.1.2';upstream_commit=$base;patch_revision='pc1';patch_sha256=$hash;portable_sha256=('a'*64)}
    Case 'no-update-does-not-rebuild' {
        Discover
        Assert (-not (Get-Content -Raw $discovery | ConvertFrom-Json).should_build) 'Same successful tuple was rebuilt.'
    }
    Case 'rest-api-array-shape-is-expanded-before-stable-filtering' {
        # PowerShell's real Invoke-RestMethod writes a JSON array as ONE object.
        # Mock that command's output shape, but exercise the production Api and
        # pagination path rather than the simpler JSON fixture-reader path.
        function Invoke-RestMethod {
            param([string]$Uri, $Headers, [int]$TimeoutSec)
            if ($Uri -match '/releases\?') {
                return ,@([pscustomobject]@{tag_name='v2.1.2';draft=$false;prerelease=$false},[pscustomobject]@{tag_name='v99.0.0-beta';draft=$false;prerelease=$true})
            }
            if ($Uri -match '/git/ref/tags/v2\.1\.2$') { return [pscustomobject]@{ref='refs/tags/v2.1.2';object=[pscustomobject]@{type='commit';sha=$base}} }
            throw 'Unexpected request in the offline REST-shape regression.'
        }
        & (Join-Path $PSScriptRoot 'check-upstream.ps1') -ManifestPath $manifestPath -CompletedStatePath $state -OutputPath $discovery
        $d=Get-Content -Raw $discovery | ConvertFrom-Json
        Assert ($d.upstream_tag -eq 'v2.1.2' -and $d.upstream_commit -eq $base -and -not $d.should_build) 'REST response array shape broke stable-release detection.'
    }
    Case 'annotated-tag-resolves-to-commit' {
        Fixtures 'v2.2.0' $base $true
        Discover
        $d = Get-Content -Raw $discovery | ConvertFrom-Json
        Assert ($d.should_build -and $d.upstream_tag -eq 'v2.2.0' -and $d.upstream_commit -eq $base) 'Annotated tag not resolved.'
    }
    Case 'moved-tag-is-refused' {
        Fixtures 'v2.1.2' $patchCommit
        Refused { Discover } 'tag moved'
    }
    Case 'api-failure-is-not-no-update' {
        Json (Join-Path $fixtures 'api-error.json') @{status=503}
        Refused { Discover } 'no update decision was made'
        # Rename only a test-owned fixture; retain the failure input as evidence.
        Move-Item -LiteralPath (Join-Path $fixtures 'api-error.json') -Destination (Join-Path $fixtures 'api-error.used.json')
    }
    Case 'functional-patch-not-ready-is-refused' {
        $notReady = $manifest.Clone(); $notReady.ready=$false
        $p=Join-Path $patchDir 'not-ready.json'; Json $p $notReady
        Refused { & (Join-Path $PSScriptRoot 'check-upstream.ps1') -ManifestPath $p -FixtureDirectory $fixtures -OutputPath $discovery } 'not ready'
    }
    $candidate1=Join-Path $root 'candidate-1'; $candidate2=Join-Path $root 'candidate-2'
    $meta1=Join-Path $root 'candidate-1.json'; $meta2=Join-Path $root 'candidate-2.json'
    Case 'patch-applies-to-isolated-upstream' {
        & (Join-Path $PSScriptRoot 'apply-patch.ps1') -ManifestPath $manifestPath -UpstreamTag v2.1.2 -UpstreamCommit $base -CandidatePath $candidate1 -OutputPath $meta1 -SourceRepository $upstream
        Assert ((Get-Content -Raw (Join-Path $candidate1 'feature.txt')) -match '^patched') 'Patch content not applied.'
        Assert-ProxyChainCleanSource $candidate1
        $receipt=Get-Content -Raw $meta1 | ConvertFrom-Json
        $branch=([string](& git -C $candidate1 branch --show-current)).Trim()
        Assert ($branch -eq 'pc-ci/v2.1.2-pc1' -and $receipt.candidate_branch -eq $branch) 'The isolated build did not create its deterministic temporary branch.'
    }
    Case 'patch-replay-has-identical-commit-and-tree' {
        & (Join-Path $PSScriptRoot 'apply-patch.ps1') -ManifestPath $manifestPath -UpstreamTag v2.1.2 -UpstreamCommit $base -CandidatePath $candidate2 -OutputPath $meta2 -SourceRepository $upstream
        $a=Get-Content -Raw $meta1 | ConvertFrom-Json; $b=Get-Content -Raw $meta2 | ConvertFrom-Json
        Assert ($a.candidate_commit -eq $b.candidate_commit -and $a.source_tree -eq $b.source_tree) 'Replayed candidate identity changed.'
        Assert ($a.candidate_branch -eq $b.candidate_branch) 'Replayed candidate branch identity changed.'
    }
    Case 'later-stable-with-unrelated-change-replays-cleanly' {
        Invoke-Git -C $upstream checkout --detach $base | Out-Null
        'A later upstream feature, outside the patch.' | Set-Content (Join-Path $upstream 'unrelated.txt') -Encoding utf8
        Invoke-Git -C $upstream add -- unrelated.txt | Out-Null
        Invoke-Git -C $upstream -c commit.gpgsign=false commit -m unrelated-upstream-change | Out-Null
        Invoke-Git -C $upstream tag v2.1.3 | Out-Null
        $next = [string](Invoke-Git -C $upstream rev-parse HEAD)
        Fixtures 'v2.1.3' $next
        Discover
        $d = Get-Content -Raw $discovery | ConvertFrom-Json
        Assert ($d.should_build -and $d.upstream_tag -eq 'v2.1.3' -and $d.upstream_commit -eq $next) 'A later stable release was not selected.'
        $receipts = @()
        foreach ($suffix in @('a', 'b')) {
            $target = Join-Path $root "later-candidate-$suffix"
            $proof = Join-Path $root "later-candidate-$suffix.json"
            & (Join-Path $PSScriptRoot 'apply-patch.ps1') -ManifestPath $manifestPath -UpstreamTag v2.1.3 -UpstreamCommit $next -CandidatePath $target -OutputPath $proof -SourceRepository $upstream
            Assert ((Get-Content -Raw (Join-Path $target 'feature.txt')) -match '^patched') 'The patch was lost during the upgrade.'
            Assert ((Get-Content -Raw (Join-Path $target 'unrelated.txt')) -match '^A later upstream feature') 'The new upstream content was lost.'
            Assert (([string](Invoke-Git -C $target rev-parse 'HEAD^')) -eq $next) 'The candidate is not based on the new stable commit.'
            Assert-ProxyChainCleanSource $target
            $receipt = Get-Content -Raw $proof | ConvertFrom-Json
            Assert ($receipt.candidate_branch -eq 'pc-ci/v2.1.3-pc1' -and $receipt.upstream_commit -eq $next -and $receipt.patch_sha256 -eq $hash) 'The upgraded candidate provenance is wrong.'
            $receipts += $receipt
        }
        Assert ($receipts[0].candidate_commit -eq $receipts[1].candidate_commit -and $receipts[0].source_tree -eq $receipts[1].source_tree) 'The upgraded candidate is not reproducible.'
    }
    Case 'patch-conflict-stops-with-conflict-evidence' {
        Invoke-Git -C $upstream checkout --detach $base | Out-Null
        "upstream changed the same line`nsecond line" | Set-Content (Join-Path $upstream 'feature.txt') -Encoding utf8
        Invoke-Git -C $upstream add . | Out-Null
        Invoke-Git -C $upstream -c commit.gpgsign=false commit -m conflict | Out-Null
        Invoke-Git -C $upstream tag v2.2.0 | Out-Null
        $sha=[string](Invoke-Git -C $upstream rev-parse HEAD)
        $conflict=Join-Path $root 'conflict.json'
        Refused { & (Join-Path $PSScriptRoot 'apply-patch.ps1') -ManifestPath $manifestPath -UpstreamTag v2.2.0 -UpstreamCommit $sha -CandidatePath (Join-Path $root 'conflict') -OutputPath $conflict -SourceRepository $upstream } 'did not apply cleanly'
        $c=Get-Content -Raw $conflict | ConvertFrom-Json
        Assert ($c.result -eq 'patch_conflict' -and 'feature.txt' -in $c.conflict_files) 'Conflict file evidence missing.'
    }
    Case 'portable-build-rejects-incomplete-test-receipt' {
        $m=Get-Content -Raw $meta1 | ConvertFrom-Json
        $incomplete=Join-Path $root 'incomplete-verification.json'
        Json $incomplete @{schema=1;kind='proxy-chain-verification';result='passed';candidate_commit=$m.candidate_commit;source_tree=$m.source_tree;patch_sha256=$hash;checks=@()}
        Refused { & (Join-Path $PSScriptRoot 'build-portable.ps1') -CandidatePath $candidate1 -MetadataPath $meta1 -VerificationPath $incomplete -OutputDirectory (Join-Path $root 'refused-portable') } 'Missing verification gate'
    }
    Case 'portable-build-rejects-test-source-mismatch' {
        $m=Get-Content -Raw $meta1 | ConvertFrom-Json
        $wrong=Join-Path $root 'mismatched-verification.json'
        Json $wrong @{schema=1;kind='proxy-chain-verification';result='passed';candidate_commit=('b'*40);source_tree=$m.source_tree;patch_sha256=$hash;checks=@()}
        Refused { & (Join-Path $PSScriptRoot 'build-portable.ps1') -CandidatePath $candidate1 -MetadataPath $meta1 -VerificationPath $wrong -OutputDirectory (Join-Path $root 'refused-source') } 'does not cover this candidate'
    }
    Case 'verification-output-cannot-equal-active-source-root' {
        Refused { & (Join-Path $PSScriptRoot 'verify-patch.ps1') -CandidatePath $candidate1 -MetadataPath $meta1 -OutputDirectory $candidate1 } 'outside the candidate source tree'
        Assert-ProxyChainCleanSource $candidate1
    }
    Case 'portable-output-cannot-equal-active-source-root' {
        Refused { & (Join-Path $PSScriptRoot 'build-portable.ps1') -CandidatePath $candidate1 -MetadataPath $meta1 -VerificationPath (Join-Path $root 'incomplete-verification.json') -OutputDirectory $candidate1 } 'outside the candidate source tree'
        Assert-ProxyChainCleanSource $candidate1
    }
    Case 'patch-receipt-cannot-equal-source-root' {
        $target=Join-Path $root 'refused-receipt-source'
        Refused { & (Join-Path $PSScriptRoot 'apply-patch.ps1') -ManifestPath $manifestPath -UpstreamTag v2.1.2 -UpstreamCommit $base -CandidatePath $target -OutputPath $target -SourceRepository $upstream } 'outside the candidate source tree'
        Assert (-not (Test-Path -LiteralPath $target)) 'Patch script created a rejected source path.'
    }
    Case 'artifact-label-follows-the-actual-patch-revision' {
        # The workflow expression is a contract: GitHub resolves this field from
        # the actual build-info step, not a hard-coded pc1 label.
        $workflow=Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '../.github/workflows/build-portable.yml')
        Assert ($workflow.Contains('name: ShardX-v1.0-based${{ inputs.upstream_tag }}-${{ steps.meta.outputs.patch_revision }}-portable-win-x64-candidate')) 'Artifact name does not use the built patch revision.'
        Assert ($workflow.Contains('"patch_revision=$($r.patch_revision)" >> $env:GITHUB_OUTPUT')) 'Artifact revision is not emitted from build-info.'
        $portableScript=Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'build-portable.ps1')
        Assert ($portableScript.Contains("ShardX-v1.0-basedv`$(`$meta.upstream_tag -replace '^v','')-portable-win-x64.exe")) 'Portable filename does not follow the ShardX-v1.0-basedv naming convention.'
    }
    Case 'canonical-ui-gate-covers-chain-password-and-navigation' {
        $verify = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'verify-patch.ps1')
        $tokens = $null; $parseErrors = $null
        $ast = [System.Management.Automation.Language.Parser]::ParseInput($verify, [ref]$tokens, [ref]$parseErrors)
        Assert ($parseErrors.Count -eq 0) 'The verifier could not be parsed.'
        $definitions = @($ast.FindAll({ param($node) $node -is [System.Management.Automation.Language.AssignmentStatementAst] -and $node.Left.Extent.Text -eq '$uiTests' }, $true))
        Assert ($definitions.Count -eq 1) 'The UI gate must have one canonical test list.'
        $listed = @($definitions[0].Right.FindAll({ param($node) $node -is [System.Management.Automation.Language.StringConstantExpressionAst] }, $true) | ForEach-Object { $_.Value })
        $required = @('proxy-chain-settings.spec.ts','proxy-chain-errors.spec.ts','proxy-chain-policy.spec.ts','settings-save.spec.ts','settings-secret.spec.ts','profile-password.spec.ts','sidebar-simple.spec.ts','sidebar.spec.ts','personalization.spec.ts','list-order.spec.ts','nested-folders.spec.ts','folders.spec.ts','profile-defaults.spec.ts','tnb-extract.spec.ts','tnb-locations.spec.ts','settings.spec.ts','engine-update.spec.ts','profile-window-maximized.spec.ts','proxyshard-v2.spec.ts','team-created.spec.ts')
        foreach ($name in $required) { Assert ($name -in $listed) "The canonical UI gate omits $name" }
        foreach ($name in @('profile-route.spec.ts','profile-route-summary.spec.ts')) { Assert ($name -in $listed) "The canonical route UI gate omits $name" }
        foreach ($name in @('ps-trial.spec.ts', 'pc17-theme-shortcuts.spec.ts', 'proxy-export-safety.spec.ts', 'provider-defaults.spec.ts')) { Assert ($name -in $listed) "The canonical stable-release UI gate omits $name" }
        Assert (($listed | Sort-Object -Unique).Count -eq $listed.Count) 'The canonical UI test list has duplicates.'
        Assert ($verify.Contains('foreach ($uiTest in $uiTests)') -and $verify.Contains('Test-Path -LiteralPath (Join-Path $candidate "e2e/$uiTest") -PathType Leaf')) 'Every required UI test must be checked before running.'
        Assert ($verify.Contains("foreach (`$uiTest in `$uiTests)") -and $verify.Contains("Invoke-ProxyChainTimedCommand ('ui-browser-' + [IO.Path]::GetFileNameWithoutExtension(`$uiTest))")) 'Playwright must consume the checked canonical UI test list.'
    }
    Case 'portable-build-never-enters-an-installer-bundler' {
        $script=Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'build-portable.ps1')
        Assert ($script.Contains('& npx tauri build --no-bundle --target x86_64-pc-windows-msvc')) 'Portable compilation still invokes installer bundling.'
        Assert ($script.Contains("build_command='npx tauri build --no-bundle --target x86_64-pc-windows-msvc'")) 'Build receipt omits the actual no-bundle command.'
    }
    Case 'cargo-target-directory-default-relative-and-absolute' {
        $suffix='x86_64-pc-windows-msvc/release'
        Assert ((Get-ProxyChainReleaseDirectory $candidate1 '') -eq (Join-Path $candidate1 "src-tauri/target/$suffix")) 'Default Cargo target path changed.'
        Assert ((Get-ProxyChainReleaseDirectory $candidate1 'build-output') -eq (Join-Path $candidate1 "build-output/$suffix")) 'Relative Cargo target directory is not relative to the candidate working directory.'
        $outside=Join-Path $root 'shared-target'
        Assert ((Get-ProxyChainReleaseDirectory $candidate1 $outside) -eq (Join-Path $outside $suffix)) 'Absolute CARGO_TARGET_DIR was ignored.'
    }
    Case 'silent-success-still-has-a-hashed-step-log' {
        $receipt = Invoke-ProxyChainLoggedCommand -Name 'silent-success' -Command 'pwsh' -Arguments @('-NoProfile','-NonInteractive','-Command','exit 0') -OutputDirectory $root
        $log = Join-Path $root $receipt.log
        Assert ($receipt.status -eq 'passed' -and (Test-Path -LiteralPath $log -PathType Leaf)) 'A successful silent tool has no step evidence.'
        Assert ((Get-Item -LiteralPath $log).Length -eq 0) 'Silent tool log was populated with fabricated output.'
        Assert ($receipt.sha256 -eq (Get-FileHash -LiteralPath $log -Algorithm SHA256).Hash.ToLowerInvariant()) 'Silent tool log hash did not match its actual bytes.'
    }
    Case 'silent-failure-preserves-log-and-blocks-the-gate' {
        Refused { Invoke-ProxyChainLoggedCommand -Name 'silent-failure' -Command 'pwsh' -Arguments @('-NoProfile','-NonInteractive','-Command','exit 7') -OutputDirectory $root } 'failed with exit code 7'
        Assert (Test-Path -LiteralPath (Join-Path $root 'silent-failure.log') -PathType Leaf) 'Failure log was not preserved.'
    }
    Case 'external-playwright-config-starts-vite-in-candidate-directory' {
        $config=New-ProxyChainPlaywrightConfig $candidate1 $root 'C:/synthetic/node.exe' 43127
        Assert ($config.webServer.cwd -eq [IO.Path]::GetFullPath($candidate1)) 'Vite would start in the proof directory instead of the candidate.'
        Assert ($config.testDir -eq (Join-Path $candidate1 'e2e')) 'UI tests do not belong to the candidate source.'
        Assert ($config.outputDir -eq (Join-Path $root 'playwright-results')) 'Browser evidence was put inside candidate source.'
        Assert ($config.workers -eq 1 -and $config.fullyParallel -eq $false) 'UI integration gates must not flood the candidate Vite server with parallel workers.'
    }
    $normalized = Join-Path $root 'normalized-source'
    New-Item -ItemType Directory -Path $normalized | Out-Null
    Invoke-Git init $normalized | Out-Null
    Invoke-Git -C $normalized config user.name 'Synthetic test' | Out-Null
    Invoke-Git -C $normalized config user.email 'synthetic@example.invalid' | Out-Null
    Invoke-Git -C $normalized config core.autocrlf true | Out-Null
    $normalFile=Join-Path $normalized 'generated.txt'
    [IO.File]::WriteAllText($normalFile, "alpha`r`nbeta`r`n")
    Invoke-Git -C $normalized add . | Out-Null
    Invoke-Git -C $normalized -c commit.gpgsign=false commit -m normalized-baseline | Out-Null
    Case 'lf-generator-with-identical-git-blob-remains-clean' {
        [IO.File]::WriteAllText($normalFile, "alpha`nbeta`n")
        $indexed=[string](Invoke-Git -C $normalized rev-parse HEAD:generated.txt)
        $written=[string](Invoke-Git -C $normalized hash-object --path generated.txt generated.txt)
        Assert ($indexed -eq $written) 'Line-ending fixture did not preserve the normalized Git blob.'
        Assert-ProxyChainCleanSource $normalized
    }
    Case 'actual-unstaged-change-is-refused' {
        [IO.File]::WriteAllText($normalFile, "changed`nbeta`n")
        Refused { Assert-ProxyChainCleanSource $normalized } 'unstaged changes'
        Invoke-Git -C $normalized restore --source HEAD --worktree -- generated.txt | Out-Null
    }
    Case 'actual-staged-change-is-refused' {
        [IO.File]::WriteAllText($normalFile, "staged change`nbeta`n")
        Invoke-Git -C $normalized add -- generated.txt | Out-Null
        Refused { Assert-ProxyChainCleanSource $normalized } 'staged changes'
        Invoke-Git -C $normalized restore --source HEAD --staged --worktree -- generated.txt | Out-Null
    }
    Case 'untracked-source-file-is-refused' {
        [IO.File]::WriteAllText((Join-Path $normalized 'untracked.txt'), 'synthetic data')
        Refused { Assert-ProxyChainCleanSource $normalized } 'untracked files'
    }
} finally {
    Json (Join-Path $root 'offline-test-results.json') @{schema=1;kind='proxy-chain-pipeline-offline-test';completed_at_utc=[DateTime]::UtcNow.ToString('o');fixture_only=$true;results=@($results.ToArray())}
    Write-Output "Offline evidence: $root"
}
