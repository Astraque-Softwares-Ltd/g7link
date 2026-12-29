#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs G7 Link on Linux, with everything it needs, and shows each step
# as it goes:
#
#   curl -fsSL https://github.com/Astraque-Softwares-Ltd/g7link/releases/latest/download/install.sh | sh
#
# It picks the package that fits this system (.deb with apt, .rpm with dnf
# or zypper, the tarball elsewhere), checks it against the release's
# SHA256SUMS.txt, installs it with its dependencies, and then sets up the
# parts that need administrator rights once: the phone as a webcam
# (v4l2loopback), the phone as a keyboard and mouse (/dev/uinput), and the
# firewall, for your local network only.
#
# Options, after `sh -s --` when piped:
#   --uninstall        Remove G7 Link and the system settings this added
#   --no-extras        Install the app only
#   --version X.Y.Z    Install that release instead of the latest
#   --package KIND     deb, rpm or tarball, instead of the one that fits
#   --help             Show this
#
# G7LINK_ASSETS_DIR=/path takes the release files from a folder instead
# of GitHub (for testing).

# Everything is in functions, called on the last line: piped into sh, the
# whole script has arrived before anything runs.

REPO="Astraque-Softwares-Ltd/g7link"
DATA_PORT=7718
MDNS_PORT=5353
LOCALSEND_PORT=53317
MIN_GLIBC="2.39"
WEBCAM_NAME="G7 Link Webcam"
VCAM_MODULES_CONF="/etc/modules-load.d/g7link-vcam.conf"
VCAM_MODPROBE_CONF="/etc/modprobe.d/g7link-vcam.conf"
UINPUT_RULE="/etc/udev/rules.d/70-g7link-uinput.rules"
# One per network card the Doctor's fix was used for.
CARD_CONF_PREFIX="/etc/sysctl.d/90-g7link-"
UINPUT_MODULES_CONF="/etc/modules-load.d/g7link-uinput.conf"
PRIVATE_NETS="192.168.0.0/16 10.0.0.0/8 172.16.0.0/12"

STEP=0
STEPS=7

setup_output() {
    if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
        BOLD="$(printf '\033[1m')"
        DIM="$(printf '\033[2m')"
        GREEN="$(printf '\033[32m')"
        YELLOW="$(printf '\033[33m')"
        RED="$(printf '\033[31m')"
        RESET="$(printf '\033[0m')"
    else
        BOLD="" DIM="" GREEN="" YELLOW="" RED="" RESET=""
    fi
}

step() {
    STEP=$((STEP + 1))
    printf '\n%s[%s/%s] %s%s\n' "$BOLD" "$STEP" "$STEPS" "$1" "$RESET"
}

say() { printf '      %s\n' "$1"; }
good() { printf '      %s%s%s\n' "$GREEN" "$1" "$RESET"; }
note() { printf '      %s%s%s\n' "$YELLOW" "$1" "$RESET"; }

fail() {
    printf '\n%sCould not install G7 Link:%s %s\n' "$RED" "$RESET" "$1" >&2
    [ -n "${2:-}" ] && printf '%s\n' "$2" >&2
    exit 1
}

# Runs a command, showing it first, with its output indented beneath.
run() {
    printf '      %s$ %s%s\n' "$DIM" "$*" "$RESET"
    run_status=0
    # The status goes down the pipe on a line of its own, after the output.
    { "$@" </dev/null 2>&1 || run_status=$?; printf '\n__exit__ %s\n' "$run_status"; } | {
        while IFS= read -r line; do
            case "$line" in
                "__exit__ "*) exit "${line#__exit__ }" ;;
                "") ;;
                *) printf '        %s%s%s\n' "$DIM" "$line" "$RESET" ;;
            esac
        done
    }
}

