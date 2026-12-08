; Hostmagic Native Rust Windows Installer (Inno Setup)
#ifndef AppVersion
  #define AppVersion "1.3.2"
#endif

[Setup]
AppId={{8E7B4F2C-5C9A-4D2B-9A47-6C3D8F1E2A90}
AppName=Hostmagic
AppVersion={#AppVersion}
AppPublisher=Obed David Pérez Uri
AppPublisherURL=https://github.com/obeduri/hostmagic-rust
AppSupportURL=https://github.com/obeduri/hostmagic-rust/issues
AppUpdatesURL=https://github.com/obeduri/hostmagic-rust/releases
DefaultDirName={localappdata}\Programs\Hostmagic
DefaultGroupName=Hostmagic
LicenseFile=..\..\LICENSE
OutputDir=Output
OutputBaseFilename=Hostmagic-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\assets\icons\hostmagic.ico
UninstallDisplayIcon={app}\hostmagic-app.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
PrivilegesRequired=lowest

[Files]
Source: "..\..\target\release\hostmagic-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\hostmagic.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\hm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Hostmagic"; Filename: "{app}\hostmagic-app.exe"
Name: "{autodesktop}\Hostmagic"; Filename: "{app}\hostmagic-app.exe"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"
Name: "addpath"; Description: "Add hostmagic and hm CLI to user PATH"; GroupDescription: "CLI:"
Name: "autostart"; Description: "Start Hostmagic automatically with Windows"; GroupDescription: "Startup:"

[Registry]
; Register hostmagic:// custom URL protocol
Root: HKCU; Subkey: "Software\Classes\hostmagic"; ValueType: string; ValueName: ""; ValueData: "URL:Hostmagic Protocol"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\hostmagic"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\hostmagic\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\hostmagic-app.exe,0"
Root: HKCU; Subkey: "Software\Classes\hostmagic\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\hostmagic-app.exe"" ""%1"""
; Add installation folder to user PATH only when not already present
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addpath; Check: NeedsAddPath(ExpandConstant('{app}'))
; Register per-user OS login autostart (starts minimized in the system tray)
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Hostmagic"; ValueData: """{app}\hostmagic-app.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\hostmagic-app.exe"; Description: "Launch Hostmagic"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Param) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;
