; Installs Loomis for one person, without admin rights, in one window. Built by
; .github/workflows/release.yml with Inno Setup 6.7, which runs webrtc.sh before:
;   iscc /DVersion=0.1.0 installer\loomis.iss
; Its window is Loomis' own (crates/app/src/setup.rs): this unpacks Loomis, opens it with --setup, and
; does what is chosen there without a window. Where that one does not open, the plain one here is
; used; its pictures (art) are the sign-in screen's own wall and mark.
;
; On the command line, besides Inno Setup's own words:
;   /VERYSILENT        no window; Loomis is not opened afterwards
;   /TASKS=desktop     with it, an icon on the desktop as well
;   /REOPEN=<profile>  opens Loomis with that profile afterwards, also when nothing was installed;
;                      the app's own updates pass it (crates/client/src/update.rs)
;   /PROGRESS          with /VERYSILENT, a small window that shows how far it is; the updates pass it
;   /CLOSE             ends a Loomis that does not close when it is asked to
;   /WAIT=<seconds>    how long it may take to close, 20 without this
;   /STATE=<file>      writes there how far it is, for the window
; The uninstaller leaves %LOCALAPPDATA%\Loomis and the sign-ins, unless its box is ticked or it is
; given /REMOVEDATA.
;
; For trials beside a person's own Loomis: /DTrial gives it another name and other places, /DExe and
; /DNotices another program to install, and /DOpenWith words for starting it.
#ifndef Version
  #error Pass /DVersion=x.y.z
#endif
#ifndef Exe
  #define Exe "..\target\release\loomis.exe"
#endif
#ifndef Notices
  #define Notices "..\target\webrtc\win-x64-release\LICENSE.md"
#endif
#ifndef OpenWith
  #define OpenWith ""
#endif
#if FileSize(Exe) <= 0
  #error There is no program at Exe
#endif
#ifdef Trial
  #define Name "Loomis Trial"
  #define Guid "{5E1B8B1C-3C0B-4B7E-8E0B-6D3B0C1F7A55}"
  #define Notifier "Loomis.Trial"
  #define Scheme "loomis-trial"
#else
  #define Name "Loomis"
  #define Guid "{7B0C5C0E-6B0B-4E0B-9D0F-2A9C1B6E4F31}"
  #define Notifier "Loomis.Desktop"
  #define Scheme "loomis"
#endif

#define Uninstalls "Software\Microsoft\Windows\CurrentVersion\Uninstall\" + Guid + "_is1"

