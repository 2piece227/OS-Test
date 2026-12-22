#!/bin/sh
# Finishes the desktop's root file system: drops what it never uses and does
# work at build time that would otherwise be repeated at every boot.
set -e
T=$1

# inittab starts the X server, and the devices are fixed, so nothing has to be
# detected.
rm -f "$T"/etc/init.d/S40xorg "$T"/etc/init.d/S*udev*
rm -rf "$T"/etc/udev/hwdb.d "$T"/lib/udev/hwdb.bin

# --- fonts
F=$T/usr/share/fonts
for f in "$F"/dejavu/*.ttf; do
	case ${f##*/} in
	DejaVuSans.ttf|DejaVuSans-Bold.ttf|DejaVuSans-Oblique.ttf) ;;
	DejaVuSansMono.ttf|DejaVuSansMono-Bold.ttf) ;;
	DejaVuSerif.ttf|DejaVuSerif-Bold.ttf) ;;
	*) rm "$f" ;;
	esac
done
# Bitmap fonts: the cursor and the Latin ones that the classic X programs ask for.
rm -rf "$F"/X11/encodings "$F"/X11/cyrillic "$F"/X11/75dpi "$F"/X11/100dpi
for f in "$F"/X11/misc/*.pcf.gz; do
	case ${f##*/} in
	*-ISO8859-1.pcf.gz|cursor.pcf.gz|nil2.pcf.gz) ;;
	*) rm "$f" ;;
	esac
done
(
	cd "$F"/X11/misc
	while read -r file xlfd; do
		[ -f "$file" ] && echo "$file $xlfd"
	done < fonts.dir > fonts.new || true
	{ wc -l < fonts.new; cat fonts.new; } > fonts.dir
	rm fonts.new
)
# Without a cache every program scans all fonts again. The cache records the
# directory's time, which the file system stores in whole seconds.
# /var/cache is a temporary directory in the running system, so it lives in /usr.
# overlay-desktop/etc/fonts/fonts.conf stands on its own.
rm -rf "$T"/etc/fonts/conf.d "$T"/usr/share/fontconfig/conf.avail
touch -d @1700000000 "$F"/dejavu
rm -rf "$T"/usr/share/fontconfig/cache "$T"/tmp/fontconfig
mkdir -p "$T"/usr/share/fontconfig/cache
FONTCONFIG_FILE=/etc/fonts/fonts.conf "$HOST_DIR"/bin/fc-cache --sysroot="$T" -v /usr/share/fonts/dejavu
test -n "$(ls "$T"/usr/share/fontconfig/cache/*.cache-*)"

# --- keyboard layouts, see package/rvweb-apps/src/xkbcache.c
X=$T/usr/share/rvweb/xkb
if [ -f "$X"/xkbcache ]; then
	[ -f "$T"/usr/bin/xkbcomp.real ] || mv "$T"/usr/bin/xkbcomp "$T"/usr/bin/xkbcomp.real
	mv "$X"/xkbcache "$T"/usr/bin/xkbcomp
fi
for f in "$X"/*.xkb; do
	"$HOST_DIR"/bin/xkbcomp -w 0 -R"$T"/usr/share/X11/xkb -xkm - "${f%.xkb}.xkm" < "$f"
done
