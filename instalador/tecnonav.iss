; Instalador de TECNO NAV (Inno Setup 6.7 o más nuevo). Estilo de instaladores TECNOSOFTT
; (kit tecnosoftt, skills/deploy/references/instalador-windows.md). Va en UTF-8 con BOM.
; No se compila a mano: lo arma scripts\instalador.ps1, que pasa la versión, la carpeta de origen
; (la que deja scripts\empaquetar.ps1) y la de salida. Las imágenes del asistente salen de
; recursos\generar_instalador.py.
;
; Decisiones (docs/decisiones.md, 2026-11-26):
; - Instalación por usuario, sin permisos de administrador: %LOCALAPPDATA%\Programs\TECNO NAV.
; - Los datos de quien navega (%LOCALAPPDATA%\TecnoNav) no se tocan al instalar ni al desinstalar.
; - WebView2 no se incluye: si falta, el instalador lo avisa y ofrece abrir la página de descarga.
; - TECNO NAV queda registrado como navegador de la persona (2026-12-01): aparece en la lista de
;   aplicaciones predeterminadas de Windows. Elegirlo lo hace la persona en Windows.
; - Sin firma de código todavía (Fase 3): SmartScreen muestra un aviso la primera vez.

#ifndef AppVersion
  #error Falta /DAppVersion=x.y.z (use scripts\instalador.ps1)
#endif
#ifndef Origen
  #error Falta /DOrigen=<carpeta de empaquetar.ps1> (use scripts\instalador.ps1)
#endif
#ifndef Salida
  #define Salida "D:\TECNONAV-BUILD\entrega"
#endif

