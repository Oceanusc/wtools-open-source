#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot

function Read-CommandList($Path, $ListPattern, $EntryPattern) {
    $source = Get-Content -LiteralPath (Join-Path $repo $Path) -Raw
    $source = $source -creplace '//[^\r\n]*', ''
    $list = [regex]::Match($source, $ListPattern)
    if (!$list.Success) {
        throw "Could not find the Tauri command list in $Path"
    }

    $commands = foreach ($entry in ($list.Groups[1].Value -split ',')) {
        if (!$entry.Trim()) { continue }
        $command = [regex]::Match($entry.Trim(), $EntryPattern)
        if (!$command.Success) {
            throw "Unrecognized entry in ${Path}: $entry"
        }
        $command.Groups[1].Value
    }
    if (!$commands) {
        throw "No Tauri commands found in $Path"
    }
    $duplicates = $commands | Group-Object -CaseSensitive | Where-Object Count -gt 1
    if ($duplicates) {
        throw "Duplicate commands in ${Path}: $($duplicates.Name -join ', ')"
    }
    $commands
}

$registered = @(Read-CommandList 'src-tauri/src/main.rs' '(?s)tauri::generate_handler!\s*\[(.*?)\]' '^(?:\w+::)*(\w+)$')
$manifest = @(Read-CommandList 'src-tauri/build.rs' '(?s)\.commands\s*\(\s*&\[(.*?)\]' '^"(\w+)"$')
$capabilities = Get-ChildItem -LiteralPath (Join-Path $repo 'src-tauri/capabilities') -Filter '*.json' -File |
    ForEach-Object { Get-Content -LiteralPath $_.FullName -Raw | ConvertFrom-Json } |
    ForEach-Object {
        $commands = @($_.permissions |
            ForEach-Object { if ($_ -is [string]) { $_ } else { $_.identifier } } |
            Where-Object { $_ -cmatch '^allow-[a-z0-9-]+$' } |
            ForEach-Object { $_.Substring(6).Replace('-', '_') })
        [pscustomobject]@{ Windows = $_.windows; Commands = $commands }
    }
$permissions = @($capabilities.Commands | Sort-Object -Unique -CaseSensitive)

$issues = @(
    $registered | Where-Object { $_ -cnotin $manifest } | ForEach-Object { "${_}: missing from src-tauri/build.rs" }
    $manifest | Where-Object { $_ -cnotin $registered } | ForEach-Object { "${_}: missing from src-tauri/src/main.rs" }
    $registered | Where-Object { $_ -cnotin $permissions } | ForEach-Object { "${_}: missing a capability grant" }
    $permissions | Where-Object { $_ -cnotin $registered } | ForEach-Object { "${_}: capability grants an unregistered command" }
    foreach ($command in $registered) {
        $expected = if ($command -cin 'open_local_search', 'super_panel_config', 'super_panel_save', 'super_panel_open', 'history_preview') {
            'main'
        } elseif ($command -clike 'local_search_*') {
            'local-search'
        } elseif ($command -clike 'super_panel_*') {
            'super-panel'
        } else {
            continue
        }
        $grants = @($capabilities | Where-Object { $command -cin $_.Commands })
        $windows = @($grants.Windows | Sort-Object -Unique -CaseSensitive)
        if ($windows.Count -ne 1 -or $windows[0] -cne $expected) {
            "${command}: expected grants only for the '$expected' window"
        }
    }
)
if ($issues.Count) {
    throw ($issues -join [Environment]::NewLine)
}

"Verified $($registered.Count) Tauri commands across registration, manifest and capabilities."
