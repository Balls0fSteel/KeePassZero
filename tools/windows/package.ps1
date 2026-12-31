<#
.SYNOPSIS
  Builds the VaultBadger Windows client and packages it (D22, D46): portable executables
  and setup programs with SHA256SUMS for GitHub, and unsigned MSIX packages for the Microsoft
  Store.

.DESCRIPTION
  Run from anywhere; the repository root is found from this script. Works in PowerShell 7
  and Windows PowerShell 5.1. Needs the MSVC Rust toolchain with the x86_64 and aarch64
  targets, the Visual C++ build tools, the Windows SDK (makeappx.exe) and NSIS 3 (see setup.ps1).

  Output (untracked):
    dist\vaultbadger-windows-<version>-x64.exe, ...-arm64.exe, dist\SHA256SUMS
    dist\vaultbadger-proxy-<version>-x64.exe, ...-arm64.exe (the browser relay; keep it in
      the same folder as the client: the client finds it by name)
    dist\vaultbadger-setup-<version>-x64.exe, ...-arm64.exe (client, relay and updater). They are
      made only when crates\update\src\keys.rs has a key: without one the installed app could
      never update itself. Publish their keepasszero-setup-* copies too for the older
      clients. The updater is in no other kind of package.
    dist\LICENSE.md, dist\THIRD-PARTY-NOTICES.md (separate release files, also in SHA256SUMS;
      the same two files are inside every MSIX)
    dist\store\VaultBadger-<version>-<arch>.msix (and .msixbundle with -Bundle)

  The Store identity (Partner Center "Product identity") is never tracked. Pass it as
  parameters, environment variables (KPZ_MSIX_NAME, KPZ_MSIX_PUBLISHER,
  KPZ_MSIX_PUBLISHER_DISPLAY_NAME) or in an untracked
  packaging\windows\store-identity.local.json with keys Name, Publisher, PublisherDisplayName.
  Without it the MSIX gets obvious placeholders and cannot be submitted.

.EXAMPLE
  pwsh tools\windows\package.ps1
  pwsh tools\windows\package.ps1 -Arch x64 -SkipMsix
#>
[CmdletBinding()]
param(
    [ValidateSet('x64', 'arm64')][string[]]$Arch = @('x64', 'arm64'),
    [string]$OutDir,
    [string]$IdentityName,
    [string]$Publisher,
    [string]$PublisherDisplayName,
    [string]$MakeNsis,
    [switch]$SkipSetup,
    [switch]$SkipMsix,
    [switch]$Bundle,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
if (-not $OutDir) { $OutDir = Join-Path $root 'dist' }
$targets = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }

# --- version from the workspace manifest -------------------------------------------------
$cargoToml = Get-Content -Raw (Join-Path $root 'Cargo.toml')
if ($cargoToml -notmatch '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"(\d+)\.(\d+)\.(\d+)[^"]*"') {
    throw 'Cannot read the workspace version from Cargo.toml'
}
$version = "$($Matches[1]).$($Matches[2]).$($Matches[3])"
$cargoToml -match '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"' | Out-Null
$fullVersion = $Matches[1]
$msixVersion = "$version.0"   # the Store reserves the last part for itself: it must be 0
Write-Host "VaultBadger $fullVersion (MSIX version $msixVersion)"

# --- reproducible, path-free build flags (docs/WINDOWS.md) -------------------------------
$sep = [char]0x1f
$flags = @("--remap-path-prefix=$root=src")
if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$($env:CARGO_HOME)=cargo" }
if ($env:RUSTUP_HOME) { $flags += "--remap-path-prefix=$($env:RUSTUP_HOME)=rustup" }
if ($env:USERPROFILE) { $flags += "--remap-path-prefix=$($env:USERPROFILE)=build" }
$flags += '-Clink-arg=/PDBALTPATH:%_PDB%'   # the debug directory keeps only the file name
# The C runtime is inside: a new Windows has no VCRUNTIME140.dll.
$flags += '-Ctarget-feature=+crt-static'
$env:CARGO_ENCODED_RUSTFLAGS = ($flags -join $sep)
Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
$env:CARGO_INCREMENTAL = '0'
$keys = Get-Content -Raw (Join-Path $root 'crates\update\src\keys.rs')
if (-not $SkipSetup -and $keys -notmatch 'TRUSTED: &\[&str\] =\s*&\[\s*"[A-Za-z0-9+/=]{88}"') {
    Write-Warning 'No update key in crates\update\src\keys.rs: no setup programs are made (docs/WINDOWS.md, Updates).'
    $SkipSetup = $true
}
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }

