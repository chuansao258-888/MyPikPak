; MAG-1f: browser `magnet:` protocol ownership for the current user.
;
; The registration is identical to the one `platform/magnet_protocol.rs` writes
; from the in-app toggle, so the settings state stays truthful after install:
; HKCU\Software\Classes\magnet -> "<exe>" "%1". HKCU needs no elevation and a
; per-user registration never rewrites another client's machine-wide handler.

!macro NSIS_HOOK_PREINSTALL
  ; CLI-R2: stop only a CLI client running from this installation folder before
  ; replacing files on update. Tauri's installer finds a running app (including
  ; a hidden one) after this hook and asks the user first. Matching by image
  ; name alone would also hit the older client's MyPikPak.exe (case-insensitive).
  Push $0
  System::Call 'kernel32::SetEnvironmentVariableW(w "MYPIKPAK_INSTALL_CLI_EXE", w "$INSTDIR\mypikpak.exe")'
  nsExec::Exec 'powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "$$p = $$env:MYPIKPAK_INSTALL_CLI_EXE; Get-Process -Name mypikpak -ErrorAction SilentlyContinue | Where-Object { $$_.Path -and [string]::Equals($$_.Path, $$p, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force -ErrorAction SilentlyContinue"'
  Pop $0
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\magnet" "" "URL:Magnet Protocol"
  WriteRegStr HKCU "Software\Classes\magnet" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\magnet\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\magnet\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; CLI-R2 (F7): remove the user Path entry and HKCU switch value on real
  ; uninstall only (never on update), hidden and waiting before files are deleted.
  Push $0
  StrCmp $UpdateMode "1" mypikpak_cli_path_done
  IfFileExists "$INSTDIR\${MAINBINARYNAME}.exe" 0 mypikpak_cli_path_done
  nsExec::Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-cli-path'
  Pop $0
mypikpak_cli_path_done:
  Pop $0

  ; Remove the handler only while it still points inside this installation.
  ; StrCmp is case-insensitive, which matches Windows path semantics.
  Push $0
  Push $1
  Push $2
  ReadRegStr $0 HKCU "Software\Classes\magnet\shell\open\command" ""
  StrCmp $0 "" mypikpak_magnet_done
  StrCmp $0 '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"' mypikpak_magnet_remove mypikpak_magnet_prefix
mypikpak_magnet_prefix:
  ; A differently quoted or cased command from this directory is still ours.
  StrLen $1 "$INSTDIR\"
  StrCpy $2 $0 $1 1
  StrCmp $2 "$INSTDIR\" mypikpak_magnet_remove mypikpak_magnet_done
mypikpak_magnet_remove:
  DeleteRegKey HKCU "Software\Classes\magnet"
mypikpak_magnet_done:
  Pop $2
  Pop $1
  Pop $0
!macroend
