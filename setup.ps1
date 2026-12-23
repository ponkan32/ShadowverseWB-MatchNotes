param([switch]$UpdateCatalog)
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
    & $python -c "import sqlite3, pathlib; db=sqlite3.connect('file:build/notes-cards.sqlite3?mode=ro',uri=True); ids={int(i) for i in pathlib.Path('match-notes/card_ids.txt').read_text().splitlines()}; raise SystemExit(int(bool(ids-{r[0] for r in db.execute('select id from cards')})))"
    $complete = ($LASTEXITCODE -eq 0)
}
if ($UpdateCatalog -or !$complete) {
    Invoke-CheckedStep $python @('match-notes/catalog.py')
}
Invoke-CheckedStep rustup @('target','add','wasm32-unknown-unknown')
Invoke-CheckedStep rustc @('--edition','2024','--crate-type','cdylib','--target','wasm32-unknown-unknown','-C','target-feature=+simd128','-C','opt-level=3','-C','panic=abort','match-notes/pixels/matcher.rs','-o','build/notes-rust/release/matcher.wasm')
foreach ($item in @('pixels','desktop')) {
    $target = if ($item -eq 'pixels') {'notes-rust'} else {'notes-desktop'}
    Invoke-CheckedStep cargo @('build','--release','--locked','-j','6','--manifest-path',"match-notes/$item/Cargo.toml",'--target-dir',"build/$target")
}
Invoke-CheckedStep './build/notes-rust/release/swb-pixels.exe' @('--pack-index')
Invoke-CheckedStep $python @('-m','unittest','discover','-s','match-notes')
Invoke-CheckedStep cargo @('test','--release','--locked','--manifest-path','match-notes/pixels/Cargo.toml','--target-dir','build/notes-rust')
Write-Host 'Ready: build/notes-desktop/release/match-notes.exe'