# Writes the line $2 to the system file $1, showing both.
put_file() {
    printf '      %s$ write %s%s\n' "$DIM" "$1" "$RESET"
    printf '        %s%s%s\n' "$DIM" "$2" "$RESET"
    if [ -n "$SUDO" ]; then
        "$SUDO" mkdir -p "${1%/*}" && printf '%s\n' "$2" | "$SUDO" tee "$1" >/dev/null
    else
        mkdir -p "${1%/*}" && printf '%s\n' "$2" > "$1"
    fi
}

# `run` with administrator rights.
admin() {
    if [ -n "$SUDO" ]; then run "$SUDO" "$@"; else run "$@"; fi
}

usage() {
    cat <<EOF
Installs G7 Link on Linux, with everything it needs.

  curl -fsSL https://github.com/$REPO/releases/latest/download/install.sh | sh
  curl -fsSL https://github.com/$REPO/releases/latest/download/install.sh | sh -s -- [options]

Options:
  --uninstall        Remove G7 Link and the system settings this added
  --no-extras        Install the app only (no webcam, keyboard or firewall setup)
  --version X.Y.Z    Install that release instead of the latest
  --package KIND     deb, rpm or tarball, instead of the one that fits
  --help             Show this
EOF
}

parse_args() {
    UNINSTALL=0
    EXTRAS=1
    WANT_VERSION=""
    PACKAGE=""
    while [ $# -gt 0 ]; do
        case "$1" in
            --uninstall) UNINSTALL=1 ;;
            --no-extras) EXTRAS=0 ;;
            --version) shift; WANT_VERSION="${1:-}"; [ -n "$WANT_VERSION" ] || fail "--version needs a version, such as 0.1.5." ;;
            --version=*) WANT_VERSION="${1#--version=}" ;;
            --package) shift; PACKAGE="${1:-}" ;;
            --package=*) PACKAGE="${1#--package=}" ;;
            -h|--help) usage; exit 0 ;;
            *) fail "unknown option $1" "Run with --help to see the options." ;;
        esac
        shift
    done
    WANT_VERSION="${WANT_VERSION#v}"
    case "$PACKAGE" in
        ""|deb|rpm|tarball) ;;
        *) fail "--package takes deb, rpm or tarball." ;;
    esac
}

# Whether version $1 is at least $2 (dotted numbers).
version_at_least() {
    [ "$(printf '%s\n%s\n' "$2" "$1" | sort -t. -k1,1n -k2,2n -k3,3n | head -n 1)" = "$2" ]
}

has() { command -v "$1" >/dev/null 2>&1; }

find_admin() {
    if [ "$(id -u)" -eq 0 ]; then
        SUDO=""
        HAVE_ADMIN=1
    elif has sudo; then
        SUDO="sudo"
        HAVE_ADMIN=1
    elif has doas; then
        SUDO="doas"
        HAVE_ADMIN=1
    else
        SUDO=""
        HAVE_ADMIN=0
    fi
}

# The user G7 Link runs as: whoever ran this, also through sudo.
find_user() {
    TARGET_USER="$(id -un)"
    TARGET_HOME="$HOME"
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
        TARGET_USER="$SUDO_USER"
        TARGET_HOME="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
    fi
}

