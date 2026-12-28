; SPDX-License-Identifier: GPL-3.0-or-later
; Installateur Lueur (Inno Setup 6). Construit par scripts/build.ps1 : ISCC /DAppVersion=x.y.z installer\lueur.iss
; Installation dans le profil (pas de droits admin). /UPDATE = mise a jour silencieuse lancee par Lueur : relance en fond.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{7D3C2A4E-6B1F-4E8C-9A57-4C1E0B9D5A21}
AppName=Lueur
AppVersion={#AppVersion}
AppVerName=Lueur {#AppVersion}
AppPublisher=Ayman
AppPublisherURL=https://github.com/aymanmechal/Lueur
AppSupportURL=https://github.com/aymanmechal/Lueur/issues
AppUpdatesURL=https://github.com/aymanmechal/Lueur/releases
DefaultDirName={localappdata}\Programs\Lueur
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Lueur-Setup-{#AppVersion}
SetupIconFile=..\ui\lueur.ico
UninstallDisplayIcon={app}\Lueur.exe
UninstallDisplayName=Lueur
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
CloseApplications=no
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Lueur
VersionInfoDescription=Installateur de Lueur
VersionInfoCopyright=GPL-3.0-or-later

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktop"; Description: "Mettre un raccourci sur le Bureau"; Flags: unchecked

[InstallDelete]
; fichiers des versions 1.x (Python) et ancien OpenRGB : rien ne doit rester
Type: filesandordirs; Name: "{app}\_internal"
Type: filesandordirs; Name: "{app}\openrgb"

[Files]
Source: "..\dist\Lueur\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{userprograms}\Lueur"; Filename: "{app}\Lueur.exe"; Comment: "Tes LED"
Name: "{userdesktop}\Lueur"; Filename: "{app}\Lueur.exe"; Tasks: desktop

[Registry]
; rien n'est ecrit ici : Lueur s'ajoute lui-meme au demarrage. A la desinstallation, on retire cette entree.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Lueur"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\Lueur.exe"; Parameters: "--background"; Flags: nowait; Check: IsUpdate
Filename: "{app}\Lueur.exe"; Description: "Ouvrir Lueur"; Flags: nowait postinstall; Check: not IsUpdate

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""Lueur OpenRGB"" /F"; Flags: runhidden waituntilterminated; RunOnceId: "task"

[Code]
function IsUpdate: Boolean;
var i: Integer;
begin
  Result := False;
  for i := 1 to ParamCount do
    if CompareText(ParamStr(i), '/UPDATE') = 0 then Result := True;
end;

procedure StopLueur(Dir: String);
var rc: Integer;
begin
  if FileExists(Dir + '\Lueur.exe') then
    Exec(Dir + '\Lueur.exe', '--quit', '', SW_HIDE, ewWaitUntilTerminated, rc);
  Sleep(1500);
  { OpenRGB tourne en admin via la tache planifiee : Stop-Process ne peut pas l'arreter, schtasks /End si }
  Exec(ExpandConstant('{sys}\schtasks.exe'), '/End /TN "Lueur OpenRGB"', '', SW_HIDE, ewWaitUntilTerminated, rc);
  { tout ce qui tourne encore depuis le dossier de Lueur (fenetre, OpenRGB livre) }
  Exec('powershell.exe', '-NoProfile -Command "Get-Process | Where-Object { $_.Path -like ''' + Dir +
       '\*'' } | Stop-Process -Force"', '', SW_HIDE, ewWaitUntilTerminated, rc);
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopLueur(ExpandConstant('{app}'));
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then StopLueur(ExpandConstant('{app}'));
  if CurUninstallStep = usPostUninstall then
    if DirExists(ExpandConstant('{userappdata}\Lueur')) then
      if SuppressibleMsgBox('Supprimer aussi tes reglages et tes effets (dossier %APPDATA%\Lueur) ?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
        DelTree(ExpandConstant('{userappdata}\Lueur'), True, True, True);
end;
