#!/usr/bin/env bash
set -euo pipefail
SDK_ROOT="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ADB_SERIAL="${ADB_SERIAL:-192.168.100.12:5555}"
# Restore the original whole-package enabled state before selecting stock Home.
# This does not uninstall packages, clear data, or change accessibility access.
"$SDK_ROOT/platform-tools/adb" -s "$ADB_SERIAL" shell pm default-state --user 0 com.mitv.tvhome
"$SDK_ROOT/platform-tools/adb" -s "$ADB_SERIAL" shell cmd package set-home-activity --user 0 com.mitv.tvhome/.MainActivityUserMode
"$SDK_ROOT/platform-tools/adb" -s "$ADB_SERIAL" shell input keyevent 3
