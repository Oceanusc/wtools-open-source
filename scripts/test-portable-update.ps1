# Run under Windows PowerShell 5.1. Only the generated fixture EXEs are replaced.
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSEdition -ne 'Desktop') { throw 'Run with powershell.exe -NoProfile -File scripts/test-portable-update.ps1' }
$root = Join-Path ([IO.Path]::GetTempPath()) ("wtools-test-" + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $root
try {
    $fixture = Join-Path $root 'fixture.exe'
    Add-Type -OutputAssembly $fixture -OutputType WindowsApplication -TypeDefinition @'
using System;
using System.Threading;
[assembly: System.Reflection.AssemblyInformationalVersion("1.2.3")]
public class Fixture {
    public static void Main(string[] args) {
        if (args.Length > 0) { Thread.Sleep(2500); return; }
        System.IO.File.WriteAllText(Environment.GetEnvironmentVariable("TEST_MARKER"), "started");
        if (Environment.GetEnvironmentVariable("TEST_MODE") == "exit") return;
        var name = @"Local\WTools-Started-" + Environment.GetEnvironmentVariable("WTOOLS_UPDATE_TOKEN");
        using (var ready = EventWaitHandle.OpenExisting(name)) { ready.Set(); }
        Thread.Sleep(2000);
    }
}
'@
    $source = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '../src-tauri/src/app/updates/apply.ps1'))
    # Suppress the interactive failure dialog only in this test worker.
    $source = $source -replace '(?m)^ +\$null = \[System.Windows.MessageBox\]::Show.*$', '    Write-Output $message'
    if ($source.Contains('MessageBox')) { throw 'Unexpected dialog in test worker' }
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($source))
    foreach ($mode in 'ready', 'exit') {
        $stage = Join-Path $root $mode
        $null = New-Item -ItemType Directory -Path $stage
        $app = Join-Path $root "app-$mode.exe"
        $package = Join-Path $stage 'wtools.exe'
        Copy-Item -LiteralPath $fixture -Destination $app
        [IO.File]::AppendAllText($app, 'previous')
        Copy-Item -LiteralPath $fixture -Destination $package
        $old = (Get-FileHash -LiteralPath $app).Hash
        $new = (Get-FileHash -LiteralPath $package).Hash
        $parent = Start-Process -FilePath $fixture -ArgumentList 'parent' -WindowStyle Hidden -PassThru
        $info = [Diagnostics.ProcessStartInfo]::new((Join-Path $PSHOME 'powershell.exe'), "-NoProfile -NonInteractive -STA -EncodedCommand $encoded")
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.EnvironmentVariables['WTOOLS_UPDATE_APP'] = $app
        $info.EnvironmentVariables['WTOOLS_UPDATE_PACKAGE'] = $package
        $info.EnvironmentVariables['WTOOLS_UPDATE_READY'] = Join-Path $stage 'ready'
        $info.EnvironmentVariables['WTOOLS_UPDATE_PARENT'] = [string]$parent.Id
        $info.EnvironmentVariables['WTOOLS_UPDATE_SCOPE'] = ''
        $info.EnvironmentVariables['WTOOLS_UPDATE_SHA256'] = $new
        $info.EnvironmentVariables['WTOOLS_UPDATE_VERSION'] = '1.2.3'
        $info.EnvironmentVariables['TEST_MODE'] = $mode
        $marker = Join-Path $root "$mode.started"
        $info.EnvironmentVariables['TEST_MARKER'] = $marker
        $worker = [Diagnostics.Process]::Start($info)
        if (!$worker.WaitForExit(60000)) { throw "Timed out: $mode" }
        $actual = (Get-FileHash -LiteralPath $app).Hash
        if (!(Test-Path -LiteralPath $marker)) { throw "Fixture did not start: $mode" }
        if ($mode -eq 'ready' -and ($worker.ExitCode -ne 0 -or $actual -ne $new)) { throw 'Failed to retain new version' }
        if ($mode -eq 'exit' -and ($worker.ExitCode -ne 1 -or $actual -ne $old)) { throw 'Failed to restore prior version' }
        if (Test-Path -LiteralPath $stage) { throw "Left staging directory: $stage" }
        Write-Output "Passed portable update: $mode"
    }
} finally {
    Start-Sleep -Milliseconds 800
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and
        [IO.Path]::GetFileName($resolved) -match '^wtools-test-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
