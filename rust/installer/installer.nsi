; The Windows installer: one window, no questions, for the current user only. Built by installer/build.ps1.
; It takes the place of the Electron version (1.x): same folder, same file name and same registry keys, so shortcuts,
; "start with Windows" and the update from inside the program go on working, and either version can replace the other.
; -DTRIAL builds one with other names and folders, to try it without touching the installed program.
Unicode true
!include LogicLib.nsh
!include FileFunc.nsh
!include MUI2.nsh

!define KEY_NAME "ec9538ca-86d2-5de0-8569-6a75c6113c1e" ; what electron-builder made of "com.lyricsmarquee.app"
!define APP "LyricsMarquee"
!define FOLDER "lyrics-marquee"
!define RUN_VALUE "electron.app.LyricsMarquee"
!ifdef TRIAL
  !undef KEY_NAME
  !define KEY_NAME "LyricsMarqueeTrial"
  !undef APP
  !define APP "LyricsMarquee Trial"
  !undef FOLDER
  !define FOLDER "lyrics-marquee-trial"
  !undef RUN_VALUE
  !define RUN_VALUE "LyricsMarqueeTrial"
!endif
!define EXE "LyricsMarquee.exe"
!define UNINSTALLER "Uninstall LyricsMarquee.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${KEY_NAME}"
!define INSTALL_KEY "Software\${KEY_NAME}"
!define SITE "https://github.com/Peter11300/LyricsMarquee"

Name "${APP}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${FOLDER}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "${APP} ${VERSION}"
AutoCloseWindow true
ShowInstDetails nevershow
ShowUninstDetails nevershow
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${APP}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "${APP}"
VIAddVersionKey LegalCopyright "MIT License"

!define MUI_ICON "..\..\assets\icon.ico"
!define MUI_UNICON "..\..\assets\icon.ico"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_INSTFILES
; Windows' own language is used when it is one of these, else the first
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Japanese"

LangString still_open ${LANG_ENGLISH} "LyricsMarquee is still open and cannot be closed.$\nPlease close it from its icon next to the clock, then choose Retry."
LangString still_open ${LANG_TRADCHINESE} "LyricsMarquee 還開著，無法自動關閉。$\n請從時鐘旁的圖示結束它，再按「重試」。"
LangString still_open ${LANG_SIMPCHINESE} "LyricsMarquee 仍在运行，无法自动关闭。$\n请从时钟旁的图标退出它，然后点“重试”。"
LangString still_open ${LANG_JAPANESE} "LyricsMarquee がまだ起動していて、終了できません。$\n時計の横のアイコンから終了して、「再試行」を押してください。"
LangString old_stays ${LANG_ENGLISH} "The previous version could not be removed. Nothing was changed.$\nPlease restart Windows and try again."
LangString old_stays ${LANG_TRADCHINESE} "無法移除舊版，這次沒有安裝。$\n請重新啟動 Windows 後再試一次。"
LangString old_stays ${LANG_SIMPCHINESE} "无法移除旧版本，这次没有安装。$\n请重新启动 Windows 后再试一次。"
LangString old_stays ${LANG_JAPANESE} "以前のバージョンを削除できなかったため、インストールしませんでした。$\nWindows を再起動してから、もう一度お試しください。"
LangString sure ${LANG_ENGLISH} "Remove LyricsMarquee from this computer?$\nYour settings are kept in case you install it again."
LangString sure ${LANG_TRADCHINESE} "要從這台電腦移除 LyricsMarquee 嗎？$\n你的設定會保留，之後重新安裝就能接著用。"
LangString sure ${LANG_SIMPCHINESE} "要从这台电脑移除 LyricsMarquee 吗？$\n你的设置会保留，以后重新安装可以继续使用。"
LangString sure ${LANG_JAPANESE} "このパソコンから LyricsMarquee を削除しますか？$\n設定は残るので、再インストールすればそのまま使えます。"

