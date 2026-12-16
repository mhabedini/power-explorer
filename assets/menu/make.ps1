# Puts menu.msix together from the list and the pictures here. It needs makeappx.exe of the Windows SDK.
$ErrorActionPreference = 'Stop'
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName | Select-Object -Last 1
$from = Join-Path ([IO.Path]::GetTempPath()) "toolbox menu $PID"
New-Item -ItemType Directory $from | Out-Null
try {
    Copy-Item "$PSScriptRoot\AppxManifest.xml", "$PSScriptRoot\logo*.png" $from
    # Without /nv it looks for the program in here, which stays outside.
    & $tool.FullName pack /o /nv /d $from /p "$PSScriptRoot\menu.msix"
    if ($LASTEXITCODE -ne 0) { throw 'makeappx failed.' }
} finally {
    Remove-Item -Recurse $from
}
