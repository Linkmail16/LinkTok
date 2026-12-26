#!/bin/sh
set -e
DEST="${HOME:?}/.local/lib/linktok"
MENU="${XDG_DATA_HOME:-$HOME/.local/share}/applications/linktok.desktop"
if [ "$1" = quitar ]; then
    rm -rf "${DEST:?}"; rm -f "$MENU"
    echo "LinkTok se quitó. Tu cuenta y tus mensajes siguen en ${XDG_DATA_HOME:-$HOME/.local/share}/linktok"
    exit 0
fi
HERE="$(cd "$(dirname "$0")" && pwd)"
if [ "$HERE" != "$DEST" ]; then
    rm -rf "${DEST:?}.nueva"; mkdir -p "$DEST.nueva"
    cp -r "$HERE/." "$DEST.nueva/" || { rm -rf "${DEST:?}.nueva"; exit 1; }
    rm -rf "${DEST:?}"; mv "$DEST.nueva" "$DEST"
fi
mkdir -p "$(dirname "$MENU")"
cat > "$MENU" <<FIN
[Desktop Entry]
Type=Application
Name=LinkTok
Comment=TikTok para escritorio
Exec="$DEST/LinkTok"
Icon=$DEST/linktok.png
Categories=AudioVideo;Network;
StartupWMClass=linktok
FIN
have="$(PATH="$PATH:/sbin:/usr/sbin" ldconfig -p 2>/dev/null || true)"
if [ -n "$have" ]; then
    for l in libX11 libX11-xcb libxcb libXcursor libXi libXrender libxkbcommon libxkbcommon-x11 libwayland-client libwayland-egl libEGL libGL libfontconfig; do
        case "$have" in *"$l.so"*) ;; *) miss="$miss $l";; esac
    done
    [ -z "$miss" ] || echo "Aviso: a tu sistema le falta$miss. Si LinkTok no abre, instálalo con tu gestor de paquetes."
fi
case "$have" in
    ""|*"libwebkit2gtk-4.1.so"*|*"libwebkitgtk-6.0.so"*) ;;
    *)
        dato(){ sed -n "s/^$1=//p" /etc/os-release 2>/dev/null | tr -d '"'; }
        id="$(dato ID)"; ver="$(dato VERSION_ID)"; ver="${ver%%.*}"; fix=""
        case " $id $(dato ID_LIKE) " in
            *" debian "*|*" ubuntu "*)
                fix="sudo apt install libwebkit2gtk-4.1-0"
                apt-cache show libwebkit2gtk-4.1-0 >/dev/null 2>&1 || ! apt-cache show libwebkitgtk-6.0-4 >/dev/null 2>&1 || fix="sudo apt install libwebkitgtk-6.0-4"
                if [ "$id" = debian ] && [ "${ver:-99}" -lt 12 ]; then fix=""; fi
                if [ "$id" = ubuntu ] && [ "${ver:-99}" -lt 22 ]; then fix=""; fi;;
            *" fedora "*) if [ "$id" = fedora ] && [ "${ver:-99}" -ge 37 ]; then fix="sudo dnf install webkit2gtk4.1"; fi;;
            *" arch "*)
                fix="sudo pacman -S webkit2gtk-4.1"
                pacman -Si webkit2gtk-4.1 >/dev/null 2>&1 || ! pacman -Si webkitgtk-6.0 >/dev/null 2>&1 || fix="sudo pacman -S webkitgtk-6.0";;
            *" suse "*|*" opensuse "*) fix="sudo zypper install libwebkit2gtk-4_1-0";;
        esac
        echo "Aviso: falta WebKitGTK, que hace falta para resolver los captchas de TikTok (también sirve tener Chromium, Chrome, Brave o Edge)."
        [ -z "$fix" ] || echo "Para instalarlo:  $fix";;
esac
echo "Listo: busca LinkTok en tus aplicaciones. Se actualiza solo."
