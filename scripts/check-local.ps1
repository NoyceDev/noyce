# Runs on Windows what CI runs, so a change is checked before it is pushed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-local.ps1 [-SkipE2E] [-E2EGrep <pattern>] [-Quick] [-RustPackages a,b] [-E2ESpecs e2e/x.spec.ts,e2e/y.spec.ts]
# -Quick: skips Rust entirely when the branch changes no .rs or Cargo files; otherwise fmt, plus
# clippy and tests only for -RustPackages. E2E runs only the -E2ESpecs spec files.
# CI on the integration branch runs everything.
# Parallel worktrees each claim one of three build lanes (..\gnomcode-build\lane-N, override
# with GNOMCODE_CHECK_LANES). The binary under test is copied out of the lane, so parallel
# checks never test each other's builds.
param(
  [switch]$SkipE2E,
  [string]$E2EGrep = '',
  [switch]$Quick,
  [string[]]$RustPackages = @(),
  [string[]]$E2ESpecs = @()
)
$ErrorActionPreference = 'Continue'
# Local e2e is opt-in (GNOMCODE_LOCAL_E2E=1): CI on next runs the full e2e suite, and a local
# full app build costs 15+ minutes when many worktrees check at once.
if (-not $env:GNOMCODE_LOCAL_E2E) { $SkipE2E = $true }
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$failed = @()

