#Requires -Version 7.0
param(
    [string] $Executable = (Join-Path $PSScriptRoot '../src-tauri/target/x86_64-pc-windows-msvc/release/wtools.exe')
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$program = (Get-Item -LiteralPath $Executable).FullName
$stage = Join-Path ([IO.Path]::GetTempPath()) ('wtools-everything-' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null

try {
    Copy-Item -LiteralPath $program -Destination (Join-Path $stage 'wtools.exe')
    Copy-Item -LiteralPath (Join-Path $project 'README.md') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $project 'LICENSE') -Destination $stage
    $docs = Join-Path $stage 'docs'
    [IO.Directory]::CreateDirectory($docs) | Out-Null
    foreach ($guide in @('guide.md', 'wtools-plugin-ai-guide.md')) {
        Copy-Item -LiteralPath (Join-Path $project "docs/$guide") -Destination $docs
    }
    Copy-Item -LiteralPath (Join-Path $project 'licenses') -Destination $stage -Recurse

    $dist = Join-Path $project 'dist'
    [IO.Directory]::CreateDirectory($dist) | Out-Null
    $output = Join-Path $dist 'WTools-Everything-windows-x64.zip'
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $output -Force
    Get-Item -LiteralPath $output
} finally {
    $resolved = (Resolve-Path -LiteralPath $stage).Path
    if ([string]::Equals($resolved, $stage, [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
