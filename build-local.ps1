param(
    [string]$OutputName = 'TrayIconHider-Rules.exe'
)

$ErrorActionPreference = 'Stop'

$compiler = 'E:\AppDownload\Visual Studio\Community\MSBuild\Current\Bin\Roslyn\csc.exe'
$framework = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319'
$outputDirectory = Join-Path $PSScriptRoot 'build'
$outputFile = Join-Path $outputDirectory $OutputName
$iconFile = Join-Path $PSScriptRoot 'TrayIconHider.ico'

# This script only compiles the four source files with the local compiler. It
# never starts the generated executable.
if (-not (Test-Path -LiteralPath $compiler)) {
    throw "C# compiler not found: $compiler"
}
if (-not (Test-Path -LiteralPath $iconFile)) {
    throw "Application icon not found: $iconFile"
}

New-Item -ItemType Directory -Force -Path $outputDirectory | Out-Null

& $compiler `
    /nologo `
    /target:winexe `
    /platform:x64 `
    /optimize+ `
    /warn:4 `
    /win32icon:$iconFile `
    /out:$outputFile `
    /reference:"$framework\System.dll" `
    /reference:"$framework\System.Core.dll" `
    /reference:"$framework\System.Drawing.dll" `
    /reference:"$framework\System.Windows.Forms.dll" `
    "$PSScriptRoot\Program.cs" `
    "$PSScriptRoot\TrayButton.cs" `
    "$PSScriptRoot\NativeTray.cs" `
    "$PSScriptRoot\RuleStore.cs" `
    "$PSScriptRoot\MainForm.cs"

if ($LASTEXITCODE -ne 0) {
    throw "Compilation failed with exit code $LASTEXITCODE"
}

Get-Item -LiteralPath $outputFile | Select-Object FullName, Length, LastWriteTime
