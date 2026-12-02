# Runs on Windows what CI runs, so a change is checked before it is pushed.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-local.ps1 [-SkipE2E] [-E2EGrep <pattern>] [-Quick] [-RustPackages a,b] [-E2ESpecs e2e/x.spec.ts,e2e/y.spec.ts]
# -Quick: skips Rust entirely when the branch changes no .rs or Cargo files; otherwise fmt, plus
# clippy and tests only for -RustPackages. E2E runs only the -E2ESpecs spec files.
# CI on the integration branch runs everything.
# Several worktrees may share one CARGO_TARGET_DIR. The build that produces the
# gnomcode binary under test runs under a lock and the binary is copied out, so
# parallel checks never test each other's builds.
param(
  [switch]$SkipE2E,
  [string]$E2EGrep = '',
  [switch]$Quick,
  [string[]]$RustPackages = @(),
  [string[]]$E2ESpecs = @()
)
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$failed = @()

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

if ($failed.Count) { Write-Host "CHECKS FAILED: $($failed -join ', ')"; exit 1 }
Write-Host 'ALL LOCAL CHECKS PASSED'
