#Requires -Version 7.0

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$target = 'x86_64-pc-windows-msvc'
$tauri = Join-Path $project 'src-tauri'
$config = Get-Content -LiteralPath (Join-Path $tauri 'tauri.conf.json') -Raw | ConvertFrom-Json
$release = Join-Path $tauri "target/$target/release"
$installerName = '{0}_{1}_x64-setup.exe' -f $config.productName, $config.version
$installer = Join-Path $release "bundle/nsis/$installerName"

Push-Location -LiteralPath $project
try {
    # Use the CMD shim so PowerShell preserves the -- separator for Cargo arguments.
    & pnpm.cmd exec tauri build --target $target --bundles nsis -- --locked
    if ($LASTEXITCODE -ne 0) {
        throw "Tauri build failed (exit code $LASTEXITCODE)."
    }

    $installer = Get-Item -LiteralPath $installer
    & (Join-Path $PSScriptRoot 'package-everything.ps1') -Executable (Join-Path $release 'wtools.exe')

    $output = Join-Path $project "dist/$($config.productName)-$($config.version)-win-x64-setup.exe"
    Copy-Item -LiteralPath $installer.FullName -Destination $output
    Get-Item -LiteralPath $output
} finally {
    Pop-Location
}
