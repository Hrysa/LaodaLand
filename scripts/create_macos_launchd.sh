#!/bin/sh
set -eu

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
for tool in node cargo npm; do
    command -v "$tool" >/dev/null || { echo "缺少构建工具: $tool" >&2; exit 1; }
done
NAME="hub-supervisor"
ROOT_DIR="$(CDPATH= cd "$(dirname "$0")/.." && pwd)" || exit 1

DIR="$HOME/Library/LaunchAgents"
mkdir -p "$DIR"

cat > "$DIR/$NAME.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>$NAME</string>
    <key>ProgramArguments</key>
    <array>
        <string>$(command -v node)</string>
        <string>$ROOT_DIR/make.mjs</string>
        <string>$NAME</string>
    </array>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>$PATH</string>
    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>$HOME/Library/Logs/$NAME.log</string>
    <key>StandardErrorPath</key>
    <string>$HOME/Library/Logs/$NAME.err</string>
</dict>
</plist>
EOF

plutil -lint "$DIR/$NAME.plist"
if launchctl print "gui/$(id -u)/$NAME" >/dev/null 2>&1; then
    launchctl bootout "gui/$(id -u)/$NAME"
fi
launchctl bootstrap "gui/$(id -u)" "$DIR/$NAME.plist"
