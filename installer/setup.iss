#define Name "ShadowverseWB対戦ノート"
#define Repo "https://github.com/ponkan32/ShadowverseWB-MatchNotes"
#define Version "0.2.0"
#define UI "notes-desktop\release\match-notes.exe"
#define Worker "notes-rust\release\swb-pixels.exe"

[Setup]
#ifdef IsolatedTest
AppId=ShadowverseWB-MatchNotes-IsolatedTest
#else
AppId={{432F8459-889F-4B43-97AD-34D389CE46E8}
#endif
AppName={#Name}
AppVersion={#Version}
AppPublisher=ponkan32
AppPublisherURL={#Repo}
AppSupportURL={#Repo}/issues
#ifdef IsolatedTest
DefaultDirName={localappdata}\Programs\ShadowverseWB-MatchNotes-IsolatedTest
#else
DefaultDirName={localappdata}\Programs\ShadowverseWB-MatchNotes
#endif
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
MinVersion=10.0.22000
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\build\dist
OutputBaseFilename=ShadowverseWB-MatchNotes-Setup-x64
UninstallDisplayIcon={app}\{#UI}
SetupIconFile=..\match-notes\desktop\icons\icon.ico
CloseApplications=no
RestartApplications=no
AllowCancelDuringInstall=no
SetupLogging=no

[Languages]
Name: ja; MessagesFile: "compiler:Languages\Japanese.isl"

[Messages]
WelcomeLabel1=ShadowverseWB対戦ノートをインストール
WelcomeLabel2=対戦の記録と振り返りに使える、非公式のWindowsアプリです。%n%n「次へ」を押すとインストールが始まります。%nデスクトップとスタートメニューにショートカットを作成します。%n%n保存済みの対戦履歴は引き継がれます。
FinishedLabel=インストールが完了しました。%n%nゲームを開いてから、対戦ノートの「ログ開始」を押してください。設定で記録中のリアルタイム表示に切り替えられます。%n%n記録を止めるときは、デスクトップの「ShadowverseWB対戦ノート」をもう一度開いてください。
ConfirmUninstall=%1 を削除しますか？%n対戦履歴はパソコンに残ります。

[Files]
Source: "..\build\{#UI}"; DestDir: "{app}\notes-desktop\release"; Flags: ignoreversion
Source: "..\build\{#Worker}"; DestDir: "{app}\notes-rust\release"; Flags: ignoreversion
Source: "..\build\notes-rust\release\matcher.wasm"; DestDir: "{app}\notes-rust\release"; Flags: ignoreversion
Source: "..\build\vcruntime140.dll"; DestDir: "{app}\notes-rust\release"; Flags: ignoreversion
Source: "..\build\notes-index.sqlite3"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\MicrosoftEdgeWebview2Setup.exe"; Flags: dontcopy

[Icons]
Name: "{userdesktop}\{#Name}"; Filename: "{app}\{#UI}"; Check: Not IsTest
Name: "{userprograms}\{#Name}"; Filename: "{app}\{#UI}"; Check: Not IsTest

[Run]
Filename: "{app}\{#UI}"; Description: "対戦ノートを開く"; Flags: postinstall nowait skipifsilent

[Code]
function IsTest: Boolean;
begin
 Result := ExpandConstant('{param:CHECKONLY|0}') = '1';
end;

function HasRuntime: Boolean;
var
 Version: String;
begin
 Result := RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
 if not Result then
   Result := RegQueryStringValue(HKCU, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
 Code: Integer;
begin
 Result := '';
 if not HasRuntime then begin
   WizardForm.StatusLabel.Caption := '画面表示に必要な Microsoft WebView2 を準備しています…';
   ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
   if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Code) or not HasRuntime then
     Result := 'Microsoft WebView2 を準備できませんでした。インターネット接続を確認してからもう一度お試しください。';
 end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
 Code: Integer;
begin
 if CurStep=ssPostInstall then begin
   if not Exec(ExpandConstant('{app}\{#Worker}'), '--check-install', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code<>0) then begin
     if not WizardSilent and (MsgBox('文字認識の準備を確認できませんでした。Windowsの「言語と地域」で日本語の言語オプションから光学式文字認識を追加してください。設定を開きますか？', mbInformation, MB_YESNO)=IDYES) then
       ShellExec('open','ms-settings:regionlanguage','','',SW_SHOWNORMAL,ewNoWait,Code);
   end;
 end;
end;
