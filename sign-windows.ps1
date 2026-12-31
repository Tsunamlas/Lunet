# Run on fresh staging copies, before computing checksums or signing update manifests.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][ValidatePattern('^[0-9A-Fa-f]{40}$')][string]$CertificateThumbprint
)
$ErrorActionPreference = 'Stop'
$stage = (Get-Item -LiteralPath $Directory).FullName
foreach ($name in 'SHA256SUMS.txt', 'check-desktop.txt', 'check-portable.txt') {
    if (Test-Path -LiteralPath (Join-Path $stage $name)) { throw "Stage unsigned copies in a fresh folder without $name." }
}
$files = foreach ($name in 'Lunet.exe', 'Lunet-Portable.exe') {
    $file = Get-Item -LiteralPath (Join-Path $stage $name)
    if ($file.VersionInfo.ProductName -ne 'Lunet' -or (Get-AuthenticodeSignature -LiteralPath $file.FullName).Status -ne 'NotSigned') {
        throw "Expected an unsigned Lunet build for $name."
    }
    $file
}
if ($files[0].VersionInfo.ProductVersion -ne $files[1].VersionInfo.ProductVersion) { throw 'Build versions differ.' }

$tool = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -File |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
if (!$tool) { throw 'Install Windows SDK Signing Tools for Desktop Apps.' }
$cert = Get-ChildItem -Path Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Thumbprint -eq $CertificateThumbprint }
if (!$cert -or !$cert.HasPrivateKey -or $cert.Issuer -eq $cert.Subject -or !$cert.Verify()) {
    throw 'A trusted code signing certificate with its private key is required in CurrentUser\My.'
}

# /sha1 selects the certificate by thumbprint. Both digests use SHA-256.
foreach ($file in $files) {
    & $tool sign /s My /sha1 $CertificateThumbprint /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 /d Lunet $file.FullName
    if ($LASTEXITCODE -ne 0) { throw "Signing or timestamping failed for $($file.Name)." }
    & $tool verify /pa /all /tw /sha1 $CertificateThumbprint $file.FullName
    if ($LASTEXITCODE -ne 0) { throw "Signature verification failed for $($file.Name)." }
}
