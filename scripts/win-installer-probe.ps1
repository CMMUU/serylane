param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
# Temporary probe only: execute exactly the final gate's functions with an
# accelerated poll and explicit fixture controls; omit its release baselines.
$gate = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'test-windows-installers.ps1') -Raw
$marker = '# The shared runner IP can exhaust'
$end = $gate.IndexOf($marker, [StringComparison]::Ordinal)
if ($end -lt 0) { throw 'Cannot isolate the final gate functions.' }
$prefix = $gate.Substring(0,$end)
if ([regex]::Matches($prefix,'Start-Sleep -Milliseconds 400').Count -ne 1) { throw 'Expected one wizard poll.' }
$prefix = $prefix.Replace('Start-Sleep -Milliseconds 400','Start-Sleep -Milliseconds 1')
$env:SERYLANE_PROBE_ARCHIVE = $Package
$tail = @'
$current = $env:SERYLANE_PROBE_ARCHIVE
$expectedHash = '3AB82E802051A2CD5816AC3FB4EF71299CE4494969E423887A2B8C671193B9C8'
if ((Get-FileHash -LiteralPath $current).Hash -ne $expectedHash) { throw 'Unexpected archived installer digest.' }
& node (Join-Path $repo 'scripts/verify-update-signature.mjs') (Join-Path $repo 'src-tauri/tauri.conf.json') $current "$current.sig"
if ($LASTEXITCODE -ne 0) { throw 'Archived installer signature verification failed.' }
Write-Host "Fixed-driver stress: artifact $expectedHash; 1ms poll; UserInteractive=$([Environment]::UserInteractive); session=$((Get-Process -Id $PID).SessionId); SESSIONNAME=$env:SESSIONNAME."
for ($attempt = 1; $attempt -le 20; $attempt++) {
    Test-InteractiveLanguage $current (Join-Path $testRoot "cancel-$attempt") $true
    Write-Host "PASS: fixed-driver 1ms stress cancellation $attempt/20 (space path)."
}
for ($attempt = 1; $attempt -le 3; $attempt++) {
    Test-InteractiveLanguage $current (Join-Path $testRoot "install-$attempt") $false
    Reset-FixtureInstallLocations
    Write-Host "PASS: fixed-driver 1ms stress install $attempt/3 (space path)."
}
$testRoot = Join-Path $env:RUNNER_TEMP ('serylane-probe-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot | Out-Null
if ($testRoot -match '\s') { throw 'No-space control directory has spaces.' }
Test-InteractiveLanguage $current (Join-Path $testRoot 'cancel') $true
Write-Host 'PASS: fixed-driver 1ms cancellation (no-space path).'
foreach ($mode in @('/S','/P')) {
    $directory = Join-Path $testRoot ('mode-' + $mode.Substring(1))
    $watch = [Diagnostics.Stopwatch]::StartNew()
    Run-Installer $current "$mode /D=$directory"
    if (!(Test-Path -LiteralPath (Join-Path $directory 'serylane.exe'))) { throw "Control mode $mode did not install the actual application." }
    if (Test-Path -LiteralPath (Join-Path $dataRoot 'install-language')) { throw "Control mode $mode persisted a language." }
    Write-Host "PASS: control mode=$mode; elapsedMs=$($watch.ElapsedMilliseconds); actual binary present; language handoff absent."
    Uninstall-Package $current $directory
    Reset-FixtureInstallLocations
}
'@
$generated = Join-Path $PSScriptRoot 'test-windows-installers-probe-generated.ps1'
try {
    [IO.File]::WriteAllText($generated, $prefix + "`n" + $tail, [Text.UTF8Encoding]::new($false))
    & $generated -Architecture arm64
} finally { Remove-Item -LiteralPath $generated -Force -ErrorAction SilentlyContinue }
