; The Windows installer (#647): per-user, so no UAC and the updater can replace the .exe.
; Built by release.yml after the release folder is staged:
;   ISCC.exe /DStage=<dist\artifact> /DOutputDir=<dist> /DAppVersion=<version> iwbtg-client.iss
; It registers .iwbz with the shell: Explorer runs "<exe>" "%1", the CLI #36 already opens and
; imports, and a second double-click is handed to the running client (#647).

#ifndef Stage
  #define Stage "."
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef AppVersion
  #define AppVersion "development"
#endif

[Setup]
AppId={{28B18CF1-14C7-440E-B176-AB60304EA88A}
AppName=IWBTG Collection
AppVersion={#AppVersion}
AppPublisher=IWBTG Collection
DefaultDirName={localappdata}\Programs\IWBTG Collection
DefaultGroupName=IWBTG Collection
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutputDir}
OutputBaseFilename=IWBTG-Collection-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ChangesAssociations=yes
UninstallDisplayIcon={app}\iwbtg-client.exe

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\IWBTG Collection"; Filename: "{app}\iwbtg-client.exe"
Name: "{autodesktop}\IWBTG Collection"; Filename: "{app}\iwbtg-client.exe"; Tasks: desktopicon

[Registry]
; The extension points at our ProgID; the ProgID says what a package is, what icon it has and
; which command opens it. Everything is per-user (HKA follows PrivilegesRequired=lowest).
Root: HKA; Subkey: "Software\Classes\.iwbz"; ValueType: string; ValueName: ""; ValueData: "IWBTGCollection.iwbz"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.iwbz"; ValueType: string; ValueName: "Content Type"; ValueData: "application/x-iwbz"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\IWBTGCollection.iwbz"; ValueType: string; ValueName: ""; ValueData: "IWBTG Collection game package"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\IWBTGCollection.iwbz\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\iwbtg-client.exe,0"
Root: HKA; Subkey: "Software\Classes\IWBTGCollection.iwbz\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\iwbtg-client.exe"" ""%1"""

[Run]
Filename: "{app}\iwbtg-client.exe"; Description: "Launch IWBTG Collection"; Flags: nowait postinstall skipifsilent