check_system() {
    step "Checking this computer"
    [ "$(uname -s)" = "Linux" ] || fail "this installer is for Linux."

    ARCH="$(uname -m)"
    case "$ARCH" in
        x86_64|amd64) ARCH="x86_64"; DEB_ARCH="amd64" ;;
        aarch64|arm64) fail "G7 Link for Linux is built for 64-bit Intel and AMD PCs so far, not ARM." ;;
        *) fail "G7 Link for Linux needs a 64-bit Intel or AMD PC (this is $ARCH)." ;;
    esac

    OS_NAME="Linux"
    if [ -r /etc/os-release ]; then
        # shellcheck disable=SC1091
        OS_NAME="$(. /etc/os-release && printf '%s' "${PRETTY_NAME:-${NAME:-Linux}}")"
    fi

    GLIBC="$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{print $2}')"
    [ -n "$GLIBC" ] || fail "G7 Link needs glibc, and this system uses another C library (such as musl on Alpine)."
    version_at_least "$GLIBC" "$MIN_GLIBC" || fail "this system is too old for G7 Link (glibc $GLIBC; it needs $MIN_GLIBC or newer)." \
        "It runs on Ubuntu 24.04 or newer, Debian 13, Fedora 40 or newer, and other distributions from 2024 on."

    good "$OS_NAME, $ARCH, glibc $GLIBC"

    if [ -z "$PACKAGE" ]; then
        if has apt-get && has dpkg; then
            PACKAGE="deb"
        elif has dnf || has zypper; then
            PACKAGE="rpm"
        else
            PACKAGE="tarball"
        fi
    fi
    find_admin
    find_user
    if [ "$HAVE_ADMIN" -eq 0 ]; then
        if [ "$PACKAGE" != "tarball" ]; then
            note "Neither sudo nor doas is here, so G7 Link goes into your home folder instead."
            PACKAGE="tarball"
        fi
        if [ "$EXTRAS" -eq 1 ]; then
            note "Without administrator rights, the webcam, keyboard and firewall setup is skipped."
            EXTRAS=0
        fi
    fi
    case "$PACKAGE" in
        deb) say "Package: .deb, installed with apt" ;;
        rpm) if has dnf; then say "Package: .rpm, installed with dnf"; else say "Package: .rpm, installed with zypper"; fi ;;
        tarball) say "Package: the portable tarball" ;;
    esac
    if [ "$HAVE_ADMIN" -eq 1 ] && [ -n "$SUDO" ]; then
        say "Some steps need administrator rights; $SUDO may ask for your password."
        # Asked once, up front, rather than in the middle of a step. sudo
        # reads the password from the terminal, not from the piped script.
        "$SUDO" true || fail "administrator rights are needed to install G7 Link."
    fi
}

# Fetches $1 to file $2.
fetch() {
    if [ -n "${G7LINK_ASSETS_DIR:-}" ]; then
        cp "$G7LINK_ASSETS_DIR/${1##*/}" "$2"
    elif has curl; then
        # A link that stalls (a network change mid-run) gives up instead of hanging: no
        # connection within 15 s, or under 1 kB/s for 30 s, and curl tries again.
        curl -fsSL --retry 3 --retry-connrefused --connect-timeout 15 --speed-limit 1024 --speed-time 30 -o "$2" "$1"
    elif has wget; then
        wget -q --timeout=30 --tries=3 -O "$2" "$1"
    else
        fail "this needs curl or wget to download G7 Link." "Install one of them and run this again."
    fi
}

find_release() {
    step "Finding the release"
    if [ -n "$WANT_VERSION" ]; then
        VERSION="$WANT_VERSION"
    elif [ -n "${G7LINK_ASSETS_DIR:-}" ]; then
        for f in "$G7LINK_ASSETS_DIR"/G7Link-*-linux-x86_64.tar.gz; do
            [ -f "$f" ] || continue
            VERSION="${f##*/G7Link-}"
            VERSION="${VERSION%-linux-x86_64.tar.gz}"
        done
    else
        VERSION=""
        if fetch "https://api.github.com/repos/$REPO/releases/latest" "$WORK/release.json"; then
            VERSION="$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\{0,1\}\([^"]*\)".*/\1/p' "$WORK/release.json" | head -n 1)"
        fi
        if [ -z "$VERSION" ] && has curl; then
            # The API can be unreachable or rate-limited; the release page's redirect names the tag too.
            latest="$(curl -fsSIL --connect-timeout 15 --max-time 60 -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest" || true)"
            case "$latest" in
                */releases/tag/v*) VERSION="${latest##*/releases/tag/v}" ;;
            esac
        fi
        [ -n "$VERSION" ] || fail "couldn't reach GitHub to find the latest release." \
            "Check the internet connection and try again, or name it: --version X.Y.Z"
    fi
    [ -n "$VERSION" ] || fail "couldn't tell which version is the latest."
    BASE_URL="https://github.com/$REPO/releases/download/v$VERSION"
    case "$PACKAGE" in
        deb) ASSET="g7link_${VERSION}_${DEB_ARCH}.deb" ;;
        rpm) ASSET="g7link-${VERSION}-1.${ARCH}.rpm" ;;
        tarball) ASSET="G7Link-${VERSION}-linux-${ARCH}.tar.gz" ;;
    esac
    good "G7 Link $VERSION"
}

