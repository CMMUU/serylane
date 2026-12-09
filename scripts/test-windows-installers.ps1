param([Parameter(Mandatory)][ValidateSet('x64','arm64')][string]$Architecture, [string]$ProbeInstaller, [int]$ProbeRepeat = 16, [int]$ProbePollMs = 400, [switch]$ProbeTraceSuccessful)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
# Deliberately restricted to disposable GitHub-hosted Windows machines. Never
# execute installer acceptance on a developer's active proxy computer.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REPOSITORY -ne 'CMMUU/serylane' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Installer acceptance is restricted to disposable Serylane GitHub-hosted Windows runners.'
}
$repo = Split-Path $PSScriptRoot -Parent
$version = (Get-Content -LiteralPath (Join-Path $repo 'package.json') -Raw | ConvertFrom-Json).version
$testRoot = Join-Path $env:RUNNER_TEMP ('serylane install ' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot | Out-Null
$dataRoot = Join-Path $env:APPDATA 'com.cmmuu.mihomodesktop'
if (Test-Path -LiteralPath $dataRoot) { throw 'Runner contains existing application data; refusing to touch it.' }
foreach ($brand in @('RouteDeck','Serylane')) {
    if (Test-Path -LiteralPath "HKCU:\Software\cmmuu\$brand") {
        throw 'Runner contains existing product installation records; refusing to touch them.'
    }
}
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approvalKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
if (Test-Path -LiteralPath $approvalKey) {
    foreach ($brand in @('RouteDeck','Serylane')) {
        if ($null -ne (Get-Item -LiteralPath $approvalKey).GetValue($brand, $null)) {
            throw 'Runner contains a pre-existing product startup approval.'
        }
    }
}
$proxyKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
function Read-Run([string]$name) {
    if (!(Test-Path -LiteralPath $runKey)) { return $null }
    # The registry provider throws a terminating exception for a missing value,
    # even with SilentlyContinue. Missing startup entries are the expected case.
    (Get-Item -LiteralPath $runKey).GetValue($name, $null)
}
if ((Read-Run 'Serylane') -or (Read-Run 'RouteDeck')) { throw 'Runner contains an existing login registration.' }
function Proxy-Snapshot {
    $value = Get-ItemProperty -LiteralPath $proxyKey
    $fields = [ordered]@{}
    foreach ($name in @('ProxyEnable','ProxyServer','ProxyOverride','AutoConfigURL')) {
        $fields[$name] = if ($value.PSObject.Properties[$name]) { $value.$name } else { $null }
    }
    $fields | ConvertTo-Json -Compress
}
$proxyBefore = Proxy-Snapshot
function Test-JournalReady([string]$path, [DateTime]$startedAt) {
    # App logs are atomically replaced. Test-Path followed by Get-Item races
    # with removal/rename; one metadata read treats a missing file as the .NET
    # 1601 UTC sentinel while retaining real I/O errors and the startup deadline.
    [IO.File]::GetLastWriteTimeUtc($path) -ge $startedAt.ToUniversalTime()
}
# Deterministic readiness regression checks, restricted by the runner guard
# above and using only this invocation's disposable directory.
$readinessProbe = Join-Path $testRoot 'readiness-probe.json'
$readinessStart = [DateTime]::UtcNow.AddMinutes(-1)
if (Test-JournalReady $readinessProbe $readinessStart) { throw 'A missing journal was considered ready.' }
[IO.File]::WriteAllText($readinessProbe, 'readiness fixture')
[IO.File]::SetLastWriteTimeUtc($readinessProbe, $readinessStart.AddMinutes(-1))
if (Test-JournalReady $readinessProbe $readinessStart) { throw 'A stale journal was considered ready.' }
[IO.File]::SetLastWriteTimeUtc($readinessProbe, $readinessStart.AddSeconds(1))
if (!(Test-JournalReady $readinessProbe $readinessStart)) { throw 'A fresh journal was not considered ready.' }
[IO.File]::Move($readinessProbe, "$readinessProbe.moved")
if (Test-JournalReady $readinessProbe $readinessStart) { throw 'A journal replacement gap was considered ready.' }
Remove-Item -LiteralPath "$readinessProbe.moved"
Write-Host 'PASS: journal readiness handles missing, stale, fresh and replacement-gap states.'
# Process.MainWindowHandle may select Tauri's tray/event-loop helper window.
# Inspect the actual named application window, including hidden top-level windows.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class InstallerWindows {
    public delegate bool Callback(IntPtr handle, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Callback callback, IntPtr parameter);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr handle, out uint process);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr handle, StringBuilder text, int maximum);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr handle, StringBuilder name, int maximum);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr handle);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr handle);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr handle, int id);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr handle, int index);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr handle, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr handle, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr handle, uint message, IntPtr wparam, StringBuilder text);
    [DllImport("kernel32.dll", ExactSpelling=true)] static extern bool GetUserPreferredUILanguages(uint flags, out uint count, IntPtr buffer, ref uint size);
    public sealed class Window { public string Title; public bool Visible; public IntPtr Handle; public string Class; public uint Owner; }
    public static Window[] AllWindows() { return ForProcess(-1); }
    public static string LastControlScan = "";
    public static Window[] ForProcess(int process) {
        var found = new List<Window>();
        EnumWindows((handle, parameter) => {
            uint owner; GetWindowThreadProcessId(handle, out owner);
            if (process == -1 || owner == process) {
                var title = new StringBuilder(512);
                GetWindowText(handle, title, title.Capacity);
                var name = new StringBuilder(128);
                GetClassName(handle, name, name.Capacity);
                found.Add(new Window { Title=title.ToString(), Visible=IsWindowVisible(handle), Handle=handle, Class=name.ToString(), Owner=owner });
            }
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
    public static string[] PreferredLanguages() {
        uint count, size = 0;
        if (!GetUserPreferredUILanguages(8, out count, IntPtr.Zero, ref size)) return new string[0];
        IntPtr buffer = Marshal.AllocHGlobal(checked((int)size * 2));
        try {
            if (!GetUserPreferredUILanguages(8, out count, buffer, ref size)) return new string[0];
            return Marshal.PtrToStringUni(buffer, (int)size).Split(new char[] {'\0'}, StringSplitOptions.RemoveEmptyEntries);
        } finally {
            Marshal.FreeHGlobal(buffer);
        }
    }
    public static IntPtr LanguageList(IntPtr window) {
        IntPtr result = IntPtr.Zero;
        var scan = new List<string>();
        EnumChildWindows(window, (handle, unused) => {
            var name = new StringBuilder(32);
            GetClassName(handle, name, name.Capacity);
            if (IsWindowVisible(handle)) {
                string kind = name.ToString();
                if (kind == "ComboBox") {
                    int count = SendMessage(handle, 0x146, IntPtr.Zero, IntPtr.Zero).ToInt32();
                    scan.Add(kind + " count=" + count);
                    if (count == 12) {
                        result = handle;
                        return false;
                    }
                } else { scan.Add(kind); }
            }
            return true;
        }, IntPtr.Zero);
        LastControlScan = String.Join(",", scan);
        return result;
    }
    public static string LanguageLabel(IntPtr list, int index) {
        var label = new StringBuilder(128);
        SendMessage(list, 0x148, (IntPtr)index, label); // CB_GETLBTEXT.
        return label.ToString();
    }
    public static int SelectedLanguage(IntPtr list) {
        return SendMessage(list, 0x147, IntPtr.Zero, IntPtr.Zero).ToInt32();
    }
    public static void SelectLanguage(IntPtr list, int index) {
        SendMessage(list, 0x14e, (IntPtr)index, IntPtr.Zero);
    }
    public static bool UncheckRunApplication(IntPtr window) {
        bool found = false;
        EnumChildWindows(window, (handle, unused) => {
            var name = new StringBuilder(32);
            GetClassName(handle, name, name.Capacity);
            // The native finish page's Run checkbox includes the product name.
            if (IsWindowVisible(handle) && name.ToString() == "Button" && (GetWindowLong(handle, -16) & 0xf) == 3) {
                var text = new StringBuilder(256);
                SendMessage(handle, 0xd, (IntPtr)text.Capacity, text);
                if (text.ToString().Contains("Serylane")) {
                    SendMessage(handle, 0xf1, IntPtr.Zero, IntPtr.Zero); // BM_SETCHECK.
                    found = true;
                    return false;
                }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static bool PressButton(IntPtr window, int control) {
        IntPtr button = GetDlgItem(window, control);
        return button != IntPtr.Zero && IsWindowEnabled(button)
            && PostMessage(window, 0x111, (IntPtr)control, button); // WM_COMMAND.
    }
}
'@
function Run-Installer([string]$file, [string]$arguments) {
    $process = Start-Process -FilePath $file -ArgumentList $arguments -PassThru -WindowStyle Hidden
    if (!$process.WaitForExit(180000)) { throw 'Installer did not finish within three minutes.' }
    if ($process.ExitCode -notin @(0,3010)) { throw "Installer failed with exit code $($process.ExitCode)." }
}
function Install-Package([string]$file, [string]$directory) {
    if ($file.EndsWith('.msi')) {
        Run-Installer 'msiexec.exe' "/i `"$file`" /qn /norestart INSTALLDIR=`"$directory`""
    } else {
        Run-Installer $file "/S /D=$directory"
    }
}
function Uninstall-Package([string]$file, [string]$directory) {
    $resolved = [IO.Path]::GetFullPath($directory)
    if (!$resolved.StartsWith([IO.Path]::GetFullPath($testRoot) + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Uninstall target escaped the disposable test directory.'
    }
    if ($file.EndsWith('.msi')) {
        Run-Installer 'msiexec.exe' "/x `"$file`" /qn /norestart"
    } else {
        Run-Installer (Join-Path $resolved 'uninstall.exe') '/S'
    }
    # NSIS can hand off to its temporary uninstaller process before exiting.
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    while ((Test-Path -LiteralPath (Join-Path $resolved 'serylane.exe')) -and [DateTime]::UtcNow -lt $deadline) {
        Start-Sleep -Milliseconds 500
    }
    if (Test-Path -LiteralPath (Join-Path $resolved 'serylane.exe')) { throw 'Uninstall left the main executable behind.' }
    Start-Sleep -Seconds 1
}
function Read-InitialLanguage([string]$executable, [string]$preference, [bool]$pending) {
    $settingsPath = Join-Path $dataRoot 'settings.json'
    $handoff = Join-Path $dataRoot 'install-language'
    $process = Start-Process -FilePath $executable -PassThru
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        do {
            Start-Sleep -Milliseconds 250
            if ($process.HasExited) { throw 'The fresh application exited during startup.' }
            $ready = (Test-Path -LiteralPath $settingsPath) -and !(Test-Path -LiteralPath $handoff)
        } until ($ready -or [DateTime]::UtcNow -ge $deadline)
        if (!$ready) { throw 'The packaged app did not finish initializing the language.' }
        $settings = Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json
        if ($settings.locale -ne $preference -or $settings.languageSelectionPending -ne $pending) {
            throw 'The packaged app did not initialize the expected first-run language.'
        }
    } finally {
        if (!$process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    }
}
function Write-InstallerProbeState([string]$directory) {
    Write-Host "PROBE state: UserInteractive=$([Environment]::UserInteractive); SESSIONNAME=$env:SESSIONNAME; PowerShellSession=$((Get-Process -Id $PID).SessionId); destination=$directory"
    Write-Host "PROBE matching processes: $(@(Get-Process | Where-Object { $_.ProcessName -match 'Serylane|RouteDeck|setup' } | Select-Object Id,ProcessName,SessionId,Path,MainWindowTitle) | ConvertTo-Json -Depth 4 -Compress)"
    $registry = @('HKCU:\Software\cmmuu','HKCU:\Software\WOW6432Node\cmmuu','HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RouteDeck','HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RouteDeck')
    foreach ($path in $registry) {
        if (Test-Path -LiteralPath $path) {
            foreach ($key in @(Get-Item -LiteralPath $path) + @(Get-ChildItem -LiteralPath $path -Recurse)) {
                $values = [ordered]@{}
                foreach ($name in $key.GetValueNames()) { $values[$name] = $key.GetValue($name) }
                Write-Host "PROBE registry $($key.Name): $($values | ConvertTo-Json -Depth 3 -Compress)"
            }
        } else { Write-Host "PROBE absent registry $path" }
    }
    foreach ($root in @($testRoot,$dataRoot,$directory)) {
        if (Test-Path -LiteralPath $root) {
            Write-Host "PROBE files $root : $(@(Get-ChildItem -LiteralPath $root -Recurse -Force | Select-Object FullName,Length) | ConvertTo-Json -Compress)"
        } else { Write-Host "PROBE absent path $root" }
    }
    $handoff = Join-Path $dataRoot 'install-language'
    if (Test-Path -LiteralPath $handoff) { Write-Host "PROBE install-language=$((Get-Content -LiteralPath $handoff -Raw))" }
}
function Test-InteractiveLanguage([string]$file, [string]$directory, [bool]$cancel) {
    $handoff = Join-Path $dataRoot 'install-language'
    $settings = Join-Path $dataRoot 'settings.json'
    $languageManifest = Get-Content -LiteralPath (Join-Path $repo 'locales/manifest.json') -Raw | ConvertFrom-Json
    $choices = @($languageManifest | ForEach-Object { $_.id })
    $default = 'en'
    foreach ($language in [InstallerWindows]::PreferredLanguages()) {
        $parts = $language.Split('-')
        $id = $parts[0]
        if ($id -eq 'zh') {
            $id = if ($parts.Count -gt 1 -and $parts[1] -in @('Hant','TW','HK','MO')) { 'zh-Hant' } else { 'zh-Hans' }
        }
        if ($id -eq 'pt') { $id = 'pt-BR' }
        if ($id -in $choices) { $default = $id; break }
    }
    $trace = [System.Collections.Generic.List[string]]::new()
    $previous = ''
    $eventSource = 'InstallerProbe-' + [guid]::NewGuid().ToString('N')
    $eventRegistered = $false
    try {
        $null = Register-CimIndicationEvent -Query 'SELECT * FROM Win32_ProcessStartTrace' -SourceIdentifier $eventSource
        $eventRegistered = $true
    } catch { $trace.Add("Process start trace subscription unavailable: $_") }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $before = @(Get-Process | Where-Object { $_.ProcessName -match 'Serylane|RouteDeck|setup' } | Select-Object Id,ProcessName,SessionId,Path,MainWindowTitle)
    $process = Start-Process -FilePath $file -ArgumentList "/D=$directory" -PassThru
    $seen = $false
    $finished = $false
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(140)
        while (!$process.HasExited -and [DateTime]::UtcNow -lt $deadline) {
            foreach ($window in [InstallerWindows]::ForProcess($process.Id)) {
                if (!$window.Visible) { continue }
                $list = [InstallerWindows]::LanguageList($window.Handle)
                $snapshot = "pid=$($window.Owner) title=$($window.Title) class=$($window.Class); children=$([InstallerWindows]::LastControlScan)"
                if ($snapshot -ne $previous) { $trace.Add("$($timer.ElapsedMilliseconds)ms $snapshot"); $previous = $snapshot }
                if ($list -ne [IntPtr]::Zero -and !$seen) {
                    for ($index = 0; $index -lt $choices.Count; $index++) {
                        if ([InstallerWindows]::LanguageLabel($list, $index) -cne $languageManifest[$index].name) {
                            throw "The native setup language label differs at index $index."
                        }
                    }
                    if ([string]::IsNullOrWhiteSpace([InstallerWindows]::LanguageLabel($list, 11))) {
                        throw 'The native setup is missing the follow-system choice.'
                    }
                    $selected = [InstallerWindows]::SelectedLanguage($list)
                    if ($selected -lt 0 -or $selected -ge $choices.Count -or $choices[$selected] -ne $default) {
                        throw "The native setup did not preselect the system match ($default)."
                    }
                    $seen = $true
                    [InstallerWindows]::SelectLanguage($list, [array]::IndexOf($choices, 'ja'))
                    if ($cancel) { [void][InstallerWindows]::PressButton($window.Handle, 2); continue }
                }
                if ($seen -and $cancel) {
                    [void][InstallerWindows]::PressButton($window.Handle, 6)
                    continue
                }
                if ([InstallerWindows]::UncheckRunApplication($window.Handle)) { $finished = $true }
                $posted = [InstallerWindows]::PressButton($window.Handle, 1)
                if ($posted -and $trace.Count -lt 300) { $trace.Add("$($timer.ElapsedMilliseconds)ms Next posted ($snapshot)") }
            }
            Start-Sleep -Milliseconds $ProbePollMs
        }
        if (!$process.HasExited -or !$seen) {
            $exit = if ($process.HasExited) { $process.ExitCode } else { 'running' }
            Write-Host "PROBE installer=$file; pid=$($process.Id); elapsedMs=$($timer.ElapsedMilliseconds); exit=$exit; cancel=$cancel; fileSHA256=$((Get-FileHash -LiteralPath $file).Hash)"
            Write-Host "PROBE before matching processes: $($before | ConvertTo-Json -Depth 4 -Compress)"
            foreach ($line in $trace) { Write-Host "PROBE timeline: $line" }
            try {
                $events = @(Get-Event -SourceIdentifier $eventSource -ErrorAction SilentlyContinue | ForEach-Object { $_.SourceEventArgs.NewEvent })
                $treeIds = @($process.Id)
                do {
                    $oldCount = $treeIds.Count
                    $treeIds = @($treeIds + @($events | Where-Object { $_.ParentProcessID -in $treeIds } | ForEach-Object { $_.ProcessID }) | Sort-Object -Unique)
                } until ($oldCount -eq $treeIds.Count)
                Write-Host "PROBE process starts (tree or same name): $(@($events | Where-Object { $_.ProcessID -in $treeIds -or $_.ProcessName -match 'Serylane|RouteDeck|setup' } | Select-Object ProcessID,ParentProcessID,ProcessName,SessionID) | ConvertTo-Json -Compress)"
                Write-Host "PROBE live related processes: $(@(Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -in $treeIds -or $_.ParentProcessId -in $treeIds -or $_.Name -match 'Serylane|RouteDeck|setup' } | Select-Object ProcessId,ParentProcessId,Name,SessionId,ExecutablePath) | ConvertTo-Json -Compress)"
                Write-Host "PROBE desktop windows: $(@([InstallerWindows]::AllWindows() | Where-Object { $_.Visible -or $_.Owner -in $treeIds } | Select-Object Owner,Title,Class,Visible) | ConvertTo-Json -Compress)"
                Write-InstallerProbeState $directory
            } catch { Write-Host "PROBE diagnostic error: $_" }
            throw "The interactive installer did not reach the language page and exit. Exit=$exit; languagePageSeen=$seen; cancel=$cancel."
        }
        if ($cancel) {
            if ((Test-Path -LiteralPath $handoff) -or (Test-Path -LiteralPath $settings) -or (Test-Path -LiteralPath (Join-Path $directory 'serylane.exe'))) {
                throw 'Cancel left an install language or application files.'
            }
        } else {
            if (!$finished -or $process.ExitCode -ne 0 -or (Test-Path -LiteralPath $settings)) {
                throw 'The interactive install did not finish with automatic launch unchecked.'
            }
            if ((Get-Content -LiteralPath $handoff -Raw) -ne 'ja') { throw 'Setup lost the selected language before launch.' }
            Read-InitialLanguage (Join-Path $directory 'serylane.exe') 'ja' $false
            Uninstall-Package $file $directory
            Remove-Item -LiteralPath $dataRoot -Recurse -Force
        }
        if ($ProbeTraceSuccessful) {
            foreach ($line in $trace) { Write-Host "PROBE success timeline: $line" }
        }
        Write-Host "PASS: $Architecture NSIS native language options, default and cancellation=$cancel."
    } finally {
        if (!$process.HasExited) { Stop-Process -Id $process.Id -Force }
        if ($eventRegistered) {
            Unregister-Event -SourceIdentifier $eventSource -ErrorAction SilentlyContinue
            Get-Event -SourceIdentifier $eventSource -ErrorAction SilentlyContinue | Remove-Event -ErrorAction SilentlyContinue
        }
    }
}
function Write-Fixture([bool]$login, [bool]$legacySettings) {
    New-Item -ItemType Directory -Path $dataRoot -Force | Out-Null
    $fixtureSettings = @{
        schemaVersion=1; locale='zh-CN'; theme='system'; launchAtLogin=$login;
        silentStartup=$true; restoreLastSession=$true; showGlobalTraffic=$false;
        networkMode='system_proxy'; mixedPort=17890; controllerPort=19090;
        controllerSecret='isolated-installer-fixture'; updateChannel='stable';
        autoCheckUpdates=$false; autoDownloadUpdates=$false; updateSource='auto';
        diagnosticsRetentionDays=7; appLogRetentionDays=3
    }
    if ($legacySettings) {
        # Real pre-0.7.7 preferences never contained either of these fields.
        $fixtureSettings.Remove('silentStartup')
        $fixtureSettings.Remove('restoreLastSession')
    }
    $fixtureSettings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dataRoot 'settings.json') -Encoding utf8
    @{
        schemaVersion=1; activeProfileId=$null; activeRevisionId=$null;
        systemProxySnapshotPresent=$false; cleanShutdown=$true; desiredRunning=$false; updatedAt=$null
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $dataRoot 'state.json') -Encoding utf8
    'preserve-upgrade-data' | Set-Content -LiteralPath (Join-Path $dataRoot 'installer-sentinel.txt') -Encoding utf8
}
function Reset-FixtureInstallLocations {
    # NSIS intentionally preserves installation-location metadata on uninstall.
    # It must not redirect the next independent MSI scenario to the preceding fixture.
    foreach ($brand in @('RouteDeck','Serylane')) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Software\cmmuu\$brand", $true)
        if (!$key) { continue }
        try {
            foreach ($name in @('', 'InstallDir')) {
                $value = $key.GetValue($name, $null)
                if (!$value) { continue }
                $resolved = [IO.Path]::GetFullPath([string]$value)
                if (!$resolved.StartsWith([IO.Path]::GetFullPath($testRoot) + '\', [StringComparison]::OrdinalIgnoreCase)) {
                    throw 'Installer location is not owned by this isolated test.'
                }
                $key.DeleteValue($name, $false)
            }
        } finally { $key.Dispose() }
    }
}
function Assert-Application([string]$executable, [bool]$login, [bool]$osDisabled) {
    $settings = Get-Content -LiteralPath (Join-Path $dataRoot 'settings.json') -Raw | ConvertFrom-Json
    $quietPreference = if ($settings.PSObject.Properties['silentStartup']) { $settings.silentStartup } else { $true }
    if ($settings.networkMode -ne 'system_proxy' -or !$quietPreference -or $settings.appLogRetentionDays -ne 3) {
        throw 'Installer failed to preserve the saved settings.'
    }
    foreach ($quiet in @($true, $false)) {
        $launchArgs = @{FilePath=$executable; PassThru=$true; WindowStyle='Hidden'}
        if ($quiet) { $launchArgs.ArgumentList = '--autostart' }
        $process = Start-Process @launchArgs
        try {
            $deadline = [DateTime]::UtcNow.AddSeconds(30)
            $journal = Join-Path $dataRoot 'app-log-v1.json'
            do {
                Start-Sleep -Milliseconds 500
                $process.Refresh()
                if ($process.HasExited) { throw 'Installed application exited during startup.' }
                if ($quiet -and @([InstallerWindows]::ForProcess($process.Id) | Where-Object { $_.Title -eq 'Serylane' -and $_.Visible }).Count) {
                    throw 'Silent login briefly revealed the main window during initialization.'
                }
                $ready = Test-JournalReady $journal $process.StartTime
            } until ($ready -or [DateTime]::UtcNow -gt $deadline)
            if (!$ready) { throw 'Installed application did not reach initialized logging.' }
            Start-Sleep -Seconds 3
            $process.Refresh()
            $windows = @([InstallerWindows]::ForProcess($process.Id))
            Write-Host "Window check (quiet=$quiet): $($windows | ConvertTo-Json -Compress)"
            $main = @($windows | Where-Object { $_.Title -eq 'Serylane' })
            if ($main.Count -ne 1) { throw 'Installed application must have exactly one Serylane main window.' }
            if ($quiet -and $main[0].Visible) { throw 'Silent login unexpectedly showed the Serylane main window.' }
            if (!$quiet -and !$main[0].Visible) { throw 'Manual launch failed to show the Serylane main window.' }
            if ($quiet) {
                $duplicate = Start-Process -FilePath $executable -ArgumentList '--autostart' -PassThru -WindowStyle Hidden
                if (!$duplicate.WaitForExit(10000)) { throw 'Duplicate login failed to exit through the single-instance handler.' }
                Start-Sleep -Seconds 1
                if (@([InstallerWindows]::ForProcess($process.Id) | Where-Object { $_.Title -eq 'Serylane' -and $_.Visible }).Count) {
                    throw 'Duplicate OS login raised the hidden main window.'
                }
                $manual = Start-Process -FilePath $executable -PassThru -WindowStyle Hidden
                if (!$manual.WaitForExit(10000)) { throw 'Explicit open failed to reach the running instance.' }
                $openDeadline = [DateTime]::UtcNow.AddSeconds(5)
                do {
                    Start-Sleep -Milliseconds 200
                    $opened = @([InstallerWindows]::ForProcess($process.Id) | Where-Object { $_.Title -eq 'Serylane' -and $_.Visible }).Count -eq 1
                } until ($opened -or [DateTime]::UtcNow -gt $openDeadline)
                if (!$opened) { throw 'Explicit open did not reveal the tray-only application.' }
            }
            if ($login) {
                $entry = Read-Run 'Serylane'
                if ($entry -ne "`"$executable`" --autostart" -or (Read-Run 'RouteDeck')) {
                    throw 'Owned legacy login registration was not migrated correctly.'
                }
                if ($osDisabled) {
                    $approval = (Get-Item -LiteralPath $approvalKey).GetValue('Serylane', $null)
                    if (!$approval -or $approval[0] -ne 3) { throw 'Migration re-enabled a Task Manager-disabled login entry.' }
                }
            } elseif ((Read-Run 'Serylane') -or (Read-Run 'RouteDeck')) { throw 'Startup was enabled without consent.' }
            if ((Proxy-Snapshot) -ne $proxyBefore) { throw 'Stopped-state login changed Windows proxy settings.' }
        } finally {
            # Only this exact process, created by this fixture, is terminated.
            if (!$process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
        }
    }
}
function Assert-Shortcuts([string]$executable) {
    $shell = New-Object -ComObject WScript.Shell
    $folders = @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('CommonPrograms'),
                 [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('CommonDesktopDirectory'))
    $found = @()
    foreach ($folder in $folders) {
        if (!$folder -or !(Test-Path -LiteralPath $folder)) { continue }
        foreach ($link in (Get-ChildItem -LiteralPath $folder -Filter '*.lnk' -Recurse)) {
            if ($link.BaseName -notin @('Serylane','RouteDeck')) { continue }
            $target = $shell.CreateShortcut($link.FullName).TargetPath
            if ($target -eq $executable) {
                if ($link.BaseName -ne 'Serylane') { throw 'Owned shortcut retained the legacy display name.' }
                $found += $link.FullName
            }
        }
    }
    if (!$found.Count) { throw 'No Serylane shortcut points to the installed application.' }
}
function Invoke-InstallerFailureControls([string]$current, [string]$failedDir) {
    try {
        # If the failed test installed despite cancellation intent, remove only its owned fixture.
        if (Test-Path -LiteralPath (Join-Path $failedDir 'uninstall.exe')) {
            Uninstall-Package $current $failedDir
        }
        if (Test-Path -LiteralPath $dataRoot) {
            # Absent at the script's runner preflight; use a fresh fixture after collecting evidence.
            Remove-Item -LiteralPath $dataRoot -Recurse -Force
        }
        Reset-FixtureInstallLocations
        $testRoot = Join-Path $env:RUNNER_TEMP ('serylane-probe-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $testRoot | Out-Null
        if ($testRoot -match '\s') { throw 'Runner temp path already contains spaces; cannot make no-space control.' }
        $directory = Join-Path $testRoot 'interactive'
        try { Test-InteractiveLanguage $current $directory $true }
        catch { Write-Host "PROBE no-space interactive failed: $_" }
        if (Test-Path -LiteralPath (Join-Path $directory 'uninstall.exe')) { Uninstall-Package $current $directory }
        if (Test-Path -LiteralPath $dataRoot) { throw 'No-space control created app data; subsequent fresh controls would be contaminated.' }
        Reset-FixtureInstallLocations
        foreach ($mode in @('/S','/P')) {
            $directory = Join-Path $testRoot ("mode-" + $mode.Substring(1))
            try {
                $watch = [Diagnostics.Stopwatch]::StartNew()
                $probe = Start-Process -FilePath $current -ArgumentList "$mode /D=$directory" -WindowStyle Hidden -PassThru
                $exited = $probe.WaitForExit(180000)
                $probeExit = if ($exited) { $probe.ExitCode } else { 'running' }
                Write-Host "PROBE mode=$mode; pid=$($probe.Id); elapsedMs=$($watch.ElapsedMilliseconds); exit=$probeExit; binaryPresent=$(Test-Path -LiteralPath (Join-Path $directory 'serylane.exe'))"
                if (!$exited) { Stop-Process -Id $probe.Id -Force; throw 'Comparison installer timed out.' }
                Write-InstallerProbeState $directory
                if (Test-Path -LiteralPath (Join-Path $directory 'uninstall.exe')) { Uninstall-Package $current $directory }
                Reset-FixtureInstallLocations
            } catch { Write-Host "PROBE mode=$mode comparison failed: $_" }
        }
    } catch { Write-Host "PROBE comparison unavailable: $_" }
}
if ($ProbeInstaller) {
    if (!(Test-Path -LiteralPath $ProbeInstaller)) { throw 'Archived NSIS artifact is absent.' }
    & node (Join-Path $repo 'scripts/verify-update-signature.mjs') (Join-Path $repo 'src-tauri/tauri.conf.json') $ProbeInstaller "$ProbeInstaller.sig"
    if ($LASTEXITCODE -ne 0) { throw 'Archived installer signature verification failed.' }
    Write-Host "PROBE archived installer hash=$((Get-FileHash -LiteralPath $ProbeInstaller).Hash); repeats=$ProbeRepeat"
    if ($ProbePollMs -lt 400) {
        Write-Host "PROBE stress: original UI driver poll interval=$ProbePollMs ms (control experiment, not natural reproduction)."
    }
    for ($attempt = 1; $attempt -le $ProbeRepeat; $attempt++) {
        $directory = Join-Path $testRoot "language-cancel-$attempt"
        try {
            Test-InteractiveLanguage $ProbeInstaller $directory $true
            Write-Host "PROBE archived original-driver cancellation attempt $attempt passed."
        } catch {
            $originalFailure = $_
            Write-Host "PROBE archived original-driver cancellation attempt $attempt failed: $originalFailure"
            Invoke-InstallerFailureControls $ProbeInstaller $directory
            throw $originalFailure
        }
    }
    return
}
# The shared runner IP can exhaust GitHub's anonymous API limit. Keep the
# read-only job token scoped to this fixed API request, never package hosts.
$releaseHeaders = @{ Accept='application/vnd.github+json'; 'X-GitHub-Api-Version'='2022-11-28' }
if ($env:GITHUB_TOKEN) { $releaseHeaders.Authorization = 'Bearer ' + $env:GITHUB_TOKEN }
$recentReleases = Invoke-RestMethod -Uri 'https://api.github.com/repos/CMMUU/serylane/releases?per_page=100' -Headers $releaseHeaders -MaximumRedirection 0 -TimeoutSec 60 -MaximumRetryCount 2
$recentVersions = @($recentReleases | Where-Object { !$_.draft -and !$_.prerelease -and $_.tag_name -match '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' } | ForEach-Object { $_.tag_name.Substring(1) } | Where-Object { [version]$_ -lt [version]$version } | Sort-Object -Property { [version]$_ } -Descending -Unique | Select-Object -First 2)
if ($recentVersions.Count -ne 2) { throw 'Two recent published installer baselines are required.' }
$base = 'https://github.com/CMMUU/serylane/releases/download/v0.7.6'
$hashes = (Invoke-WebRequest -Uri "$base/SHA256SUMS.txt").Content
if ($hashes -is [byte[]]) { $hashes = [Text.Encoding]::UTF8.GetString($hashes) }
foreach ($kind in @('nsis','msi')) {
    $suffix = if ($kind -eq 'nsis') { "$Architecture-setup.exe" } else { "${Architecture}_en-US.msi" }
    $legacyName = "RouteDeck_0.7.6_$suffix"
    $legacy = Join-Path $testRoot $legacyName
    Invoke-WebRequest -Uri "$base/$legacyName" -OutFile $legacy
    $match = [regex]::Match($hashes, '(?m)^([a-fA-F0-9]{64})\s+\*?' + [regex]::Escape($legacyName) + '\s*$')
    if (!$match.Success -or (Get-FileHash -LiteralPath $legacy -Algorithm SHA256).Hash -ne $match.Groups[1].Value) {
        throw 'Published baseline installer checksum mismatch.'
    }
    $current = Join-Path $repo "src-tauri/target/release/bundle/$kind/Serylane_${version}_$suffix"
    if (!(Test-Path -LiteralPath $current)) { throw 'Expected signed build installer is missing.' }
    if ($kind -eq 'nsis') {
        try { Test-InteractiveLanguage $current (Join-Path $testRoot 'language-cancel') $true }
        catch {
            $originalFailure = $_
            Write-Host "PROBE first language test failed, starting controlled comparisons: $originalFailure"
            Invoke-InstallerFailureControls $current (Join-Path $testRoot 'language-cancel')
            throw $originalFailure
        }
        Test-InteractiveLanguage $current (Join-Path $testRoot 'language-interactive') $false
        Reset-FixtureInstallLocations
        $directory = Join-Path $testRoot 'language-passive'
        Run-Installer $current "/P /D=$directory"
        if (Test-Path -LiteralPath (Join-Path $dataRoot 'install-language')) {
            throw 'The passive installer persisted a language selection.'
        }
        Uninstall-Package $current $directory
        Write-Host "PASS: $Architecture NSIS passive installation completed without choosing a language."
    } else {
        Remove-Item -LiteralPath $dataRoot -Recurse -Force
        Reset-FixtureInstallLocations
        $directory = Join-Path $testRoot 'language-msi'
        Install-Package $current $directory
        Read-InitialLanguage (Join-Path $directory 'serylane.exe') 'system' $true
        Uninstall-Package $current $directory
        Write-Host "PASS: $Architecture MSI fresh profile defers language selection to the application."
    }
    $recentPackages = @{}
    foreach ($recent in $recentVersions) {
        $recentBase = "https://github.com/CMMUU/serylane/releases/download/v$recent"
        $manifest = Invoke-RestMethod -Uri "$recentBase/latest-serylane.json" -TimeoutSec 60 -MaximumRetryCount 2
        $platformArch = if ($Architecture -eq 'arm64') { 'aarch64' } else { 'x86_64' }
        $entry = $manifest.platforms.PSObject.Properties["windows-$platformArch-$kind"].Value
        $name = "Serylane_${recent}_$suffix"
        if ($manifest.version -ne $recent -or $entry.url -ne "$recentBase/$name") { throw 'Recent installer identity mismatch.' }
        $package = Join-Path $testRoot $name
        Invoke-WebRequest -Uri $entry.url -OutFile $package -TimeoutSec 240 -MaximumRetryCount 2
        if ((Get-Item -LiteralPath $package).Length -ne $entry.size -or (Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -ne $entry.sha256) { throw 'Recent installer size or digest mismatch.' }
        [IO.File]::WriteAllText("$package.sig", $entry.signature)
        & node (Join-Path $repo 'scripts/verify-update-signature.mjs') (Join-Path $repo 'src-tauri/tauri.conf.json') $package "$package.sig"
        if ($LASTEXITCODE -ne 0) { throw 'Recent installer signature mismatch.' }
        $recentPackages[$recent] = $package
    }
    foreach ($scenario in (@('fresh','upgrade','upgrade-login','upgrade-login-disabled','upgrade-login-legacy-settings','upgrade-in-app') + @($recentVersions | ForEach-Object { "recent-$_" }))) {
        Reset-FixtureInstallLocations
        $approval = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', $true)
        if ($approval) {
            try { $approval.DeleteValue('RouteDeck', $false); $approval.DeleteValue('Serylane', $false) }
            finally { $approval.Dispose() }
        }
        $directory = Join-Path $testRoot "$kind-$scenario"
        $login = $scenario.StartsWith('upgrade-login')
        $osDisabled = $scenario -eq 'upgrade-login-disabled'
        Write-Fixture $login ($scenario -eq 'upgrade-login-legacy-settings')
        $settingsBefore = (Get-FileHash -LiteralPath (Join-Path $dataRoot 'settings.json')).Hash
        if ($scenario -ne 'fresh') {
            $recent = if ($scenario.StartsWith('recent-')) { $scenario.Substring(7) } else { $null }
            $baselinePackage = if ($recent) { $recentPackages[$recent] } else { $legacy }
            Install-Package $baselinePackage $directory
            $baselineName = if ($recent) { 'serylane.exe' } else { 'routedeck.exe' }
            if (!(Test-Path -LiteralPath (Join-Path $directory $baselineName))) { throw 'Baseline installation not found at requested directory.' }
            if ($recent) {
                $oldProbe = Join-Path $testRoot "$kind-$recent-old.json"
                $oldProcess = Start-Process -FilePath (Join-Path $directory 'serylane.exe') -ArgumentList '--serylane-update-probe' -RedirectStandardOutput $oldProbe -Wait -PassThru
                if ($oldProcess.ExitCode -ne 0 -or (Get-Content -LiteralPath $oldProbe -Raw | ConvertFrom-Json).version -ne $recent) { throw 'Old published process identity mismatch.' }
            }
            if ($login) {
                if (!(Test-Path -LiteralPath $runKey)) { New-Item -Path $runKey | Out-Null }
                # Real auto-launch 0.5 legacy serialization: unquoted path, no args, trailing space.
                New-ItemProperty -LiteralPath $runKey -Name 'RouteDeck' -Value "$directory\routedeck.exe " -PropertyType String -Force | Out-Null
                if ($osDisabled) {
                    $approval = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run')
                    try { $approval.SetValue('RouteDeck', [byte[]]@(3,0,0,0,0,0,0,0,0,0,0,0), [Microsoft.Win32.RegistryValueKind]::Binary) }
                    finally { $approval.Dispose() }
                }
            }
        }
        if ($scenario -eq 'upgrade-in-app' -or $scenario.StartsWith('recent-')) {
            $env:SERYLANE_UPDATE_BASELINE_VERSION = if ($scenario.StartsWith('recent-')) { $scenario.Substring(7) } else { '0.7.6' }
            $env:SERYLANE_UPDATE_INSTALL_DIR = $directory
            $env:SERYLANE_UPDATE_ARCHIVE = $current
            $env:SERYLANE_UPDATE_RECEIPT = Join-Path $testRoot "$kind-update-receipt.json"
            try {
                & cargo test --manifest-path (Join-Path $repo 'src-tauri/Cargo.toml') --lib updater_native_windows_installer_child -- --ignored --nocapture
                if ($LASTEXITCODE -ne 0) { throw 'Product updater child failed before installer launch.' }
                if (!(Test-Path -LiteralPath $env:SERYLANE_UPDATE_RECEIPT)) { throw 'Product updater did not execute.' }
                $receipt = Get-Content -LiteralPath $env:SERYLANE_UPDATE_RECEIPT -Raw | ConvertFrom-Json
                if ($receipt.stage -ne 'replacing' -or $receipt.target -ne $version) { throw 'Product updater did not pass its preflight.' }
                $until = [DateTime]::UtcNow.AddSeconds(180)
                do {
                    Start-Sleep -Milliseconds 500
                    $next = Join-Path $directory 'serylane.exe'
                    $installed = $false
                    if (Test-Path -LiteralPath $next) {
                        try { $installed = [string]([Diagnostics.FileVersionInfo]::GetVersionInfo($next).ProductVersion) -match ('^' + [regex]::Escape($version) + '(\.0)?$') }
                        catch [IO.FileNotFoundException] { } # Atomic installer replacement gap.
                    }
                    if ($installed -and $kind -eq 'nsis') {
                        # NSIS writes the main executable before extracting the other
                        # binaries and removing the legacy name. Its current-version
                        # uninstall record is committed afterwards; a PE version
                        # alone is not evidence that the installation has finished.
                        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Uninstall\RouteDeck')
                        if (!$key) { $installed = $false }
                        else {
                            try {
                                $installed = ($key.GetValue('DisplayVersion', '') -eq $version) -and
                                    ($key.GetValue('MainBinaryName', '') -eq 'serylane.exe')
                            } finally { $key.Dispose() }
                        }
                    }
                } while (!$installed -and [DateTime]::UtcNow -lt $until)
                if (!$installed) { throw 'Installer launched but the new executable and current uninstall record were not ready.' }
                Start-Sleep -Seconds 3
                $probeFile = Join-Path $testRoot "$kind-new-process.json"
                $probe = Start-Process -FilePath $next -ArgumentList '--serylane-update-probe' -RedirectStandardOutput $probeFile -Wait -PassThru
                if ($probe.ExitCode -ne 0) { throw 'Installed executable failed identity probe.' }
                $identity = Get-Content -LiteralPath $probeFile -Raw | ConvertFrom-Json
                if ($identity.version -ne $version -or $identity.identifier -ne 'com.cmmuu.mihomodesktop') { throw 'New process did not confirm the expected version.' }
                Write-Host "PASS: product check/download/signature/preflight/installer/new-process $kind $Architecture."
            } finally {
                Remove-Item Env:SERYLANE_UPDATE_INSTALL_DIR,Env:SERYLANE_UPDATE_ARCHIVE,Env:SERYLANE_UPDATE_RECEIPT,Env:SERYLANE_UPDATE_BASELINE_VERSION -ErrorAction SilentlyContinue
            }
        } else {
            Install-Package $current $directory
        }
        $executable = Join-Path $directory 'serylane.exe'
        $info = (Get-Item -LiteralPath $executable).VersionInfo
        if ($info.ProductName -ne 'Serylane' -or !$info.ProductVersion.StartsWith($version)) { throw 'Installed binary branding/version mismatch.' }
        if (Test-Path -LiteralPath (Join-Path $directory 'routedeck.exe')) { throw 'Upgrade left the old main executable behind.' }
        if ((Get-FileHash -LiteralPath (Join-Path $dataRoot 'settings.json')).Hash -ne $settingsBefore) { throw 'Upgrade rewrote application settings.' }
        Assert-Shortcuts $executable
        Assert-Application $executable $login $osDisabled
        Uninstall-Package $current $directory
        if ((Read-Run 'Serylane') -or (Read-Run 'RouteDeck')) { throw 'Uninstall left owned login registration.' }
        if (!(Test-Path -LiteralPath (Join-Path $dataRoot 'installer-sentinel.txt'))) { throw 'Default uninstall removed user data.' }
        Write-Host "PASS: $Architecture $kind $scenario; branding, settings, shortcuts, silent/manual startup, stopped proxy, uninstall."
    }
}
