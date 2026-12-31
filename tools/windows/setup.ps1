<#
.SYNOPSIS
  Makes one setup program with NSIS 3 from built executables (packaging\windows\vaultbadger.nsi).
  package.ps1 and test-setup.ps1 call it.

.DESCRIPTION
  makensis.exe is taken from -MakeNsis, the environment variable MAKENSIS, PATH or the usual
  folder. The unpacked zip of NSIS is enough; it need not be installed.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Arch,
    [Parameter(Mandatory)][string]$App,
    [Parameter(Mandatory)][string]$Proxy,
    [Parameter(Mandatory)][string]$Updater,
    [Parameter(Mandatory)][string]$OutFile,
    [string]$MakeNsis,
    # For test-setup.ps1 only: see /DREHEARSE in the script.
    [switch]$Rehearse
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$found = @($MakeNsis, $env:MAKENSIS, (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source,
    (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe')) |
    Where-Object { $_ -and (Test-Path $_ -PathType Leaf) } | Select-Object -First 1
if (-not $found) { throw 'makensis.exe not found: get NSIS 3 (nsis.sourceforge.io) and set MAKENSIS to it, or use -SkipSetup' }
foreach ($f in @($App, $Proxy, $Updater)) { if (-not (Test-Path $f)) { throw "Missing build output: $f" } }
$defines = @("/DVERSION=$Version", "/DARCH=$Arch", "/DAPP=$App", "/DPROXY=$Proxy", "/DUPDATER=$Updater", "/DOUTFILE=$OutFile")
if ($Rehearse) { $defines += '/DREHEARSE' }
# A warning can be a file or a string that is not in the setup: it counts as an error.
& $found /V2 /WX /NOCD /INPUTCHARSET UTF8 @defines (Join-Path $root 'packaging\windows\vaultbadger.nsi') | Out-Host
if ($LASTEXITCODE -ne 0) { throw "makensis failed for $Arch" }
Write-Host "setup ok: $(Split-Path -Leaf $OutFile)"
