$ErrorActionPreference = 'Stop'
$app = $env:WTOOLS_UPDATE_APP
$package = $env:WTOOLS_UPDATE_PACKAGE
$ready = $env:WTOOLS_UPDATE_READY
$scope = $env:WTOOLS_UPDATE_SCOPE
$directory = [IO.Path]::GetDirectoryName($package)
$backup = Join-Path $directory 'previous.exe'
$failed = Join-Path $directory 'failed.exe'
$acknowledged = $false
$appStopped = $false
$packageLock = $null
$keepBackup = $false

try {
    $parent = Get-Process -Id ([int]$env:WTOOLS_UPDATE_PARENT)
    # Acquire the process handle while the previous WTools instance is still running.
    $null = $parent.Handle
    if ($scope) {
        # Pin the verified installer until its process has finished reading it.
        $packageLock = [IO.File]::Open($package, 'Open', 'Read', 'Read')
    }
    if ((Get-FileHash -LiteralPath $package).Hash -ne $env:WTOOLS_UPDATE_SHA256) {
        throw '更新包校验失败。'
    }

    [IO.File]::WriteAllText($ready, '')
    $acknowledged = $true
    if (!$parent.WaitForExit(30000)) { throw '等待 WTools 退出超时。' }
    $appStopped = $true

    if ($scope) {
        # NSIS takes the unquoted /D= argument last, including any spaces in the path.
        $arguments = @('/P', '/UPDATE', '/NS', "/$scope", ('/D=' + [IO.Path]::GetDirectoryName($app)))
        $installer = Start-Process -FilePath $package -ArgumentList $arguments -Wait -PassThru
        if ($installer.ExitCode -ne 0) { throw "安装程序未完成更新（退出码 $($installer.ExitCode)）。" }
    } else {
        if ((Get-FileHash -LiteralPath $package).Hash -ne $env:WTOOLS_UPDATE_SHA256) {
            throw '更新包校验失败。'
        }
        [IO.File]::Replace($package, $app, $backup)
    }

    if ([Diagnostics.FileVersionInfo]::GetVersionInfo($app).ProductVersion -ne $env:WTOOLS_UPDATE_VERSION) {
        throw '更新后的 WTools 版本与发布版本不一致。'
    }
    Start-Process -FilePath $app
} catch {
    if (!$acknowledged) { exit 1 }
    $message = $_.Exception.Message
    if ([IO.File]::Exists($backup)) {
        try {
            if ([IO.File]::Exists($app)) {
                [IO.File]::Replace($backup, $app, $failed)
            } else {
                [IO.File]::Move($backup, $app)
            }
        } catch {
            $keepBackup = $true
            $message += "`n旧版 EXE 已保存在 $backup。"
        }
    }
    if ($appStopped -and !$keepBackup -and [IO.File]::Exists($app)) {
        Start-Process -FilePath $app -ErrorAction SilentlyContinue
    }
    Add-Type -AssemblyName PresentationFramework
    $null = [System.Windows.MessageBox]::Show($message, 'WTools 更新失败')
    exit 1
} finally {
    if ($packageLock) { $packageLock.Dispose() }
    Remove-Item -LiteralPath $ready, $package, $failed -ErrorAction SilentlyContinue
    if (!$keepBackup) {
        Remove-Item -LiteralPath $backup -ErrorAction SilentlyContinue
        try { [IO.Directory]::Delete($directory) } catch [IO.IOException] {} catch [UnauthorizedAccessException] {}
    }
}
