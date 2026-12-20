Unicode true
RequestExecutionLevel user
ManifestDPIAware true
Name "Twilight Echo GPUI"
BrandingText "Twilight Echo ${VERSION}  ·  x64"
OutFile "${SETUP_EXE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_FILENAME}"
!define MUI_ICON "${APP_ICON}"
!define MUI_UNICON "${APP_ICON}"
!include MUI2.nsh
!ifdef STORE_PAYLOAD
  SetCompress off
!else
  SetCompressor /SOLID lzma
!endif

!include LogicLib.nsh
!include "${PROJECT_DIR}\gpui-owned-files.nsh"
!include gpui-managed-installer.nsh
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\52012069-c962-5125-96cf-86809b3ce164"
!define INSTALL_KEY "Software\52012069-c962-5125-96cf-86809b3ce164"
!define UNINSTALL_EXE "Uninstall ${APP_FILENAME}.exe"

InstallDirRegKey HKCU "${INSTALL_KEY}" "InstallLocation"
AllowSkipFiles off
Var PreviousDir
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDirectory
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(ChooseFolder)"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
SetFont /LANG=${LANG_SIMPCHINESE} "Microsoft YaHei UI" 9
SetFont /LANG=${LANG_ENGLISH} "Segoe UI" 9

LangString ChooseFolder ${LANG_SIMPCHINESE} "请选择空文件夹，或保留原安装目录以更新现有版本。"
LangString ChooseFolder ${LANG_ENGLISH} "Choose an empty folder, or keep the current folder to update your installation."
LangString InvalidFolder ${LANG_SIMPCHINESE} "请选择可写的本地空文件夹或原安装目录。不能使用磁盘根目录、目录链接或存有其他文件的文件夹。"
LangString InvalidFolder ${LANG_ENGLISH} "Choose a writable, empty local folder or your current installation folder. Drive roots, linked folders and unrelated files are not allowed."
LangString MoveFolder ${LANG_SIMPCHINESE} "要将 Twilight Echo 从以下位置迁移到新目录吗？$\r$\n$PreviousDir$\r$\n$\r$\n旧目录中的程序文件将被移除，曲库和设置会保留。"
LangString MoveFolder ${LANG_ENGLISH} "Move Twilight Echo from this folder to the new location?$\r$\n$PreviousDir$\r$\n$\r$\nOld program files will be removed. Your library and settings will be kept."
LangString un.InvalidFolder ${LANG_SIMPCHINESE} "请从原安装目录卸载 Twilight Echo。未更改任何文件。"
LangString un.InvalidFolder ${LANG_ENGLISH} "Run the uninstaller from the registered Twilight Echo folder. No files have been changed."
LangString UpgradeFailed ${LANG_SIMPCHINESE} "无法移除旧版程序文件。请完全退出 Twilight Echo 后重试。"
LangString UpgradeFailed ${LANG_ENGLISH} "Could not retire the previous installation. Exit Twilight Echo and try again."

Function CheckDirectory
  ReadRegStr $PreviousDir HKCU "${INSTALL_KEY}" "InstallLocation"
  !insertmacro gpuiValidateRoot "$PreviousDir" "install"
  StrCmp $R8 1 0 invalid_folder
  ${If} $PreviousDir != ""
  ${AndIf} $PreviousDir != $INSTDIR
  ${AndIf} ${FileExists} "$PreviousDir\${UNINSTALL_EXE}"
    MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION "$(MoveFolder)" /SD IDNO IDYES check_write
    SetErrorLevel 2
    Abort
  ${EndIf}
  check_write:
  ClearErrors
  CreateDirectory "$INSTDIR"
  IfErrors invalid_folder
  GetTempFileName $0 "$INSTDIR"
  IfErrors invalid_folder
  Delete "$0"
  IfErrors invalid_folder
  SetErrorLevel 0
  Return
  invalid_folder:
  MessageBox MB_OK|MB_ICONSTOP "$(InvalidFolder)" /SD IDOK
  SetErrorLevel 2
  Abort
FunctionEnd

Function un.onInit
  ReadRegStr $PreviousDir HKCU "${INSTALL_KEY}" "InstallLocation"
  !insertmacro gpuiValidateRoot "$PreviousDir" "remove"
  ${If} $R8 == 0
    MessageBox MB_OK|MB_ICONSTOP "$(un.InvalidFolder)" /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
FunctionEnd

; Only the installed version knows its complete file inventory.
Function RetirePrevious
  ${If} $PreviousDir != ""
  ${AndIf} ${FileExists} "$PreviousDir\${UNINSTALL_EXE}"
    Push $INSTDIR
    StrCpy $INSTDIR "$PreviousDir"
    !insertmacro gpuiValidateRoot "$PreviousDir" "remove"
    Pop $INSTDIR
    StrCmp $R8 1 0 failed
    InitPluginsDir
    ClearErrors
    CopyFiles /SILENT "$PreviousDir\${UNINSTALL_EXE}" "$PLUGINSDIR\old-uninstall.exe"
    IfErrors failed
    ExecWait '"$PLUGINSDIR\old-uninstall.exe" /S --updated _?=$PreviousDir' $0
    IfErrors failed
    StrCmp $0 0 0 failed
  ${EndIf}
  Return
  failed:
  ${If} $PreviousDir != $INSTDIR
    !insertmacro gpuiRetireOwnedFiles
  ${EndIf}
  MessageBox MB_OK|MB_ICONSTOP "$(UpgradeFailed)" /SD IDOK
  SetErrorLevel 2
  Abort
FunctionEnd

Section
  ; Silent installation bypasses all wizard callbacks, including DirectoryLeave.
  ${If} ${Silent}
    Call CheckDirectory
  ${EndIf}
  !insertmacro customCheckAppRunning
  ${If} $PreviousDir == $INSTDIR
    Call RetirePrevious
  ${EndIf}
  ClearErrors
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD}\*"
  WriteUninstaller "$INSTDIR\${UNINSTALL_EXE}"
  ${If} ${Errors}
    SetErrorLevel 2
    Abort
  ${EndIf}
  ; A move must not remove the old program before the new copy is complete.
  ${If} $PreviousDir != $INSTDIR
    Call RetirePrevious
  ${EndIf}
  CreateShortcut "$SMPROGRAMS\Twilight Echo GPUI.lnk" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  CreateShortcut "$DESKTOP\Twilight Echo GPUI.lnk" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  WriteRegStr HKCU "${INSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Twilight Echo GPUI"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALL_EXE}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALL_EXE}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${If} $PreviousDir != ""
  ${AndIf} $0 == '"$PreviousDir\${APP_EXECUTABLE_FILENAME}"'
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}"'
  ${EndIf}
SectionEnd

Function .onInstSuccess
  IfSilent +2
  ExecShell "open" "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
FunctionEnd

Section "Uninstall"
  !insertmacro customCheckAppRunning
  !insertmacro gpuiRetireOwnedFiles
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "--updated" $1
  ${If} ${Errors}
    !insertmacro gpuiRemoveAutoStart
  ${EndIf}
  Delete "$SMPROGRAMS\Twilight Echo GPUI.lnk"
  Delete "$DESKTOP\Twilight Echo GPUI.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${INSTALL_KEY}"
SectionEnd