download() {
    step "Downloading $ASSET"
    say "From $BASE_URL"
    fetch "$BASE_URL/$ASSET" "$WORK/$ASSET" || fail "couldn't download $ASSET." \
        "If this release has no such file yet, try --package tarball."
    fetch "$BASE_URL/SHA256SUMS.txt" "$WORK/SHA256SUMS.txt" || fail "couldn't download SHA256SUMS.txt to check the download."
    size="$(du -h "$WORK/$ASSET" | cut -f1)"
    say "Downloaded $size"
    expected="$(awk -v f="$ASSET" '$2 == f || $2 == "*"f {print $1}' "$WORK/SHA256SUMS.txt" | head -n 1)"
    [ -n "$expected" ] || fail "$ASSET isn't listed in SHA256SUMS.txt, so it can't be checked."
    actual="$(sha256sum "$WORK/$ASSET" | cut -d' ' -f1)"
    [ "$actual" = "$expected" ] || fail "the download doesn't match SHA256SUMS.txt; it may be damaged or tampered with." \
        "Nothing was installed. Try again in a moment."
    good "Checksum matches SHA256SUMS.txt"
    # Readable by the package manager's own user (apt's _apt).
    chmod 755 "$WORK"
    chmod 644 "$WORK/$ASSET"
}

install_tarball_dependencies() {
    if has pacman; then
        admin pacman -S --needed --noconfirm libglvnd libx11 libxcb libxkbcommon wayland fontconfig freetype2 dbus \
            fuse3 openh264 libpulse libxtst wl-clipboard xclip xdg-utils polkit curl \
            || note "Some libraries didn't install; G7 Link may not start until they do."
    else
        say "Make sure OpenGL, X11 or Wayland, fontconfig, freetype and D-Bus libraries are installed."
    fi
}

install_app() {
    step "Installing G7 Link"
    case "$PACKAGE" in
        deb)
            admin env DEBIAN_FRONTEND=noninteractive apt-get update || note "Couldn't refresh the package lists; trying with what's there."
            admin env DEBIAN_FRONTEND=noninteractive apt-get install -y "$WORK/$ASSET" \
                || fail "apt couldn't install the package." "The messages above say why."
            if [ -f /etc/apt/sources.list.d/g7link.sources ]; then
                say "New versions come with apt upgrade, too."
            fi
            ;;
        rpm)
            if has dnf; then
                admin dnf install -y --nogpgcheck "$WORK/$ASSET" || fail "dnf couldn't install the package." "The messages above say why."
            else
                admin zypper --non-interactive --no-gpg-checks install "$WORK/$ASSET" \
                    || fail "zypper couldn't install the package." "The messages above say why."
            fi
            ;;
        tarball)
            run tar -xzf "$WORK/$ASSET" -C "$WORK" || fail "couldn't unpack $ASSET."
            if [ "$HAVE_ADMIN" -eq 1 ]; then
                install_tarball_dependencies
                admin "$WORK/G7Link-$VERSION-linux-$ARCH/install.sh" || fail "the tarball's installer failed." "The messages above say why."
            else
                run "$WORK/G7Link-$VERSION-linux-$ARCH/install.sh" || fail "the tarball's installer failed." "The messages above say why."
                case ":$PATH:" in
                    *":$HOME/.local/bin:"*) ;;
                    *) note "Add ~/.local/bin to your PATH to start it with g7link-desktop from a terminal." ;;
                esac
            fi
            ;;
    esac
    good "G7 Link $VERSION is installed, with its entry in your app menu"
}

