; Inno Setup script for the MIPS Assembly Simulator (Windows installer).
; Build it with build-installer.ps1, which builds the release binaries and
; passes the version from Cargo.toml as /DAppVersion=<version>.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppName "MIPS Assembly Simulator"
#define Root "..\.."

[Setup]
AppId={{6C1F0E2A-8B54-4E0B-9D3E-2F7A41C5B9D8}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Brandon Robertiello
AppPublisherURL=https://github.com/brobertiello/MIPS
AppSupportURL=https://github.com/brobertiello/MIPS/issues
VersionInfoVersion={#AppVersion}
; Per-user install without admin rights; the dialog offers all users instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
SetupIconFile={#Root}\crates\mips-gui\assets\icon\mips-sim.ico
UninstallDisplayIcon={app}\mips-sim.exe
UninstallDisplayName={#AppName}
OutputDir={#Root}\target\installer
OutputBaseFilename=MIPS-Assembly-Simulator-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Root}\target\release\mips-sim.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\mips-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\examples\*.asm"; DestDir: "{app}\examples"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "{#Root}\README.md"; DestDir: "{app}"
Source: "{#Root}\crates\mips-gui\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; DestName: "IBM-Plex-OFL.txt"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\mips-sim.exe"
Name: "{autoprograms}\{#AppName} examples"; Filename: "{app}\examples"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\mips-sim.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\mips-sim.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
