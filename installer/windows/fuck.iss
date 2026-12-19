; Fuck压缩 Windows 安装包（Inno Setup 7，ISCC 编译）
; 编译： "D:\claude\tools\innosetup7\ISCC.exe" installer\windows\fuck.iss
#define MyAppName "Fuck压缩"
#define MyAppVersion "0.4.0"
#define MyAppExeName "fuck-gui.exe"
#define MyAppPublisher "seagull"
#define RepoRoot "..\.."

[Setup]
AppId={{8E1B6E5A-3C1D-4B7E-9F2A-6D4C2A9B7F10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\Fuck压缩
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#RepoRoot}\dist-win
OutputBaseFilename=Fuck压缩-Setup-{#MyAppVersion}
SetupIconFile={#RepoRoot}\assets\icon\fuck.ico
UninstallDisplayIcon={app}\fuck.ico
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
VersionInfoVersion=0.4.0.0
VersionInfoDescription={#MyAppName} 安装程序
VersionInfoProductName={#MyAppName}

[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式(&D)"; GroupDescription: "附加任务："; Flags: checkedonce
Name: "fileassoc"; Description: "把 .fuck 归档关联到 Fuck压缩(&F)"; GroupDescription: "附加任务："; Flags: checkedonce

[Files]
Source: "{#RepoRoot}\target\release\fuck-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\target\release\fuck.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\assets\icon\fuck.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.md"; DestDir: "{app}"; DestName: "README.md"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\fuck.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\fuck.ico"; Tasks: desktopicon
Name: "{group}\Fuck压缩 命令行"; Filename: "{cmd}"; Parameters: "/k ""{app}\fuck.exe"" --help"; WorkingDir: "{app}"; IconFilename: "{app}\fuck.ico"; Comment: "在命令行窗口里使用 fuck.exe（/k 保持窗口不关闭）"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"

[Registry]
; 管理员安装（默认）写 HKCR；按用户安装（/CURRENTUSER 或取消 UAC 提权）写 HKCU\Software\Classes
Root: HKCR; Subkey: ".fuck"; ValueType: string; ValueName: ""; ValueData: "FuckArchive"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: fileassoc; Check: IsAdminInstallMode
Root: HKCR; Subkey: "FuckArchive"; ValueType: string; ValueName: ""; ValueData: "Fuck压缩归档"; Flags: uninsdeletekey; Tasks: fileassoc; Check: IsAdminInstallMode
Root: HKCR; Subkey: "FuckArchive\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\fuck.ico,0"; Tasks: fileassoc; Check: IsAdminInstallMode
Root: HKCR; Subkey: "FuckArchive\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc; Check: IsAdminInstallMode
Root: HKCU; Subkey: "Software\Classes\.fuck"; ValueType: string; ValueName: ""; ValueData: "FuckArchive"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: fileassoc; Check: not IsAdminInstallMode
Root: HKCU; Subkey: "Software\Classes\FuckArchive"; ValueType: string; ValueName: ""; ValueData: "Fuck压缩归档"; Flags: uninsdeletekey; Tasks: fileassoc; Check: not IsAdminInstallMode
Root: HKCU; Subkey: "Software\Classes\FuckArchive\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\fuck.ico,0"; Tasks: fileassoc; Check: not IsAdminInstallMode
Root: HKCU; Subkey: "Software\Classes\FuckArchive\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: fileassoc; Check: not IsAdminInstallMode

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "启动 {#MyAppName}"; Flags: nowait postinstall skipifsilent
