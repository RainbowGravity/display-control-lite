; Inno Setup 6 script for Display Control Lite.
; Build with tools\build_installer.ps1 (it compiles the release exe and passes the version).
; Per-user install: no administrator rights needed, nothing outside the user profile.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define AppName "Display Control Lite"
#define AppExe "DisplayControlLite.exe"
; must match RUN_VALUE in app/src/shell.rs and AUMID in app/src/toast.rs
#define RunValue "DisplayControlLite"
#define Aumid "DisplayControlLite.Desktop"

[Setup]
AppId={{6F1C2B7E-4D35-4E8A-9B1F-2C7D3A5E9F40}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=RainbowGravity
AppPublisherURL=https://github.com/RainbowGravity/display-control-lite
AppSupportURL=https://github.com/RainbowGravity/display-control-lite/issues
AppUpdatesURL=https://github.com/RainbowGravity/display-control-lite/releases
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\app\assets\app.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=DisplayControlLite-{#AppVersion}-setup
; an update closes the running copy (it lives in the tray) and starts it again at the end
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "portuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "thai"; MessagesFile: "compiler:Languages\Thai.isl"

[CustomMessages]
AutoStart=Start with Windows (in the tray)
russian.AutoStart=Запускать вместе с Windows (в трее)
german.AutoStart=Mit Windows starten (im Infobereich)
spanish.AutoStart=Iniciar con Windows (en la bandeja)
french.AutoStart=Lancer avec Windows (dans la zone de notification)
italian.AutoStart=Avvia con Windows (nell'area di notifica)
portuguese.AutoStart=Iniciar com o Windows (na bandeja)
turkish.AutoStart=Windows ile başlat (sistem tepsisinde)
japanese.AutoStart=Windows と同時に起動 (トレイに常駐)
korean.AutoStart=Windows 시작 시 실행 (트레이)
thai.AutoStart=เริ่มพร้อม Windows (ในถาด)

[Tasks]
Name: "autostart"; Description: "{cm:AutoStart}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\monctl.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; the same shortcut the app makes for itself: toasts need its AppUserModelID
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; AppUserModelID: "{#Aumid}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"" --minimized"; Tasks: autostart
; the app can switch autostart on by itself later, so always clear it on uninstall
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#RunValue}"; Flags: uninsdeletevalue
; written by the app for its notifications
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Aumid}"; Flags: uninsdeletekey dontcreatekey

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM {#AppExe} /F"; Flags: runhidden; RunOnceId: "StopApp"

; settings in %APPDATA%\DisplayControlLite are kept, so a reinstall picks them up
