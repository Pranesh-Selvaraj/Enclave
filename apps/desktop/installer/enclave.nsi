; Enclave desktop Windows installer (NSIS 3).
;
; Built from CI with:
;   makensis /DVERSION=0.1.0 /DBIN=...\enclave-desktop.exe /DOUTFILE=...\Enclave-0.1.0-windows-x86_64-setup.exe installer\enclave.nsi
;
; Per-user install (no elevation) into %LOCALAPPDATA%\Programs\Enclave. The
; updater downloads this .exe and verifies its SHA-256 + Ed25519 release
; signature before launching it.

Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef BIN
  !define BIN "..\target\release\enclave-desktop.exe"
!endif
!ifndef OUTFILE
  !define OUTFILE "Enclave-windows-x86_64-setup.exe"
!endif

Name "Enclave"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Enclave"
InstallDirRegKey HKCU "Software\Enclave" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ABORTWARNING
!define MUI_ICON "${__FILEDIR__}\..\assets\icons\icon.ico"
!define MUI_UNICON "${__FILEDIR__}\..\assets\icons\icon.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Enclave" SecMain
  SetOutPath "$INSTDIR"
  File "${BIN}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Enclave"
  CreateShortcut "$SMPROGRAMS\Enclave\Enclave.lnk" "$INSTDIR\enclave-desktop.exe"
  CreateShortcut "$DESKTOP\Enclave.lnk" "$INSTDIR\enclave-desktop.exe"
  WriteRegStr HKCU "Software\Enclave" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "DisplayName" "Enclave"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "Publisher" "Enclave contributors"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "UninstallString" "$INSTDIR\uninstall.exe"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\enclave-desktop.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Enclave\Enclave.lnk"
  RMDir "$SMPROGRAMS\Enclave"
  Delete "$DESKTOP\Enclave.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Enclave"
  DeleteRegKey HKCU "Software\Enclave"
SectionEnd
