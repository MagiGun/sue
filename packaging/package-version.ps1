# The three numeric fields used by both WiX installers and winget.
param([Parameter(Mandatory = $true)][string]$Version)
$ErrorActionPreference = "Stop"
if ($Version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][a-zA-Z0-9.+-]+)?$') {
    throw "Invalid Sue version: $Version"
}
$base = ($Version -split '[-+]')[0]
$public, $package = (Get-Content (Join-Path $PSScriptRoot "package-version.txt") -Raw).Trim() -split '\s+'
if ($base -eq $package) { throw "$package is reserved for Sue $public" }
if ($base -eq $public) { $package } else { $base }