# --- build -------------------------------------------------------------------------------
Push-Location $root
try {
    foreach ($a in $Arch) {
        $t = $targets[$a]
        if (-not $SkipBuild) {
            if ((& rustup target list --installed) -notcontains $t) {
                throw "Rust target $t is missing for the pinned toolchain: run 'rustup target add $t'"
            }
            Write-Host "== cargo build ($a, $t)"
            & cargo build --locked --release --target $t -p kpz-ffi --features windows-ui --bin vaultbadger-windows
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $t" }
            # The relay the browser starts (D24): Browser support needs it beside the client.
            & cargo build --locked --release --target $t -p kpz-browser --bin vaultbadger-proxy
            if ($LASTEXITCODE -ne 0) { throw "cargo build (vaultbadger-proxy) failed for $t" }
            if (-not $SkipSetup) {
                # Without features: neither the test channel nor the signing tool.
                & cargo build --locked --release --target $t -p kpz-update --bin vaultbadger-updater
                if ($LASTEXITCODE -ne 0) { throw "cargo build (vaultbadger-updater) failed for $t" }
            }
        }
    }
} finally { Pop-Location }

# --- dist --------------------------------------------------------------------------------
New-Item -ItemType Directory -Force $OutDir | Out-Null
Get-ChildItem $OutDir -Filter 'vaultbadger-windows-*.exe' -ErrorAction SilentlyContinue | Remove-Item -Force
Get-ChildItem $OutDir -Filter 'vaultbadger-proxy-*.exe' -ErrorAction SilentlyContinue | Remove-Item -Force
Get-ChildItem $OutDir -Filter 'keepasszero-setup-*.exe' -ErrorAction SilentlyContinue | Remove-Item -Force
Get-ChildItem $OutDir -Filter 'vaultbadger-setup-*.exe' -ErrorAction SilentlyContinue | Remove-Item -Force
$sums = @()
$exes = @{}
$proxies = @{}
$updaters = @{}
foreach ($a in $Arch) {
    $builtDir = Join-Path $targetDir "$($targets[$a])\release"
    foreach ($item in @(
        @{ Built = (Join-Path $builtDir 'vaultbadger-windows.exe'); Name = "vaultbadger-windows-$fullVersion-$a.exe"; Kind = 'exe' },
        @{ Built = (Join-Path $builtDir 'vaultbadger-proxy.exe'); Name = "vaultbadger-proxy-$fullVersion-$a.exe"; Kind = 'proxy' })) {
        if (-not (Test-Path $item.Built)) { throw "Missing build output: $($item.Built)" }
        $dest = Join-Path $OutDir $item.Name
        Copy-Item $item.Built $dest -Force
        if ($item.Kind -eq 'exe') { $exes[$a] = $dest } else { $proxies[$a] = $dest }
        $hash = (Get-FileHash -Algorithm SHA256 $dest).Hash.ToLowerInvariant()
        $sums += "$hash  $($item.Name)"
    }
}
if (-not $SkipSetup) {
    foreach ($a in $Arch) {
        $updater = Join-Path $targetDir "$($targets[$a])\release\vaultbadger-updater.exe"
        $name = "vaultbadger-setup-$fullVersion-$a.exe"
        $dest = Join-Path $OutDir $name
        & (Join-Path $PSScriptRoot 'setup.ps1') -Version $fullVersion -Arch $a -App $exes[$a] -Proxy $proxies[$a] `
            -Updater $updater -OutFile $dest -MakeNsis $MakeNsis
        $updaters[$a] = $updater
        $hash = (Get-FileHash -Algorithm SHA256 $dest).Hash.ToLowerInvariant()
        $sums += "$hash  $name"
        # Older updaters build this URL locally. Both names must serve the same signed bytes.
        $aliasName = "keepasszero-setup-$fullVersion-$a.exe"
        Copy-Item $dest (Join-Path $OutDir $aliasName) -Force
        $sums += "$hash  $aliasName"
    }
}
# The licence and the third-party notices travel with every release: separate files beside
# the executables (the plain exe download stays a single file), listed in SHA256SUMS.
$noticeFiles = @('LICENSE.md', 'THIRD-PARTY-NOTICES.md')
foreach ($n in $noticeFiles) {
    $src = Join-Path $root $n
    if (-not (Test-Path $src)) { throw "Missing release file: $n" }
    $dest = Join-Path $OutDir $n
    Copy-Item $src $dest -Force
    $hash = (Get-FileHash -Algorithm SHA256 $dest).Hash.ToLowerInvariant()
    $sums += "$hash  $n"
}
# sha256sum format, LF endings, no byte order mark.
$sumsPath = Join-Path $OutDir 'SHA256SUMS'
[IO.File]::WriteAllText($sumsPath, (($sums -join "`n") + "`n"), (New-Object Text.UTF8Encoding($false)))

# --- privacy scan: the builder's name and home path must not be in a shipped file --------
function Get-Needles {
    $n = New-Object System.Collections.Generic.List[string]
    foreach ($p in @($env:USERPROFILE, $root, $env:CARGO_HOME, $env:RUSTUP_HOME, $HOME)) {
        if ($p -and $p.Length -ge 4) { $n.Add($p) }
    }
    $u = $env:USERNAME
    # The built-in account has the name of a word that the programs use. Its folder counts below.
    if ($u -and $u.Length -ge 4 -and $u -ne 'Administrator') { $n.Add($u) }
    if ($u) { $n.Add("\Users\$u\"); $n.Add("/Users/$u/") }
    $n | Select-Object -Unique
}
function Test-Private([string]$Path) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Path))
    $hits = @()
    foreach ($needle in (Get-Needles)) {
        $wide = ($needle.ToCharArray() | ForEach-Object { "$_" }) -join [string][char]0
        foreach ($form in @($needle, $wide)) {
            if ($text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0) { $hits += $needle; break }
        }
    }
    if ($hits.Count -gt 0) {
        # Report only that something matched, not the value.
        throw "Privacy scan failed: $Path contains $($hits.Count) builder-specific string(s)"
    }
}
# What a program says about itself: which system libraries it asks for, and built-in names.
function Test-Contains([string]$Path, [string]$Word) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Path))
    $text.IndexOf($Word, [StringComparison]::OrdinalIgnoreCase) -ge 0
}
foreach ($a in $Arch) {
    # The setup is compressed, so its contents are looked at before they go in.
    foreach ($f in @($exes[$a], $proxies[$a], $updaters[$a]) | Where-Object { $_ }) {
        Test-Private $f
        if (Test-Contains $f 'VCRUNTIME140') { throw "$f needs the Visual C++ runtime" }
        Write-Host "privacy scan ok: $(Split-Path -Leaf $f)"
    }
    # D1, D46: only the updater can open a connection, and only to the addresses it has built in.
    foreach ($library in @('winhttp.dll', 'wininet.dll', 'ws2_32.dll')) {
        foreach ($f in @($exes[$a], $proxies[$a])) {
            if (Test-Contains $f $library) { throw "$(Split-Path -Leaf $f) asks for $library" }
        }
    }
    if ($updaters[$a] -and (Test-Contains $updaters[$a] 'KPZ_UPDATE_TEST')) { throw 'The updater has the test channel' }
    # Without this manifest Windows takes it for an installer and wants an administrator for it.
    if ($updaters[$a] -and -not (Test-Contains $updaters[$a] "level='asInvoker'")) { throw 'The updater has no manifest' }
}

if ($SkipMsix) { Write-Host "dist: $OutDir"; return }

# --- MSIX --------------------------------------------------------------------------------
function Find-SdkTool([string]$Name) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $host_ = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
    $found = Get-ChildItem $kits -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^10\.' } | Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { foreach ($d in @($host_, 'x64', 'x86')) { Join-Path $_.FullName "$d\$Name" } } |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $found) { throw "$Name not found: install the Windows SDK" }
    $found
}
$makeappx = Find-SdkTool 'makeappx.exe'

$idFile = Join-Path $root 'packaging\windows\store-identity.local.json'
$local = $null
if (Test-Path $idFile) { $local = Get-Content -Raw $idFile | ConvertFrom-Json }
function Pick($param, $envName, $localKey, $default) {
    if ($param) { return $param }
    $e = [Environment]::GetEnvironmentVariable($envName)
    if ($e) { return $e }
    if ($local -and $local.$localKey) { return $local.$localKey }
    $default
}
$idName = Pick $IdentityName 'KPZ_MSIX_NAME' 'Name' 'Placeholder.VaultBadger'
$idPublisher = Pick $Publisher 'KPZ_MSIX_PUBLISHER' 'Publisher' 'CN=Placeholder'
$idDisplay = Pick $PublisherDisplayName 'KPZ_MSIX_PUBLISHER_DISPLAY_NAME' 'PublisherDisplayName' 'Placeholder'
if ($idName -eq 'Placeholder.VaultBadger') {
    Write-Warning 'No Store identity given: the MSIX carries placeholders and cannot be submitted.'
}
foreach ($v in @($idName, $idPublisher, $idDisplay)) {
    if ($v -match '[<>&"]') { throw 'Identity values must not contain < > & or quotes' }
}

$storeDir = Join-Path $OutDir 'store'
New-Item -ItemType Directory -Force $storeDir | Out-Null
Get-ChildItem "$storeDir\*" -Include *.msix, *.msixbundle -ErrorAction SilentlyContinue | Remove-Item -Force
$template = Get-Content -Raw -Encoding UTF8 (Join-Path $root 'packaging\windows\AppxManifest.xml')
$msixFiles = @()
foreach ($a in $Arch) {
    $stage = Join-Path $root "packaging\windows\build\$a"
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force (Join-Path $stage 'Assets') | Out-Null
    Copy-Item $exes[$a] (Join-Path $stage 'VaultBadger.exe')
    # The client looks for vaultbadger-proxy.exe in its own folder.
    Copy-Item $proxies[$a] (Join-Path $stage 'vaultbadger-proxy.exe')
    Copy-Item (Join-Path $root 'packaging\windows\Assets\*.png') (Join-Path $stage 'Assets')
    foreach ($n in $noticeFiles) { Copy-Item (Join-Path $root $n) (Join-Path $stage $n) }
    $manifest = $template.Replace('@IDENTITY_NAME@', $idName).Replace('@PUBLISHER@', $idPublisher).
        Replace('@PUBLISHER_DISPLAY_NAME@', $idDisplay).Replace('@VERSION@', $msixVersion).Replace('@ARCH@', $a)
    [IO.File]::WriteAllText((Join-Path $stage 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding($false)))
    $msix = Join-Path $storeDir "VaultBadger-$fullVersion-$a.msix"
    & $makeappx pack /d $stage /p $msix /o | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed for $a" }
    foreach ($f in (Get-ChildItem $stage -Recurse -File)) { Test-Private $f.FullName }
    $msixFiles += $msix
    Write-Host "msix ok: $(Split-Path -Leaf $msix)"
}
if ($Bundle -and $Arch.Count -gt 1) {
    $bdir = Join-Path $root 'packaging\windows\build\bundle'
    if (Test-Path $bdir) { Remove-Item -Recurse -Force $bdir }
    New-Item -ItemType Directory -Force $bdir | Out-Null
    $msixFiles | ForEach-Object { Copy-Item $_ $bdir }
    $bundlePath = Join-Path $storeDir "VaultBadger-$fullVersion.msixbundle"
    & $makeappx bundle /d $bdir /p $bundlePath /bv $msixVersion /o | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'makeappx bundle failed' }
    Write-Host "bundle ok: $(Split-Path -Leaf $bundlePath)"
}
Write-Host "dist: $OutDir"