# Whether the kernel can load modules here (not in most containers).
can_load_modules() {
    [ -d "/lib/modules/$(uname -r)" ] && has modprobe
}

setup_webcam() {
    step "Phone as webcam"
    if [ "$EXTRAS" -eq 0 ]; then say "Skipped."; return 0; fi
    if ! can_load_modules; then
        note "Skipped: this system can't load kernel modules (a container?)."
        return 0
    fi
    if ! modinfo v4l2loopback >/dev/null 2>&1; then
        say "Installing the v4l2loopback driver, which gives apps the G7 Link Webcam"
        if has apt-get; then
            admin env DEBIAN_FRONTEND=noninteractive apt-get install -y "linux-headers-$(uname -r)" \
                || note "No kernel headers for $(uname -r); the driver may not build."
            admin env DEBIAN_FRONTEND=noninteractive apt-get install -y v4l2loopback-dkms || true
        elif has dnf; then
            admin dnf install -y v4l2loopback || true
        elif has zypper; then
            admin zypper --non-interactive install v4l2loopback-kmp-default || true
        elif has pacman; then
            admin pacman -S --needed --noconfirm v4l2loopback-dkms || true
        fi
    fi
    if ! modinfo v4l2loopback >/dev/null 2>&1; then
        if has dnf; then
            note "Fedora gets v4l2loopback from RPM Fusion. To use the phone as a webcam, enable it"
            note "(https://rpmfusion.org/Configuration), then run: sudo dnf install v4l2loopback"
        else
            note "v4l2loopback isn't available for this kernel; the phone as webcam won't work until it is."
        fi
        return 0
    fi
    put_file "$VCAM_MODULES_CONF" "v4l2loopback"
    put_file "$VCAM_MODPROBE_CONF" "options v4l2loopback exclusive_caps=1 card_label=\"$WEBCAM_NAME\""
    if [ -d /sys/module/v4l2loopback ]; then
        good "Ready: the driver is loaded and starts with the computer"
        return 0
    fi
    if admin modprobe v4l2loopback exclusive_caps=1 "card_label=$WEBCAM_NAME"; then
        good "Ready: apps list the G7 Link Webcam"
    elif has mokutil && mokutil --sb-state 2>/dev/null | grep -q enabled; then
        note "Secure Boot blocks the new driver until its key is enrolled. Run:"
        note "  sudo mokutil --import /var/lib/dkms/mok.pub"
        note "then restart and choose Enroll MOK. After that, the webcam works."
    else
        note "The driver didn't load now; it will after a restart."
    fi
}

setup_input() {
    step "Phone as keyboard and mouse"
    if [ "$EXTRAS" -eq 0 ]; then say "Skipped."; return 0; fi
    if [ ! -d /etc/udev ]; then
        note "Skipped: this system has no udev."
        return 0
    fi
    # The signed-in user (not every account) may create input devices, as
    # with game controller drivers.
    put_file "$UINPUT_RULE" 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"'
    put_file "$UINPUT_MODULES_CONF" "uinput"
    if can_load_modules; then
        admin modprobe uinput || true
    fi
    if has udevadm && [ -d /run/udev ]; then
        admin udevadm control --reload-rules || true
        admin udevadm trigger --sysname-match=uinput || true
    fi
    good "Ready: your phone can type and move the pointer here"
}

