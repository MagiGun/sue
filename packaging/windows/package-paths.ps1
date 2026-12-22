# Compute paths without touching the filesystem. Cargo runs from the
# repository root, so relative CARGO_TARGET_DIR values start there too.
param(
    [Parameter(Mandatory = $true)][string]$Root,
    [Parameter(Mandatory = $true)][string]$Target,
    [string]$CargoTargetDir
)
$ErrorActionPreference = "Stop"
if (-not $CargoTargetDir) { $CargoTargetDir = "target" }
$base = [IO.Path]::GetFullPath([IO.Path]::Combine($Root, $CargoTargetDir))
[PSCustomObject]@{
    Binaries = [IO.Path]::Combine($base, $Target, "release")
    Stage = [IO.Path]::Combine($base, "windows-package-" + [Guid]::NewGuid().ToString("N"))
}
