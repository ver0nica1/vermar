; El instalador de Vermar (Inno Setup 6). Se arma con scripts\make-installer.ps1.
;
; Instala solo para el usuario, sin permisos de administrador, en
; %LOCALAPPDATA%\Programs\Vermar. Sirve también para actualizar.

#define Exe "..\target\release\vermar.exe"
#define Version GetStringFileInfo(Exe, "ProductVersion")

[Setup]
AppId=Vermar
AppName=Vermar
AppVersion={#Version}
AppVerName=Vermar {#Version}
AppPublisher=Vermar
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Vermar
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Una sola pantalla: Instalar.
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
UsePreviousAppDir=no
CloseApplications=no
ShowLanguageDialog=no
WizardStyle=modern dynamic
WizardImageFile=installer.png
WizardSmallImageFile=..\crates\vermar-app\assets\logo.png
SetupIconFile=..\crates\vermar-app\assets\vermar.ico
UninstallDisplayIcon={app}\vermar.exe
UninstallDisplayName=Vermar
OutputDir=..\target\installer
OutputBaseFilename=Vermar-Setup-{#Version}
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.RemoveData=¿Borrar también tu configuración, notas, scripts e historial de Vermar?%n%nSi piensas volver a instalarlo, elige No.
en.RemoveData=Also delete your Vermar settings, notes, scripts, and history?%n%nIf you plan to install it again, choose No.

[InstallDelete]
; Lo de la versión anterior del puente, y el desinstalador de scripts\install.ps1.
Type: filesandordirs; Name: "{app}\bridge"
Type: files; Name: "{app}\uninstall.ps1"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\LICENCIAS.txt"; DestDir: "{app}"; Flags: ignoreversion
; El puente de las extensiones, con sus librerías.
Source: "..\bridge\*"; DestDir: "{app}\bridge"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\Vermar"; Filename: "{app}\vermar.exe"; WorkingDir: "{app}"

[Registry]
; La entrada de scripts\install.ps1 en «Aplicaciones instaladas»: que no salga dos veces.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Uninstall\Vermar"; ValueType: none; Flags: deletekey

[Run]
Filename: "{app}\vermar.exe"; Description: "{cm:LaunchProgram,Vermar}"; Flags: nowait postinstall

[UninstallDelete]
Type: filesandordirs; Name: "{app}\bridge"

[Code]
var
  Installed: Boolean;

procedure CloseVermar;
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im vermar.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if Code = 0 then
    Sleep(1000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseVermar;
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

// Una actualización automática que no se pudo terminar: Vermar ya se cerró
// para actualizarse, así que se vuelve a abrir el que había.
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if WizardSilent and not Installed then
    Exec(ExpandConstant('{localappdata}\Programs\Vermar\vermar.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    CloseVermar;
    // «Iniciar con Windows»: la tarea que crea Vermar y la entrada de antes.
    Exec(ExpandConstant('{sys}\schtasks.exe'), '/delete /f /tn "\Vermar\Iniciar Vermar al iniciar sesión"', '', SW_HIDE, ewWaitUntilTerminated, Code);
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Vermar');
  end;
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
    if MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\vermar'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\vermar'), True, True, True);
    end;
end;