# Build lanes: cargo lets one build use a target dir at a time, so parallel checks from
# several worktrees each take the first free lane instead of queueing on one folder.
# A lane is claimed for the whole run; a lane whose owner process is gone is reclaimed.
$laneRoot = if ($env:GNOMCODE_CHECK_LANES) { $env:GNOMCODE_CHECK_LANES } else { Join-Path (Split-Path $root -Parent) 'gnomcode-build' }
$laneCount = if ($env:GNOMCODE_CHECK_LANE_COUNT) { [int]$env:GNOMCODE_CHECK_LANE_COUNT } else { 10 }
$laneLock = $null
while (-not $laneLock) {
  foreach ($i in 1..$laneCount) {
    $lane = Join-Path $laneRoot "lane-$i"
    New-Item -ItemType Directory -Force -Path $lane | Out-Null
    $claim = Join-Path $lane '.claimed-by'
    if (Test-Path $claim) {
      $owner = Get-Content $claim -ErrorAction SilentlyContinue
      if ($owner -and (Get-Process -Id $owner -ErrorAction SilentlyContinue)) { continue }
      Remove-Item $claim -Force -ErrorAction SilentlyContinue
    }
    try {
      $stream = [System.IO.File]::Open($claim, 'CreateNew', 'Write')
      $bytes = [Text.Encoding]::ASCII.GetBytes("$PID"); $stream.Write($bytes, 0, $bytes.Length); $stream.Close()
      $laneLock = $claim; $env:CARGO_TARGET_DIR = $lane; break
    } catch { continue }
  }
  if (-not $laneLock) { Write-Host '==> all build lanes busy, waiting'; Start-Sleep -Seconds 10 }
}
Write-Host "==> build lane: $env:CARGO_TARGET_DIR"
# Lanes are shared by worktrees. Cargo decides freshness of workspace crates by file times, so a
# lane last used by another worktree can reuse that worktree's gnomcode-* builds. When the lane
# changes worktree, drop only the workspace crates' fingerprints; dependencies stay cached.
$ownerFile = Join-Path $env:CARGO_TARGET_DIR '.worktree'
if ((Get-Content $ownerFile -ErrorAction SilentlyContinue) -ne $root) {
  Get-ChildItem (Join-Path $env:CARGO_TARGET_DIR 'debug\.fingerprint') -Directory -Filter 'gnomcode*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
  Set-Content -Path $ownerFile -Value $root
}
# Check builds need no debugger info or incremental cache (useless across worktrees):
# much smaller lanes and faster links. Panics and test failures still show file:line.
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
try {

function Step($name, [scriptblock]$body) {
  Write-Host "==> $name"
  & $body
  if ($LASTEXITCODE -ne 0) { $script:failed += $name; Write-Host "    FAILED: $name" }
}

if ($Quick) {
  # Files this branch changes against the integration branch, committed or not.
  # Working tree vs the tip of next: counts this branch's own edits, committed or not, and never
  # files a not-yet-committed merge of next brought in.
  $changed = @(git diff --name-only origin/next 2>$null) + @(git ls-files --others --exclude-standard 2>$null)
  $rustChanged = @($changed | Where-Object { $_ -match '\.rs$|Cargo\.(toml|lock)$' }).Count -gt 0
  if (-not $rustChanged) {
    Write-Host '==> Rust: no .rs or Cargo changes, skipping fmt, clippy and tests (CI on next runs them)'
  } else {
    Step 'cargo fmt' { cargo fmt --all --check }
    if ($RustPackages.Count) {
      $pkgArgs = $RustPackages | ForEach-Object { '-p', $_ }
      Step 'cargo clippy (changed packages)' { cargo clippy @pkgArgs --all-targets -- -D warnings 2>&1 | Select-Object -Last 15 }
    } else {
      Write-Host '    No -RustPackages given: pass the changed crates so clippy and tests can run on them'
      $script:failed += 'rust packages not given'
    }
    foreach ($pkg in $RustPackages) { Step "cargo test -p $pkg" { cargo test -p $pkg 2>&1 | Select-String -Pattern 'test result|FAILED|panicked' } }
  }
} else {
  Step 'rust quality gate' { powershell -NoProfile -ExecutionPolicy Bypass -File .agents/skills/rust-quality-gate/scripts/check.ps1 }
}

Step 'web install' { Push-Location web; if (-not (Test-Path node_modules)) { npm ci --no-audit --no-fund | Out-Null }; Pop-Location; $global:LASTEXITCODE = 0 }
Step 'web unit tests' { Push-Location web; node --test test/*.test.mjs | Select-Object -Last 8; Pop-Location }
Step 'web typecheck' { Push-Location web; npm run -s typecheck; Pop-Location }
Step 'web lint' { Push-Location web; npm run -s lint | Select-Object -Last 2; Pop-Location }

Step 'desktop install' { Push-Location apps/desktop; if (-not (Test-Path node_modules)) { npm ci --no-audit --no-fund | Out-Null }; Pop-Location; $global:LASTEXITCODE = 0 }
Step 'desktop lint' { Push-Location apps/desktop; npm run -s lint; Pop-Location }
Step 'desktop typecheck' { Push-Location apps/desktop; npm run -s typecheck; Pop-Location }
Step 'desktop tests' { Push-Location apps/desktop; npm test 2>&1 | Select-Object -Last 8; Pop-Location }

if (-not $SkipE2E) {
  $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
  $lock = Join-Path $target '.gnomcode-e2e-build.lock'
  New-Item -ItemType Directory -Force -Path $target | Out-Null
  while ($true) {
    try { New-Item -ItemType Directory -Path $lock -ErrorAction Stop | Out-Null; break } catch { Start-Sleep -Seconds 5 }
  }
  $binary = Join-Path $root 'target-e2e\gnomcode.exe'
  try {
    Step 'embed console' { node scripts/build-local-console.mjs | Select-Object -Last 1 }
    Step 'build gnomcode' { cargo build -p gnomcode 2>$null }
    New-Item -ItemType Directory -Force -Path (Split-Path $binary) | Out-Null
    Copy-Item (Join-Path $target 'debug\gnomcode.exe') $binary -Force
  } finally {
    Remove-Item $lock -Force -Recurse -ErrorAction SilentlyContinue
  }
  $env:GNOMCODE_BINARY = $binary
  $out = Join-Path $root 'web\test-results'
  Step 'e2e' {
    Push-Location web
    if ($Quick -and $E2ESpecs.Count) { npx playwright test @E2ESpecs --reporter=line --output=$out | Select-Object -Last 12 }
    elseif ($E2EGrep) { npx playwright test --reporter=line -g $E2EGrep --output=$out | Select-Object -Last 12 }
    else { npx playwright test --reporter=line --output=$out | Select-Object -Last 12 }
    Pop-Location
  }
}

} finally {
  Remove-Item $laneLock -Force -ErrorAction SilentlyContinue
}

if ($failed.Count) { Write-Host "CHECKS FAILED: $($failed -join ', ')"; exit 1 }
Write-Host 'ALL LOCAL CHECKS PASSED'
