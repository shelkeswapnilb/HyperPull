[Setup]
AppId={{8F93B4E2-5C3A-4F8B-9D1A-62A1B9E70700}
AppName=HyperPull Turbo Download Studio
AppVersion=12.1.0
AppPublisher=HyperPull Project
DefaultDirName={localappdata}\HyperPull\App
DefaultGroupName=HyperPull
UninstallDisplayIcon={app}\HyperPull.exe
SetupIconFile=..\assets\hyperpull.ico
Compression=lzma2/ultra64
SolidCompression=yes
PrivilegesRequired=lowest
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=HyperPull_Setup_v12.1.0

[Tasks]
Name: "desktopicon"; Description: "Create a &Desktop shortcut"; GroupDescription: "Additional icons:"
Name: "startup"; Description: "Start HyperPull automatically with Windows"; GroupDescription: "Startup:"

[Files]
Source: "..\dist\HyperPull.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\extension\*"; DestDir: "{app}\extension"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\extension-firefox\*"; DestDir: "{app}\extension-firefox"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\HyperPull"; Filename: "{app}\HyperPull.exe"
Name: "{autodesktop}\HyperPull"; Filename: "{app}\HyperPull.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "HyperPull"; ValueData: """{app}\HyperPull.exe"""; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\HyperPull.exe"; Description: "Launch HyperPull Turbo Download Studio"; Flags: nowait postinstall skipifsilent