[Setup]
AppId={{#Guid}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=Loomis
VersionInfoVersion={#Version}
DefaultDirName={autopf}\{#Name}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableWelcomePage=no
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
; Done below, in the normal way, so that nothing is lost.
CloseApplications=no
SetupIconFile=..\crates\app\assets\app.ico
; Has Windows read the icons again; without it the taskbar keeps the old logo.
ChangesAssociations=yes
UninstallDisplayIcon={app}\Loomis.exe
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=Loomis-Setup-{#Version}
; `bg` of crates/app/src/ui/tokens.rs. Windows' high contrast turns all of it off.
WizardStyle=modern dynamic windows11 excludelightcontrols hidebevels
WizardBackColor=#ffffff
WizardBackColorDynamicDark=#09090b
WizardBackImageFile=art\start-light-*.png
WizardBackImageFileDynamicDark=art\start-dark-*.png
WizardImageFile=
WizardSmallImageFile=

[Messages]
SetupWindowTitle=%1
UninstallAppFullTitle=%1

; What an installer that was ended halfway left: nothing else ever removes it.
[InstallDelete]
Type: files; Name: "{app}\is-*.tmp"
; Its place until 0.3.0. Windows goes on showing the picture it once read at a path, so a new logo
; gets a new one.
Type: files; Name: "{app}\app.ico"

[UninstallDelete]
Type: files; Name: "{app}\is-*.tmp"
; Made before the files are copied (KeepToOneself), so it is not in the list of what was installed.
Type: dirifempty; Name: "{app}"

[Files]
; For the first picture, before the long unpacking.
Source: "..\crates\app\assets\app.ico"; Flags: dontcopy
Source: "..\crates\app\assets\app.ico"; DestDir: "{app}"; DestName: "loomis.ico"; Flags: ignoreversion
Source: "{#Notices}"; DestDir: "{app}"; DestName: "Third-party notices.md"; Flags: ignoreversion
; The uninstaller has no pictures of its own.
Source: "art\start-light-200.png"; DestDir: "{app}\art"; DestName: "light.png"; Flags: ignoreversion
Source: "art\start-dark-200.png"; DestDir: "{app}\art"; DestName: "dark.png"; Flags: ignoreversion
; The last: when another file cannot be replaced, the old Loomis is still whole.
Source: "{#Exe}"; DestDir: "{app}"; DestName: "Loomis.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\Loomis.exe"; Parameters: "{#OpenWith}"; IconFilename: "{app}\loomis.ico"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\Loomis.exe"; Parameters: "{#OpenWith}"; IconFilename: "{app}\loomis.ico"; Check: WantsIcon

; The name and icon Windows shows on a notification (views/inbox.rs).
[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Notifier}"; ValueType: string; ValueName: "DisplayName"; ValueData: "{#Name}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Notifier}"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\loomis.ico"

; Links in emails open the app (crates/app/src/links.rs).
Root: HKCU; Subkey: "Software\Classes\{#Scheme}"; ValueType: string; ValueData: "URL:{#Name}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#Scheme}"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\{#Scheme}\shell\open\command"; ValueType: string; ValueData: """{app}\Loomis.exe"" --open ""%1"""

[Code]
type
  TFound = (Nothing, Older, Same, Newer);

var
  Found: TFound;
  { Loomis.exe is in Folder: known before Inno Setup lets a script ask for its app folder. }
  FoundVersion, Folder: String;
  Line, Note, Problem: TNewStaticText;
  OnDesktop: TNewCheckBox;
  Installed: Boolean;
  { Loomis was asked to close and did not: the next try ends it. }
  Stuck: Boolean;
  { Where this says how far it is, and what it said last. }
  StateFile: String;
  Percent: Integer;

const
  WM_CLOSE = $0010;
  DRIVE_FIXED = 3;
  PROCESS_QUERY_LIMITED_INFORMATION = $1000;

function FindWindowEx(Parent, After: HWND; ClassName, Title: Cardinal): HWND;
external 'FindWindowExW@user32.dll stdcall';
function OpenEvent(Access: DWORD; Inherit: BOOL; Name: String): THandle;
external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Event: THandle): BOOL;
external 'SetEvent@kernel32.dll stdcall';

function IsWindowVisible(Window: HWND): BOOL;
external 'IsWindowVisible@user32.dll stdcall';

function GetWindowThreadProcessId(Window: HWND; var Process: DWORD): DWORD;
external 'GetWindowThreadProcessId@user32.dll stdcall';

function OpenProcess(Access: DWORD; Inherit: BOOL; Process: DWORD): THandle;
external 'OpenProcess@kernel32.dll stdcall';

function QueryFullProcessImageName(Process: THandle; Flags: DWORD; Name: String; var Size: DWORD): BOOL;
external 'QueryFullProcessImageNameW@kernel32.dll stdcall';

function CloseHandle(Handle: THandle): BOOL;
external 'CloseHandle@kernel32.dll stdcall';

function GetSystemMetrics(Index: Integer): Integer;
external 'GetSystemMetrics@user32.dll stdcall';

function GetDpiForSystem: Integer;
external 'GetDpiForSystem@user32.dll stdcall';

function GetDriveType(Root: String): Cardinal;
external 'GetDriveTypeW@kernel32.dll stdcall';

function HasWord(const Word: String): Boolean;
var
  At: Integer;
begin
  Result := False;
  for At := 1 to ParamCount do
    if CompareText(ParamStr(At), Word) = 0 then
      Result := True;
end;

{ What stands behind Word, as "/WAIT=". }
function ValueOf(const Word: String): String;
var
  At: Integer;
begin
  Result := '';
  for At := 1 to ParamCount do
    if CompareText(Copy(ParamStr(At), 1, Length(Word)), Word) = 0 then
      Result := Copy(ParamStr(At), Length(Word) + 1, Length(ParamStr(At)));
end;

{ Read by crates/app/src/setup/work.rs (Told). }
procedure Tell(const Text: String);
begin
  if StateFile <> '' then
    SaveStringToFile(StateFile, Text, False);
end;

function ProgramOf(Window: HWND): String;
var
  Id, Size: DWORD;
  Process: THandle;
begin
  Result := '';
  GetWindowThreadProcessId(Window, Id);
  Process := OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, Id);
  if Process = 0 then
    exit;
  Size := 1024;
  SetLength(Result, Size);
  if QueryFullProcessImageName(Process, 0, Result, Size) then
    SetLength(Result, Size)
  else
    Result := '';
  CloseHandle(Process);
end;

{ Whether nobody runs or reads the file, so that it can be replaced. }
function IsFree(const Name: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := not FileExists(Name);
  if Result then
    exit;
  try
    Stream := TFileStream.Create(Name, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
    Result := True;
  except
  end;
end;

{ Ends every program that runs from the file Exe, also one without a window. }
procedure EndProgram(const Exe: String);
var
  Service, Running, One: Variant;
  At: Integer;
begin
  try
    Service := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Service.ConnectServer('.', 'root\cimv2');
    Running := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name = ''' + ExtractFileName(Exe) + '''');
    for At := 0 to Running.Count - 1 do
      try
        One := Running.ItemIndex(At);
        if CompareText(One.ExecutablePath, Exe) = 0 then
          One.Terminate;
      except
        { It has ended by itself, or belongs to someone else. }
      end;
  except
    Log('Loomis could not be ended: ' + GetExceptionMessage);
  end;
end;

{ Asks the installed Loomis to quit, and waits until it has saved and ended. One that is too old to
  hear that is closed as its Close button does. False when it has not ended in time; with Force it is
  ended then. }
function CloseLoomis(const Force: Boolean): Boolean;
var
  Window: HWND;
  Asks: THandle;
  Exe, Name: String;
  Tries: Integer;
begin
  Exe := AddBackslash(Folder) + 'Loomis.exe';
  Result := IsFree(Exe);
  if Result then
    exit;
  { The name is made in crates/app/src/front.rs too. }
  Name := LowerCase(Exe);
  StringChangeEx(Name, '\', '/', True);
  Asks := OpenEvent(2, False, 'Local\Loomis-quit-' + Name);
  if Asks <> 0 then begin
    SetEvent(Asks);
    CloseHandle(Asks);
  end;
  if Asks = 0 then
    Window := FindWindowEx(0, 0, 0, 0)
  else
    Window := 0;
  while Window <> 0 do begin
    if IsWindowVisible(Window) then
      if CompareText(ProgramOf(Window), Exe) = 0 then
        PostMessage(Window, WM_CLOSE, 0, 0);
    Window := FindWindowEx(0, Window, 0, 0);
  end;
  for Tries := 1 to StrToIntDef(ValueOf('/WAIT='), 20) * 5 do begin
    Sleep(200);
    Result := IsFree(Exe);
    if Result then
      exit;
  end;
  if not Force then
    exit;
  EndProgram(Exe);
  for Tries := 1 to 25 do begin
    Sleep(200);
    Result := IsFree(Exe);
    if Result then
      exit;
  end;
end;

{ Not a panel: a style paints those in its own colour. }
procedure FillIn(const Form: TSetupForm; const Left, Width, Scale: Integer; const Color: TColor);
var
  Fill: TBitmapImage;
begin
  Fill := TBitmapImage.Create(Form);
  Fill.Parent := Form;
  Fill.BackColor := Color;
  Fill.SetBounds(MulDiv(Left, Scale, 96), 0, MulDiv(Width, Scale, 96), Form.Height);
end;

procedure WordsIn(const Form: TSetupForm; const Top, Size, Scale: Integer; const Color: TColor; const Words: String);
var
  Line: TLabel;
begin
  Line := TLabel.Create(Form);
  Line.Parent := Form;
  Line.AutoSize := False;
  Line.Transparent := True;
  Line.Alignment := taCenter;
  Line.Font.Name := 'Segoe UI Semibold';
  Line.Font.Height := -MulDiv(Size, Scale, 96);
  Line.Font.Color := Color;
  Line.Caption := Words;
  Line.SetBounds(0, MulDiv(Top, Scale, 96), MulDiv(263, Scale, 96), MulDiv(Size * 2, Scale, 96));
end;

{ A still picture of Loomis' own window (crates/app/src/setup.rs: its size, its side, its mark), from
  the click until that window is there and closes this one. }
function StartPicture: TSetupForm;
var
  Mark: TBitmapImage;
  Scale: Integer;
  Ink: TColor;
begin
  Result := CreateCustomForm(780, 520, True, True);
  Scale := GetDpiForSystem;
  Result.BorderStyle := bsNone;
  Result.Position := poDesigned;
  Result.Caption := '{#Name}';
  Result.SetBounds((GetSystemMetrics(0) - MulDiv(780, Scale, 96)) div 2,
    (GetSystemMetrics(1) - MulDiv(520, Scale, 96)) div 2, MulDiv(780, Scale, 96), MulDiv(520, Scale, 96));
  if IsDarkInstallMode then begin
    Result.Color := $0B0909;
    FillIn(Result, 0, 263, Scale, $0B0909);
    FillIn(Result, 263, 1, Scale, $251F1F);
  end
  else begin
    Result.Color := $FFFFFF;
    FillIn(Result, 0, 263, Scale, $F8F7F7);
    FillIn(Result, 263, 1, Scale, $EEECEC);
  end;
  ExtractTemporaryFile('app.ico');
  Mark := TBitmapImage.Create(Result);
  Mark.Parent := Result;
  Mark.SetBounds(MulDiv(159, Scale, 192), MulDiv(338, Scale, 192), MulDiv(104, Scale, 96), MulDiv(104, Scale, 96));
  InitializeBitmapImageFromIcon(Mark, ExpandConstant('{tmp}\app.ico'), clNone, [256]);
  Ink := $0B0A0A;
  if IsDarkInstallMode then
    Ink := $FAFAFA;
  WordsIn(Result, 296, 19, Scale, Ink, '{#Name}');
  WordsIn(Result, 480, 12, Scale, $7A7171, 'Getting ready');
  Result.Show;
  Result.Refresh;
end;

{ What the window has to know, read by crates/app/src/setup/work.rs (Facts). }
function Facts(const Watch: String; const Start: HWND): String;
var
  Lines: TArrayOfString;
  Kind, Root: String;
  Letter, Count: Integer;
  Free, All: Int64;
begin
  case Found of
    Older: Kind := 'older';
    Same: Kind := 'same';
    Newer: Kind := 'newer';
  else
    Kind := 'new';
  end;
  SetArrayLength(Lines, 38);
  Lines[0] := 'name={#Name}';
  Lines[1] := 'version={#Version}';
  Lines[2] := 'kind=' + Kind;
  Lines[3] := 'had=' + FoundVersion;
  Lines[4] := 'folder=' + RemoveBackslashUnlessRoot(Folder);
  Lines[5] := 'needs=' + IntToStr({#FileSize(Exe)} * 2);
  Lines[6] := 'setup=' + ExpandConstant('{srcexe}');
  Lines[7] := 'state=' + ExpandConstant('{tmp}\state.txt');
  Lines[8] := 'watch=' + Watch;
  Lines[9] := 'open={#OpenWith}';
  Lines[10] := 'start=' + IntToStr(Start);
  Lines[11] := 'usual=' + ExpandConstant('{autopf}\{#Name}');
  Count := 12;
  for Letter := Ord('A') to Ord('Z') do begin
    Root := Chr(Letter) + ':\';
    if GetDriveType(Root) = DRIVE_FIXED then
      if GetSpaceOnDisk64(Root, Free, All) then begin
        Lines[Count] := 'disk=' + Chr(Letter) + '|' + IntToStr(Free) + '|' + IntToStr(All);
        Count := Count + 1;
      end;
  end;
  SetArrayLength(Lines, Count);
  Result := ExpandConstant('{tmp}\facts.txt');
  SaveStringsToUTF8File(Result, Lines, False);
end;

{ Opens Loomis' own window for this. True when it did everything that there is to do. }
function ShowsItself: Boolean;
var
  Start: TSetupForm;
  Code: Integer;
begin
  Result := False;
  Start := nil;
  try
    Start := StartPicture;
    ExtractTemporaryFile('{#ExtractFileName(Exe)}');
    Result := Exec(ExpandConstant('{tmp}\{#ExtractFileName(Exe)}'), '--setup "' + Facts('0', Start.Handle) + '"', '',
      SW_SHOWNORMAL, ewWaitUntilTerminated, Code) and (Code = 0);
  except
    Log('The window did not open: ' + GetExceptionMessage);
  end;
  Start.Free;
end;

{ Opens the small window that follows an update. It is only something to look at. }
procedure ShowProgress;
var
  Code: Integer;
begin
  StateFile := ExpandConstant('{tmp}\state.txt');
  try
    ExtractTemporaryFile('{#ExtractFileName(Exe)}');
    Exec(ExpandConstant('{tmp}\{#ExtractFileName(Exe)}'), '--setup "' + Facts('1', 0) + '"', '', SW_SHOWNORMAL,
      ewWaitUntilIdle, Code);
  except
    Log('The window did not open: ' + GetExceptionMessage);
  end;
end;

function InitializeSetup: Boolean;
var
  Had, Brings: Int64;
begin
  Found := Nothing;
  RegQueryStringValue(HKA, '{#Uninstalls}', 'InstallLocation', Folder);
  if RegQueryStringValue(HKA, '{#Uninstalls}', 'DisplayVersion', FoundVersion)
    and StrToVersion(FoundVersion, Had) and StrToVersion('{#Version}', Brings) then
    case ComparePackedVersion(Had, Brings) of
      0: Found := Same;
      1: Found := Newer;
    else
      Found := Older;
    end;
  Result := not (WizardSilent and (Found = Newer));
  if not Result then begin
    Log('Loomis ' + FoundVersion + ' is installed, which is newer than {#Version}. Nothing was changed.');
    exit;
  end;
  StateFile := ValueOf('/STATE=');
  if Folder = '' then
    Folder := ValueOf('/DIR=');
  if Folder = '' then
    Folder := ExpandConstant('{autopf}\{#Name}');
  if not WizardSilent then
    Result := not ShowsItself
  else if HasWord('/PROGRESS') then
    ShowProgress;
end;

{ A line of text across the window, its middle at Share of the height in thousandths. }
function TextAt(const Form: TSetupForm; const Share, Lines: Integer; const Size: Integer; const Caption: String): TNewStaticText;
begin
  Result := TNewStaticText.Create(Form);
  Result.Parent := Form;
  Result.AutoSize := False;
  Result.WordWrap := True;
  Result.Alignment := taCenter;
  Result.ShowAccelChar := False;
  Result.Font.Size := Size;
  Result.Left := Form.ClientWidth div 6;
  Result.Width := Form.ClientWidth - 2 * Result.Left;
  Result.Height := ScaleY(2 * Size) * Lines;
  Result.Top := MulDiv(Form.ClientHeight, Share, 1000) - Result.Height div 2;
  Result.Caption := Caption;
end;

procedure PlaceButton(const Form: TSetupForm; const Button: TNewButton);
begin
  Button.Width := ScaleX(176);
  Button.Height := ScaleY(34);
  Button.Left := (Form.ClientWidth - Button.Width) div 2;
  Button.Top := MulDiv(Form.ClientHeight, 645, 1000) - Button.Height div 2;
end;

procedure PlaceBox(const Form: TSetupForm; const Box: TNewCheckBox; const Caption: String);
begin
  Box.Parent := Form;
  Box.Caption := Caption;
  Box.Height := ScaleY(20);
  Box.Width := ScaleX(28) + Form.CalculateButtonWidth([Caption]) - ScaleX(16);
  Box.Left := (Form.ClientWidth - Box.Width) div 2;
  Box.Top := MulDiv(Form.ClientHeight, 760, 1000) - Box.Height div 2;
end;

procedure InitializeWizard;
var
  Name: TNewStaticText;
begin
  Folder := WizardDirValue;
  { Everything stands on the window itself; the pages behind it only turn. }
  WizardForm.OuterNotebook.Visible := False;
  WizardForm.BackButton.Left := -WizardForm.Width;
  WizardForm.BackButton.TabStop := False;
  { Out of sight, but Esc still presses it. }
  WizardForm.CancelButton.Left := -WizardForm.Width;
  WizardForm.CancelButton.TabStop := False;

  Name := TextAt(WizardForm, 435, 1, 18, 'Loomis');
  Name.Font.Name := 'Segoe UI Semibold';
  Line := TextAt(WizardForm, 520, 2, 10, 'Projects, time and budget');
  case Found of
    Older: Line.Caption := 'Loomis ' + FoundVersion + ' is on this computer.' + #13#10 + 'Your work and your sign-in stay as they are.';
    Same: Line.Caption := 'Loomis ' + FoundVersion + ' is installed.' + #13#10 + 'Repair puts its files back; your work and your sign-in stay.';
    Newer: Line.Caption := 'Loomis ' + FoundVersion + ' is on this computer, which is newer than this {#Version}. It stays, as an older one could not read its data.';
  end;
  Note := TextAt(WizardForm, 850, 1, 9, 'For you only. No admin rights needed.');
  Note.Visible := Found <> Newer;
  Problem := TextAt(WizardForm, 775, 3, 9, '');
  Problem.Visible := False;

  PlaceButton(WizardForm, WizardForm.NextButton);
  OnDesktop := TNewCheckBox.Create(WizardForm);
  PlaceBox(WizardForm, OnDesktop, 'Icon on the desktop');
  OnDesktop.Checked := True;
  OnDesktop.Visible := Found = Nothing;

  WizardForm.ProgressGauge.Parent := WizardForm;
  WizardForm.ProgressGauge.Width := ScaleX(300);
  WizardForm.ProgressGauge.Height := ScaleY(6);
  WizardForm.ProgressGauge.Left := (WizardForm.ClientWidth - WizardForm.ProgressGauge.Width) div 2;
  WizardForm.ProgressGauge.Top := WizardForm.NextButton.Top + (WizardForm.NextButton.Height - WizardForm.ProgressGauge.Height) div 2;
  WizardForm.ProgressGauge.Visible := False;
end;

procedure ShowProblem(const Text: String);
begin
  Problem.Caption := Text;
  Problem.Visible := True;
  OnDesktop.Visible := False;
  Note.Visible := False;
  if Stuck then
    WizardForm.NextButton.Caption := 'Close it and continue'
  else
    WizardForm.NextButton.Caption := 'Try again';
end;

procedure CurPageChanged(CurPageID: Integer);
var
  Installs: Boolean;
begin
  { Inno Setup presses Next itself then, and only where it can be seen. }
  Installs := CurPageID = wpInstalling;
  if WizardSilent then begin
    { /SILENT still shows the window. }
    WizardForm.ProgressGauge.Visible := True;
    WizardForm.NextButton.Left := -WizardForm.Width;
    OnDesktop.Visible := False;
    exit;
  end;
  WizardForm.ProgressGauge.Visible := Installs;
  WizardForm.NextButton.Visible := CurPageID = wpWelcome;
  if Installs then begin
    Problem.Visible := False;
    OnDesktop.Visible := False;
    if Found = Nothing then
      Line.Caption := 'Installing…'
    else if Found = Older then
      Line.Caption := 'Updating to {#Version}…'
    else
      Line.Caption := 'Repairing…';
  end
  else if CurPageID = wpPreparing then
    ShowProblem(WizardForm.PreparingLabel.Caption)
  else
    case Found of
      Older: WizardForm.NextButton.Caption := 'Update to {#Version}';
      Same: WizardForm.NextButton.Caption := 'Repair';
      Newer: WizardForm.NextButton.Caption := 'Close';
    else
      WizardForm.NextButton.Caption := 'Install';
    end;
end;

{ Why it cannot be installed now, or nothing. }
function Obstacle: String;
var
  Free, All: Int64;
begin
  Result := '';
  Tell('closing');
  if not CloseLoomis(Stuck or HasWord('/CLOSE')) then begin
    if Stuck or HasWord('/CLOSE') then begin
      Result := 'Another program is using Loomis. Close it, then try again. Nothing was changed.';
      Tell('trouble ' + Result);
    end
    else begin
      Result := 'Loomis is still open and does not answer. What you wrote is saved as you go, so it can be closed from here.';
      Tell('open');
    end;
    Stuck := True;
  end
  else if GetSpaceOnDisk64(ExtractFileDrive(WizardDirValue), Free, All) and (Free < {#FileSize(Exe)} * 2) then
    Result := 'There is not enough room on this computer. Loomis needs ' + IntToStr({#FileSize(Exe)} * 2 div 1048576) + ' MB. Nothing was changed.';
  if (Result <> '') and not Stuck then
    Tell('trouble ' + Result);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Why: String;
begin
  Result := True;
  if WizardSilent or (CurPageID <> wpWelcome) then
    exit;
  if Found = Newer then begin
    WizardForm.Close;
    Result := False;
    exit;
  end;
  WizardForm.NextButton.Enabled := False;
  WizardForm.Update;
  Why := Obstacle;
  WizardForm.NextButton.Enabled := True;
  Result := Why = '';
  if not Result then
    ShowProblem(Why);
end;

{ An update leaves the desktop as it is. }
function WantsIcon: Boolean;
begin
  if WizardSilent then
    Result := CompareText(ExpandConstant('{param:TASKS|}'), 'desktop') = 0
  else
    Result := (Found = Nothing) and OnDesktop.Checked;
end;

{ Outside the person's own folders, such as at the top of a disk, every account of the computer may
  change what is there, and so the program that this person starts. This leaves it to them alone. }
function KeepToOneself(const Target: String): Boolean;
var
  Me: String;

  function Icacls(const Words: String): Boolean;
  var
    Code: Integer;
  begin
    Result := Exec(ExpandConstant('{sys}\icacls.exe'), AddQuotes(Target) + ' ' + Words, '', SW_HIDE,
      ewWaitUntilTerminated, Code) and (Code = 0);
  end;

begin
  Result := Pos(Lowercase(AddBackslash(GetEnv('USERPROFILE'))), Lowercase(Target)) = 1;
  if Result then
    exit;
  Me := AddQuotes(GetEnv('USERDOMAIN') + '\' + GetUserNameString);
  { System and Administrators by number: their names differ from language to language. }
  Result := ForceDirectories(Target) and Icacls('/reset')
    and Icacls('/inheritance:r /grant:r ' + Me + ':(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-32-544:(OI)(CI)F')
    and Icacls('/setowner ' + Me);
end;

{ Removes the program from the folder it had, when it goes to another one; the person's data stays.
  The last thing before the files are copied: what can be in the way was looked at before. }
function LeaveOldFolder(const Target: String): String;
var
  Old: String;
  Code, Tries: Integer;
begin
  Result := '';
  Old := AddBackslash(Folder);
  if (Found = Nothing) or (CompareText(Old, AddBackslash(Target)) = 0) then
    exit;
  Tell('leaving');
  if FileExists(Old + 'unins000.exe') then
    if Exec(Old + 'unins000.exe', '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code)
      and (Code = 0) then
      { It works on from a copy of itself. }
      for Tries := 1 to 300 do begin
        if not FileExists(Old + 'unins000.exe') and not RegKeyExists(HKA, '{#Uninstalls}') then
          break;
        Sleep(200);
      end;
  if FileExists(Old + 'Loomis.exe') then
    Result := 'Loomis could not be removed from its old folder. Nothing was changed.'
  else begin
    Found := Nothing;
    Folder := Target;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Target: String;
begin
  if WizardSilent then
    Result := Obstacle;
  if Result <> '' then
    exit;
  Target := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  { One that is there already works as it did, also on a disk that knows no rights. }
  if not KeepToOneself(Target) and not FileExists(AddBackslash(Target) + 'Loomis.exe') then begin
    RemoveDir(Target);
    Result := 'That folder cannot be kept from the other accounts of this computer. Choose another one. Nothing was changed.';
  end
  else if WizardSilent then
    Result := LeaveOldFolder(Target);
  if Result <> '' then
    Tell('trouble ' + Result);
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  Confirm := CurPageID = wpInstalling;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
var
  Now: Integer;
begin
  Now := CurProgress div (MaxProgress div 100 + 1);
  if Now > Percent then begin
    Percent := Now;
    Tell('copying ' + IntToStr(Now));
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

function Shows(const Exe: String): Boolean;
var
  Window: HWND;
begin
  Result := False;
  Window := FindWindowEx(0, 0, 0, 0);
  while (Window <> 0) and not Result do begin
    if IsWindowVisible(Window) then
      Result := CompareText(ProgramOf(Window), Exe) = 0;
    Window := FindWindowEx(0, Window, 0, 0);
  end;
end;

{ Opens Loomis: after an install with a window, and after every update that the app started, even
  one that failed. }
procedure Reopen;
var
  Exe, Profile, Words: String;
  Code, At: Integer;
begin
  Profile := ExpandConstant('{param:REOPEN|}');
  for At := 1 to Length(Profile) do
    if Pos(Profile[At], 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_') = 0 then
      exit;
  if (Profile = '') and (WizardSilent or not Installed) then
    exit;
  Words := '{#OpenWith}';
  if Profile <> '' then
    Words := Trim('--profile ' + Profile + ' ' + Words);
  Exe := AddBackslash(Folder) + 'Loomis.exe';
  { The Loomis that asked for the update has closed: it opens again even when another one hangs. }
  if FileExists(Exe) and (CloseLoomis(False) or (Profile <> '')) then
    if Exec(Exe, Words, '', SW_SHOWNORMAL, ewNoWait, Code) and HasWord('/PROGRESS') then
      { The small window stays until then, so that there is always something to see. }
      for At := 1 to 80 do begin
        if Shows(Exe) then
          exit;
        Sleep(100);
      end;
end;

procedure DeinitializeSetup;
var
  At: Integer;
begin
  Reopen;
  if Installed then
    Tell('done')
  else if HasWord('/PROGRESS') then
    Tell('trouble');
  { The small window stands in the folder that goes away now. }
  if HasWord('/PROGRESS') then
    for At := 1 to 25 do begin
      if IsFree(ExpandConstant('{tmp}\{#ExtractFileName(Exe)}')) then
        exit;
      Sleep(200);
    end;
end;

{ Asks in a window like the installer's. The uninstaller then starts itself again without its own
  questions: they cannot be changed. }
function InitializeUninstall: Boolean;
var
  Form: TSetupForm;
  Picture: TBitmapImage;
  Name, Text, Trouble: TNewStaticText;
  Button: TNewButton;
  Data: TNewCheckBox;
  Words: String;
  Code: Integer;
begin
  Folder := ExpandConstant('{app}');
  if UninstallSilent then begin
    Result := CloseLoomis(HasWord('/CLOSE'));
    exit;
  end;
  Result := False;
  Form := CreateCustomForm(ScaleX(596), ScaleY(432), True, True);
  { Inno Setup 6.7 scales it once more here, though its manual asks for a scaled size. }
  if Form.ClientWidth > ScaleX(600) then begin
    Form.Free;
    Form := CreateCustomForm(596, 432, True, True);
  end;
  try
    Form.Caption := '{#Name}';
    if not HighContrastActive then begin
      Picture := TBitmapImage.Create(Form);
      Picture.Parent := Form;
      Picture.SetBounds(0, 0, Form.ClientWidth, Form.ClientHeight);
      Picture.Stretch := True;
      try
        if IsDarkInstallMode then
          Picture.PngImage.LoadFromFile(ExpandConstant('{app}\art\dark.png'))
        else
          Picture.PngImage.LoadFromFile(ExpandConstant('{app}\art\light.png'));
      except
        Picture.Visible := False;
      end;
    end;
    Name := TextAt(Form, 435, 1, 18, 'Remove Loomis?');
    Name.Font.Name := 'Segoe UI Semibold';
    Text := TextAt(Form, 520, 2, 10, 'Your work stays on the server.' + #13#10 + 'You can install Loomis again at any time.');
    Trouble := TextAt(Form, 865, 3, 9, 'Your sign-in, your settings and what was not sent to the server yet stay on this computer unless you tick this.');
    Button := TNewButton.Create(Form);
    Button.Parent := Form;
    Button.Caption := 'Uninstall';
    Button.ModalResult := mrOk;
    PlaceButton(Form, Button);
    Data := TNewCheckBox.Create(Form);
    PlaceBox(Form, Data, 'Also remove my local data');
    while Form.ShowModal = mrOk do begin
      if CloseLoomis(Stuck) then begin
        Words := '/SILENT /NORESTART';
        if Data.Checked then
          Words := Words + ' /REMOVEDATA';
        Exec(ExpandConstant('{uninstallexe}'), Words, '', SW_SHOWNORMAL, ewNoWait, Code);
        exit;
      end;
      Stuck := True;
      Trouble.Caption := 'Loomis is still open and does not answer. What you wrote is saved as you go, so it can be closed from here.';
      Button.Caption := 'Close it and continue';
    end;
  finally
    Form.Free;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
#ifndef Trial
  if (CurUninstallStep = usUninstall) and HasWord('/REMOVEDATA') then
    Exec(ExpandConstant('{app}\Loomis.exe'), '--forget-sign-ins', '', SW_HIDE, ewWaitUntilTerminated, Code);
#endif
  if (CurUninstallStep = usPostUninstall) and HasWord('/REMOVEDATA') then
    DelTree(ExpandConstant('{localappdata}\{#Name}'), True, True, True);
end;
