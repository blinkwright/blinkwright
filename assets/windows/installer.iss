; The installer for Windows, made by `cargo xtask package` with Inno Setup 6.
; It installs for one user, so it asks for no administrator.
; The task gives Version, Root, Built and Licences.

[Setup]
; Never change it: Windows recognizes an installed Blinkwright by it.
AppId={{6E0B7C1A-52C4-4B0E-9E0B-3C1F0D5B8A47}
AppName=Blinkwright
AppVersion={#Version}
AppVerName=Blinkwright {#Version}
AppPublisher=Blinkwright
AppPublisherURL=https://www.blinkwright.com
AppSupportURL=https://github.com/blinkwright/blinkwright/issues
AppUpdatesURL=https://www.blinkwright.com/download/
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Blinkwright
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
DisableWelcomePage=no
ChangesEnvironment=yes
; The own check below also waits for the debug engine, which has no window.
CloseApplications=no
SetupIconFile={#Root}\assets\brand\app-icon.ico
UninstallDisplayIcon={app}\blinkwright-gui.exe
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=Blinkwright-windows-x64

[Tasks]
Name: path; Description: "Use the command ""blinkwright"" in every terminal (adds its folder to your PATH)"
Name: desktop; Description: "Put an icon on the desktop"; Flags: unchecked

[Files]
Source: "{#Built}\blinkwright-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Built}\blinkwright.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Licences}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Blinkwright"; Filename: "{app}\blinkwright-gui.exe"
Name: "{autodesktop}\Blinkwright"; Filename: "{app}\blinkwright-gui.exe"; Tasks: desktop

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: path; Check: not IsInPath

[UninstallDelete]
; Where an update keeps the version before, see crates/updates/src/windows.rs.
Type: filesandordirs; Name: "{app}\previous-*"

[Run]
Filename: "{app}\blinkwright-gui.exe"; Description: "Open Blinkwright"; Flags: nowait postinstall skipifsilent

[Code]
const
  Environment = 'Environment';
  { The debug engine ends 10 seconds after the last window. }
  Patience = 15;

function Path: String;
begin
  if not RegQueryStringValue(HKCU, Environment, 'Path', Result) then
    Result := '';
end;

function IsInPath: Boolean;
begin
  Result := Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', ';' + Lowercase(Path) + ';') > 0;
end;

procedure LeavePath;
var
  All, Own: String;
  Start: Integer;
begin
  All := ';' + Path + ';';
  Own := ';' + ExpandConstant('{app}') + ';';
  Start := Pos(Lowercase(Own), Lowercase(All));
  if Start = 0 then
    exit;
  Delete(All, Start, Length(Own) - 1);
  { Without the two that were added above. }
  All := Copy(All, 2, Length(All) - 2);
  RegWriteExpandStringValue(HKCU, Environment, 'Path', All);
end;

{ Windows lets nobody write to a program that runs. }
function IsFree(Name: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := True;
  Name := ExpandConstant('{app}\') + Name;
  if FileExists(Name) then
  try
    Stream := TFileStream.Create(Name, fmOpenReadWrite);
    Stream.Free;
  except
    Result := False;
  end;
end;

function Ended: Boolean;
var
  Second: Integer;
begin
  for Second := 1 to Patience do
  begin
    Result := IsFree('blinkwright.exe') and IsFree('blinkwright-gui.exe');
    if Result then
      exit;
    Sleep(1000);
  end;
end;

const
  Busy = 'Blinkwright is still running. Disconnect the chip, close all windows of Blinkwright and the AI assistants that use it. Then try again. After a project with breakpoints, its debug engine stays for ten more minutes.';

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not Ended then
    Result := Busy;
end;

function InitializeUninstall: Boolean;
begin
  Result := Ended;
  if not Result then
    SuppressibleMsgBox(Busy, mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usPostUninstall then
    LeavePath;
end;
