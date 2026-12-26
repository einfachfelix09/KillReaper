# Signiert die fertige exe mit dem eigenen ZenoCity-Zertifikat (legt es beim ersten Mal an).
param([Parameter(Mandatory)][string]$Datei)
$ErrorActionPreference = 'Stop'
$z = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object Subject -eq 'CN=ZenoCity' | Sort-Object NotAfter | Select-Object -Last 1
if (-not $z) {
  $z = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=ZenoCity' -FriendlyName 'Zeno Clips' -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy NonExportable -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(3)
}
$t = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe' | Select-Object -Last 1
& $t sign /sha1 $z.Thumbprint /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /d 'Zeno Clips' $Datei
exit $LASTEXITCODE