# Prints the commands that open (or with $1 = delete, close) the ports.
ufw_rules() {
    for net in $PRIVATE_NETS fe80::/10; do
        for port in $DATA_PORT $LOCALSEND_PORT; do
            echo "ufw $1 allow from $net to any port $port proto tcp"
            echo "ufw $1 allow from $net to any port $port proto udp"
        done
        echo "ufw $1 allow from $net to any port $MDNS_PORT proto udp"
    done
}

firewalld_rules() {
    for net in $PRIVATE_NETS; do
        for port in $DATA_PORT $LOCALSEND_PORT; do
            for proto in tcp udp; do
                echo "firewall-cmd --permanent --$1-rich-rule='rule family=\"ipv4\" source address=\"$net\" port port=\"$port\" protocol=\"$proto\" accept'"
            done
        done
        echo "firewall-cmd --permanent --$1-rich-rule='rule family=\"ipv4\" source address=\"$net\" port port=\"$MDNS_PORT\" protocol=\"udp\" accept'"
    done
    for port in $DATA_PORT $LOCALSEND_PORT; do
        for proto in tcp udp; do
            echo "firewall-cmd --permanent --$1-rich-rule='rule family=\"ipv6\" source address=\"fe80::/10\" port port=\"$port\" protocol=\"$proto\" accept'"
        done
    done
    echo "firewall-cmd --permanent --$1-rich-rule='rule family=\"ipv6\" source address=\"fe80::/10\" port port=\"$MDNS_PORT\" protocol=\"udp\" accept'"
}

firewall_kind() {
    if has ufw && $SUDO ufw status 2>/dev/null </dev/null | grep -q '^Status: active'; then
        echo ufw
    elif has firewall-cmd && firewall-cmd --state >/dev/null 2>&1 </dev/null; then
        echo firewalld
    fi
}

# Tells the app what was opened in the firewall (it can't read the rules
# itself): writes the line $2 to the file $1 in its data folder, as the user.
remember() {
    [ -n "$TARGET_HOME" ] || return 0
    dir="${XDG_DATA_HOME:-$TARGET_HOME/.local/share}/G7Link"
    if [ "$(id -u)" -eq 0 ] && [ "$TARGET_USER" != "root" ]; then
        # The user's shell expands these, so a quote in the folder name stays a quote.
        # shellcheck disable=SC2016
        NL_DIR="$dir" NL_FILE="$1" NL_LINE="$2" su -s /bin/sh "$TARGET_USER" \
            -c 'mkdir -p "$NL_DIR" && printf "%s\n" "$NL_LINE" > "$NL_DIR/$NL_FILE"' 2>/dev/null || true
    elif [ "$(id -u)" -ne 0 ]; then
        if mkdir -p "$dir"; then printf '%s\n' "$2" > "$dir/$1" || true; fi
    fi
}

remember_firewall() { remember firewall_verified "$DATA_PORT"; }

# Tailscale's interface, which phones use away from home. Tailscale's own
# rules may let everything in on it already; then this rule changes nothing.
allow_tailnet() {
    [ -e /sys/class/net/tailscale0 ] || return 0
    if admin ufw allow in on tailscale0 to any port "$DATA_PORT" proto udp; then
        remember firewall_tailnet "tailscale0 $DATA_PORT"
        good "Ready: your phone can reach this PC through Tailscale too"
    else
        note "Couldn't allow G7 Link on Tailscale; the Connection Doctor in G7 Link can do it later."
    fi
}

