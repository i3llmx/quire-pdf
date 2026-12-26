<#  Builds Quire and, if Inno Setup is available, its installer.
    Needs Rust (https://rustup.rs). Everything else is fetched or optional.
      .\build.ps1                      build + package
      .\build.ps1 -Iscc C:\path\ISCC.exe #>
param([string]$Iscc = "ISCC.exe", [string]$Pdfium = "")
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$pdfiumBuild = 'chromium/8230'   # the version the test suite is run against
if (-not $Pdfium) {
    $Pdfium = "$PSScriptRoot\vendor\pdfium"
    if (-not (Test-Path "$Pdfium\bin\pdfium.dll")) {
        New-Item -ItemType Directory -Force $Pdfium | Out-Null
        $url = "https://github.com/bblanchon/pdfium-binaries/releases/download/$([uri]::EscapeDataString($pdfiumBuild))/pdfium-win-x64.tgz"
        Write-Output "Downloading PDFium ($pdfiumBuild)"
        Invoke-WebRequest $url -OutFile "$Pdfium\pdfium.tgz" -UseBasicParsing
        tar -xf "$Pdfium\pdfium.tgz" -C $Pdfium
        if ($LASTEXITCODE) { throw 'Could not unpack PDFium' }
    }
}
# Keep this computer's folder names (and so the user name) out of the finished program.
$cargoHome = if ($env:CARGO_HOME) { (Resolve-Path $env:CARGO_HOME).Path } else { "$env:USERPROFILE\.cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = @("$env:USERPROFILE=~", "$cargoHome=cargo", "$PSScriptRoot=quire" | ForEach-Object { "--remap-path-prefix=$_" }) -join [char]0x1f
cargo build --release --locked
if ($LASTEXITCODE) { throw 'Build failed' }
$target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
$app = "$PSScriptRoot\dist\app"
if (Test-Path $app) { Remove-Item $app -Recurse -Force }
New-Item -ItemType Directory -Force $app | Out-Null
Copy-Item "$target\release\quire.exe", "$Pdfium\bin\pdfium.dll", LICENSE, THIRD-PARTY-NOTICES.txt $app
$cmd = Get-Command $Iscc -ErrorAction SilentlyContinue
if ($cmd) {
    & $cmd.Source /Qp "/DStage=$app" installer\quire.iss
    if ($LASTEXITCODE) { throw 'Installer failed' }
    Write-Output "Installer: dist\QuirePDF-Setup.exe"
} else { Write-Output "App: dist\app (install Inno Setup 6 or newer to build the installer)" }
