; Noyce setup wizard for Windows (Inno Setup 6). Built by make-windows-installer.cjs from the
; folder `electron-forge package` produces; do not compile by hand without the defines below.
;
;   AppVersion  product version, from apps/desktop/package.json
;   SourceDir   the packaged app (out\Noyce-win32-x64 or out\Noyce-win32-arm64)
;   Arch        x64 (default) or arm64; arm64 writes Noyce-Setup-arm64.exe and installs on Windows on ARM only
;   RepoRoot    repository root (LICENSE, scripts\noyce.ico)
;   OutputDir   where Noyce-Setup.exe is written
;
; Command-line switches beyond Inno Setup's own (/SILENT, /VERYSILENT, /DIR=, /TASKS=, /LOG=):
;   /RELAUNCH       start Noyce when a silent install finishes (used by the in-app updater)
;   /SANDBOX=<dir>  tests only: put shortcuts, the sign-in entry, PATH and the search for older
;                   installs under <dir> instead of the real user profile, and never start Noyce

#ifndef AppVersion
  #error Define AppVersion
#endif
#ifndef SourceDir
  #error Define SourceDir
#endif
#ifndef RepoRoot
  #error Define RepoRoot
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef Arch
  #define Arch "x64"
#endif

[Setup]
; Never change AppId: Windows and later updates find this install by it.
AppId={{6F1D2C1E-5B0A-4C8E-9C1E-3A7D9B2E4F10}
AppName=Noyce
AppVersion={#AppVersion}
AppVerName=Noyce {#AppVersion}
AppPublisher=Noyce
AppPublisherURL=https://noyce.dev
AppSupportURL=https://github.com/NoyceDev/noyce/issues
AppUpdatesURL=https://noyce.dev/downloads
AppCopyright=Copyright Noyce contributors. Licensed under the Apache License 2.0.
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName=Noyce
VersionInfoDescription=Noyce Setup
VersionInfoCompany=Noyce
; Per-user install: no administrator prompt. {autopf} is %LOCALAPPDATA%\Programs here.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Noyce
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=no
UsePreviousAppDir=yes
UsePreviousTasks=yes
AllowNoIcons=no
LicenseFile={#RepoRoot}\LICENSE
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
OutputBaseFilename=Noyce-Setup-arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=Noyce-Setup
#endif
MinVersion=10.0
OutputDir={#OutputDir}
SetupIconFile={#RepoRoot}\scripts\noyce.ico
UninstallDisplayIcon={app}\noyce-desktop.exe
UninstallDisplayName=Noyce
WizardStyle=modern
WizardSizePercent=110
WizardImageFile=wizard-image-100.bmp,wizard-image-150.bmp,wizard-image-200.bmp,wizard-image-250.bmp
WizardSmallImageFile=wizard-small-image-100.bmp,wizard-small-image-150.bmp,wizard-small-image-200.bmp,wizard-small-image-250.bmp
WizardImageStretch=no
#ifdef QuickBuild
Compression=none
#else
Compression=lzma2/max
SolidCompression=yes
#endif
; Close Noyce if it holds files that need replacing, and never restart Windows for it.
CloseApplications=force
RestartApplications=no
ChangesEnvironment=yes
; Tells Windows to read icons again, so an update that changes the icon does not leave the old one on the shortcuts.
ChangesAssociations=yes
SetupLogging=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
SetupWindowTitle=Noyce setup
UninstallAppFullTitle=Uninstall Noyce
WelcomeLabel1=Welcome to Noyce setup
WelcomeLabel2=Setup will install [name/ver] on this computer.%n%nYour projects, settings and history are kept in your user folder, not in the install folder, so installing, updating or uninstalling never removes them.
WizardLicense=License agreement
LicenseLabel=Noyce is open source under the Apache License 2.0.
LicenseLabel3=Please read the license. You need to accept it to install Noyce.
LicenseAccepted=I &accept the license
LicenseNotAccepted=I &do not accept the license
WizardSelectDir=Install location
SelectDirDesc=Where should Noyce be installed?
SelectDirLabel3=Setup will install Noyce in this folder. The default needs no administrator permission.
SelectDirBrowseLabel=To continue, click Next. To use a different folder, click Browse.
WizardSelectTasks=Options
SelectTasksDesc=Choose how Noyce fits into Windows.
SelectTasksLabel2=Choose the options you want, then click Next. You can change the sign-in setting later in Noyce.
WizardReady=Ready to install
ReadyLabel1=Setup is ready to install Noyce.
ReadyLabel2a=Click Install to start, or click Back to change your choices.
ReadyLabel2b=Click Install to start.
WizardPreparing=Preparing to install
PreparingDesc=Setup is getting ready to install Noyce.
WizardInstalling=Installing
InstallingLabel=Please wait while Setup installs Noyce.
FinishedHeadingLabel=Noyce is installed
FinishedLabelNoIcons=Setup has finished installing Noyce.
FinishedLabel=Setup has finished installing Noyce. You can open it from the Start menu.
ClickFinish=Click Finish to close Setup.
ExitSetupTitle=Exit setup
ExitSetupMessage=Noyce is not installed yet. If you exit now, nothing is changed and you can run Setup again later.%n%nExit setup?
ConfirmUninstall=Remove Noyce from this computer?%n%nYour projects, settings and history in your user folder are kept.
UninstalledAll=Noyce was removed from this computer. Your projects, settings and history are still in your user folder.
UninstalledMost=Noyce was removed, but some files could not be deleted because they were in use. Restart Windows, then delete the Noyce install folder if it is still there.
UninstallStatusLabel=Please wait while Noyce is removed.
WizardUninstalling=Removing Noyce

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"
Name: "autostart"; Description: "Start Noyce when I sign in"; Flags: unchecked
Name: "addtopath"; Description: "Add the noyce command to PATH, for terminals"

[InstallDelete]
; An update replaces the app wholesale, so files a newer version dropped do not linger.
Type: filesandordirs; Name: "{app}\resources"
Type: filesandordirs; Name: "{app}\locales"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "migrate-legacy.ps1"; Flags: dontcopy

[Icons]
Name: "{code:StartMenuDir}\Noyce"; Filename: "{app}\noyce-desktop.exe"; WorkingDir: "{app}"; AppUserModelID: "app.gnomcode.desktop"; Comment: "Noyce, the open-source Agentic Development Environment"
Name: "{code:DesktopDir}\Noyce"; Filename: "{app}\noyce-desktop.exe"; WorkingDir: "{app}"; AppUserModelID: "app.gnomcode.desktop"; Comment: "Noyce, the open-source Agentic Development Environment"; Tasks: desktopicon

[INI]
Filename: "{app}\setup-options.ini"; Section: "Setup"; Key: "Sandbox"; String: "{code:SandboxRoot}"

[UninstallDelete]
Type: files; Name: "{app}\setup-options.ini"
Type: dirifempty; Name: "{app}"

[Run]
; A sandboxed test install never starts Noyce: it would use the real data folder.
Filename: "{app}\noyce-desktop.exe"; Description: "Launch Noyce"; Flags: nowait postinstall skipifsilent; Check: not InSandbox
Filename: "{app}\noyce-desktop.exe"; Flags: nowait; Check: RelaunchRequested and not InSandbox

[Code]
var
  Sandbox: String;
  LegacyAutostart: Boolean;
  TasksPageSeen: Boolean;

function SandboxRoot(Param: String): String;
begin
  Result := Sandbox;
end;

function InSandbox: Boolean;
begin
  Result := Sandbox <> '';
end;

function StartMenuDir(Param: String): String;
begin
  if InSandbox then Result := Sandbox + '\StartMenu' else Result := ExpandConstant('{userprograms}');
end;

function DesktopDir(Param: String): String;
begin
  if InSandbox then Result := Sandbox + '\Desktop' else Result := ExpandConstant('{userdesktop}');
end;

function LegacyRoot: String;
begin
  if InSandbox then Result := Sandbox + '\LocalAppData' else Result := ExpandConstant('{localappdata}');
end;

{ Registry locations, all under HKCU. The sandbox mirrors them under Software\NoyceSandbox. }
function SoftwareKey(Root: String): String;
begin
  if Root <> '' then Result := 'Software\NoyceSandbox' else Result := 'Software';
end;

function RunKey(Root: String): String;
begin
  Result := SoftwareKey(Root) + '\Microsoft\Windows\CurrentVersion\Run';
end;

function EnvironmentKey(Root: String): String;
begin
  if Root <> '' then Result := 'Software\NoyceSandbox\Environment' else Result := 'Environment';
end;

function RelaunchRequested: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/RELAUNCH') = 0 then Result := True;
end;

function PathUnder(Path, Root: String): Boolean;
var
  P, R: String;
begin
  P := Lowercase(RemoveBackslashUnlessRoot(Path));
  R := Lowercase(RemoveBackslashUnlessRoot(Root));
  Result := (R <> '') and ((P = R) or (Pos(R + '\', P) = 1));
end;

{ The program at the start of a command line such as "C:\x\app.exe" --background. }
function CommandProgram(Command: String): String;
var
  I: Integer;
begin
  Command := Trim(Command);
  if (Length(Command) > 0) and (Command[1] = '"') then
  begin
    Delete(Command, 1, 1);
    I := Pos('"', Command);
    if I > 0 then Result := Copy(Command, 1, I - 1) else Result := Command;
  end else begin
    I := Pos(' ', Command);
    if I > 0 then Result := Copy(Command, 1, I - 1) else Result := Command;
  end;
end;

function AutostartCommand: String;
begin
  Result := '"' + ExpandConstant('{app}') + '\noyce-desktop.exe" --background';
end;

{ The sign-in entry is the Run value "Noyce", the name the in-app setting uses. Builds before 2.0 wrote
  "Gnomcode"; it is still read so an older entry is recognised, and it is replaced by "Noyce". }
const
  RunValueName = 'Noyce';
  LegacyRunValueName = 'Gnomcode';

function RunValueOf(Root, Name, Dir: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, RunKey(Root), Name, Command) and PathUnder(CommandProgram(Command), Dir);
end;

function RunValuePointsInto(Root, Dir: String): Boolean;
begin
  Result := RunValueOf(Root, RunValueName, Dir) or RunValueOf(Root, LegacyRunValueName, Dir);
end;

procedure RemoveRunValuesFor(Root, Dir: String);
begin
  if RunValueOf(Root, RunValueName, Dir) then RegDeleteValue(HKCU, RunKey(Root), RunValueName);
  if RunValueOf(Root, LegacyRunValueName, Dir) then RegDeleteValue(HKCU, RunKey(Root), LegacyRunValueName);
end;

function LegacyInstallFound: Boolean;
var
  R: String;
begin
  R := LegacyRoot;
  Result := FileExists(R + '\noyce\Update.exe') or FileExists(R + '\gnomcode\Update.exe') or
    FileExists(R + '\Gnomcode\Noyce-Uninstall.exe') or FileExists(R + '\Gnomcode\Gnomcode-Uninstall.exe') or
    ((not InSandbox) and RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Gnomcode'));
end;

function LegacyAutostartOn: Boolean;
var
  Command, R: String;
begin
  R := LegacyRoot;
  Result := False;
  if RegQueryStringValue(HKCU, RunKey(Sandbox), RunValueName, Command) or
    RegQueryStringValue(HKCU, RunKey(Sandbox), LegacyRunValueName, Command) then
    Result := PathUnder(CommandProgram(Command), R + '\noyce') or PathUnder(CommandProgram(Command), R + '\gnomcode');
end;

function InitializeSetup: Boolean;
begin
  Sandbox := RemoveBackslashUnlessRoot(ExpandConstant('{param:SANDBOX|}'));
  Result := True;
end;

procedure InitializeWizard;
var
  Caption: String;
begin
  if LegacyInstallFound then
  begin
    Caption := WizardForm.WelcomeLabel2.Caption;
    StringChangeEx(Caption, 'Click Next', 'Setup found an earlier copy of Noyce. It will close it and replace it with this version. Your data is not touched.' + #13#10#13#10 + 'Click Next', True);
    WizardForm.WelcomeLabel2.Caption := Caption;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  { Keep "Start Noyce when I sign in" on for someone who had it on in an earlier copy. }
  if (CurPageID = wpSelectTasks) and not TasksPageSeen then
  begin
    TasksPageSeen := True;
    if LegacyAutostartOn or RunValuePointsInto(Sandbox, WizardDirValue) then
      WizardSelectTasks('autostart');
  end;
end;

{ Finds the nearest folder that exists and checks that this user can create files in it. }
function CanWriteTo(Dir: String): Boolean;
var
  Probe: String;
begin
  while (Dir <> '') and not DirExists(Dir) do
  begin
    if ExtractFileDir(Dir) = Dir then Break;
    Dir := ExtractFileDir(Dir);
  end;
  Probe := AddBackslash(Dir) + 'noyce-setup-' + IntToStr(Random(1000000)) + '.tmp';
  Result := SaveStringToFile(Probe, 'probe', False);
  if Result then DeleteFile(Probe);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    if FileExists(AddBackslash(WizardDirValue) + 'Update.exe') then
    begin
      MsgBox('This folder holds an earlier copy of Noyce that Setup removes during the install.' + #13#10#13#10 +
        'Choose a different folder, such as the default one.', mbError, MB_OK);
      Result := False;
    end else if not CanWriteTo(WizardDirValue) then
    begin
      MsgBox('You do not have permission to install in this folder.' + #13#10#13#10 +
        'Choose a folder in your user profile, such as the default one, and try again.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

function Quote(S: String): String;
begin
  Result := '"' + S + '"';
end;

function PowerShell: String;
begin
  Result := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
end;

{ Before files are copied: stop running copies and remove older installs (see migrate-legacy.ps1). }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Script, ResultFile, Params, Leftovers: String;
  Lines: TArrayOfString;
  I, Code: Integer;
begin
  Result := '';
  ExtractTemporaryFile('migrate-legacy.ps1');
  Script := ExpandConstant('{tmp}\migrate-legacy.ps1');
  ResultFile := ExpandConstant('{tmp}\migrate-result.txt');
  Params := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ' + Quote(Script) +
    ' -InstallDir ' + Quote(ExpandConstant('{app}')) + ' -ResultFile ' + Quote(ResultFile);
  if InSandbox then
    Params := Params + ' -LocalAppData ' + Quote(LegacyRoot) + ' -DesktopDir ' + Quote(DesktopDir('')) +
      ' -StartMenuDir ' + Quote(StartMenuDir('')) + ' -SoftwareKey ' + Quote('HKCU:\' + SoftwareKey(Sandbox)) +
      ' -EnvironmentKey ' + Quote('HKCU:\' + EnvironmentKey(Sandbox));
  Log('Preparing: ' + Params);
  if not Exec(PowerShell, Params, '', SW_HIDE, ewWaitUntilTerminated, Code) or not LoadStringsFromFile(ResultFile, Lines) then
  begin
    if LegacyInstallFound then
      SuppressibleMsgBox('Setup could not remove the earlier copy of Noyce. Noyce will still be installed.' + #13#10#13#10 +
        'To remove the earlier copy, open Settings > Apps > Installed apps and uninstall it. Your data is not affected.',
        mbInformation, MB_OK, IDOK);
    Exit;
  end;
  Leftovers := '';
  for I := 0 to GetArrayLength(Lines) - 1 do
  begin
    Log('Prepare result: ' + Lines[I]);
    if Lines[I] = 'autostart=1' then LegacyAutostart := True;
    if Pos('leftover=', Lines[I]) = 1 then Leftovers := Leftovers + #13#10 + Copy(Lines[I], 10, Length(Lines[I]));
  end;
  if Leftovers <> '' then
    SuppressibleMsgBox('Setup removed the earlier copy of Noyce, but some of its files were in use:' + #13#10 + Leftovers + #13#10#13#10 +
      'Noyce will still be installed. You can delete these files after restarting Windows. Your data is not affected.',
      mbInformation, MB_OK, IDOK);
end;

function PathEntries(Root: String): String;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey(Root), 'Path', Result) then Result := '';
end;

{ Rebuilds a ;-separated PATH with or without Entry, keeping every other entry as it was. }
function PathWith(Path, Entry: String; Include: Boolean): String;
var
  Rest, Part: String;
  I: Integer;
  Found: Boolean;
begin
  Result := '';
  Found := False;
  Rest := Path;
  while Rest <> '' do
  begin
    I := Pos(';', Rest);
    if I > 0 then begin Part := Copy(Rest, 1, I - 1); Delete(Rest, 1, I); end
    else begin Part := Rest; Rest := ''; end;
    if Part = '' then Continue;
    if CompareText(RemoveBackslashUnlessRoot(Part), Entry) = 0 then
    begin
      if not Include or Found then Continue;
      Found := True;
    end;
    if Result <> '' then Result := Result + ';';
    Result := Result + Part;
  end;
  if Include and not Found then
  begin
    if Result <> '' then Result := Result + ';';
    Result := Result + Entry;
  end;
end;

procedure SetPathEntry(Root, Entry: String; Include: Boolean);
var
  Before, After: String;
begin
  Before := PathEntries(Root);
  After := PathWith(Before, Entry, Include);
  if After <> Before then
    RegWriteExpandStringValue(HKCU, EnvironmentKey(Root), 'Path', After);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Bin: String;
begin
  if CurStep <> ssPostInstall then Exit;
  { Sign-in entry. A silent update keeps an entry that was on; the wizard follows the checkbox. }
  if WizardIsTaskSelected('autostart') or (WizardSilent and (LegacyAutostart or RunValuePointsInto(Sandbox, ExpandConstant('{app}')))) then
  begin
    if RunValueOf(Sandbox, LegacyRunValueName, ExpandConstant('{app}')) then
      RegDeleteValue(HKCU, RunKey(Sandbox), LegacyRunValueName);
    RegWriteStringValue(HKCU, RunKey(Sandbox), RunValueName, AutostartCommand);
  end
  else if (not WizardSilent) and RunValuePointsInto(Sandbox, ExpandConstant('{app}')) then
    RemoveRunValuesFor(Sandbox, ExpandConstant('{app}'));
  { The noyce command for terminals. }
  Bin := ExpandConstant('{app}\resources\bin');
  if WizardIsTaskSelected('addtopath') then
    SetPathEntry(Sandbox, Bin, True)
  else if not WizardSilent then
    SetPathEntry(Sandbox, Bin, False);
end;

{ ---- Uninstall ---- }

procedure StopRunningCopies(Dir: String);
var
  Code: Integer;
  Command: String;
begin
  { Only Noyce programs started from this install folder: other copies of Noyce, and this uninstaller
    (which runs from the same folder), are left alone. }
  StringChangeEx(Dir, '''', '''''', True);
  Command := '$d = ''' + RemoveBackslashUnlessRoot(Dir) + '\''; ' +
    '$n = ''noyce-desktop.exe'',''noyce.exe'',''noyce-hook.exe'',''gnomcode.exe'',''gnomcode-hook.exe''; ' +
    'Get-CimInstance Win32_Process | Where-Object { $n -contains $_.Name -and $_.ExecutablePath -and $_.ExecutablePath.StartsWith($d, [StringComparison]::OrdinalIgnoreCase) } | ' +
    'ForEach-Object { if ($_.Name -eq ''noyce-desktop.exe'') { taskkill.exe /F /PID $_.ProcessId } else { taskkill.exe /T /F /PID $_.ProcessId } } 2>$null | Out-Null';
  Exec(PowerShell, '-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "' + Command + '"', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Root, App: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  App := ExpandConstant('{app}');
  Root := GetIniString('Setup', 'Sandbox', '', App + '\setup-options.ini');
  StopRunningCopies(App);
  { Remove the sign-in entry only when it starts this copy (the in-app toggle writes the same value). }
  RemoveRunValuesFor(Root, App);
  SetPathEntry(Root, App + '\resources\bin', False);
end;
