#ifndef BuildNumber
  #define BuildNumber "0"
#endif

[Setup]
AppId={{22F553E8-D693-4192-B994-DC4BEAE231FE}
AppName=Sputnik
AppMutex=Local\SputnikDesktop-22F553E8-D693-4192-B994-DC4BEAE231FE
AppVersion=0.1.{#BuildNumber}
DefaultDirName={localappdata}\Programs\Sputnik
DefaultGroupName=Sputnik
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
SetupIconFile=sputnik.ico
UninstallDisplayIcon={app}\sputnik.ico
OutputDir=..
OutputBaseFilename=sputnik-desktop-setup
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"

[CustomMessages]
english.StopFailed=Could not stop Sputnik background synchronization. Close Sputnik and try again.
polish.StopFailed=Nie udało się zatrzymać synchronizacji Sputnika. Zamknij aplikację i spróbuj ponownie.

[Files]
Source: "..\target\release\sputnik-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\sputnik-sync.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\sheet\*"; DestDir: "{app}\sheet"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\target\release\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "sputnik.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Sputnik"; Filename: "{app}\sputnik-desktop.exe"; IconFilename: "{app}\sputnik.ico"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "SputnikSync"; ValueData: """{app}\sputnik-sync.exe"""; Flags: uninsdeletevalue

[Run]
Filename: "{app}\sputnik-sync.exe"; Flags: nowait
Filename: "{app}\sputnik-desktop.exe"; Description: "{cm:LaunchProgram,Sputnik}"; Flags: nowait postinstall skipifsilent

[Code]
function StopSync: Boolean;
var
  Daemon: String;
  ExitCode: Integer;
begin
  Daemon := ExpandConstant('{app}\sputnik-sync.exe');
  Result := True;
  if FileExists(Daemon) then
    Result := Exec(Daemon, '--stop', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) and (ExitCode = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not StopSync then
    Result := CustomMessage('StopFailed');
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usUninstall) and not StopSync then
    RaiseException(CustomMessage('StopFailed'));
end;
