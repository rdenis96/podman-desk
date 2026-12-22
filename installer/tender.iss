; Windows installer for Tender, built by CI with Inno Setup:  iscc /DVersion=0.8.1 installer\tender.iss
; Installs for the current user only (no admin prompt) into %LOCALAPPDATA%\Programs\Tender.

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
; Never change AppId: upgrades and the uninstaller find an existing install by it.
AppId={{6F2C1B7E-4D3A-4E8B-9C51-2A7D0E5B9F14}
AppName=Tender
AppVersion={#Version}
AppVerName=Tender {#Version}
AppPublisher=rdenis96
AppPublisherURL=https://github.com/rdenis96/tender
AppSupportURL=https://github.com/rdenis96/tender/issues
AppUpdatesURL=https://github.com/rdenis96/tender/releases/latest
DefaultDirName={localappdata}\Programs\Tender
DefaultGroupName=Tender
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Tender-Setup
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\tender.exe
LicenseFile=..\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Tender may be running (often in the tray) during an upgrade. Closing its window only hides it to the tray,
; so PrepareToInstall below stops it. CloseApplications stays for anything else holding the files.
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\tender.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tender"; Filename: "{app}\tender.exe"
Name: "{autodesktop}\Tender"; Filename: "{app}\tender.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\tender.exe"; Description: "{cm:LaunchProgram,Tender}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Stop the installed Tender so its exe can be removed. Only this copy: a portable or dev tender.exe keeps running.
; shortcut: a ' in the install path breaks the quoting and Tender is left running, so the uninstaller reports the exe in use. Upgrade to a [Code] section if that is ever reported.
Filename: "powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-Process tender -ErrorAction SilentlyContinue | Where-Object Path -eq '{app}\tender.exe' | Stop-Process -Force"""; Flags: runhidden; RunOnceId: "StopTender"

[Registry]
; Settings > Start at sign-in writes this value. Remove it with the app so nothing points at a deleted exe.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Tender"; Flags: uninsdeletevalue

[Code]
// Stops the installed Tender (only that copy, as the uninstaller does) before files are copied.
// Without this a Tender in the tray keeps tender.exe open: a silent install fails with exit code 5.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Exe: String;
  Code: Integer;
begin
  Exe := ExpandConstant('{app}\tender.exe');
  StringChangeEx(Exe, '''', '''''', True); // a ' in the path, doubled for the PowerShell string
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process tender -ErrorAction SilentlyContinue | Where-Object Path -eq ''' + Exe + ''' | Stop-Process -Force; Start-Sleep -Milliseconds 500"',
    '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
