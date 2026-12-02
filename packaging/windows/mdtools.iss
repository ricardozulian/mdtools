; mdtools installer for Windows (Inno Setup 6).
; release-windows.ps1 compiles it with:
;   ISCC /DAppVersion=<x.y.z> /DStageDir=<folder> /DOutDir=<folder> /DIconFile=<mdpad.ico> mdtools.iss
; StageDir holds mdpad.exe, mdperfect.exe, LICENSE.txt,
; THIRD-PARTY-LICENSES.txt and CHANGELOG.md.
;
; A per-user install: no admin rights, files in
; %LOCALAPPDATA%\Programs\mdtools, PATH and file types in HKCU only.

#ifndef AppVersion
  #error Give the version: /DAppVersion=x.y.z
#endif
#ifndef StageDir
  #error Give the folder of the files: /DStageDir=...
#endif
#ifndef OutDir
  #define OutDir "."
#endif

[Setup]
; the AppId stays the same for all versions (upgrades find the old install)
AppId={{4440C3B7-CD04-4B68-8E00-BD79CCE3750F}
AppName=mdtools
AppVersion={#AppVersion}
AppVerName=mdtools {#AppVersion} (beta)
AppPublisher=Ricardo Amaral
AppPublisherURL=https://idadox.ai
AppSupportURL=https://idadox.ai
VersionInfoVersion={#AppVersion}
VersionInfoDescription=mdtools setup (mdpad and mdperfect)
DefaultDirName={autopf}\mdtools
DefaultGroupName=mdtools
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutDir}
OutputBaseFilename=mdtools-{#AppVersion}-windows-x64-setup
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
UninstallDisplayIcon={app}\mdpad.exe
UninstallDisplayName=mdtools {#AppVersion}
LicenseFile={#StageDir}\LICENSE.txt
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesEnvironment=yes
ChangesAssociations=yes

[Types]
Name: "full"; Description: "Both programs"
Name: "custom"; Description: "Choose the programs"; Flags: iscustom

[Components]
Name: "mdpad"; Description: "mdpad: the Markdown editor with windows and menus"; Types: full custom
Name: "mdperfect"; Description: "mdperfect: the Markdown editor for the terminal"; Types: full custom

[Tasks]
Name: "addtopath"; Description: "Add mdtools to the PATH (start mdperfect or mdpad from a terminal)"; Components: mdperfect
Name: "openwith"; Description: "Show mdpad in ""Open with"" for .md files"; Components: mdpad
Name: "desktopicon"; Description: "Make a desktop shortcut for mdpad"; Components: mdpad; Flags: unchecked

[Files]
Source: "{#StageDir}\mdpad.exe"; DestDir: "{app}"; Components: mdpad; Flags: ignoreversion
Source: "{#StageDir}\mdperfect.exe"; DestDir: "{app}"; Components: mdperfect; Flags: ignoreversion
Source: "{#StageDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\mdpad"; Filename: "{app}\mdpad.exe"; Components: mdpad
Name: "{autodesktop}\mdpad"; Filename: "{app}\mdpad.exe"; Tasks: desktopicon

[Registry]
; "Open with" for .md and .markdown (Windows lets the user choose the default)
Root: HKA; Subkey: "Software\Classes\mdtools.markdown"; ValueType: string; ValueName: ""; ValueData: "Markdown document"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\mdtools.markdown\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\mdpad.exe,0"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\mdtools.markdown\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\mdpad.exe"" ""%1"""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "mdtools.markdown"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: string; ValueName: "mdtools.markdown"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
; the application entry needs its own open command: Windows matches the
; mdpad.exe of the user's Open with history to it, and an entry without a
; command keeps mdpad out of the short Open with list
Root: HKA; Subkey: "Software\Classes\Applications\mdpad.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "mdpad"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\mdpad.exe\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\mdpad.exe,0"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\mdpad.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\mdpad.exe"" ""%1"""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\mdpad.exe\SupportedTypes"; ValueType: string; ValueName: ".md"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\mdpad.exe\SupportedTypes"; ValueType: string; ValueName: ".markdown"; ValueData: ""; Tasks: openwith
; Mark mdpad as already seen for .md and .markdown. Windows shows a new
; "Open with" app only in "Choose another app" (marked New) and puts it in
; the short Open with list after the user accepts it there. With these
; values, mdpad is in the short list at once. The default app does not
; change: only the user can set it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts"; ValueType: dword; ValueName: "mdtools.markdown_.md"; ValueData: 0; Flags: uninsdeletevalue; Tasks: openwith
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts"; ValueType: dword; ValueName: "mdtools.markdown_.markdown"; ValueData: 0; Flags: uninsdeletevalue; Tasks: openwith

[Run]
Filename: "{app}\mdpad.exe"; Description: "Start mdpad"; Flags: nowait postinstall skipifsilent; Components: mdpad

[Code]
const
  EnvKey = 'Environment';

{ the user PATH has Dir (case-insensitive, as a whole entry) }
function PathHas(Path, Dir: string): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') > 0;
end;

procedure AddToPath(Dir: string);
var
  Path: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Path) then
    Path := '';
  if PathHas(Path, Dir) then
    exit;
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: string);
var
  Path, Upper, Entry: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Path) then
    exit;
  if not PathHas(Path, Dir) then
    exit;
  { remove the entry, with the separator before or after it }
  Path := ';' + Path + ';';
  Upper := Uppercase(Path);
  Entry := ';' + Uppercase(Dir) + ';';
  P := Pos(Entry, Upper);
  Delete(Path, P, Length(Entry) - 1);
  { trim the added separators }
  if Copy(Path, 1, 1) = ';' then
    Delete(Path, 1, 1);
  if Copy(Path, Length(Path), 1) = ';' then
    Delete(Path, Length(Path), 1);
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Path);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
