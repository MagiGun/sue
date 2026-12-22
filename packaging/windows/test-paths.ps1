# Dry run with fictional paths. No filesystem changes or build tools.
$ErrorActionPreference = "Stop"
$helper = Join-Path $PSScriptRoot "package-paths.ps1"
$root = "C:\work tree\Sue"
$target = "aarch64-pc-windows-msvc"
foreach ($case in @(
    @{ Dir = $null; Base = "$root\target" },
    @{ Dir = "..\scratch"; Base = "C:\work tree\scratch" },
    @{ Dir = "Z:\external [cache]\bin"; Base = "Z:\external [cache]\bin" }
)) {
    $paths = & $helper -Root $root -Target $target -CargoTargetDir $case.Dir
    $next = & $helper -Root $root -Target $target -CargoTargetDir $case.Dir
    if ($paths.Binaries -ne "$($case.Base)\$target\release") { throw "Wrong binary location" }
    if ([IO.Path]::GetDirectoryName($paths.Stage) -ne $case.Base) { throw "Wrong staging parent" }
    if ($paths.Stage -eq $next.Stage) { throw "Reused staging directory" }
}
Write-Output "Windows packaging paths passed"
