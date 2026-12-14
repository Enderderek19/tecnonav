# TECNO NAV

Navegador de escritorio para Windows, liviano y simple, hecho por [TECNOSOFTT](https://tecnosoftt.com).

Este repositorio guarda solo las descargas. El código fuente no es público por ahora.

## Descargar

1. Abra la [versión más reciente](https://github.com/Enderderek19/tecnonav/releases/latest).
2. Descargue el archivo `TecnoNav-X.Y.Z-instalador.exe` y ábralo.

Windows puede mostrar el aviso «Windows protegió su PC», porque el instalador todavía no tiene certificado de firma de código. Cada versión publica su SHA-256 para comprobar el archivo:

```powershell
Get-FileHash .\TecnoNav-X.Y.Z-instalador.exe -Algorithm SHA256
```

## Requisitos

- Windows 10 u 11 de 64 bits.
- El componente WebView2 de Microsoft (viene con Windows 11).

## Actualizaciones

TECNO NAV instalado busca una versión nueva como máximo una vez al día, comprueba la firma del anuncio y el SHA-256 del instalador, y la instala al cerrar el programa. Se apaga en Ajustes. La copia portátil no se actualiza sola.

## Tor

La ventana privada con Tor usa `tor.exe` y `lyrebird.exe` del Tor Expert Bundle oficial, sin cambios. Sus licencias y la ubicación de su código fuente vienen en la carpeta `tor\licencias` de la instalación. TECNO NAV no está afiliado a The Tor Project.

## Contacto

<https://tecnosoftt.com>
