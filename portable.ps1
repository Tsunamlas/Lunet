# Run from a PowerShell prompt with the Rust MSVC x64 toolchain and Windows SDK.
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    # Resolve the original Node and CodeBurn bundle from the matching release.
    if (!(Test-Path -LiteralPath './cb-tools.tar.xz')) {
        $inputPath=(Resolve-Path -LiteralPath './Lunet-Portable.exe').Path
        if ((Get-FileHash -LiteralPath $inputPath -Algorithm SHA256).Hash -ne '21C1F9C34C07923E5FE42619C3998EDB5A522DC413A02BD23A19E6162263D543') {
            throw 'Place the original Lunet-Portable.exe from 0.7.10 next to this script'
        }
        $data=[IO.File]::ReadAllBytes($inputPath)
        $archive=[byte[]]::new(26569796)
        [Array]::Copy($data,6285007,$archive,0,$archive.Length)
        [IO.File]::WriteAllBytes((Join-Path $PSScriptRoot 'cb-tools.tar.xz'),$archive)
    }
    $env:LUNET_CODEBURN_ZIP = (Resolve-Path -LiteralPath './cb-tools.tar.xz').Path
    if ((Get-FileHash -LiteralPath $env:LUNET_CODEBURN_ZIP -Algorithm SHA256).Hash -ne '6A61D1FDF7FE1EDA090443B5F87949E9C88FAE4BC447063D913F31BC6259FF35') {
        throw 'Unexpected bundled CodeBurn archive'
    }
    $env:RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE\.cargo=cargo --remap-path-prefix=$($pwd.Path)=lunet --remap-path-prefix=$env:USERPROFILE\.rustup=rust --remap-path-prefix=$env:USERPROFILE=home"
    cargo rustc --release --locked --target-dir ./target -p lunet-shell --bin lunet --features portable -- -C target-feature=+crt-static
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    Copy-Item -LiteralPath ./target/release/lunet.exe -Destination ./Lunet-Portable-rebuilt.exe
} finally {
    Pop-Location
}
