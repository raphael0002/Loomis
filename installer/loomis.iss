; Installs Loomis for one person, without admin rights. Their data in %LOCALAPPDATA%\Loomis stays
; when it is uninstalled. Built by .github/workflows/release.yml, which runs webrtc.sh before:
;   iscc /DVersion=0.1.0 installer\loomis.iss
#ifndef Version
  #error Pass /DVersion=x.y.z
#endif

[Setup]
AppId={{7B0C5C0E-6B0B-4E0B-9D0F-2A9C1B6E4F31}
AppName=Loomis
AppVersion={#Version}
AppVerName=Loomis {#Version}
AppPublisher=Loomis
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Loomis
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableDirPage=yes
DisableProgramGroupPage=yes
CloseApplications=yes
WizardStyle=modern
SetupIconFile=..\crates\app\assets\app.ico
UninstallDisplayIcon={app}\Loomis.exe
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=Loomis-Setup-{#Version}

[Tasks]
Name: desktop; Description: "Put Loomis on the desktop"; Flags: unchecked

[Files]
Source: "..\target\release\loomis.exe"; DestDir: "{app}"; DestName: "Loomis.exe"; Flags: ignoreversion
Source: "..\crates\app\assets\app.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\webrtc\win-x64-release\LICENSE.md"; DestDir: "{app}"; DestName: "Third-party notices.md"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Loomis"; Filename: "{app}\Loomis.exe"
Name: "{autodesktop}\Loomis"; Filename: "{app}\Loomis.exe"; Tasks: desktop

; The name and icon Windows shows on a notification (views/inbox.rs).
[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Loomis.Desktop"; ValueType: string; ValueName: "DisplayName"; ValueData: "Loomis"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Loomis.Desktop"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\app.ico"

; Links in emails open the app (crates/app/src/links.rs).
Root: HKCU; Subkey: "Software\Classes\loomis"; ValueType: string; ValueData: "URL:Loomis"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\loomis"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\loomis\shell\open\command"; ValueType: string; ValueData: """{app}\Loomis.exe"" --open ""%1"""

[Run]
Filename: "{app}\Loomis.exe"; Description: "Open Loomis"; Flags: nowait postinstall skipifsilent
