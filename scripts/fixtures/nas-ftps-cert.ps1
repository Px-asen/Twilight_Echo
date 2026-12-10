using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates
param([Parameter(Mandatory)][string]$OutputDir)
$ErrorActionPreference='Stop'
$caKey=[RSA]::Create(2048); $leafKey=[RSA]::Create(2048)
try {
 $hash=[HashAlgorithmName]::SHA256; $pad=[RSASignaturePadding]::Pkcs1
 $ca=[CertificateRequest]::new("CN=Twilight ephemeral FTPS root",$caKey,$hash,$pad)
 $ca.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($true,$false,0,$true))
 $ca.CertificateExtensions.Add([X509KeyUsageExtension]::new([X509KeyUsageFlags]::KeyCertSign -bor [X509KeyUsageFlags]::CrlSign,$true))
 $ca.CertificateExtensions.Add([X509SubjectKeyIdentifierExtension]::new($ca.PublicKey,$false))
 $now=[DateTimeOffset]::UtcNow
 $root=$ca.CreateSelfSigned($now.AddHours(-2),$now.AddDays(2))
 $req=[CertificateRequest]::new("CN=127.0.0.1",$leafKey,$hash,$pad)
 $req.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($false,$false,0,$true))
 $req.CertificateExtensions.Add([X509KeyUsageExtension]::new([X509KeyUsageFlags]::DigitalSignature -bor [X509KeyUsageFlags]::KeyEncipherment,$true))
 $eku=[OidCollection]::new();[void]$eku.Add([Oid]::new("1.3.6.1.5.5.7.3.1"));$req.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($eku,$false))
 $san=[SubjectAlternativeNameBuilder]::new();$san.AddIpAddress([System.Net.IPAddress]::Loopback);$req.CertificateExtensions.Add($san.Build())
 $leaf=$req.Create($root,$now.AddHours(-1),$now.AddDays(1),[byte[]](1,2,3,4,5))
 [IO.File]::WriteAllBytes((Join-Path $OutputDir 'ca.der'),$root.RawData)
 [IO.File]::WriteAllBytes((Join-Path $OutputDir 'leaf.der'),$leaf.RawData)
 [IO.File]::WriteAllBytes((Join-Path $OutputDir 'key.der'),$leafKey.ExportPkcs8PrivateKey())
 $leaf.Dispose();$root.Dispose()
} finally { $caKey.Dispose(); $leafKey.Dispose() }
