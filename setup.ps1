param([switch]$UpdateCatalog, [int[]]$CardSetId=@())
$ErrorActionPreference='Stop'
Set-Location -LiteralPath $PSScriptRoot
function Invoke-CheckedStep {
    $exe, $arguments = $args
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "Failed: $exe $arguments" }
}
if (-not (Test-Path -LiteralPath '.venv/Scripts/python.exe')) {
    Invoke-CheckedStep python @('-m','venv','.venv')
}
$python='.venv/Scripts/python.exe'
Invoke-CheckedStep $python @('-m','pip','install','--only-binary=:all:','-r','requirements.txt')
New-Item -ItemType Directory -Force -Path build/notes-rust/release | Out-Null
$complete = Test-Path -LiteralPath 'build/notes-cards.sqlite3'
if ($complete) {
    & $python -c "import sqlite3,pathlib; db=sqlite3.connect('file:build/notes-cards.sqlite3?mode=ro',uri=True); load=lambda name:set(map(int,pathlib.Path('match-notes/'+name).read_text().split())); cached=dict(db.execute('select id,substr(png,26,1) from cards')); raise SystemExit(2 if load('card_ids.txt')-cached.keys() else int(any(cached.get(i)!=bytes([6]) for i in load('alpha-set-10011.txt'))))"
    $cacheStatus = $LASTEXITCODE
    $complete = ($cacheStatus -eq 0)
    if ($cacheStatus -eq 1 -and $CardSetId -notcontains 10011) { $CardSetId += 10011 }
}
if ($UpdateCatalog -or !$complete -or $CardSetId.Count) {
    $catalogArgs=@('match-notes/catalog.py')
    foreach ($id in $CardSetId) { $catalogArgs+=@('--add-set',[string]$id) }
    Invoke-CheckedStep $python @catalogArgs
}
foreach ($item in @('pixels','desktop')) {
    $target = if ($item -eq 'pixels') {'notes-rust'} else {'notes-desktop'}
    Invoke-CheckedStep cargo @('build','--release','--locked','-j','6','--manifest-path',"match-notes/$item/Cargo.toml",'--target-dir',"build/$target")
}
Invoke-CheckedStep './build/notes-rust/release/swb-pixels.exe' @('--pack-index')
Invoke-CheckedStep $python @('-m','unittest','discover','-s','match-notes')
Invoke-CheckedStep cargo @('test','--release','--locked','--manifest-path','match-notes/pixels/Cargo.toml','--target-dir','build/notes-rust')
Invoke-CheckedStep cargo @('test','--release','--locked','--manifest-path','match-notes/desktop/Cargo.toml','--target-dir','build/notes-desktop')
Invoke-CheckedStep $python @('installer/check_export.py','build/notes-desktop/release/match-notes.exe')
Write-Host 'Ready: build/notes-desktop/release/match-notes.exe'
