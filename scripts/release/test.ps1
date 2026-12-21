# Exercise the Windows installer against local artifacts without network or user PATH changes.
$ErrorActionPreference = 'Stop'
$env:CODEPARITY_BIN_DIR = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
$assets = Join-Path $PWD "target/distribution/$env:TAG"
$releaseTag = $env:TAG
function Invoke-RestMethod($Uri) {
    if ($Uri -ne 'https://api.github.com/repos/techtheist/codeparity/releases/latest') {
        throw "Unexpected URL $Uri"
    }
    return @{ tag_name = $releaseTag }
}
function Invoke-WebRequest([switch]$UseBasicParsing, $Uri, $OutFile) {
    $name = ([uri]$Uri).Segments[-1]
    if ($Uri -ne "https://github.com/techtheist/codeparity/releases/download/$releaseTag/$name") {
        throw "Unexpected URL $Uri"
    }
    Copy-Item -LiteralPath (Join-Path $assets $name) -Destination $OutFile
    if ($damage -and $name.EndsWith('.sha256')) { Set-Content -LiteralPath $OutFile -Value 'damaged' }
}
$damage = $false
./install.ps1
./install.ps1
$exe = Join-Path $env:CODEPARITY_BIN_DIR 'codeparity.exe'
if ((& $exe --version) -ne "codeparity $($env:TAG.Substring(1))") { throw 'Unexpected version' }
$original = (Get-FileHash -LiteralPath $exe).Hash
$damage = $true
try {
    ./install.ps1
    throw 'Accepted damaged checksum'
} catch {
    if ($_.Exception.Message -notlike 'SHA-256 mismatch*') { throw }
}
if ((Get-FileHash -LiteralPath $exe).Hash -ne $original) { throw 'Failed update replaced the installation' }
