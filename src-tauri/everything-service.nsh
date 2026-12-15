; The service must never run from a user's writable installation or data directory.
!define WTOOLS_TAURI_DIR "${__FILEDIR__}"
!define WTOOLS_SERVICE_DIR "$PROGRAMFILES64\WTools Everything Service"
!define WTOOLS_SERVICE_EXE "${WTOOLS_SERVICE_DIR}\Everything.exe"
!define WTOOLS_SERVICE_OWNER "Software\WTools\EverythingService"
!define WTOOLS_SERVICE_KEY "SYSTEM\CurrentControlSet\Services\Everything"

!macro NSIS_HOOK_POSTINSTALL
  ${If} $MultiUser.InstallMode == "AllUsers"
    Push $0
    Push $1
    ; Only ERROR_SERVICE_DOES_NOT_EXIST permits an install. Leave stopped services alone.
    nsExec::ExecToStack '"$SYSDIR\sc.exe" query Everything'
    Pop $0
    Pop $1
    ${If} $0 == "1060"
      SetOutPath "${WTOOLS_SERVICE_DIR}"
      File "/oname=Everything.exe" "${WTOOLS_TAURI_DIR}\target\everything-service\everything.exe"
      File "/oname=LICENSE.txt" "${WTOOLS_TAURI_DIR}\..\licenses\Everything-LICENSE.txt"
      ClearErrors
      ExecWait '"${WTOOLS_SERVICE_EXE}" -install-service' $0
      ReadRegStr $1 HKLM "${WTOOLS_SERVICE_KEY}" "ImagePath"
      StrLen $0 '"${WTOOLS_SERVICE_EXE}"'
      StrCpy $1 $1 $0
      ${If} $1 == '"${WTOOLS_SERVICE_EXE}"'
        WriteRegStr HKLM "${WTOOLS_SERVICE_OWNER}" "InstallLocation" "$INSTDIR"
      ${Else}
        ; Do not delete a service binary if its registration could not be read.
        nsExec::ExecToStack '"$SYSDIR\sc.exe" query Everything'
        Pop $0
        Pop $1
        ${If} $0 == "1060"
          DetailPrint "Everything 服务未安装，仍可使用文件夹索引。"
          Delete "${WTOOLS_SERVICE_EXE}"
          Delete "${WTOOLS_SERVICE_DIR}\LICENSE.txt"
        ${EndIf}
      ${EndIf}
      SetOutPath "$INSTDIR"
    ${EndIf}
    Pop $1
    Pop $0
    ClearErrors
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $MultiUser.InstallMode == "AllUsers"
  ${AndIf} $UpdateMode <> 1
    Push $0
    Push $1
    ReadRegStr $0 HKLM "${WTOOLS_SERVICE_OWNER}" "InstallLocation"
    ${If} $0 == $INSTDIR
      ; A subsequent Everything installation may have replaced the shared service.
      ReadRegStr $1 HKLM "${WTOOLS_SERVICE_KEY}" "ImagePath"
      StrLen $0 '"${WTOOLS_SERVICE_EXE}"'
      StrCpy $1 $1 $0
      ${If} $1 == '"${WTOOLS_SERVICE_EXE}"'
        SetOutPath "${WTOOLS_SERVICE_DIR}"
        ExecWait '"${WTOOLS_SERVICE_EXE}" -uninstall-service' $0
        SetOutPath "$TEMP"
      ${EndIf}
      nsExec::ExecToStack '"$SYSDIR\sc.exe" query Everything'
      Pop $0
      Pop $1
      ${If} $0 == "1060"
        Delete "${WTOOLS_SERVICE_EXE}"
        Delete "${WTOOLS_SERVICE_DIR}\LICENSE.txt"
        RMDir "${WTOOLS_SERVICE_DIR}"
        DeleteRegValue HKLM "${WTOOLS_SERVICE_OWNER}" "InstallLocation"
        DeleteRegKey /ifempty HKLM "${WTOOLS_SERVICE_OWNER}"
      ${EndIf}
    ${EndIf}
    Pop $1
    Pop $0
    ClearErrors
  ${EndIf}
!macroend
