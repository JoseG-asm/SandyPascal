param([Parameter(Mandatory)][string]$ViceHook,[string]$Dest="package")
$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
try {
 $sdk=(Resolve-Path "$ViceHook/SDK").Path
 $dll=(Resolve-Path "$ViceHook/bin/ViceHook.dll").Path
 if((Get-FileHash $dll).Hash -ne '4BFB5C67614BFE3FEC5E1B5DA1C352CFD3C5C7EDED48DD2E4204508F92C68402'){throw 'Expected ViceHook v0.13.0'}
 $vc=& "$([Environment]::GetFolderPath('ProgramFilesX86'))\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Auxiliary\Build\vcvars64.bat'|Select-Object -First 1
 if(!$vc){throw 'MSVC x64 required'}
 New-Item -ItemType Directory -Force package/bridge,"$Dest/runtime/mods","$Dest/telemetry" | Out-Null
 cmd.exe /d /c "call `"$vc`" >nul && cl /nologo /LD /O2 /EHsc /utf-8 /std:c++17 /MT /DNDEBUG /DNOMINMAX /DWIN32_LEAN_AND_MEAN /Fo:package\bridge\ /Fe:package\bridge\SandyTelemetry.asi /I `"$sdk\inc`" telemetry\src\*.cpp /link `"$sdk\lib\ViceHook.lib`""
 if($LASTEXITCODE){throw 'Bridge build failed'}
 Copy-Item $dll,package/bridge/SandyTelemetry.asi "$Dest/runtime/mods/" -Force
 Copy-Item telemetry/LICENSE*,telemetry/NOTICE.md "$Dest/telemetry/" -Force
}finally{Pop-Location}
