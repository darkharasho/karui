# Replaces electron-builder's check for a running app in the installers and uninstallers karui-pack
# makes, for both engines. electron-builder 26.15's own misses an app that is a single process, as a
# KarUI app is, and depends on what PowerShell may do. Two engines must never use one data folder at
# once, so nothing is installed or removed while a program runs from the install folder.

!include "LogicLib.nsh"

# How long an app that is closing may take.
!ifndef KARUI_CLOSING_MS
  !define KARUI_CLOSING_MS 30000
!endif

# Counts the programs that run from the install folder into $R0. ACTION `close` also asks each to
# close, `end` ends it, and `count` does neither. Uses $R1 to $R7, and needs karuiFindFolder's.
!macro karuiPrograms ACTION
  StrCpy $R0 0
  # The numbers, and after them the name of a program.
  System::Alloc 131072
  Pop $R1
  System::Call 'kernel32::K32EnumProcesses(p R1, i 65536, *i 0 R2) i .R3'
  ${If} $R3 = 0
    # Unknown, so not safe.
    StrCpy $R0 1
    StrCpy $R2 0
  ${EndIf}
  IntOp $R2 $R2 / 4
  ${While} $R2 > 0
    IntOp $R2 $R2 - 1
    IntOp $R3 $R2 * 4
    IntOp $R3 $R1 + $R3
    System::Call '*$R3(i .R4)'
    # PROCESS_QUERY_LIMITED_INFORMATION, which works for an app run as administrator too. While this
    # is open the number can't become another program's.
    System::Call 'kernel32::OpenProcess(i 0x1000, i 0, i R4) p .R5'
    StrCpy $R6 ""
    StrCpy $R7 0
    ${If} $R5 = 0
      # Another user's, or protected. The system gives its name all the same, as
      # \Device\HarddiskVolume3\..., with NtQuerySystemInformation's SystemProcessIdInformation.
      IntOp $R3 $R1 + 65536
      System::Call '*(p R4, &i2 0, &i2 65534, p R3) p .R5'
      System::Call 'ntdll::NtQuerySystemInformation(i 88, p R5, i 12, p 0) i .R7'
      ${If} $R7 = 0
        System::Call '*$R5(p, &i2 .R7)'
        IntOp $R7 $R7 & 0xffff
        IntOp $R7 $R3 + $R7
        System::Call '*$R7(&i2 0)'
        System::Call '*$R3(&w${NSIS_MAX_STRLEN} .R6)'
      ${EndIf}
      System::Free $R5
      # The name as it was started, so maybe a short one (HML~1.EXE): its file knows the long one.
      # Opened as karuiFindFolder does the folder.
      System::Call 'kernel32::CreateFileW(w "\\?\GLOBALROOT$R6", i 0, i 7, p 0, i 3, i 0, p 0) p .R5'
      ${If} $R5 <> -1
        System::Call 'kernel32::GetFinalPathNameByHandleW(p R5, w .R7, i ${NSIS_MAX_STRLEN}, i 2) i .R3'
        ${If} $R3 > 0
          StrCpy $R6 $R7
        ${EndIf}
        System::Call 'kernel32::CloseHandle(p R5)'
      ${EndIf}
      StrCpy $R7 0
      !insertmacro karuiIsIn $karuiDeviceFolder
      # It can't be ended either, so it is only counted.
      IntOp $R0 $R0 + $R7
    ${Else}
      System::Call 'kernel32::GetExitCodeProcess(p R5, *i 0 R7)'
      # STILL_ACTIVE: a program that has ended is listed for as long as somebody has it open.
      ${If} $R7 = 259
        StrCpy $R7 ${NSIS_MAX_STRLEN}
        System::Call 'kernel32::QueryFullProcessImageNameW(p R5, i 0, w .R6, *i R7R7) i .R3'
        ${If} $R3 = 0
          StrCpy $R6 ""
        ${EndIf}
        # It can have been started by its short name (HML~1.EXE).
        System::Call 'kernel32::GetLongPathNameW(w R6, w .R7, i ${NSIS_MAX_STRLEN}) i .R3'
        ${If} $R3 > 0
          StrCpy $R6 $R7
        ${EndIf}
      ${EndIf}
      StrCpy $R7 0
      !insertmacro karuiIsIn $karuiFolder
      !insertmacro karuiIsIn $karuiRealFolder
      System::Call 'kernel32::GetCurrentProcessId() i .R3'
      ${If} $R7 = 1
      ${AndIf} $R4 <> $R3
        IntOp $R0 $R0 + 1
        !if ${ACTION} == close
          # Without /F it only asks the program's windows to close.
          nsExec::Exec '"$SYSDIR\taskkill.exe" /PID $R4'
          Pop $R3
        !endif
        !if ${ACTION} == end
          # PROCESS_TERMINATE and SYNCHRONIZE
          System::Call 'kernel32::OpenProcess(i 0x100001, i 0, i R4) p .R3'
          ${If} $R3 <> 0
            System::Call 'kernel32::TerminateProcess(p R3, i 1)'
            System::Call 'kernel32::WaitForSingleObject(p R3, i 5000)'
            System::Call 'kernel32::CloseHandle(p R3)'
          ${EndIf}
        !endif
      ${EndIf}
      System::Call 'kernel32::CloseHandle(p R5)'
    ${EndIf}
  ${EndWhile}
  System::Free $R1
