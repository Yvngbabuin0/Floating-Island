; Installer for Floating Island, made with Inno Setup 6.
;
;   cargo build --release
;   ISCC.exe installer\floating-island.iss
;
; The result is target\installer\FloatingIsland-<version>-setup.exe. The
; version comes from the executable, which takes it from Cargo.toml.

#define Name "Floating Island"
#define Exe "floating-island.exe"
#define Source "..\target\release\" + Exe
#define Version GetStringFileInfo(Source, "ProductVersion")
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define ApprovedKey "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
#define Url "https://github.com/Yvngbabuin0/Floating-Island"
#if Version == ""
  #error Build the release executable first: cargo build --release
#endif

[Setup]
; Identifies the app across versions. Never change it.
AppId={{ADC90346-E01E-4A39-AD89-EEB95A98A544}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=Yvngbabuin0
AppPublisherURL={#Url}
AppSupportURL={#Url}/issues
AppUpdatesURL={#Url}/releases
VersionInfoVersion={#Version}
; Per user, so it never asks for administrator rights.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
; One click less. Another folder: /DIR="path"
DisableDirPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 11
MinVersion=10.0.22000
; The code below closes the island, which also gives Windows its volume popup back.
CloseApplications=no
OutputDir=..\target\installer
OutputBaseFilename=FloatingIsland-{#Version}-setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName={#Name}
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
en.StartWithWindows=Start with Windows
es.StartWithWindows=Iniciar con Windows
en.StillRunning=Floating Island is still running. Quit it from its icon next to the clock and try again.
es.StillRunning=Floating Island sigue abierto. Ciérralo desde su icono junto al reloj e inténtalo de nuevo.

[Tasks]
; Only offered the first time: after that, the tray menu and Windows' Startup
; apps page decide, and an update must not undo what the user chose there.
Name: "startup"; Description: "{cm:StartWithWindows}"; Flags: unchecked; Check: IsFirstInstall

[Files]
Source: "{#Source}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"

[Registry]
; The same values as src/system/startup.rs.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "FloatingIsland"; ValueData: """{app}\{#Exe}"""; Tasks: startup
Root: HKCU; Subkey: "{#ApprovedKey}"; ValueType: none; ValueName: "FloatingIsland"; Flags: deletevalue; Tasks: startup

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent
; A silent update opens the island again if it was open.
Filename: "{app}\{#Exe}"; Flags: nowait; Check: ReopenAfterSilent

[Code]
const
  WM_CLOSE = $0010;

var
  FirstInstall, WasRunning: Boolean;

function IsFirstInstall: Boolean;
begin
  Result := FirstInstall;
end;

function ReopenAfterSilent: Boolean;
begin
  Result := WizardSilent and WasRunning;
end;

function IsRunning: Boolean;
begin
  Result := CheckForMutexes('FloatingIsland')
    or (FindWindowByClassName('FloatingIsland') <> 0);
end;

{ Asks the island to quit and waits up to five seconds. }
function CloseIsland: Boolean;
var
  Window: HWND;
  Tries: Integer;
begin
  Window := FindWindowByClassName('FloatingIsland');
  if Window <> 0 then
    PostMessage(Window, WM_CLOSE, 0, 0);
  Tries := 0;
  while IsRunning and (Tries < 50) do
  begin
    Sleep(100);
    Tries := Tries + 1;
  end;
  Result := not IsRunning;
end;

function InitializeSetup: Boolean;
begin
  FirstInstall := not RegKeyExists(HKCU,
    'Software\Microsoft\Windows\CurrentVersion\Uninstall\' + '{ADC90346-E01E-4A39-AD89-EEB95A98A544}_is1');
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  WasRunning := IsRunning;
  if not CloseIsland then
    Result := CustomMessage('StillRunning');
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseIsland;
  if not Result then
    SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_OK, IDOK);
end;

{ The tray menu can also turn on starting with Windows, so the entry is
  removed here, but only if it points to the copy being uninstalled. }
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
begin
  if (Step = usPostUninstall)
    and RegQueryStringValue(HKCU, '{#RunKey}', 'FloatingIsland', Command)
    and (CompareText(Command, ExpandConstant('"{app}\{#Exe}"')) = 0) then
  begin
    RegDeleteValue(HKCU, '{#RunKey}', 'FloatingIsland');
    RegDeleteValue(HKCU, '{#ApprovedKey}', 'FloatingIsland');
  end;
end;
