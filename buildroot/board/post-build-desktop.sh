#!/bin/sh
# Init scripts the desktop image does not need: inittab starts the X server,
# and the devices are fixed, so nothing has to be detected.
set -e
rm -f "$1"/etc/init.d/S40xorg "$1"/etc/init.d/S10udev "$1"/etc/init.d/S*udev*