[Setup]
; El AppId identifica la instalación para actualizar y desinstalar. Nunca cambiarlo.
AppId={{6F2B1C8E-4D3A-4B7E-9C21-7A5E3D9F0B14}
AppName=TECNO NAV
AppVersion={#AppVersion}
AppVerName=TECNO NAV {#AppVersion}
AppPublisher=TECNOSOFTT
AppPublisherURL=https://tecnosoftt.com
AppSupportURL=https://tecnosoftt.com
AppComments=Desarrollado por TECNOSOFTT · Todos los derechos reservados
AppCopyright=© 2026 TECNOSOFTT. Todos los derechos reservados.
VersionInfoCompany=TECNOSOFTT
VersionInfoCopyright=© 2026 TECNOSOFTT. Todos los derechos reservados.
VersionInfoProductName=TECNO NAV
VersionInfoDescription=Instalador de TECNO NAV
VersionInfoVersion={#AppVersion}
SetupIconFile={#SourcePath}recursos\icono.ico
UninstallDisplayIcon={app}\tecnonav.exe
UninstallDisplayName=TECNO NAV
WizardStyle=modern
WizardImageFile={#SourcePath}recursos\instalador\asistente-grande-*.png
WizardSmallImageFile={#SourcePath}recursos\instalador\asistente-chico-*.png
Compression=lzma2
SolidCompression=yes
MinVersion=10.0
; Del producto:
DisableWelcomePage=no
DefaultDirName={autopf}\TECNO NAV
DefaultGroupName=TECNO NAV
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Salida}
OutputBaseFilename=TecnoNav-{#AppVersion}-instalador
CloseApplications=yes
RestartApplications=no
; Mientras corre, TECNO NAV espera a que termine antes de abrir (wait_for_installer en
; crates\tn-shell\src\update_os.rs, que reconoce el nombre TecnoNav-X.Y.Z-instalador.exe).
ShowLanguageDialog=no
; Registra TECNO NAV como navegador: avisa a Windows para que lo lea al terminar.
ChangesAssociations=yes

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Messages]
BeveledLabel=Desarrollado por TECNOSOFTT · Todos los derechos reservados

[CustomMessages]
es.FaltaWebView2=Este equipo no tiene el runtime WebView2 de Microsoft, el motor que muestra las páginas. Sin él, TECNO NAV no puede abrir páginas.%n%n¿Quiere abrir ahora la página de descarga? Descargue el "Evergreen Bootstrapper", ejecútelo y luego abra TECNO NAV.
es.AbrirAlTerminar=Abrir TECNO NAV
es.DatosSeQuedan=Sus datos (historial, marcadores, sesiones y ajustes) se conservan en %LOCALAPPDATA%\TecnoNav. Si quiere borrarlos también, elimine esa carpeta.

[Tasks]
Name: "escritorio"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Origen}\tecnonav.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Origen}\LICENCIAS-TERCEROS.txt"; DestDir: "{app}"; Flags: ignoreversion
; Tor y lyrebird para la ventana privada con Tor (1.14.0), con sus licencias.
Source: "{#Origen}\tor\*"; DestDir: "{app}\tor"; Flags: ignoreversion recursesubdirs
; Ícono de los avisos de Windows (avisos push, 1.15.0).
Source: "{#Origen}\tecnonav-aviso.png"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; El LEEME.txt ya no va con el instalador (1.16.1): se borra el de versiones anteriores.
Type: files; Name: "{app}\LEEME.txt"

[Icons]
Name: "{autoprograms}\TECNO NAV"; Filename: "{app}\tecnonav.exe"; Comment: "Navegador de TECNOSOFTT"
Name: "{autodesktop}\TECNO NAV"; Filename: "{app}\tecnonav.exe"; Tasks: escritorio

[Registry]
; TECNO NAV como navegador (Ajustes, General, «Navegador predeterminado»). Va en las claves de la
; persona (HKA sin administrador es HKCU) y se quita al desinstalar. Los identificadores
; TecnoNavURL y TecnoNavHTM los usa crates\tn-shell\src\default_browser.rs.
Root: HKA; Subkey: "Software\Classes\TecnoNavURL"; ValueType: string; ValueName: ""; ValueData: "Dirección web de TECNO NAV"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TecnoNavURL"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\TecnoNavURL\Application"; ValueType: string; ValueName: "ApplicationName"; ValueData: "TECNO NAV"
Root: HKA; Subkey: "Software\Classes\TecnoNavURL\Application"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Classes\TecnoNavURL\Application"; ValueType: string; ValueName: "ApplicationCompany"; ValueData: "TECNOSOFTT"
Root: HKA; Subkey: "Software\Classes\TecnoNavURL\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Classes\TecnoNavURL\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tecnonav.exe"" -- ""%1"""
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM"; ValueType: string; ValueName: ""; ValueData: "Documento de TECNO NAV"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM\Application"; ValueType: string; ValueName: "ApplicationName"; ValueData: "TECNO NAV"
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM\Application"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM\Application"; ValueType: string; ValueName: "ApplicationCompany"; ValueData: "TECNOSOFTT"
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Classes\TecnoNavHTM\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tecnonav.exe"" -- ""%1"""
Root: HKA; Subkey: "Software\Classes\.htm\OpenWithProgids"; ValueType: string; ValueName: "TecnoNavHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.html\OpenWithProgids"; ValueType: string; ValueName: "TecnoNavHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "TecnoNavHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.svg\OpenWithProgids"; ValueType: string; ValueName: "TecnoNavHTM"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV"; ValueType: string; ValueName: ""; ValueData: "TECNO NAV"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\tecnonav.exe"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "TECNO NAV"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Navegador de TECNOSOFTT: bloquea anuncios y sitios peligrosos."
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\tecnonav.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities\StartMenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "TECNO NAV"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "TecnoNavURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "TecnoNavURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "TecnoNavHTM"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "TecnoNavHTM"
; Identidad de los avisos de Windows (avisos push, 1.15.0): sin ella Windows no muestra los avisos
; de una aplicación de escritorio. No toca los accesos directos ni la barra de tareas.
Root: HKA; Subkey: "Software\Classes\AppUserModelId\TECNOSOFTT.TecnoNav"; ValueType: string; ValueName: "DisplayName"; ValueData: "TECNO NAV"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\AppUserModelId\TECNOSOFTT.TecnoNav"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\tecnonav-aviso.png"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "TECNO NAV"; ValueData: "Software\Clients\StartMenuInternet\TECNO NAV\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\tecnonav.exe"; Description: "{cm:AbrirAlTerminar}"; Flags: nowait postinstall skipifsilent
; Actualización instalada al abrir TECNO NAV (/RELANZAR=1): se vuelve a abrir solo, ya actualizado.
Filename: "{app}\tecnonav.exe"; Flags: nowait; Check: Relanzar

[Code]
const
  ClaveWebView2 = 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  ClaveWebView2x86 = 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  PaginaWebView2 = 'https://developer.microsoft.com/microsoft-edge/webview2/';

// Regla de Microsoft para detectar el runtime Evergreen: la clave "pv" existe y no es 0.0.0.0.
function VersionValida(Raiz: Integer; Clave: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Raiz, Clave, 'pv', Version)
    and (Version <> '') and (Version <> '0.0.0.0');
end;

// La actualización automática pide volver a abrir TECNO NAV al terminar (crates\tn-app\src\update.rs).
function Relanzar(): Boolean;
begin
  Result := ExpandConstant('{param:RELANZAR|0}') = '1';
end;

function WebView2Instalado(): Boolean;
begin
  Result := VersionValida(HKLM, ClaveWebView2x86) or VersionValida(HKLM, ClaveWebView2)
    or VersionValida(HKCU, ClaveWebView2);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Codigo: Integer;
begin
  if (CurStep = ssPostInstall) and not WizardSilent() and not WebView2Instalado() then
    if MsgBox(CustomMessage('FaltaWebView2'), mbConfirmation, MB_YESNO) = IDYES then
      ShellExec('open', PaginaWebView2, '', '', SW_SHOWNORMAL, ewNoWait, Codigo);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent() then
    MsgBox(ExpandConstant(CustomMessage('DatosSeQuedan')), mbInformation, MB_OK);
end;
