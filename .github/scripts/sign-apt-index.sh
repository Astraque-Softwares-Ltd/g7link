#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# sign-apt-index.sh <folder with Release> <public key>: signs the apt source's `Release`
# as `InRelease` with the key in APT_SIGNING_KEY, and checks it as apt will: with the
# public key that's in the package.
set -euo pipefail
folder=$1 public=$2
GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all || true; rm -rf "$GNUPGHOME"' EXIT
gpg --batch --quiet --import <<<"$APT_SIGNING_KEY"
gpg --batch --yes --quiet --digest-algo SHA512 --clearsign --output "$folder/InRelease" "$folder/Release"
gpg --batch --quiet --dearmor <"$public" >"$GNUPGHOME/public.gpg"
gpgv --keyring "$GNUPGHOME/public.gpg" "$folder/InRelease" || {
    echo "::error::the signing key isn't the one in the package ($public)"
    rm -f "$folder/InRelease"
    exit 1
}
