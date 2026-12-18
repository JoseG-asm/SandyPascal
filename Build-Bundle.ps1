param([Parameter(Mandatory)][string]$Zip,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference="Stop"
$csc="$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if(!(Test-Path $csc)){throw "Install .NET Framework 4.8"}
& $csc /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /r:System.IO.Compression.dll /r:System.Windows.Forms.dll "/win32icon:$PSScriptRoot\launcher\assets\icon.ico" "/resource:$Zip,payload.zip" "/out:$Output" "$PSScriptRoot\launcher\Bundle.cs"
if($LASTEXITCODE){throw 'Bundle build failed'}
