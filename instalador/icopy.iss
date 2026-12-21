; iCopy — per-user installer (no admin required). Build with empaquetar.ps1.
#ifndef Version
  #error Missing /DVersion=X.Y.Z
#endif
#define Root ".."
#if Pos("-", Version) > 0
  #define NumVersion Copy(Version, 1, Pos("-", Version) - 1)
#else
  #define NumVersion Version
#endif

[Setup]
AppId={{8F2C4E1A-6B7D-4C3E-9A51-2D7E0B6F4C19}
AppName=iCopy
AppVersion={#Version}
AppVerName=iCopy {#Version}
AppPublisher=Z1Code
AppPublisherURL=https://github.com/Z1Code/iCopy
AppUpdatesURL=https://github.com/Z1Code/iCopy/releases
; Same folder used by instalar.ps1: updates that installation without migrating anything.
DefaultDirName={localappdata}\Programs\icopia
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#Root}\dist
OutputBaseFilename=iCopy-Setup-{#Version}
SetupIconFile={#Root}\icopia\assets\icopia.ico
UninstallDisplayIcon={app}\icopia-bandeja.exe
UninstallDisplayName=iCopy
; VersionInfoVersion only accepts numbers: strip the "-rc.1" suffix from pre-releases.
VersionInfoVersion={#NumVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=no

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.Autoarranque=Iniciar iCopy con Windows
en.Autoarranque=Start iCopy with Windows
es.Abrir=Abrir iCopy
en.Abrir=Open iCopy
es.BorrarDatos=¿Borrar también la configuración y la sesión de iCloud de iCopy?%n%nTus fotos no se tocan.
en.BorrarDatos=Also delete iCopy's settings and iCloud session?%n%nYour photos are not touched.

[Tasks]
Name: "autoarranque"; Description: "{cm:Autoarranque}"; Check: FirstInstall

[Files]
Source: "{#Root}\icopia\target\release\icopia.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\icopia\target\release\icopia-bandeja.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\icopia\target\release\icopia-login.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\puente\dist\puente-icloud.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\iCopy"; Filename: "{app}\icopia-bandeja.exe"

[Registry]
; First install only: after that, the user controls it from the tray icon menu.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "icopia"; ValueData: """{app}\icopia-bandeja.exe"""; Tasks: autoarranque

[Run]
Filename: "{app}\icopia-bandeja.exe"; Description: "{cm:Abrir}"; Flags: nowait postinstall; Check: ShouldLaunch

[Code]
var
  IsFirst: Boolean;

function InitializeSetup(): Boolean;
begin
  IsFirst := not FileExists(ExpandConstant('{localappdata}\Programs\icopia\icopia-bandeja.exe'));
  Result := True;
end;

function FirstInstall(): Boolean;
begin
  Result := IsFirst;
end;

{ /SINARRANCAR=1: do not launch the app after finishing (tests). }
function ShouldLaunch(): Boolean;
begin
  Result := ExpandConstant('{param:SINARRANCAR|0}') <> '1';
end;

{ Close only processes belonging to THIS installation (never from another folder). }
procedure CloseIcopy();
var
  ExitCode: Integer;
begin
  Exec('powershell.exe',
    '-NoProfile -NonInteractive -Command "Get-Process icopia-bandeja,icopia-login,icopia,puente-icloud -ErrorAction SilentlyContinue | Where-Object { $_.Path -like ''' +
    ExpandConstant('{app}') + '\*'' } | Stop-Process -Force; Start-Sleep -Milliseconds 700"',
    '', SW_HIDE, ewWaitUntilTerminated, ExitCode);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseIcopy();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  CloseIcopy();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { Remove Windows startup entry only if it points to this installation. }
    if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'icopia', Value) and
       (Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Value)) > 0) then
      RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'icopia');
    if (not UninstallSilent) and
       (MsgBox(CustomMessage('BorrarDatos'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
      DelTree(ExpandConstant('{userappdata}\icopia'), True, True, True);
  end;
end;
