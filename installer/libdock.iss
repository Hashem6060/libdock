; Windows installer for libdock, built with Inno Setup 6 (iscc).
;
;   iscc /DMyAppVersion=0.2.0 installer\libdock.iss
;
; The release workflow passes the version of the tag. The program installs for
; the current user only (no administrator rights), so it can replace its own
; executable when it updates itself.

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\libdock.exe"
#endif

[Setup]
AppId={{532C37AB-B374-4152-8B2A-A107EE112B35}
AppName=libdock
AppVersion={#MyAppVersion}
AppVerName=libdock {#MyAppVersion}
AppPublisher=Hashem6060
AppPublisherURL=https://github.com/Hashem6060/libdock
AppSupportURL=https://github.com/Hashem6060/libdock/issues
AppUpdatesURL=https://github.com/Hashem6060/libdock/releases
DefaultDirName={autopf}\libdock
DefaultGroupName=libdock
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=..\assets\libdock.ico
UninstallDisplayIcon={app}\libdock.exe
OutputDir=Output
OutputBaseFilename=libdock-v{#MyAppVersion}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\libdock"; Filename: "{app}\libdock.exe"
Name: "{autodesktop}\libdock"; Filename: "{app}\libdock.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\libdock.exe"; Description: "Start libdock"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Left behind by the program's self-update.
Type: files; Name: "{app}\libdock.exe.old"
Type: files; Name: "{app}\libdock.exe.new"
