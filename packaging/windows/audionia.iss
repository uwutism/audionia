; Audionia Windows Installer Script (Inno Setup 6)
; Requires Inno Setup 6 (iscc.exe) to compile into a standalone Setup .exe.
;
; User database (%LOCALAPPDATA%\Audionia or AUDIONIA_DATA_DIR) and user media
; files are explicitly NEVER modified or deleted during install, upgrade, or
; uninstall.

#define MyAppName "Audionia"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "Audionia Contributors"
#define MyAppURL "https://github.com/audionia/audionia"
#define MyAppExeName "audionia-desktop.exe"
#define MyAppId "com.audionia.app"
#define StagingDir "..\..\dist\Audionia-0.1.0-win64"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#StagingDir}\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=Audionia-{#MyAppVersion}-win64-setup
SetupIconFile=audionia.ico
UninstallDisplayIcon={app}\audionia.ico
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StagingDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\audionia.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\audionia.ico"; Comment: "Audionia synced audiobook and e-book reader"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\audionia.ico"; Tasks: desktopicon; Comment: "Audionia synced audiobook and e-book reader"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // Deliberately leave %LOCALAPPDATA%\Audionia (audionia.db, settings)
    // and all user media directories completely untouched.
    if not UninstallSilent then
      Log('Audionia uninstalled. User data in %LOCALAPPDATA%\Audionia and user media files were preserved.');
  end;
end;