!macroend

# Sets $R7 to 1 if the path $R6 starts with FOLDER. The system compares, ignoring case: NSIS's own
# comparison follows the user's language.
!macro karuiIsIn FOLDER
  StrLen $R3 ${FOLDER}
  StrCpy $R3 $R6 $R3
  System::Call 'kernel32::CompareStringOrdinal(w R3, i -1, w "${FOLDER}", i -1, i 1) i .R3'
  ${If} $R3 = 2
    StrCpy $R7 1
  ${EndIf}
!macroend

# Sets the install folder, each with a backslash at the end: $karuiFolder as given, $karuiRealFolder
# without links in it, as a program's path is given, and $karuiDeviceFolder with the device for the
# drive. In variables of their own: electron-builder's macros change registers, `isUpdated` $R9.
!macro karuiFindFolder
  Var /GLOBAL karuiFolder
  Var /GLOBAL karuiRealFolder
  Var /GLOBAL karuiDeviceFolder
  System::Call 'kernel32::GetLongPathNameW(w "$INSTDIR", w .R6, i ${NSIS_MAX_STRLEN}) i .R3'
  ${If} $R3 = 0
    StrCpy $R6 $INSTDIR
  ${EndIf}
  StrCpy $karuiFolder $R6
  StrCpy $karuiRealFolder $R6
  # No program is there.
  StrCpy $karuiDeviceFolder "?"
  # OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS (a folder) and everybody may share it.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR", i 0, i 7, p 0, i 3, i 0x02000000, p 0) p .R5'
  ${If} $R5 <> -1
    System::Call 'kernel32::GetFinalPathNameByHandleW(p R5, w .R6, i ${NSIS_MAX_STRLEN}, i 0) i .R3'
    ${If} $R3 > 0
      # \\?\C:\... or \\?\UNC\server\...
      StrCpy $karuiRealFolder $R6 "" 4
      StrCpy $R3 $karuiRealFolder 4
      ${If} $R3 == "UNC\"
        StrCpy $R3 $karuiRealFolder "" 4
        StrCpy $karuiRealFolder "\\$R3"
      ${EndIf}
    ${EndIf}
    # VOLUME_NAME_NT
    System::Call 'kernel32::GetFinalPathNameByHandleW(p R5, w .R6, i ${NSIS_MAX_STRLEN}, i 2) i .R3'
    ${If} $R3 > 0
      StrCpy $karuiDeviceFolder $R6
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p R5)'
  ${EndIf}
  !insertmacro karuiEndWithBackslash $karuiFolder
  !insertmacro karuiEndWithBackslash $karuiRealFolder
  !insertmacro karuiEndWithBackslash $karuiDeviceFolder
!macroend

!macro karuiEndWithBackslash PATH
  StrCpy $R3 ${PATH} "" -1
  ${If} $R3 != "\"
    StrCpy ${PATH} "${PATH}\"
  ${EndIf}
!macroend

!macro customCheckAppRunning
  !insertmacro karuiFindFolder
  StrCpy $R0 0
  StrLen $0 $karuiFolder
  # Not a whole drive, whose programs are not the app's.
  ${If} $0 > 3
    !insertmacro karuiPrograms count
    ${If} $R0 > 0
      # The installed uninstaller starts a copy of itself, and may take a moment to end.
      Sleep 500
      !insertmacro karuiPrograms count
    ${EndIf}
  ${EndIf}
  ${If} $R0 > 0
    # During an update the app closes by itself. Otherwise the user is asked, as electron-builder does.
    ${IfNot} ${isUpdated}
      ${IfNot} ${Cmd} `MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(appRunning)" /SD IDOK IDOK`
        Quit
      ${EndIf}
      !insertmacro karuiPrograms close
    ${EndIf}
    DetailPrint "$(appClosing)"
    System::Call 'kernel32::GetTickCount() i .r0'
    ${Do}
      Sleep 200
      !insertmacro karuiPrograms count
      ${If} $R0 = 0
        ${ExitDo}
      ${EndIf}
      System::Call 'kernel32::GetTickCount() i .r1'
      IntOp $1 $1 - $0
    ${LoopUntil} $1 >= ${KARUI_CLOSING_MS}

    StrCpy $0 0
    ${While} $R0 > 0
      !insertmacro karuiPrograms end
      !insertmacro karuiPrograms count
      IntOp $0 $0 + 1
      ${If} $R0 > 0
      ${AndIf} $0 >= 3
        # One of an administrator's or another user's, or one that something starts again.
        ${IfNot} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(appCannotBeClosed)" /SD IDCANCEL IDRETRY`
          SetErrorLevel 2
          Quit
        ${EndIf}
      ${EndIf}
    ${EndWhile}
  ${EndIf}
!macroend