; Asks the program to close, as "Quit" in its menu does, and waits until its file can be replaced.
!macro CLOSE_PROGRAM un
Function ${un}CloseProgram
  retry:
  ${For} $1 1 40
    FindWindow $0 "LyricsMarqueeMain"
    ${If} $0 <> 0
      SendMessage $0 ${WM_CLOSE} 0 0 /TIMEOUT=2000
    ${EndIf}
    ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
      Return
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${IfNot} ${Errors}
      FileClose $0
      Return
    ${EndIf}
    Sleep 250
  ${Next}
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(still_open)" /SD IDCANCEL IDRETRY retry
  SetErrorLevel 2
  Quit
FunctionEnd
!macroend
!insertmacro CLOSE_PROGRAM ""
!insertmacro CLOSE_PROGRAM "un."

Section
  SetShellVarContext current
  ; Icons the user has thrown away stay away. Looked up first: the old uninstaller takes the key with it.
  ReadRegStr $R0 HKCU "${INSTALL_KEY}" "InstallLocation"
  StrCpy $R1 "yes"
  StrCpy $R2 "yes"
  ${If} $R0 != ""
    ${IfNot} ${FileExists} "$DESKTOP\${APP}.lnk"
      StrCpy $R1 ""
    ${EndIf}
    ${IfNot} ${FileExists} "$SMPROGRAMS\${APP}.lnk"
      StrCpy $R2 ""
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\resources\app.asar"
    ; The Electron version: its own uninstaller closes it and knows its files. The settings are somewhere else.
    ReadRegStr $1 HKCU "${INSTALL_KEY}" "InstallLocation"
    ${If} $1 == $INSTDIR
    ${AndIf} ${FileExists} "$INSTDIR\${UNINSTALLER}"
      InitPluginsDir
      CopyFiles /SILENT "$INSTDIR\${UNINSTALLER}" "$PLUGINSDIR\old-uninstaller.exe"
      ClearErrors
      ExecWait '"$PLUGINSDIR\old-uninstaller.exe" /S /KEEP_APP_DATA /currentuser --keep-shortcuts --updated _?=$INSTDIR' $0
    ${EndIf}
    ${If} ${FileExists} "$INSTDIR\resources\app.asar"
      MessageBox MB_OK|MB_ICONSTOP "$(old_stays)" /SD IDOK
      SetErrorLevel 2
      Quit
    ${EndIf}
  ${Else}
    Call CloseProgram
  ${EndIf}

  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "${PROGRAM}"
  File "/oname=LICENSE.txt" "..\..\LICENSE"
  File "/oname=THIRD-PARTY-LICENSES.txt" "${LICENSES}"
  WriteUninstaller "$INSTDIR\${UNINSTALLER}"

  ${If} $R1 != ""
    CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
  ${EndIf}
  ${If} $R2 != ""
    CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"
  ${EndIf}

  WriteRegStr HKCU "${INSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${INSTALL_KEY}" "KeepShortcuts" "true"
  WriteRegStr HKCU "${INSTALL_KEY}" "ShortcutName" "${APP}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP} ${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Peter11300"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${SITE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "HelpLink" "${SITE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}" /currentuser'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /currentuser /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Function .onInstSuccess
  ${IfNot} ${Silent}
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

Function un.onInit
  MessageBox MB_OKCANCEL "$(sure)" /SD IDOK IDOK +2
  Quit
FunctionEnd

Section "Uninstall"
  SetShellVarContext current
  Call un.CloseProgram
  ; Only what was installed, never the whole folder: somebody may keep other files there
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\${UNINSTALLER}"
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"

  ; The installer of the Electron version calls this with --updated: the choices of the user stay then
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "--updated" $1
  ${If} ${Errors}
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${RUN_VALUE}"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${RUN_VALUE}"
    Delete "$DESKTOP\${APP}.lnk"
    Delete "$SMPROGRAMS\${APP}.lnk"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${INSTALL_KEY}"
SectionEnd
