# Runs installer.nsh's check and nothing else: it installs nothing. Exit code 0 when the check lets an
# installer go on. Run it as: running-app.exe [--updated] /D=<install folder>
!include "LogicLib.nsh"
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

# electron-builder's own `isUpdated` and what it needs, as it writes them into its installers.
!include "${FLAGS}"

!include "${INCLUDE}"

Section
  !insertmacro customCheckAppRunning
  SetErrorLevel 0
SectionEnd
