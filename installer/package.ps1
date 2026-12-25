$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
# Keep developer profile paths out of Rust panic locations in shipped executables.
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = if ($oldFlags) { @($oldFlags.Split([char]31)) } elseif ($env:RUSTFLAGS) { @($env:RUSTFLAGS -split '\s+' | Where-Object { $_ }) } else { @() }
try {
    $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @("--remap-path-prefix=$env:USERPROFILE=/builder", "--remap-path-prefix=$PWD=/src")) -join [char]31
    & .\setup.ps1
    if ($LASTEXITCODE -ne 0) { throw "Build failed" }
} finally { $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags }
$tool=Join-Path $PWD 'build\inno-6.7.3.exe'
if (!(Test-Path -LiteralPath build/inno/iscc.exe)) {
    Invoke-WebRequest 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_3/innosetup-6.7.3.exe' -OutFile $tool
    if ((Get-FileHash $tool).Hash -ne '9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732') { throw 'Inno Setup hash mismatch' }
    $p=Start-Process -FilePath $tool -WindowStyle Hidden -ArgumentList '/CURRENTUSER','/PORTABLE=1','/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',('/DIR="{0}\build\inno"' -f $PWD) -Wait -PassThru
    if ($p.ExitCode) { throw "Inno Setup failed" }
}
$crt=Get-ChildItem -Path "$env:ProgramFiles\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\vcruntime140.dll" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$crt) { throw 'Install Visual Studio x64 C++ redistributable files' }
Copy-Item -LiteralPath $crt.FullName -Destination build/vcruntime140.dll
Invoke-WebRequest 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile build/MicrosoftEdgeWebview2Setup.exe
foreach ($file in 'build/vcruntime140.dll','build/MicrosoftEdgeWebview2Setup.exe') {
    $sig = Get-AuthenticodeSignature -LiteralPath $file
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') { throw "Unexpected signature: $file" }
}
& .venv/Scripts/python.exe installer/notices.py
if ($LASTEXITCODE) { throw "Failed to generate notices" }
& .venv/Scripts/python.exe installer/check_payload.py
if ($LASTEXITCODE) { throw "Unexpected installer contents" }
& .venv/Scripts/python.exe installer/check_startup.py --installed
if ($LASTEXITCODE) { throw "Startup or isolated install verification failed" }
& build/inno/ISCC.exe installer/setup.iss
if ($LASTEXITCODE) { throw "Installer build failed" }
Get-FileHash build/dist/ShadowverseWB-MatchNotes-Setup-x64.exe
