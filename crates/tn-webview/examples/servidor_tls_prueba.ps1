# LABORATORIO (prueba, no es parte del producto): servidor https local con un certificado
# autofirmado, para probar G11-04 (sitio con certificado no valido) con `rellenado_segunda.rs`.
#
# - El certificado se crea en memoria en cada corrida y no se instala en ningun almacen de
#   Windows: para el motor es un certificado NO valido (emisor desconocido), que es lo que se
#   quiere probar. No hace falta ser administrador.
# - Escucha solo en 127.0.0.1 y termina solo a los -Segundos.
# - Sirve una pagina de acceso minima con valores vacios. Nunca recibe datos reales.
#
# Uso: powershell -NoProfile -File servidor_tls_prueba.ps1 -Puerto 18479 -Segundos 150
param([int]$Puerto = 18479, [int]$Segundos = 150)
$ErrorActionPreference = 'Stop'

$rsa = [System.Security.Cryptography.RSACng]::new(2048)
$peticion = [System.Security.Cryptography.X509Certificates.CertificateRequest]::new(
    'CN=localhost', $rsa,
    [System.Security.Cryptography.HashAlgorithmName]::SHA256,
    [System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
$san = [System.Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
$san.AddDnsName('localhost')
$peticion.CertificateExtensions.Add($san.Build())
$propio = $peticion.CreateSelfSigned([DateTimeOffset]::Now.AddDays(-1), [DateTimeOffset]::Now.AddDays(2))
# Ida y vuelta por PFX: SslStream necesita una clave privada que el proveedor de Windows pueda
# usar; la clave temporal se borra al soltar el objeto.
$pfx = $propio.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Pfx, 'prueba')
$certificado = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($pfx, 'prueba')

$cuerpo = '<!doctype html><title>tls de prueba</title><form><input id=u type=text><input id=p type=password></form>'
$respuesta = [Text.Encoding]::ASCII.GetBytes(
    "HTTP/1.1 200 OK`r`nContent-Type: text/html; charset=utf-8`r`nContent-Length: $($cuerpo.Length)`r`n" +
    "Cache-Control: no-store`r`nConnection: close`r`n`r`n$cuerpo")

$escucha = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Puerto)
$escucha.Start()
Write-Output "servidor tls de prueba en https://localhost:$Puerto durante $Segundos s"
$fin = (Get-Date).AddSeconds($Segundos)
$atendidas = 0
try {
    while ((Get-Date) -lt $fin) {
        if (-not $escucha.Pending()) { Start-Sleep -Milliseconds 40; continue }
        $cliente = $escucha.AcceptTcpClient()
        try {
            $cliente.ReceiveTimeout = 3000
            $tls = [System.Net.Security.SslStream]::new($cliente.GetStream(), $false)
            $tls.AuthenticateAsServer($certificado, $false, [System.Security.Authentication.SslProtocols]::Tls12, $false)
            $bufer = New-Object byte[] 4096
            [void]$tls.Read($bufer, 0, $bufer.Length)
            $tls.Write($respuesta, 0, $respuesta.Length)
            $tls.Flush()
            $tls.Close()
            $atendidas++
        } catch {
            # Un cliente que corta el saludo (el motor lo hace al ver el certificado) no es un error.
        } finally {
            $cliente.Close()
        }
    }
} finally {
    $escucha.Stop()
    $certificado.Dispose()
    $propio.Dispose()
    $rsa.Dispose()
}
Write-Output "servidor tls de prueba: $atendidas respuestas completas"
