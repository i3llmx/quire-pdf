; Quire PDF installer. Installs for the current user only, so it never needs administrator rights.
; Build with: ISCC /DStage=<folder holding quire.exe, pdfium.dll and the notices> installer\quire.iss
#ifndef Stage
  #define Stage "..\dist\app"
#endif
#define Version GetVersionNumbersString(Stage + "\quire.exe")

[Setup]
AppId={{6E0B9C1E-3B0C-4F0E-9C55-7B2F5A4D1E90}
AppName=Quire PDF
AppVersion={#Version}
AppVerName=Quire PDF
AppPublisher=Quire PDF contributors
DefaultDirName={autopf}\Quire PDF
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\quire.exe
UninstallDisplayName=Quire PDF
OutputDir=..\dist
OutputBaseFilename=QuirePDF-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes

[Tasks]
Name: desktop; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Quire PDF"; Filename: "{app}\quire.exe"
Name: "{autodesktop}\Quire PDF"; Filename: "{app}\quire.exe"; Tasks: desktop

[Registry]
; The document type
Root: HKA; Subkey: "Software\Classes\QuirePDF.Document"; ValueType: string; ValueData: "PDF document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\QuirePDF.Document\DefaultIcon"; ValueType: string; ValueData: "{app}\quire.exe,-2"
Root: HKA; Subkey: "Software\Classes\QuirePDF.Document\shell\open\command"; ValueType: string; ValueData: """{app}\quire.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "QuirePDF.Document"; ValueData: ""; Flags: uninsdeletevalue
; "Open with" entry
Root: HKA; Subkey: "Software\Classes\Applications\quire.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Quire PDF"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\quire.exe\shell\open\command"; ValueType: string; ValueData: """{app}\quire.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\quire.exe\DefaultIcon"; ValueType: string; ValueData: "{app}\quire.exe,-2"
Root: HKA; Subkey: "Software\Classes\Applications\quire.exe\SupportedTypes"; ValueType: string; ValueName: ".pdf"; ValueData: ""
; Listing in Settings > Default apps
Root: HKA; Subkey: "Software\Quire PDF"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Quire PDF\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Quire PDF"
Root: HKA; Subkey: "Software\Quire PDF\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Fast PDF viewer and editor"
Root: HKA; Subkey: "Software\Quire PDF\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\quire.exe,0"
Root: HKA; Subkey: "Software\Quire PDF\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "QuirePDF.Document"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Quire PDF"; ValueData: "Software\Quire PDF\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "ms-settings:defaultapps?registeredAppUser=Quire%20PDF"; Description: "Choose Quire as the default PDF app (opens Windows Settings)"; Flags: postinstall shellexec nowait skipifsilent
Filename: "{app}\quire.exe"; Description: "Start Quire PDF"; Flags: postinstall nowait skipifsilent unchecked
