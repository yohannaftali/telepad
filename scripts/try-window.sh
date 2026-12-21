#!/bin/sh
# Start Telepad's window with made-up hosts and check that it draws
# (scripts/try-window.py); pictures and logs go to window/.
#   sh scripts/try-window.sh target/release/telepad
set -eu
exe=$1
[ -f "$exe" ] || exe=$exe.exe
tmp=${RUNNER_TEMP:-/tmp}
python3 -m venv "$tmp/venv" || python -m venv "$tmp/venv"
bin="$tmp/venv/bin"
[ -d "$bin" ] || bin="$tmp/venv/Scripts"
"$bin/python" -m pip install -q psutil pillow
if [ "$(uname -s)" = Linux ]; then
    # Without a window manager an X11 window of GPUI stays black.
    xvfb-run -a -s "-screen 0 1400x900x24" \
        sh -c 'openbox & sleep 1; "$0" scripts/try-window.py "$1" window' "$bin/python" "$exe"
else
    "$bin/python" scripts/try-window.py "$exe" window
fi
