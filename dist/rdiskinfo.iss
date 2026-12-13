#ifndef AppVersion
  #define AppVersion "0.2.2"
#endif
#ifndef StageDir
  #define StageDir "..\rdiskinfo-windows-x86_64"
#endif
#ifndef OutputDir
  #define OutputDir ".."
#endif

[Setup]
AppId={{7E8F3E4A-2B9C-4D6A-9E51-3A6B7C8D9E0F}
AppName=RDiskInfo
AppVersion={#AppVersion}
AppVerName=RDiskInfo {#AppVersion}
AppPublisher=Yuri Nogueira
AppPublisherURL=https://github.com/yurinogueira/RDiskInfo
AppSupportURL=https://github.com/yurinogueira/RDiskInfo/issues
AppUpdatesURL=https://github.com/yurinogueira/RDiskInfo/releases
DefaultDirName={autopf}\RDiskInfo
DefaultGroupName=RDiskInfo
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=rdiskinfo.ico
UninstallDisplayIcon={app}\rdiskinfo.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
OutputDir={#OutputDir}
OutputBaseFilename=RDiskInfo-Setup-{#AppVersion}-x64

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\RDiskInfo"; Filename: "{app}\rdiskinfo.exe"
Name: "{group}\{cm:UninstallProgram,RDiskInfo}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\RDiskInfo"; Filename: "{app}\rdiskinfo.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rdiskinfo.exe"; Description: "{cm:LaunchProgram,RDiskInfo}"; Flags: nowait postinstall skipifsilent
