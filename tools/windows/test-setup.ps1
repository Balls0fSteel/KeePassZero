<#
.SYNOPSIS
  Tests the setup program and an update from end to end on this PC (D46): install, look for an
  update, download, install it, busy files, one program, uninstall.

.DESCRIPTION
  Uses the client and the relay that package.ps1 built and an updater of its own with the test
  channel: the list comes from a server on 127.0.0.1 and is signed with a key made for the test.
  Two setups are made from the same files, one with this version and one that says 99.0.0.

  It installs for real, so it refuses to run where VaultBadger is installed, and it ends the
  VaultBadger it started. The user's settings are put back and the backups are not touched. For all
  users (-AllUsers) it must run as administrator; its setups then start a second copy with these
  rights, as they do for a user who has none, only without the question of Windows.

.EXAMPLE
  pwsh tools\windows\package.ps1 -SkipMsix; pwsh tools\windows\test-setup.ps1
#>
[CmdletBinding()]
param([switch]$AllUsers, [string]$MakeNsis)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$other = if ($arch -eq 'arm64') { 'x64' } else { 'arm64' }
$triple = if ($arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$app = Join-Path $target "$triple\release\vaultbadger-windows.exe"
$proxy = Join-Path $target "$triple\release\vaultbadger-proxy.exe"
$hive = if ($AllUsers) { 'HKLM:' } else { 'HKCU:' }
$mode = if ($AllUsers) { '/ALLUSERS' } else { '/CURRENTUSER' }
$folder = if ($AllUsers) { "$env:ProgramFiles\VaultBadger" } else { "$env:LOCALAPPDATA\Programs\VaultBadger" }
$key = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\KeePassZero'
$programs = [Environment]::GetFolderPath($(if ($AllUsers) { 'CommonPrograms' } else { 'Programs' }))
$data = "$env:LOCALAPPDATA\KeePassZero"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

function Assert([bool]$Good, [string]$What) {
    if (-not $Good) { throw "FAILED: $What" }
    Write-Host "ok: $What"
}
function Wait-For([scriptblock]$Test, [int]$Seconds = 30) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) { if (& $Test) { return $true }; Start-Sleep -Milliseconds 200 }
    [bool](& $Test)
}
function Installed { (Get-ItemProperty "$hive\$key" -ErrorAction SilentlyContinue).DisplayVersion }
function Starts { (Get-ItemProperty $run -ErrorAction SilentlyContinue).KeePassZero }
function Running { @(Get-Process VaultBadger -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$folder\VaultBadger.exe" }) }
function Stop-App { Running | Stop-Process -Force; Wait-For { (Running).Count -eq 0 } | Out-Null }
function Hash([string]$Path) { (Get-FileHash $Path).Hash }
function Setup([string]$Path) { (Start-Process $Path -ArgumentList '/S', $mode -Wait -PassThru).ExitCode }
function Updater([string[]]$Arguments) {
    # Not through a pipe, nor with -Wait: both would also wait for the app that it may start.
    $p = Start-Process "$folder\vaultbadger-updater.exe" -ArgumentList $Arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput "$work\said.txt"
    if (-not $p.WaitForExit(30000)) { $p | Stop-Process -Force; throw 'the updater does not end' }
    Get-Content "$work\said.txt" | Select-Object -Last 1
}

foreach ($h in 'HKCU:', 'HKLM:') { if (Test-Path "$h\$key") { throw 'VaultBadger is installed here: this test would replace it' } }
if (Starts) { throw 'VaultBadger starts with Windows here: this test would remove that' }
if (Test-Path $folder) { throw "$folder is there already" }
$desktopFolder = [Environment]::GetFolderPath($(if ($AllUsers) { 'CommonDesktopDirectory' } else { 'DesktopDirectory' }))
foreach ($where in $programs, $desktopFolder) {
    foreach ($shortcut in 'VaultBadger.lnk', 'KeePassZero.lnk') {
        if (Test-Path "$where\$shortcut") { throw 'An existing shortcut would be replaced' }
    }
}
foreach ($f in $app, $proxy) { if (-not (Test-Path $f)) { throw "$f is missing: run package.ps1 first" } }
(Get-Content -Raw (Join-Path $root 'Cargo.toml')) -match '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"' | Out-Null
$version = $Matches[1]

# The updater with the test channel is built apart, so that it cannot end up in a release.
$env:CARGO_INCREMENTAL = '0'
$apart = Join-Path $target 'setup-test'
Push-Location $root
try {
    & cargo build --locked --release --target-dir $apart -p kpz-update --features 'test-channel,release-tool'
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
} finally { Pop-Location }
$updater = "$apart\release\vaultbadger-updater.exe"
$release = "$apart\release\kpz-release.exe"

$work = Join-Path ([IO.Path]::GetTempPath()) "kpz-setup-test-$PID"
$site = "$work\site"
New-Item -ItemType Directory -Force "$site\v99.0.0" | Out-Null
$port = 20000 + $PID % 20000
$server = $null; $busy = $null
$marker = "$data\Backups\setup-test-$PID.txt"
$settings = "$data\settings.json"
# A setup with administrator rights lets Explorer start it, without them. That needs a desktop.
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$desktop = @(Get-Process explorer -ErrorAction SilentlyContinue | Where-Object SessionId -eq (Get-Process -Id $PID).SessionId).Count
$kept = "$work\settings.json"
$had = Test-Path $settings
# Clean settings: a database opened again at the start would change the title of the window.
if ($had) { Copy-Item $settings $kept; Remove-Item $settings }
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class KpzTest {
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    public static IntPtr Find(int process, string title) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, data) => {
            uint owner; GetWindowThreadProcessId(window, out owner);
            var text = new StringBuilder(100); GetWindowText(window, text, 100);
            if (owner != process || !IsWindowVisible(window) || text.ToString() != title) return true;
            found = window; return false;
        }, IntPtr.Zero);
        return found;
    }
    public static void Command(IntPtr window, int id) { if (window != IntPtr.Zero) PostMessage(window, 0x111, (IntPtr)id, IntPtr.Zero); }
}
'@
try {
    $old = "$work\vaultbadger-setup-$version-$arch.exe"
    $new = "$site\v99.0.0\vaultbadger-setup-99.0.0-$arch.exe"
    $make = @{ Arch = $arch; App = $app; Proxy = $proxy; Updater = $updater; MakeNsis = $MakeNsis; Rehearse = $AllUsers }
    & "$PSScriptRoot\setup.ps1" @make -Version $version -OutFile $old
    & "$PSScriptRoot\setup.ps1" @make -Version '99.0.0' -OutFile $new
    Copy-Item $new "$site\v99.0.0\vaultbadger-setup-99.0.0-$other.exe"
    foreach ($a in $arch, $other) { Copy-Item $new "$site\v99.0.0\keepasszero-setup-99.0.0-$a.exe" }
    $sums = Get-ChildItem "$site\v99.0.0\*.exe" | ForEach-Object { "$((Hash $_.FullName).ToLower())  $($_.Name)" }
    [IO.File]::WriteAllText("$site\v99.0.0\SHA256SUMS", (($sums -join "`n") + "`n"))
    $env:KPZ_UPDATE_TEST_KEY = @(& $release keygen "$work\key.pem")[-1]
    & $release sign "$work\key.pem" "$site\update.txt" "$site\v99.0.0" | Out-Null
    Assert ($LASTEXITCODE -eq 0) 'the list is signed'
    $env:KPZ_UPDATE_TEST_LIST = "http://127.0.0.1:$port/update.txt"
    $env:KPZ_UPDATE_TEST_FILES = "http://127.0.0.1:$port"
    $serve = @'
param($Site, $Port)
$l = New-Object Net.HttpListener; $l.Prefixes.Add("http://127.0.0.1:$Port/"); $l.Start()
while ($true) {
    $c = $l.GetContext(); $p = $Site + $c.Request.Url.AbsolutePath.Replace('/', '\')
    if (Test-Path $p -PathType Leaf) { $b = [IO.File]::ReadAllBytes($p); $c.Response.ContentLength64 = $b.Length; $c.Response.OutputStream.Write($b, 0, $b.Length) }
    else { $c.Response.StatusCode = 404 }
    $c.Response.Close()
}
'@
    [IO.File]::WriteAllText("$work\serve.ps1", $serve)
    $server = Start-Process powershell -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$work\serve.ps1`"", "`"$site`"", $port
    New-Item -ItemType Directory -Force "$data\Backups", "$work\same" | Out-Null
    # A list with nothing but the version that is installed.
    foreach ($a in $arch, $other) {
        Copy-Item $old "$work\same\vaultbadger-setup-$version-$a.exe"
        Copy-Item $old "$work\same\keepasszero-setup-$version-$a.exe"
    }
    $sums = Get-ChildItem "$work\same\*.exe" | ForEach-Object { "$((Hash $_.FullName).ToLower())  $($_.Name)" }
    [IO.File]::WriteAllText("$work\same\SHA256SUMS", (($sums -join "`n") + "`n"))
    & $release sign "$work\key.pem" "$site\same.txt" "$work\same" | Out-Null
    Set-Content $marker 'stays'

    # --- a new installation
    Assert ((Setup $old) -eq 0) 'the setup ends well'
    Assert ((Installed) -eq $version) 'Settings > Apps has the version'
    Assert ((Hash "$folder\VaultBadger.exe") -eq (Hash $app) -and (Hash "$folder\vaultbadger-proxy.exe") -eq (Hash $proxy)) 'the programs are there'
    foreach ($f in 'vaultbadger-updater.exe', 'LICENSE.md', 'THIRD-PARTY-NOTICES.md', 'uninstall.exe') { Assert (Test-Path "$folder\$f") "$f is there" }
    Assert (Test-Path "$programs\VaultBadger.lnk") 'the Start menu has it'
    Assert ((Get-ItemProperty "$hive\Software\Classes\KeePassZero.kdbx\shell\open\command").'(default)' -eq "`"$folder\VaultBadger.exe`" `"%1`"") 'databases can be opened with it'
    Assert ((Running).Count -eq 0) 'a silent setup starts nothing'

    # --- an update
    $list = $env:KPZ_UPDATE_TEST_LIST
    $env:KPZ_UPDATE_TEST_LIST = $list.Replace('update.txt', 'same.txt')
    Assert (Wait-For { (Updater 'check') -eq 'current' }) 'the installed version is not offered again'
    $env:KPZ_UPDATE_TEST_LIST = $list
    Assert (Wait-For { (Updater 'check') -eq 'newer 99.0.0' }) 'the updater finds the newer version'
    Assert ((Updater 'download') -eq 'ready 99.0.0') 'and downloads it'
    $got = "$data\update\vaultbadger-setup-99.0.0-$arch.exe"
    Assert ((Hash $got) -eq (Hash $new)) 'as it is on the server'
    $bytes = [IO.File]::ReadAllBytes($got); $bytes[5000] = $bytes[5000] -bxor 1; [IO.File]::WriteAllBytes($got, $bytes)
    Assert ((Updater 'install', '4') -eq 'failed file') 'a file that was changed afterwards is not started'
    Assert (Wait-For { (Running).Count -eq 1 }) 'the app comes back instead'
    Stop-App
    Assert ((Updater 'download') -eq 'ready 99.0.0') 'it is downloaded again'
    $busy = Start-Process ping -ArgumentList '-t', '127.0.0.1' -PassThru -WindowStyle Hidden
    Assert ((Updater 'install', "$($busy.Id)") -eq 'started') 'the updater starts the setup'
    Start-Sleep 3
    Assert ((Installed) -eq $version) 'which waits for the app to end'
    $early = Start-Process "$folder\VaultBadger.exe" -PassThru
    Assert ($early.WaitForExit(10000) -and (Installed) -eq $version) 'a start in the meantime ends at once'
    $busy | Stop-Process -Force
    Assert (Wait-For { (Installed) -eq '99.0.0' }) 'and then installs the new version'
    if ($admin -and -not $desktop -and -not $AllUsers) { Write-Host 'SKIPPED: no desktop here on which the app could start again'; Start-Process "$folder\VaultBadger.exe" }
    Assert (Wait-For { (Running).Count -eq 1 }) 'and starts the app again'

    # --- files in use
    Assert ((Setup $old) -ne 0) 'a setup gives up while the app is open'
    Assert ((Installed) -eq '99.0.0' -and -not (Get-ChildItem "$folder\*.new")) 'and leaves everything as it was'
    Stop-App
    Copy-Item "$env:SystemRoot\System32\PING.EXE" "$folder\vaultbadger-proxy.exe" -Force
    $busy = Start-Process "$folder\vaultbadger-proxy.exe" -ArgumentList '-t', '127.0.0.1' -PassThru -WindowStyle Hidden
    Assert ((Setup $old) -eq 0) 'a helper that a browser uses does not stop the setup'
    Assert ((Hash "$folder\vaultbadger-proxy.exe") -eq (Hash $proxy) -and (Test-Path "$folder\vaultbadger-proxy.exe.old0")) 'the old one is moved aside'
    Assert (-not $busy.HasExited) 'and still runs'

    # --- an update from the menu of the app, with a yes to every question
    if ($desktop) {
        Remove-Item "$data\update\*" -ErrorAction SilentlyContinue
        $first = Start-Process "$folder\VaultBadger.exe" -PassThru
        Assert (Wait-For { [KpzTest]::Find($first.Id, 'VaultBadger') -ne [IntPtr]::Zero }) 'the app starts'
        [KpzTest]::Command([KpzTest]::Find($first.Id, 'VaultBadger'), 129)
        Assert (Wait-For { [KpzTest]::Command([KpzTest]::Find($first.Id, 'VaultBadger update'), 6); (Installed) -eq '99.0.0' } 60) 'it checks, downloads, closes and is replaced'
        Assert (Wait-For { (Running).Count -eq 1 -and (Running)[0].Id -ne $first.Id }) 'and comes back'
        Assert (Wait-For { (Get-Content -Raw $settings) -match '"update_installing": null' }) 'and knows how the update went'
        Stop-App

        # --- one program, also without a window
        if (Test-Path $settings) { [IO.File]::WriteAllText($settings, (Get-Content -Raw $settings).Replace('"keep_running": true', '"keep_running": false')) }
        $first = Start-Process "$folder\VaultBadger.exe" -ArgumentList '--background' -PassThru
        Assert (Wait-For { (Get-Content -Raw $settings) -match '"keep_running": true' }) 'it starts with only the icon'
        Start-Sleep 2
        Assert (-not $first.HasExited -and [KpzTest]::Find($first.Id, 'VaultBadger') -eq [IntPtr]::Zero) 'and shows no window'
        Assert ((Setup $old) -ne 0 -and -not $first.HasExited) 'a setup gives up then, too, and does not end it'
        $second = Start-Process "$folder\VaultBadger.exe" -PassThru
        Assert ($second.WaitForExit(10000)) 'a second start ends'
        Assert (Wait-For { [KpzTest]::Find($first.Id, 'VaultBadger') -ne [IntPtr]::Zero }) 'and the first one shows its window'
        Assert ((Running).Count -eq 1) 'one program runs'
        Stop-App
    } else { Write-Host 'SKIPPED: no desktop here for the menu of the app' }

    # --- gone again
    if (-not (Test-Path $run)) { New-Item $run | Out-Null } # a new user has none
    Set-ItemProperty $run KeePassZero "`"$folder\VaultBadger.exe`" --background"
    Start-Process "$folder\uninstall.exe" -ArgumentList '/S' -Wait
    Assert (Wait-For { -not (Test-Path "$hive\$key") }) 'the uninstaller ends'
    Assert (Wait-For { -not (Test-Path "$folder\uninstall.exe") }) 'and takes itself away'
    Assert (-not (Test-Path "$hive\Software\Classes\KeePassZero.kdbx")) 'the file type is gone'
    Assert (-not (Test-Path "$programs\VaultBadger.lnk")) 'the shortcut is gone'
    Assert (-not (Test-Path "$folder\VaultBadger.exe") -and -not (Test-Path "$folder\vaultbadger-proxy.exe")) 'the programs are gone'
    Assert (Wait-For { -not (Test-Path "$data\update") }) 'the downloads are gone'
    Assert (Test-Path $marker) 'the backups stay'
    Assert (Wait-For { -not (Starts) }) 'the start with Windows is gone'
    Assert ((@(Get-ChildItem $folder -ErrorAction SilentlyContinue).Name -join ' ') -eq 'vaultbadger-proxy.exe.old0') 'only the helper that still runs is left'
    $busy | Stop-Process -Force; $busy.WaitForExit(); $busy = $null
    Assert ((Setup $old) -eq 0 -and -not (Test-Path "$folder\*.old*")) 'the next setup clears it away'
    $elsewhere = '"C:\Elsewhere\VaultBadger.exe" --background'
    Set-ItemProperty $run KeePassZero $elsewhere
    Start-Process "$folder\uninstall.exe" -ArgumentList '/S' -Wait
    Assert (Wait-For { -not (Test-Path $folder) }) 'without anything in use the folder goes, too'
    Assert (Test-Path $marker) 'and the backups still stay'
    Assert ((Starts) -eq $elsewhere) 'and so does the start of a copy in another place'
    # Recreate an older installation's layout and its Windows registrations.
    Assert ((Setup $old) -eq 0) 'installed for the upgrade trial'
    Rename-Item "$folder\VaultBadger.exe" 'KeePassZero.exe'
    Rename-Item "$folder\vaultbadger-proxy.exe" 'keepasszero-proxy.exe'
    Rename-Item "$folder\vaultbadger-updater.exe" 'keepasszero-updater.exe'
    Rename-Item "$programs\VaultBadger.lnk" 'KeePassZero.lnk'
    Set-ItemProperty "$hive\$key" DisplayIcon "$folder\KeePassZero.exe,0"
    $start = "`"$folder\KeePassZero.exe`" --background"
    Set-ItemProperty $run KeePassZero $start
    Assert ((Setup $new) -eq 0 -and (Installed) -eq '99.0.0') 'legacy upgrade in place'
    Assert ((Get-ItemProperty "$hive\$key").DisplayName -eq 'VaultBadger') 'the new name in Windows Settings'
    Assert ((Test-Path "$programs\VaultBadger.lnk") -and -not (Test-Path "$programs\KeePassZero.lnk")) 'one renamed shortcut'
    Assert ((Starts) -eq $start -and (Hash "$folder\KeePassZero.exe") -eq (Hash $app)) 'the old start command still works'
    Assert ((Hash "$folder\keepasszero-proxy.exe") -eq (Hash $proxy)) 'the registered browser helper stays in place'
    Assert ((Hash "$folder\keepasszero-updater.exe") -eq (Hash $updater)) 'the matching updater is there'
    Assert (-not (Test-Path "$folder\VaultBadger.exe")) 'one installation only'
    Start-Process "$folder\uninstall.exe" -ArgumentList '/S' -Wait
    Assert (Wait-For { -not (Test-Path $folder) -and -not (Starts) }) 'the upgraded programs and start command are gone'
    Write-Host 'PASSED'
} finally {
    foreach ($p in $busy, $server) { if ($p -and -not $p.HasExited) { $p | Stop-Process -Force } }
    Stop-App
    Remove-ItemProperty $run KeePassZero -ErrorAction SilentlyContinue
    if (Test-Path "$folder\uninstall.exe") { Start-Process "$folder\uninstall.exe" -ArgumentList '/S' -Wait; Wait-For { -not (Test-Path "$hive\$key") } | Out-Null }
    if ($had) { Copy-Item $kept $settings -Force } else { Remove-Item $settings -ErrorAction SilentlyContinue }
    Remove-Item $marker, "$data\update\update.txt", "$data\update\vaultbadger-setup-*" -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    Remove-Item Env:KPZ_UPDATE_TEST_* -ErrorAction SilentlyContinue
}