setup_firewall() {
    step "Firewall"
    if [ "$EXTRAS" -eq 0 ]; then say "Skipped."; return 0; fi
    case "$(firewall_kind)" in
        ufw)
            say "Opening G7 Link's ports to your local network only"
            ufw_rules "" | while IFS= read -r rule; do
                # IPv6 rules fail where ufw has IPv6 turned off; that's fine.
                # shellcheck disable=SC2086
                admin $rule || case "$rule" in *fe80::*) ;; *) exit 1 ;; esac
            done || { note "Some rules didn't apply; G7 Link's Settings can fix this later."; return 0; }
            remember_firewall
            good "Ready: phones on your network can reach this PC"
            allow_tailnet
            ;;
        firewalld)
            say "Opening G7 Link's ports to your local network only"
            firewalld_rules add > "$WORK/firewalld.sh"
            echo "firewall-cmd --reload" >> "$WORK/firewalld.sh"
            admin sh -e "$WORK/firewalld.sh" || { note "Some rules didn't apply; G7 Link's Settings can fix this later."; return 0; }
            remember_firewall
            good "Ready: phones on your network can reach this PC"
            ;;
        *)
            good "No firewall is on, so there's nothing to open"
            ;;
    esac
}

finish() {
    printf '\n%sG7 Link %s is ready.%s\n' "$BOLD" "$VERSION" "$RESET"
    echo "Open it from your app menu, or run g7link-desktop."
    echo "It updates itself from now on. If it was already open, quit and open it again."
    show_phone_app
}

# Where to get the Android app: the installed app prints a QR code of it to
# scan with the phone. Any time later: g7link-desktop --phone-app
show_phone_app() {
    printf '\n%sOn your phone%s\n' "$BOLD" "$RESET"
    app="$(find_app)"
    if [ -n "$app" ] && "$app" --phone-app; then
        echo "Then open G7 Link on the phone and pair. To see this again: g7link-desktop --phone-app"
    else
        echo "Get the Android app: https://github.com/$REPO/releases/download/v$VERSION/G7Link-$VERSION-android.apk"
        echo "Then open G7 Link on the phone and pair."
    fi
}

# The installed app, wherever this or an older installer put it; empty when
# it isn't there.
find_app() {
    user_share="${XDG_DATA_HOME:-$TARGET_HOME/.local/share}"
    for candidate in "$(command -v g7link-desktop 2>/dev/null || true)" /usr/bin/g7link-desktop \
        /usr/local/bin/g7link-desktop /opt/g7link/g7link-desktop "$TARGET_HOME/.local/bin/g7link-desktop" \
        "$user_share/g7link-app/g7link-desktop"; do
        if [ -n "$candidate" ] && [ -x "$candidate" ]; then
            echo "$candidate"
            return 0
        fi
    done
}

# Has the installed app undo what it set up for the user (the file managers'
# Send to entries, the phone bookmarks, its menu entry, starting with the
# computer) and quit if it's running. As the user, not root: those are in
# their home. Whatever happens, the uninstall goes on.
app_cleanup() {
    app="$(find_app)"
    if [ -z "$app" ]; then
        say "The app isn't here, so it can't clean up after itself."
        return 0
    fi
    set -- "$app" --uninstall
    if [ "$(id -u)" -eq 0 ] && [ "$TARGET_USER" != "root" ]; then
        # The user's shell expands it, so a quote in the path stays a quote.
        # shellcheck disable=SC2016
        set -- env G7LINK_APP="$app" su -s /bin/sh "$TARGET_USER" -c 'exec "$G7LINK_APP" --uninstall'
    fi
    if has timeout; then set -- timeout 60 "$@"; fi
    if run "$@"; then
        good "The app removed its menu entries and file manager actions"
    else
        note "The app couldn't clean up after itself; going on."
    fi
}

