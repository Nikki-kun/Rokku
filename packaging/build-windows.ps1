[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',

    [string]$OutputDirectory
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repository = Split-Path -Parent $PSScriptRoot
if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path $repository 'dist\windows'
}
$outputPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$architecture = if ($Target -eq 'x86_64-pc-windows-msvc') { 'x64' } else { 'arm64' }
$consoleEncoding = [Console]::OutputEncoding

Push-Location -LiteralPath $repository
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $metadataJson = cargo metadata --no-deps --format-version 1 --locked
    if ($LASTEXITCODE -ne 0) {
        throw "cargo metadata failed (exit $LASTEXITCODE)."
    }

    $metadata = $metadataJson | ConvertFrom-Json
    $package = $metadata.packages | Where-Object { $_.name -eq 'rokku' }
    if (@($package).Count -ne 1 -or $package.version -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$') {
        throw 'Could not determine the Rokku package version.'
    }

    cargo build --locked --release --package rokku --bin rokku --target $Target
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed (exit $LASTEXITCODE)."
    }

    $builtExecutable = Join-Path $metadata.target_directory "$Target\release\rokku.exe"
    $fileName = "rokku-$($package.version)-windows-$architecture.exe"
    $releaseExecutable = Join-Path $outputPath $fileName
    $checksumFile = "$releaseExecutable.sha256"

    [void][System.IO.Directory]::CreateDirectory($outputPath)
    Copy-Item -LiteralPath $builtExecutable -Destination $releaseExecutable -Force
    $hash = (Get-FileHash -LiteralPath $releaseExecutable -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText($checksumFile, "$hash  $fileName`n")

    Write-Output $releaseExecutable, $checksumFile
}
finally {
    [Console]::OutputEncoding = $consoleEncoding
    Pop-Location
}
