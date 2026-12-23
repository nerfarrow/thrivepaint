#!/bin/bash
[ -n "$DBUS_SESSION_BUS_ADDRESS" ] || exec dbus-run-session -- "$0" "$@"
# Runs inside the rig: an empty desktop nobody sees, with thrivePaint on it, then "$@".
#   docker run … thrivepaint-rig:test /src/rig/desk.sh bash /tests/something.sh
export XDG_RUNTIME_DIR=/tmp/run SCREEN=${SCREEN:-1600x1000} HOME=/home/thrive
export WLR_BACKENDS=headless WLR_RENDERER=${WLR_RENDERER:-pixman} WLR_LIBINPUT_NO_DEVICES=1 LIBGL_ALWAYS_SOFTWARE=1
mkdir -p -m 700 $XDG_RUNTIME_DIR $HOME/.config/labwc
cat > $HOME/.config/labwc/rc.xml <<'X'
<labwc_config><core><decoration>server</decoration></core><focus><followMouse>no</followMouse></focus>
<mouse><default/><context name="Frame"><mousebind button="A-Left" action="Drag"/><mousebind button="A-Left" action="Press"/><mousebind button="A-Right" action="Drag"/><mousebind button="A-Right" action="Press"/></context></mouse>
<windowRules><windowRule identifier="com.nerfarrow.thrivePaint" matchOnce="true"><action name="Maximize"/></windowRule></windowRules></labwc_config>
X
# Its own menu has an Exit in it, which a hand that clicks about finds sooner or later.
echo '<openbox_menu><menu id="root-menu" label=""><item label="Nothing"><action name="None"/></item></menu></openbox_menu>' > $HOME/.config/labwc/menu.xml
labwc > /tmp/labwc.log 2>&1 &
for _ in $(seq 50); do [ -S $XDG_RUNTIME_DIR/wayland-0 ] && break; sleep .1; done
export WAYLAND_DISPLAY=wayland-0 XDG_SESSION_TYPE=wayland
wlr-randr --output HEADLESS-1 --custom-mode $SCREEN >/dev/null
paint() { /build/target/release/thrivepaint "$@" > /tmp/paint.log 2>&1 & for _ in $(seq 100); do wlrctl window find app_id:com.nerfarrow.thrivePaint >/dev/null 2>&1 && break; sleep .1; done; sleep 1; }
hand() { python3 -I /src/rig/hand.py "$@"; }
export -f paint hand
"$@"
