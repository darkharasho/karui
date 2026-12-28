# Runs installer.nsh's check and nothing else: it installs nothing. Exit code 0 when the check lets an
# installer go on. Run it as: running-app.exe [--updated] /D=<install folder>
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!addplugindir /x86-unicode "${PLUGINS}"

Name "running-app"
OutFile "${OUT}"
RequestExecutionLevel user
SilentInstall silent
Unicode true
InstallDir "$TEMP\karui-no-folder"

LoadLanguageFile "${NSISDIR}\Contrib\Language files\English.nlf"
LangString appRunning ${LANG_ENGLISH} "running"
LangString appClosing ${LANG_ENGLISH} "closing"
LangString appCannotBeClosed ${LANG_ENGLISH} "cannot be closed"

!macro _isUpdated _a _b _t _f
  StrCmp $9 "updated" `${_t}` `${_f}`
!macroend
!define isUpdated `"" isUpdated ""`

!include "${INCLUDE}"

Section
  ${GetParameters} $8
  ClearErrors
  ${GetOptions} $8 "--updated" $9
  ${If} ${Errors}
    StrCpy $9 ""
  ${Else}
    StrCpy $9 "updated"
  ${EndIf}
  !insertmacro customCheckAppRunning
  SetErrorLevel 0
SectionEnd
