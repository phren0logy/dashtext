# Run beside DashtextDesktop.exe. Explorer supplies the selected file paths.
[CmdletBinding()]
param([switch]$Remove)
$ErrorActionPreference = 'Stop'
$target = Join-Path $PSScriptRoot 'DashtextDesktop.exe'
foreach ($item in @(
    @{ Name = 'Review in Dashtext.lnk'; Arguments = 'capture --files' }
    @{ Name = 'Edit Markdown in Dashtext.lnk'; Arguments = 'markdown open --' }
)) {
    $path = Join-Path ([Environment]::GetFolderPath('SendTo')) $item.Name
    $arguments = $item.Arguments
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($path)
    if (Test-Path -LiteralPath $path) {
        if ($link.TargetPath -ne $target -or $link.Arguments -ne $arguments) {
            throw "The existing shortcut has a different target or arguments. Left unchanged: $path"
        }
        if ($Remove) { Remove-Item -LiteralPath $path }
    } elseif (-not $Remove) {
        if (-not (Test-Path -LiteralPath $target -PathType Leaf)) {
            throw "Missing $target"
        }
        $link.TargetPath = $target
        $link.Arguments = $arguments
        $link.Save()
    }
}
