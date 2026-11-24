# Builds Power Explorer and puts its setup in dist\. The setup is the program itself, with the libraries
# of FFmpeg and 7-Zip and the one for File Explorer packed in behind it: under a name with "setup" in it, it
# opens the window that installs it.
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
    cargo build --release --locked --manifest-path preview\Cargo.toml --target-dir target\preview
    if ($LASTEXITCODE -ne 0) { throw 'The build of the library for File Explorer failed.' }
    Copy-Item target\preview\release\ToolboxPreview.dll target\release\ -Force
    New-Item -ItemType Directory -Force dist | Out-Null
    # A program with a window: PowerShell waits for it only when told to.
    $to = Join-Path $PSScriptRoot 'dist\PowerExplorerSetup.exe'
    $pack = Start-Process target\release\windows-toolbox.exe -ArgumentList '--pack', "`"$to`"" -Wait -PassThru
    if ($pack.ExitCode -ne 0) { throw 'Packing the setup failed.' }
    # The extension for Firefox as Mozilla takes it for signing. Names in it need forward slashes.
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $zip = Join-Path $PSScriptRoot 'dist\FirefoxExtension.zip'
    Remove-Item $zip -ErrorAction SilentlyContinue
    $out = [IO.Compression.ZipFile]::Open($zip, 'Create')
    try {
        $from = Join-Path $PSScriptRoot 'assets\browser'
        foreach ($file in Get-ChildItem $from -Recurse -File) {
            $name = $file.FullName.Substring($from.Length + 1).Replace('\', '/')
            if ($name -eq 'manifest.json') { continue }
            if ($name -eq 'firefox.json') { $name = 'manifest.json' }
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($out, $file.FullName, $name)
        }
    } finally {
        $out.Dispose()
    }
    $exe = Get-Item dist\PowerExplorerSetup.exe
    '{0} ({1:N1} MB)' -f $exe.FullName, ($exe.Length / 1MB)
    'SHA-256 ' + (Get-FileHash $exe).Hash
} finally {
    Pop-Location
}