uninstall() {
    STEPS=3
    find_admin
    find_user
    step "Removing G7 Link"
    app_cleanup
    removed=0
    if has dpkg && dpkg -s g7link >/dev/null 2>&1; then
        admin env DEBIAN_FRONTEND=noninteractive apt-get remove -y g7link && removed=1
    fi
    if has rpm && rpm -q --quiet g7link 2>/dev/null; then
        if has dnf; then admin dnf remove -y g7link && removed=1
        elif has zypper; then admin zypper --non-interactive remove g7link && removed=1
        else admin rpm -e g7link && removed=1
        fi
    fi
    if [ -d /opt/g7link ]; then
        admin rm -rf /opt/g7link /usr/local/bin/g7link-desktop /usr/share/applications/g7link.desktop \
            /usr/share/metainfo/org.g7link.desktop.metainfo.xml /usr/share/icons/hicolor/scalable/apps/g7link.svg \
            /usr/share/icons/hicolor/512x512/apps/g7link.png && removed=1
    fi
    user_share="${XDG_DATA_HOME:-$TARGET_HOME/.local/share}"
    if [ -d "$user_share/g7link-app" ]; then
        run rm -rf "$user_share/g7link-app" "$TARGET_HOME/.local/bin/g7link-desktop" \
            "$user_share/metainfo/org.g7link.desktop.metainfo.xml" && removed=1
    fi
    # The menu entry and icon the app keeps for itself, and starting with the computer.
    run rm -f "$user_share/applications/g7link.desktop" "$user_share/icons/hicolor/256x256/apps/g7link.png" \
        "$user_share/icons/hicolor/512x512/apps/g7link.png" "$user_share/icons/hicolor/scalable/apps/g7link.svg" \
        "${XDG_CONFIG_HOME:-$TARGET_HOME/.config}/autostart/g7link.desktop"
    if [ "$removed" -eq 1 ]; then good "The app is removed"; else say "The app wasn't installed by a package or the tarball."; fi

    step "Removing the system settings"
    if [ "$HAVE_ADMIN" -eq 1 ]; then
        admin rm -f "$VCAM_MODULES_CONF" "$VCAM_MODPROBE_CONF" "$UINPUT_RULE" "$UINPUT_MODULES_CONF"
        if has udevadm && [ -d /run/udev ]; then admin udevadm control --reload-rules || true; fi
        # Each card is as the system starts it again after a restart.
        admin rm -f "$CARD_CONF_PREFIX"*.conf
        good "Webcam, keyboard and network card settings are removed"
    else
        note "Without administrator rights, settings in /etc stay."
    fi

    step "Closing the firewall"
    case "$(firewall_kind)" in
        ufw)
            ufw_rules delete | while IFS= read -r rule; do
                # shellcheck disable=SC2086
                admin $rule || true
            done
            # The rule for Tailscale, if the installer added it; it may not be there.
            admin ufw delete allow in on tailscale0 to any port "$DATA_PORT" proto udp || true
            rm -f "$user_share/G7Link/firewall_tailnet" 2>/dev/null || true
            good "G7 Link's ports are closed again"
            ;;
        firewalld)
            firewalld_rules remove | sed 's/$/ || true/' > "$WORK/firewalld.sh"
            echo "firewall-cmd --reload" >> "$WORK/firewalld.sh"
            admin sh "$WORK/firewalld.sh" || true
            good "G7 Link's ports are closed again"
            ;;
        *) say "No firewall is on." ;;
    esac

    printf '\n%sG7 Link is removed.%s\n' "$BOLD" "$RESET"
    echo "Your settings and paired devices are still in ${user_share}/G7Link;"
    echo "delete that folder to remove them too."
}

main() {
    # modprobe, modinfo and udevadm live in sbin, which isn't always on a user's PATH.
    PATH="$PATH:/usr/sbin:/sbin"
    setup_output
    parse_args "$@"
    WORK="$(mktemp -d "${TMPDIR:-/tmp}/g7link-install.XXXXXX")" || fail "couldn't create a temporary folder."
    trap 'rm -rf "$WORK"' EXIT
    trap 'exit 130' INT TERM

    if [ "$UNINSTALL" -eq 1 ]; then
        printf '%sG7 Link uninstaller%s\n' "$BOLD" "$RESET"
        uninstall
        return 0
    fi

    printf '%sG7 Link installer%s\n' "$BOLD" "$RESET"
    check_system
    find_release
    download
    install_app
    setup_webcam
    setup_input
    setup_firewall
    finish
}

main "$@"
