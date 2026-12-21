!include FileFunc.nsh

; New installs may use an empty local directory. Replacing or removing files
; requires both the registered path and the identity of the installed payload.
!macro gpuiValidateRoot expected mode
  StrCpy $R8 0
  ; NSIS GetFullPathName fails if an intermediate directory is not yet present.
  System::Call 'kernel32::GetFullPathNameW(w "$INSTDIR", i ${NSIS_MAX_STRLEN}, w .r1, p 0)i.r3'
  StrCpy $2 "$INSTDIR" 2 1
  ${If} $3 < ${NSIS_MAX_STRLEN}
  ${AndIf} $2 == ":\"
  ${AndIf} $3 > 3
    StrCpy $INSTDIR "$1"
    StrCpy $0 "$1" 3
    System::Call 'kernel32::GetDriveTypeW(w r0)i.r2'
    ${If} $2 == 3 ; fixed drive
    ${OrIf} $2 == 2 ; removable drive
      StrCpy $R8 1
      ; Check parents too: the selected last component may not yet exist.
      StrCpy $5 "$1"
      ${Do}
        System::Call 'kernel32::GetFileAttributesW(w r5)i.r2 ?e'
        Pop $4
        ${If} $2 == -1
          ${If} $4 != 2
          ${AndIf} $4 != 3
            StrCpy $R8 0
          ${EndIf}
        ${Else}
          IntOp $2 $2 & 0x410 ; directory, not a reparse point
          ${If} $2 <> 0x10
            StrCpy $R8 0
          ${EndIf}
        ${EndIf}
        ${GetParent} "$5" $5
        StrLen $3 $5
      ${LoopWhile} $3 > 3
    ${EndIf}
  ${EndIf}
  ${If} $R8 == 1
    StrCpy $R8 0
    ${If} ${FileExists} "$INSTDIR\gpui-install.id"
      ${If} "${expected}" != ""
        GetFullPathName $0 "${expected}"
        ${If} $0 == $INSTDIR
          ClearErrors
          FileOpen $3 "$INSTDIR\gpui-install.id" r
          ${IfNot} ${Errors}
            FileRead $3 $4
            FileClose $3
            ${If} $4 == "${APP_ID}"
              StrCpy $R8 1
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
    !if "${mode}" == "install"
    ${Else}
      StrCpy $R8 1
      FindFirst $6 $7 "$INSTDIR\*.*"
      ${DoWhile} $7 != ""
        ${If} $7 != "."
        ${AndIf} $7 != ".."
          StrCpy $R8 0
          ${ExitDo}
        ${EndIf}
        FindNext $6 $7
      ${Loop}
      FindClose $6
    !endif
    ${EndIf}
  ${EndIf}
!macroend

; A portable copy or source build can use the same executable name. Never find
; or kill a process by name: test only the exact image that will be replaced.
!macro customCheckAppRunning
  ${If} ${FileExists} "$INSTDIR\${APP_EXECUTABLE_FILENAME}"
    StrCpy $R6 0
    gpui_wait_for_exit:
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\${APP_EXECUTABLE_FILENAME}", i 0x40000000, i 7, p 0, i 3, i 0, p 0)p.r2'
    ${If} $2 != -1
      System::Call 'kernel32::CloseHandle(p r2)'
    ${Else}
      IntOp $R6 $R6 + 1
      ${If} $R6 < 12
        Sleep 250
        Goto gpui_wait_for_exit
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Exit the installed Twilight Echo GPUI player, then retry. If it is already closed, check that this folder is writable." /SD IDCANCEL IDRETRY gpui_wait_for_exit
      SetErrorLevel 2
      Quit
    ${EndIf}
  ${EndIf}
!macroend

!macro gpuiRemoveAutoStart
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${If} $0 == '"$INSTDIR\${APP_EXECUTABLE_FILENAME}"'
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP_ID}"
  ${EndIf}
!macroend
