# Builds Sue for Windows, for one architecture: a portable zip, an .msi
# installer, and a setup .exe (the .msi inside a program that carries Sue's
# icon, since Windows draws every .msi file with its own icon).
#
#   powershell -File packaging/windows/build.ps1                  (x64)
#   powershell -File packaging/windows/build.ps1 -Arch arm64
#   powershell -File packaging/windows/build.ps1 -Arch x86
#
# Needs Rust with the MSVC build tools (and its target for -Arch). The
# installers need WiX 5: `dotnet tool install --global wix --version 5.0.2`,
# then `wix extension add -g WixToolset.UI.wixext/5.0.2` and
# `wix extension add -g WixToolset.BootstrapperApplications.wixext/5.0.2`;
# without it only the zip is made. The version is SUE_VERSION when set (the
# Release workflow sets it from the version typed or the tag pushed), else
# Cargo.toml's. Binaries and staging use CARGO_TARGET_DIR when set.
#
# Signing: Windows calls unsigned programs "Unknown publisher" and warns
# before running them. With SUE_SIGN set to the signtool arguments that
# pick a certificate, every program and installer is signed with it and
# timestamped:
#
#   a certificate file          /f "C:\path\to\cert.pfx" /p <password>
#   one in the store or a token  /sha1 <the certificate's thumbprint>
#   Azure Artifact Signing       /dlib "<folder>\Azure.CodeSigning.Dlib.dll" /dmdf "<folder>\metadata.json"
#
# SUE_SIGN_TIMESTAMP picks the timestamp server (DigiCert's by default;
# Azure Artifact Signing wants http://timestamp.acs.microsoft.com) and
# SIGNTOOL the signtool.exe (the newest Windows SDK's by default).
param(
    [ValidateSet("x64", "x86", "arm64")]
    [string]$Arch = "x64"
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..\..")).Path
Set-Location -LiteralPath $root
$version = if ($env:SUE_VERSION) { $env:SUE_VERSION.TrimStart("v") } else {
    (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
}
$env:SUE_VERSION = $version
$numbers = & (Join-Path $PSScriptRoot "..\package-version.ps1") $version
$target = @{ x64 = "x86_64-pc-windows-msvc"; x86 = "i686-pc-windows-msvc"; arm64 = "aarch64-pc-windows-msvc" }[$Arch]
$out = Join-Path $root "dist"
$paths = & (Join-Path $PSScriptRoot "package-paths.ps1") -Root $root -Target $target -CargoTargetDir $env:CARGO_TARGET_DIR
$work = Join-Path $paths.Stage "Sue"
$art = Join-Path $paths.Stage "installer"

# A fresh, private staging folder avoids deleting a previous build. Leave a
# failed build for inspection. Never follow links or descend into subfolders.
function Clear-SuePackageStage {
    foreach ($folder in $paths.Stage, $work, $art) {
        if ((Get-Item -LiteralPath $folder -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { return }
    }
    foreach ($folder in $work, $art) {
        Get-ChildItem -LiteralPath $folder -File | ForEach-Object { Remove-Item -LiteralPath $_.FullName }
        [IO.Directory]::Delete($folder)
    }
    [IO.Directory]::Delete($paths.Stage)
}

$signing = [bool]$env:SUE_SIGN
if ($signing) {
    $signtool = if ($env:SIGNTOOL) { $env:SIGNTOOL } else {
        Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
            Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
    }
    if (-not $signtool) { throw "SUE_SIGN is set but there is no signtool.exe: install the Windows SDK or set SIGNTOOL" }
    $timestamp = if ($env:SUE_SIGN_TIMESTAMP) { $env:SUE_SIGN_TIMESTAMP } else { "http://timestamp.digicert.com" }
} else {
    Write-Warning "SUE_SIGN is not set: the programs and installers are not signed"
}
# Signs files in place (nothing without SUE_SIGN). The description is the
# name Windows shows when it asks whether to let the program change the PC.
function Sign-Files([string[]]$Paths) {
    if (-not $signing) { return }
    $files = ($Paths | ForEach-Object { "`"$_`"" }) -join " "
    $arguments = "sign $env:SUE_SIGN /fd SHA256 /tr $timestamp /td SHA256 /d Sue /du https://magigun.github.io/sue/ $files"
    $process = Start-Process -FilePath $signtool -ArgumentList $arguments -NoNewWindow -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "signtool could not sign $($Paths -join ', ')" }
}

# Sue.exe opens the window with no console; sue-cli.exe is for a terminal.
# Both carry Sue's icon (bins/sue/build.rs).
cargo build --release -p sue --bins --target $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
[IO.Directory]::CreateDirectory($out) | Out-Null
New-Item -ItemType Directory -Path $paths.Stage | Out-Null
New-Item -ItemType Directory -Path $work, $art | Out-Null
Copy-Item -LiteralPath (Join-Path $paths.Binaries "sue.exe") -Destination (Join-Path $work "Sue.exe")
Copy-Item -LiteralPath (Join-Path $paths.Binaries "sue-cli.exe") -Destination (Join-Path $work "sue-cli.exe")
Sign-Files (Join-Path $work "Sue.exe"), (Join-Path $work "sue-cli.exe")
Copy-Item README.md $work
Copy-Item LICENSE (Join-Path $work "LICENSE.txt")
Copy-Item NOTICE (Join-Path $work "NOTICE.txt")
Copy-Item assets\icons\sue_icon.ico $work

$zip = Join-Path $out "Sue-$version-windows-$Arch-portable.zip"
Compress-Archive -LiteralPath ([IO.Directory]::GetFiles($work)) -DestinationPath $zip -Force

$wix = Get-Command wix -ErrorAction SilentlyContinue
if (-not $wix) {
    Write-Warning "WiX is not installed: no .msi or setup .exe this time"
    Clear-SuePackageStage
    Get-ChildItem -LiteralPath $out -Filter "Sue-$version-windows-$Arch*"
    exit 0
}

# What the installers show beside the files: the notice and then the
# license as RTF, one paragraph for each (its lines joined, so the text wraps to
# the page instead of breaking at every line), and Sue's icon on the
# pages (a banner on top, a panel on the left of the first and last page,
# and the setup program's logo).
$text = ((Get-Content NOTICE -Raw) + "`n`n" + (Get-Content LICENSE -Raw)) -replace "\\", "\\" -replace "\{", "\{" -replace "\}", "\}"
$paragraphs = @($text.Trim() -split "\r?\n\s*\r?\n" | ForEach-Object { ($_.Trim() -split "\s*\r?\n\s*") -join " " })
$paragraphs[0] = "{\b " + $paragraphs[0] + "}"
$rtf = "{\rtf1\ansi\deff0{\fonttbl{\f0\fswiss Segoe UI;}}\pard\sa180\f0\fs18 " + ($paragraphs -join "\par`r`n") + "\par}"
Set-Content -LiteralPath (Join-Path $art "LICENSE.rtf") -Value $rtf -Encoding ascii
Copy-Item assets\icons\sue_icon.ico $art

Add-Type -AssemblyName System.Drawing
$icon = [System.Drawing.Image]::FromFile((Join-Path $root "assets\icons\sue_icon_512.png"))
function New-Picture([int]$Width, [int]$Height, [scriptblock]$Paint, [string]$Path, $Format) {
    $picture = New-Object System.Drawing.Bitmap $Width, $Height, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    if ($Format -eq [System.Drawing.Imaging.ImageFormat]::Png) {
        $picture.Dispose()
        $picture = New-Object System.Drawing.Bitmap $Width, $Height, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    }
    $graphics = [System.Drawing.Graphics]::FromImage($picture)
    $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $graphics.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    & $Paint $graphics
    $graphics.Dispose()
    $picture.Save($Path, $Format)
    $picture.Dispose()
}
$bmp = [System.Drawing.Imaging.ImageFormat]::Bmp
# The banner over the inner pages: white, the title on its left, the icon
# on its right.
New-Picture 493 58 {
    param($g)
    $g.Clear([System.Drawing.Color]::White)
    $g.DrawImage($icon, 493 - 44 - 10, 7, 44, 44)
} (Join-Path $art "banner.bmp") $bmp
# The first and last page: a dark panel with the icon and the name on the
# left, white where the text goes.
New-Picture 493 312 {
    param($g)
    $g.Clear([System.Drawing.Color]::White)
    $panel = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(11, 11, 11))
    $g.FillRectangle($panel, 0, 0, 164, 312)
    $g.DrawImage($icon, 26, 72, 112, 112)
    $font = New-Object System.Drawing.Font "Segoe UI Semibold", 20, ([System.Drawing.GraphicsUnit]::Pixel)
    $format = New-Object System.Drawing.StringFormat
    $format.Alignment = [System.Drawing.StringAlignment]::Center
    $g.DrawString("Sue", $font, [System.Drawing.Brushes]::White, (New-Object System.Drawing.RectangleF 0, 196, 164, 32), $format)
} (Join-Path $art "dialog.bmp") $bmp
New-Picture 64 64 {
    param($g)
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.DrawImage($icon, 0, 0, 64, 64)
} (Join-Path $art "logo.png") ([System.Drawing.Imaging.ImageFormat]::Png)
$icon.Dispose()

# The .msi and the setup program must agree on the upgrade order.
$msi = Join-Path $out "Sue-$version-windows-$Arch.msi"
& $wix.Source build packaging\windows\sue.wxs -arch $Arch -ext WixToolset.UI.wixext `
    -d "Version=$numbers" -d "Source=$work" -d "Art=$art" -o $msi
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Sign-Files $msi

# The setup program, with the (signed) .msi inside. Signed, it is signed
# twice: first the engine inside it, which runs the install with the
# rights it asks for, then the whole program.
$setup = Join-Path $out "Sue-$version-windows-$Arch-setup.exe"
& $wix.Source build packaging\windows\setup.wxs -arch $Arch -ext WixToolset.BootstrapperApplications.wixext `
    -d "Version=$numbers" -d "Source=$art" -d "Msi=$msi" -o $setup
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if ($signing) {
    $engine = Join-Path $art "engine.exe"
    $unsigned = Join-Path $art "setup.exe"
    Move-Item -LiteralPath $setup -Destination $unsigned
    & $wix.Source burn detach $unsigned -engine $engine
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Sign-Files $engine
    & $wix.Source burn reattach $unsigned -engine $engine -o $setup
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Sign-Files $setup
}
foreach ($installer in $msi, $setup) {
    Remove-Item -LiteralPath ([IO.Path]::ChangeExtension($installer, "wixpdb")) -ErrorAction SilentlyContinue
}
Clear-SuePackageStage
Get-ChildItem -LiteralPath $out -Filter "Sue-$version-windows-$Arch*"
