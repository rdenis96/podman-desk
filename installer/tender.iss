; Windows installer for Tender, built by CI with Inno Setup:  iscc /DVersion=0.6.0 installer\tender.iss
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
; Tender may be running (often in the tray) during an upgrade: close it first.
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
; Stop a running Tender so its exe can be removed.
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM tender.exe"; Flags: runhidden; RunOnceId: "StopTender"

[Registry]
; Settings > Start at sign-in writes this value. Remove it with the app so nothing points at a deleted exe.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Tender"; Flags: uninsdeletevalue
